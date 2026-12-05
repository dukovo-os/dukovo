// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The socket the runtime sends a container's terminal to.
//!
//! A container with `-t` has no pipes: the runtime opens a pseudo-terminal,
//! keeps the slave for the container and sends the master to the path it was
//! given as `--console-socket` (`runtime::command`), in a message with the
//! descriptor attached (SCM_RIGHTS). The monitor makes that socket as
//! conmon's `setup_console_socket` does, in the temporary folder (`TMPDIR`,
//! else `/tmp`) under a name of its own, except that it is `SOCK_SEQPACKET`
//! and not `SOCK_STREAM` (ADR 0636), as every local socket of the
//! monitor's is.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::Duration;

use socket2::{Domain, Socket, Type};
use sysapi::{net, poll};

use super::serve::bind_in;

/// How long the monitor waits for the terminal once the runtime has ended:
/// the runtime sends it before it ends, so a terminal that is not there by
/// now is not coming.
const TERMINAL_WAIT: Duration = Duration::from_secs(5);

/// The listening socket, removed when it goes.
pub struct ConsoleSocket {
    listener: Socket,
    path: PathBuf,
}

impl ConsoleSocket {
    /// Makes the socket `conmon-term.PID` in `folder`.
    ///
    /// # Errors
    ///
    /// What binding the socket fails with: ENOENT for a folder that is not
    /// there.
    pub fn create(folder: impl AsRef<Path>) -> io::Result<Self> {
        let name = format!("conmon-term.{}", std::process::id());
        let path = folder.as_ref().join(&name);
        // A socket left by a monitor of the same number that did not clean
        // up would make the bind fail.
        let _ = std::fs::remove_file(&path);
        let listener = Socket::new(Domain::UNIX, Type::SEQPACKET, None)?;
        bind_in(&listener, folder.as_ref(), &name)?;
        // The runtime's one connection waits in the backlog until the
        // monitor accepts it.
        listener.listen(1)?;
        Ok(ConsoleSocket { listener, path })
    }

    /// The path the runtime is told as `--console-socket`.
    pub fn path(&self) -> &str {
        self.path.to_str().unwrap_or_default()
    }

    /// Takes the terminal's master that the runtime sent.
    ///
    /// # Errors
    ///
    /// `ErrorKind::TimedOut` when no runtime connected in time,
    /// `ErrorKind::InvalidData` when the message carried no descriptor.
    pub fn receive_terminal(&self) -> io::Result<OwnedFd> {
        if !poll::wait_readable(&self.listener, TERMINAL_WAIT)? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the runtime did not send the terminal to the console socket",
            ));
        }
        let (connection, _) = self.listener.accept()?;
        let mut message = [0u8; 64];
        let mut fds = Vec::new();
        net::receive_with_fds(connection.as_fd(), &mut message, &mut fds, 1)?;
        fds.pop().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the runtime's message to the console socket carried no terminal",
            )
        })
    }
}

impl Drop for ConsoleSocket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    use socket2::SockAddr;
    use sysapi::fd;

    use super::*;

    fn folder(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("hull-console-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("the test folder is made");
        path.to_string_lossy().into_owned()
    }

    fn connect(path: &str) -> Socket {
        let client = Socket::new(Domain::UNIX, Type::SEQPACKET, None).expect("a socket");
        client.connect(&SockAddr::unix(path).expect("an address")).expect("the connection");
        client
    }

    #[test]
    fn the_terminal_a_runtime_sends_arrives_as_a_descriptor() {
        let console =
            ConsoleSocket::create(&folder("descriptor")).expect("the console socket is made");
        let client = UnixStream::from(OwnedFd::from(connect(console.path())));
        let (from, to) = fd::pipe().expect("a pipe");
        net::send_with_fds(&client, b"/dev/pts/9", &[to.as_fd()]).expect("the send");
        let master = console.receive_terminal().expect("the descriptor");
        fd::write(&master, b"x").expect("the descriptor is the pipe's write end");
        let mut byte = [0u8; 1];
        assert_eq!(fd::read(&from, &mut byte).expect("a read"), 1);
    }

    #[test]
    fn a_message_without_a_descriptor_is_no_terminal() {
        let console = ConsoleSocket::create(&folder("plain")).expect("the console socket is made");
        let mut client = UnixStream::from(OwnedFd::from(connect(console.path())));
        client.write_all(b"hello").expect("the send");
        let error = console.receive_terminal().expect_err("no descriptor came");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn the_socket_is_removed_when_the_monitor_lets_go_of_it() {
        let console =
            ConsoleSocket::create(&folder("removed")).expect("the console socket is made");
        let path = PathBuf::from(console.path());
        assert!(path.exists());
        drop(console);
        assert!(!path.exists());
    }
}
