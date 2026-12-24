// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The relay between two ends of real sockets.

use std::io::{Read, Write};
use std::sync::atomic::AtomicU32;
use std::time::Instant;

use super::*;

/// A relay with an app connected and the window server's end of it, in a
/// folder of their own.
struct Ends {
    relay: Option<Relay>,
    app: UnixStream,
    server: UnixStream,
    listener: UnixListener,
    folder: PathBuf,
}

impl Ends {
    #[expect(
        clippy::disallowed_methods,
        reason = "a test runs on Linux, whose sockets take a limit"
    )]
    fn new() -> Ends {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("wire-times-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let listener = UnixListener::bind(folder.join("server")).unwrap();
        let relay = Relay::start(&folder.join("relay"), &folder.join("server")).unwrap();
        let app = UnixStream::connect(folder.join("relay")).unwrap();
        let (server, _) = listener.accept().unwrap();
        for end in [&app, &server] {
            end.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        }
        Ends { relay: Some(relay), app, server, listener, folder }
    }

    fn relay(&self) -> &Relay {
        self.relay.as_ref().unwrap()
    }

    /// What passed, once `count` things did.
    fn passed(&self, count: usize) -> Vec<What> {
        let until = Instant::now() + Duration::from_secs(30);
        let mut passed = Vec::new();
        while passed.len() < count && Instant::now() < until {
            passed.extend(self.relay().take().into_iter().map(|passed| passed.what));
            std::thread::yield_now();
        }
        passed
    }
}

