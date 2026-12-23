// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The attach socket and the `ctl` fifo, as files and sockets: what
//! [`super::attach`] frames, [`AttachServer`] and [`ControlFifo`] carry.
//!
//! Both live in the bundle folder (`attach` and `ctl`), where Podman looks
//! for them (`oci_conmon_attach_common.go`). The socket is a
//! `SOCK_SEQPACKET` socket of mode 0700 that any number of clients
//! connect to; the fifo is opened for reading and, so that it does not
//! report an end every time Podman closes its side, for writing too, as
//! conmon does. The monitor makes the fifo with the socket, as conmon does,
//! and also for a container whose log passes through, when it runs the
//! container's health checks: Podman sets their timer through the fifo.
//!
//! A client that cannot take what the container wrote at once loses that
//! record and the container goes on: the container must not wait for a
//! person's terminal. A client whose connection fails is dropped.
//! `--full-attach`'s socket paths past 108 bytes are bound by the socket's
//! name from the bundle folder ([`crate::hull::unix`]), as a socket address
//! cannot hold them.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use socket2::{Domain, Socket, Type};
use sysapi::process;

use super::Stream;
use super::args::Options;
use super::attach::{CLIENT_READ_SIZE, CtlError, CtlMessage, CtlParser, record, socket_place};
use crate::hull::unix;

/// What `ctl` is made with before the umask: Podman opens it for writing as
/// the user that started the container.
const CTL_MODE: u32 = 0o666;
/// How many clients may wait to be accepted.
const BACKLOG: i32 = 10;
/// How long the listener is left alone after an accept failed: the client
/// that waits keeps it ready, and at the descriptor limit every try fails.
const ACCEPT_REST: Duration = Duration::from_secs(1);

/// What a read from a client gave.
#[derive(Debug, PartialEq, Eq)]
pub enum ClientRead {
    /// This many bytes, for the container's input.
    Bytes(usize),
    /// The client's input ended: it shut down its writing, closed its end
    /// or its connection failed.
    Ended,
    /// Nothing is there after all.
    Nothing,
}

/// An attached client: it gets the container's output until a write to it
/// fails, and its input is read until it ends.
struct Client {
    socket: Socket,
    /// Whether its input goes on. Podman shuts down its writing at once
    /// when it attaches no input, and reads the output after that, so a
    /// client whose input ended keeps its output, as conmon's does.
    reading: bool,
}

/// The attach socket and its clients of one container.
pub struct AttachServer {
    listener: Socket,
    clients: Vec<Client>,
    /// Whether a client ever came.
    attended: bool,
    /// When an accept that failed is tried again.
    resting_until: Option<Instant>,
    socket_path: PathBuf,
    symlink: Option<PathBuf>,
}

/// The `ctl` fifo of one container.
pub struct ControlFifo {
    reader: File,
    // Held so that the fifo has a writer, which keeps it from reporting
    // the end of the file when Podman closes its side.
    _writer: File,
    parser: CtlParser,
}

impl ControlFifo {
    /// Makes the fifo in the bundle folder `options` names, or opens the
    /// one an earlier run left.
    ///
    /// # Errors
    ///
    /// What making or opening the fifo fails with.
    pub fn create(options: &Options) -> io::Result<Self> {
        let (reader, writer) = open_ctl(&Path::new(&options.bundle).join("ctl"))?;
        Ok(ControlFifo { reader, _writer: writer, parser: CtlParser::new() })
    }

    /// The fifo, readable when Podman wrote to it.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.reader.as_fd()
    }

    /// Reads what Podman wrote to the fifo and gives the messages in it.
    pub fn read(&mut self) -> Vec<Result<CtlMessage, CtlError>> {
        let mut buffer = [0u8; super::attach::CTL_BUFFER];
        let room = self.parser.room();
        match (&self.reader).read(&mut buffer[..room]) {
            Ok(read) if read > 0 => self.parser.feed(&buffer[..read]),
            _ => Vec::new(),
        }
    }
}

impl AttachServer {
    /// Makes the socket for the container `options` names. `None` for a
    /// legacy exec session, which has none, and no `ctl` fifo either.
    ///
    /// # Errors
    ///
    /// What making the symlink, the socket or the fifo fails with.
    pub fn create(options: &Options) -> io::Result<Option<Self>> {
        let Some(place) = socket_place(options) else { return Ok(None) };
        let mut symlink = None;
        if let Some((link, target)) = &place.symlink {
            // A link left by an earlier run that did not end cleanly.
            let _ = fs::remove_file(link);
            std::os::unix::fs::symlink(target, link)?;
            symlink = Some(PathBuf::from(link));
        }
        let socket_path = PathBuf::from(&place.path);
        let listener = bind_listener(&socket_path)?;
        Ok(Some(AttachServer {
            listener,
            clients: Vec::new(),
            attended: false,
            resting_until: None,
            socket_path,
            symlink,
        }))
    }

