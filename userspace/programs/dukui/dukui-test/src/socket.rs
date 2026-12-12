// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's command socket: where a test's lines come in
//! (`dukui-driver tell`).
//!
//! The socket is `$XDG_RUNTIME_DIR/dukui-test/NAME`, or
//! `/tmp/dukui-test/NAME` where the environment names no folder. The
//! window waits for it in the event loop with the window server's
//! connection, and reads each connection that is handed to it without
//! blocking: a test that writes slowly holds nothing up.

use std::fs::{self, DirBuilder};
use std::io::{ErrorKind, Read};
use std::os::fd::AsFd;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use dukui_platform::{EventLoop, Platform, PlatformError, Source};

use crate::told::Told;

/// How long a line is at the most: a connection that sends more is
/// let go of.
const LINE_MOST: usize = 4096;

/// Whether `name` can name a window: it names a file of the socket's
/// folder.
pub fn valid(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\0']) && name != "." && name != ".."
}

/// Where the socket of the window `name` is.
fn place(name: &str) -> PathBuf {
    let folder = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    folder.join("dukui-test").join(name)
}

/// A connection that was handed to the socket, and the part of a line
/// it has sent.
#[derive(Debug)]
struct Peer {
    stream: UnixStream,
    line: Vec<u8>,
    closed: bool,
}

impl Peer {
    /// Reads what the connection has, and says each line that is whole
    /// to `told`.
    fn read(&mut self, told: &mut Vec<Told>) {
        let mut bytes = [0; 512];
        loop {
            let read = match self.stream.read(&mut bytes) {
                Ok(0) => {
                    // A last line with no newline is a line too.
                    let last = core::mem::take(&mut self.line);
                    self.closed = true;
                    return take(&last, told);
                }
                Ok(read) => read,
                Err(why) if why.kind() == ErrorKind::WouldBlock => return,
                Err(why) if why.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.closed = true;
                    return;
                }
            };
            for &byte in &bytes[..read] {
                if byte != b'\n' {
                    self.line.push(byte);
                    continue;
                }
                take(&core::mem::take(&mut self.line), told);
            }
            if self.line.len() > LINE_MOST {
                eprintln!("dukui-test: a line of more than {LINE_MOST} bytes is not taken");
                self.closed = true;
                return;
            }
        }
    }
}

/// Says the line `bytes` holds to `told`, if it is one that asks
/// anything, and on the standard error otherwise.
fn take(bytes: &[u8], told: &mut Vec<Told>) {
    let line = String::from_utf8_lossy(bytes);
    if line.trim().is_empty() {
        return;
    }
    match Told::parse(&line) {
        Ok(asked) => told.push(asked),
        Err(why) => eprintln!("dukui-test: {why}"),
    }
}

/// The window's socket, and the connections to it.
#[derive(Debug)]
pub struct Listening {
    listener: UnixListener,
    path: PathBuf,
    peers: Vec<Peer>,
    heard: Vec<Told>,
}

impl Listening {
    /// Makes the socket of the window `name`.
    ///
    /// # Errors
    ///
    /// When another window of the name listens, or the socket cannot be
    /// made.
    pub fn start(name: &str) -> Result<Listening, String> {
        let path = place(name);
        let folder = path.parent().map_or_default(PathBuf::from);
        let made = DirBuilder::new().recursive(true).mode(0o700).create(&folder);
        made.map_err(|why| format!("the folder {} of the sockets: {why}", folder.display()))?;
        // A socket that nobody answers at was left by a window that
        // ended without taking it away.
        if path.exists() {
            if UnixStream::connect(&path).is_ok() {
                return Err(format!("a window called {name} is running: {}", path.display()));
            }
            fs::remove_file(&path).map_err(|why| format!("{}: {why}", path.display()))?;
        }
        let listener = UnixListener::bind(&path)
            .map_err(|why| format!("the socket {}: {why}", path.display()))?;
        listener
            .set_nonblocking(true)
            .map_err(|why| format!("the socket {}: {why}", path.display()))?;
        Ok(Listening { listener, path, peers: Vec::new(), heard: Vec::new() })
    }

    /// Waits as `waits` does for `platform` and for the socket and its
    /// connections, and reads what came.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn wait(
        &mut self,
        waits: &mut EventLoop,
        platform: &mut dyn Platform,
    ) -> Result<(), PlatformError> {
        let readable: Vec<bool> = {
            let fds = std::iter::once(self.listener.as_fd())
                .chain(self.peers.iter().map(|peer| peer.stream.as_fd()));
            let mut sources: Vec<Source<'_>> = fds.map(Source::read).collect();
            waits.wait_with(platform, &mut sources)?;
            sources.iter().map(Source::readable).collect()
        };
        for (peer, ready) in self.peers.iter_mut().zip(&readable[1..]) {
            if *ready {
                peer.read(&mut self.heard);
            }
        }
        self.peers.retain(|peer| !peer.closed);
        if readable[0] {
            self.accept();
        }
        Ok(())
    }

    /// Takes in the connections that wait at the socket, and reads what
    /// each has sent already.
    fn accept(&mut self) {
        while let Ok((stream, _)) = self.listener.accept() {
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            let mut peer = Peer { stream, line: Vec::new(), closed: false };
            peer.read(&mut self.heard);
            if !peer.closed {
                self.peers.push(peer);
            }
        }
    }

    /// The lines that came since this was last asked, in the order they
    /// came.
    pub fn told(&mut self) -> Vec<Told> {
        core::mem::take(&mut self.heard)
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // A socket that is gone already is what is wanted.
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// A peer on one end of a pair of sockets, and the other end.
    fn pair() -> (Peer, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (Peer { stream: ours, line: Vec::new(), closed: false }, theirs)
    }

    #[test]
    fn a_name_that_leaves_the_folder_is_no_name() {
        assert!(valid("one"));
        for name in ["", "a/b", "..", ".", "a\0b"] {
            assert!(!valid(name), "{name:?}");
        }
    }

    #[test]
    fn lines_are_taken_as_they_are_whole_and_a_partial_one_waits() {
        let (mut peer, mut theirs) = pair();
        let mut told = Vec::new();
        theirs.write_all(b"color 2266aa\nqu").unwrap();
        peer.read(&mut told);
        assert_eq!(told, [Told::Color(0x2266aa)]);
        assert!(!peer.closed);
        theirs.write_all(b"it\n").unwrap();
        peer.read(&mut told);
        assert_eq!(told, [Told::Color(0x2266aa), Told::Quit]);
    }

    #[test]
    fn a_last_line_with_no_newline_is_taken_when_the_connection_ends() {
        let (mut peer, mut theirs) = pair();
        theirs.write_all(b"quit").unwrap();
        drop(theirs);
        let mut told = Vec::new();
        peer.read(&mut told);
        assert_eq!(told, [Told::Quit]);
        assert!(peer.closed);
    }

    #[test]
    fn a_line_that_asks_nothing_known_is_dropped_and_the_ones_after_it_are_taken() {
        let (mut peer, mut theirs) = pair();
        theirs.write_all(b"dance\n\ncolor 000001\n").unwrap();
        let mut told = Vec::new();
        peer.read(&mut told);
        assert_eq!(told, [Told::Color(1)]);
    }

    #[test]
    fn a_connection_that_sends_no_end_of_line_is_let_go_of_at_the_longest_line() {
        let (mut peer, mut theirs) = pair();
        theirs.write_all(&vec![b'a'; LINE_MOST + 1]).unwrap();
        peer.read(&mut Vec::new());
        assert!(peer.closed);
    }
}