impl Drop for Ends {
    fn drop(&mut self) {
        self.relay = None;
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// `length` bytes that say where each is, after a header that makes them a
/// message of an object nothing follows.
fn bytes(length: usize) -> Vec<u8> {
    (0..length).map(|at| (at % 251) as u8).collect()
}

fn read(mut from: &UnixStream, length: usize) -> Vec<u8> {
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes).unwrap();
    bytes
}

#[test]
fn bytes_and_descriptors_arrive_unchanged_and_in_order() {
    let ends = Ends::new();
    let pipes: Vec<(OwnedFd, OwnedFd)> =
        (0..FDS_MAX).map(|_| sysapi::fd::pipe().unwrap()).collect();
    let writes: Vec<BorrowedFd<'_>> = pipes.iter().map(|(_, write)| write.as_fd()).collect();
    for (from, to) in [(&ends.app, &ends.server), (&ends.server, &ends.app)] {
        (&mut &*from).write_all(b"first").unwrap();
        send_with_fds(from, b"with", &writes).unwrap();
        (&mut &*from).write_all(b"last").unwrap();
        let mut came = Vec::new();
        let mut fds = Vec::new();
        let mut buffer = [0; 64];
        while came.len() < 13 {
            let length = receive_with_fds(to, &mut buffer, &mut fds, FDS_MAX).unwrap();
            came.extend_from_slice(&buffer[..length]);
        }
        assert_eq!(came, b"firstwithlast");
        assert_eq!(fds.len(), FDS_MAX);
        for (n, (fd, (read, _))) in (0u8..).zip(fds.iter().zip(&pipes)) {
            sysapi::fd::write(fd, &[n]).unwrap();
            let mut byte = [0];
            assert_eq!(sysapi::fd::read(read, &mut byte).unwrap(), 1);
            assert_eq!(byte, [n]);
        }
    }
}

#[test]
fn a_full_socket_one_way_does_not_stop_the_other() {
    let ends = Ends::new();
    // Far more than the sockets hold, which nobody reads yet.
    let much = bytes(8 << 20);
    let server = ends.server.try_clone().unwrap();
    let sent = much.clone();
    let writing = std::thread::spawn(move || (&mut &server).write_all(&sent).unwrap());
    for _ in 0..100 {
        (&mut &ends.app).write_all(b"ping").unwrap();
        assert_eq!(read(&ends.server, 4), b"ping");
    }
    assert!(!writing.is_finished());
    assert!(read(&ends.app, much.len()) == much);
    writing.join().unwrap();
}

#[test]
fn either_ends_going_ends_both_after_what_it_said() {
    for app_goes in [true, false] {
        let ends = Ends::new();
        let (mut goes, stays) = if app_goes {
            (ends.app.try_clone().unwrap(), &ends.server)
        } else {
            (ends.server.try_clone().unwrap(), &ends.app)
        };
        goes.write_all(b"last words").unwrap();
        goes.shutdown(std::net::Shutdown::Both).unwrap();
        let mut came = Vec::new();
        (&mut &*stays).read_to_end(&mut came).unwrap();
        assert_eq!(came, b"last words", "{app_goes}");
        assert!(ends.relay().wait_gone(Duration::from_secs(30)));
        assert_eq!(ends.passed(2), [What::Came, What::Went], "{app_goes}");
    }
}

#[test]
fn what_passed_is_noted_with_the_app_and_a_time() {
    let ends = Ends::new();
    let before = monotonic_ns();
    // wl_display.get_registry, then a registry bind of wl_compositor, a
    // surface of it and its commit.
    let words: &[u32] = &[1, 12 << 16 | 1, 2];
    let bind: &[u32] = &[2, 40 << 16, 1, 14];
    let commit: &[u32] = &[4, 8 << 16 | 6];
    let mut requests: Vec<u8> =
        [words, bind].concat().iter().flat_map(|w| w.to_ne_bytes()).collect();
    requests.extend(b"wl_compositor\0\0\0");
    let tail: &[u32] = &[6, 3, 3, 12 << 16, 4];
    requests.extend([tail, commit].concat().iter().flat_map(|w| w.to_ne_bytes()));
    (&mut &ends.app).write_all(&requests).unwrap();
    assert_eq!(read(&ends.server, requests.len()), requests);
    let passed = ends.relay().take();
    assert_eq!(
        passed.iter().map(|passed| (passed.app, passed.what)).collect::<Vec<_>>(),
        [(1, What::Came), (1, What::Commit { surface: 1, pixels: false, acked: None })]
    );
    assert!(passed[1].at_ns >= before && passed[1].at_ns <= monotonic_ns());
    // A second app's number is the next.
    let _second = UnixStream::connect(ends.folder.join("relay")).unwrap();
    let _its_server = ends.listener.accept().unwrap();
    assert_eq!(ends.passed(1), [What::Came]);
}

#[test]
fn a_dropped_relay_ends_its_connections_and_removes_its_socket() {
    let mut ends = Ends::new();
    assert_eq!(ends.passed(1), [What::Came]);
    assert!(!ends.relay().wait_gone(Duration::ZERO));
    ends.relay = None;
    assert!(!ends.folder.join("relay").exists());
    assert_eq!((&mut &ends.app).read(&mut [0]).unwrap(), 0);
    assert_eq!((&mut &ends.server).read(&mut [0]).unwrap(), 0);
}

#[test]
fn an_app_is_let_go_when_no_window_server_is_there() {
    let folder = std::env::temp_dir().join(format!("wire-times-{}-none", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let relay = Relay::start(&folder.join("relay"), &folder.join("server")).unwrap();
    let mut app = UnixStream::connect(folder.join("relay")).unwrap();
    assert_eq!(app.read(&mut [0]).unwrap(), 0);
    assert_eq!(relay.take(), []);
    drop(relay);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_window_servers_socket_is_found_as_libwayland_does() {
    let some = |text: &str| Some(OsString::from(text));
    assert_eq!(server_socket(None, some("/run/u")), Ok("/run/u/wayland-0".into()));
    assert_eq!(server_socket(some("w-1"), some("/run/u")), Ok("/run/u/w-1".into()));
    assert_eq!(server_socket(some("/s/w"), None), Ok("/s/w".into()));
    assert!(server_socket(some("w-1"), None).is_err());
}