    /// The listening socket, which is readable when a client waits.
    pub fn listener(&self) -> BorrowedFd<'_> {
        self.listener.as_fd()
    }

    /// The clients' descriptors, each with the number that
    /// [`AttachServer::read_client`] takes and whether its input goes on.
    pub fn clients(&self) -> impl Iterator<Item = (usize, BorrowedFd<'_>, bool)> {
        self.clients
            .iter()
            .enumerate()
            .map(|(index, client)| (index, client.socket.as_fd(), client.reading))
    }

    /// Drops client number `index`, whose connection has ended both ways.
    /// The clients after it move up a number.
    pub fn drop_client(&mut self, index: usize) {
        self.clients.remove(index);
    }

    /// Whether clients came and every one of them has gone: false before
    /// the first, which Podman may still be about to attach.
    pub fn deserted(&self) -> bool {
        self.attended && self.clients.is_empty()
    }

    /// How long the listener is still to be left alone, after an accept
    /// that failed.
    pub fn rest(&self) -> Option<Duration> {
        let left = self.resting_until?.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }

    /// Takes every client that waits to be accepted.
    ///
    /// # Errors
    ///
    /// What accepting fails with, after which the listener rests
    /// ([`Self::rest`]).
    pub fn accept_waiting(&mut self) -> io::Result<()> {
        loop {
            match self.listener.accept() {
                Ok((socket, _)) => {
                    socket.set_nonblocking(true)?;
                    self.clients.push(Client { socket, reading: true });
                    self.attended = true;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    self.resting_until = Some(Instant::now() + ACCEPT_REST);
                    return Err(error);
                }
            }
        }
    }

    /// Reads what client number `index` sent, at most [`CLIENT_READ_SIZE`]
    /// bytes, into `buffer`. A client whose input ends is read no more but
    /// keeps the output; one whose connection failed is dropped, and the
    /// clients after it move up a number.
    pub fn read_client(&mut self, index: usize, buffer: &mut [u8]) -> ClientRead {
        let room = buffer.len().min(CLIENT_READ_SIZE);
        let Some(client) = self.clients.get_mut(index).filter(|client| client.reading) else {
            return ClientRead::Nothing;
        };
        match (&client.socket).read(&mut buffer[..room]) {
            Ok(0) => {
                client.reading = false;
                ClientRead::Ended
            }
            Ok(read) => ClientRead::Bytes(read),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => ClientRead::Nothing,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => ClientRead::Nothing,
            Err(_) => {
                self.clients.remove(index);
                ClientRead::Ended
            }
        }
    }

    /// Sends what the container wrote to `stream` to every client, as one
    /// record each, and drops a client the write fails to, one that has
    /// gone. `data` is at most one read of the container's output.
    pub fn broadcast(&mut self, stream: Stream, data: &[u8]) {
        let Some(record) = record(stream, data) else { return };
        self.clients.retain(|client| match (&client.socket).write(&record) {
            Ok(_) => true,
            Err(error) => {
                matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
            }
        });
    }
}

impl Drop for AttachServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
        if let Some(link) = &self.symlink {
            let _ = fs::remove_file(link);
        }
    }
}

/// Binds a listening socket of mode 0700 at `path`.
fn bind_listener(path: &Path) -> io::Result<Socket> {
    let socket = Socket::new(Domain::UNIX, Type::SEQPACKET, None)?;
    let _ = fs::remove_file(path);
    // The socket is made with the mode this umask leaves, which is 0700,
    // so that no one else connects in the moment before a chmod.
    process::with_umask(0o077, || unix::bind(&socket, path))?;
    socket.listen(BACKLOG)?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// Makes the fifo at `path` and opens it for reading, without waiting for
/// a writer, and for writing.
fn open_ctl(path: &Path) -> io::Result<(File, File)> {
    match sysapi::fs::make_fifo(path, CTL_MODE) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let reader = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    let writer = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    Ok((reader, writer))
}

#[cfg(test)]
mod tests {
    use socket2::SockAddr;

    use super::super::args::{Invocation, parse};
    use super::*;
    use crate::hull::unix::SUN_PATH_MAX;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hull-serve-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("the test folder is made");
        path
    }

    fn options(bundle: &Path, extra: &[&str]) -> Options {
        let bundle = bundle.to_string_lossy().into_owned();
        let mut args = vec!["-c", "ctr1", "-u", "uuid1", "-r", "/r", "-l", "none", "-b", &bundle];
        args.extend(extra);
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, "/w") {
            Ok(Invocation::Run(options)) => *options,
            other => panic!("{other:?}"),
        }
    }

    fn connect(path: &Path) -> Socket {
        let client = Socket::new(Domain::UNIX, Type::SEQPACKET, None).expect("a socket");
        client.connect(&SockAddr::unix(path).expect("an address")).expect("the connection");
        client
    }

    fn read_record(client: &Socket) -> Vec<u8> {
        sysapi::poll::wait_readable(client, Duration::from_secs(5)).expect("a wait");
        let mut buffer = [0u8; 9000];
        let read = (&*client).read(&mut buffer).expect("a record");
        buffer[..read].to_vec()
    }

    #[test]
    fn a_client_gets_each_write_of_the_container_as_one_record() {
        let bundle = folder("records");
        let mut server =
            AttachServer::create(&options(&bundle, &["--full-attach"])).unwrap().unwrap();
        let client = connect(&bundle.join("attach"));
        sysapi::poll::wait_readable(server.listener(), Duration::from_secs(5)).unwrap();
        server.accept_waiting().unwrap();
        server.broadcast(Stream::Stdout, b"one");
        server.broadcast(Stream::Stderr, b"two");
        assert_eq!(read_record(&client), b"\x02one");
        assert_eq!(read_record(&client), b"\x03two");
        fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn what_a_client_sends_is_read_raw_and_after_its_end_it_still_gets_the_output() {
        let bundle = folder("input");
        let mut server =
            AttachServer::create(&options(&bundle, &["--full-attach"])).unwrap().unwrap();
        let client = connect(&bundle.join("attach"));
        sysapi::poll::wait_readable(server.listener(), Duration::from_secs(5)).unwrap();
        server.accept_waiting().unwrap();
        (&client).write_all(b"hello\n").unwrap();
        let (index, fd, reading) = server.clients().next().unwrap();
        assert!(index == 0 && reading);
        sysapi::poll::wait_readable(fd, Duration::from_secs(5)).unwrap();
        let mut buffer = [0u8; 100];
        assert_eq!(server.read_client(0, &mut buffer), ClientRead::Bytes(6));
        assert_eq!(&buffer[..6], b"hello\n");
        assert_eq!(server.read_client(0, &mut buffer), ClientRead::Nothing);
        // Podman ends its input at once when it attaches none.
        client.shutdown(std::net::Shutdown::Write).unwrap();
        assert_eq!(server.read_client(0, &mut buffer), ClientRead::Ended);
        assert!(server.clients().all(|(_, _, reading)| !reading));
        assert_eq!(server.read_client(0, &mut buffer), ClientRead::Nothing);
        server.broadcast(Stream::Stdout, b"after");
        assert_eq!(read_record(&client), b"\x02after");
        // A client that has gone is dropped at the next write.
        drop(client);
        server.broadcast(Stream::Stdout, b"gone");
        assert!(server.clients.is_empty());
        fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn the_socket_is_private_and_goes_with_the_server() {
        use std::os::unix::fs::PermissionsExt;
        let bundle = folder("mode");
        let server = AttachServer::create(&options(&bundle, &["--full-attach"])).unwrap().unwrap();
        let mode = fs::metadata(bundle.join("attach")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        drop(server);
        assert!(!bundle.join("attach").exists());
        fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn the_ctl_fifo_carries_a_resize_and_a_reopen() {
        let bundle = folder("ctl");
        let mut control = ControlFifo::create(&options(&bundle, &["--full-attach"])).unwrap();
        let mut fifo = OpenOptions::new().write(true).open(bundle.join("ctl")).unwrap();
        fifo.write_all(b"1 24 80\n2 0 0\n").unwrap();
        assert_eq!(
            control.read(),
            vec![Ok(CtlMessage::Resize { height: 24, width: 80 }), Ok(CtlMessage::ReopenLogs)]
        );
        // With the writer gone the fifo still has the monitor's own, so
        // there is nothing to read and no end of file.
        drop(fifo);
        assert!(control.read().is_empty());
        // A second run of the monitor opens the fifo the first one left.
        drop(control);
        let mut again = ControlFifo::create(&options(&bundle, &["--full-attach"])).unwrap();
        OpenOptions::new()
            .write(true)
            .open(bundle.join("ctl"))
            .unwrap()
            .write_all(b"12 0 0\n")
            .unwrap();
        assert_eq!(again.read(), vec![Ok(CtlMessage::HealthStart)]);
        fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn without_full_attach_the_socket_is_behind_a_link_in_the_socket_folder() {
        let bundle = folder("link-bundle");
        let sockets = folder("link-sockets");
        let socket_dir = sockets.to_string_lossy().into_owned();
        let server = AttachServer::create(&options(&bundle, &["--socket-dir-path", &socket_dir]))
            .unwrap()
            .unwrap();
        let link = sockets.join("uuid1");
        assert_eq!(fs::read_link(&link).unwrap(), bundle);
        let client = connect(&link.join("attach"));
        drop(client);
        drop(server);
        assert!(!link.exists());
        fs::remove_dir_all(bundle).unwrap();
        fs::remove_dir_all(sockets).unwrap();
    }

    #[test]
    fn a_full_attach_path_past_the_address_is_bound_from_its_folder() {
        let mut bundle = folder("long");
        for part in ["a".repeat(40), "b".repeat(40), "c".repeat(40)] {
            bundle.push(part);
        }
        fs::create_dir_all(&bundle).unwrap();
        let server = AttachServer::create(&options(&bundle, &["--full-attach"])).unwrap().unwrap();
        assert!(bundle.join("attach").as_os_str().len() >= SUN_PATH_MAX);
        assert!(fs::symlink_metadata(bundle.join("attach")).is_ok());
        drop(server);
        assert!(fs::symlink_metadata(bundle.join("attach")).is_err());
        let top = bundle.ancestors().nth(3).unwrap().to_owned();
        fs::remove_dir_all(top).unwrap();
    }
}
