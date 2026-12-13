// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The services that follow the screen sessions: root's programs that
//! asked `follow` on sessiond's socket (section 7.7 of the design), such
//! as a sound server that mutes the sessions behind. Each keeps its
//! connection, and is told `ok`, a line for each session as it stands,
//! then a line for each change: `front N` when session N comes in front,
//! `locked N`, `unlocked N` and `ended N`.
//!
//! sessiond never waits for a follower: one that does not take a line at
//! once, or has gone, is let go, and may ask again.

use std::io::{ErrorKind, Write};
use std::os::unix::net::UnixStream;

/// The most followers at once.
const MOST: usize = 8;

/// The followers.
#[derive(Debug, Default)]
pub struct Followers {
    streams: Vec<UnixStream>,
}

impl Followers {
    /// Why another follower is refused, if it is: there are [`MOST`].
    pub fn refusal(&self) -> Option<String> {
        (self.streams.len() >= MOST)
            .then(|| format!("sessiond has {MOST} followers, the most it takes"))
    }

    /// Takes `stream` as a follower and tells it `ok` and `lines`, how
    /// the sessions stand; when there are too many already, it is let go
    /// ([`Followers::refusal`] says so first).
    pub fn add(&mut self, stream: UnixStream, lines: &[String]) {
        if self.refusal().is_some() {
            return;
        }
        let mut stream = Some(stream);
        let first = std::iter::once("ok").chain(lines.iter().map(String::as_str));
        for line in first {
            stream = stream.filter(|stream| told(stream, line));
        }
        self.streams.extend(stream);
    }

    /// Tells every follower `line`.
    pub fn tell(&mut self, line: &str) {
        self.streams.retain(|stream| told(stream, line));
    }

    /// How many there are.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.streams.len()
    }
}

/// Whether `stream` took `line` and its newline whole, at once.
fn told(mut stream: &UnixStream, line: &str) -> bool {
    let bytes = format!("{line}\n");
    loop {
        match stream.write(bytes.as_bytes()) {
            Ok(written) => return written == bytes.len(),
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};

    use super::*;
    use crate::testing::soon;

    fn lines(reader: &mut BufReader<UnixStream>, count: usize) -> Vec<String> {
        (0..count)
            .map(|_| {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                line.trim_end().to_owned()
            })
            .collect()
    }

    #[test]
    fn a_follower_hears_how_the_sessions_stand_then_each_change() {
        let mut followers = Followers::default();
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        followers.add(ours, &["unlocked 4".into(), "front 4".into()]);
        followers.tell("locked 4");
        let mut reader = BufReader::new(theirs);
        assert_eq!(lines(&mut reader, 4), ["ok", "unlocked 4", "front 4", "locked 4"]);
    }

    #[test]
    fn a_follower_that_went_is_let_go() {
        let mut followers = Followers::default();
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        followers.add(ours, &[]);
        drop(theirs);
        assert!(soon(|| {
            followers.tell("ended 4");
            followers.len() == 0
        }));
    }

    #[test]
    fn a_follower_that_does_not_read_is_let_go() {
        let mut followers = Followers::default();
        let (ours, _theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        followers.add(ours, &[]);
        let long = "x".repeat(4096);
        for _ in 0..10_000 {
            followers.tell(&long);
            if followers.len() == 0 {
                return;
            }
        }
        panic!("a follower that never reads was kept");
    }

    #[test]
    fn there_are_few_followers() {
        let mut followers = Followers::default();
        let mut kept = Vec::new();
        for _ in 0..MOST {
            assert_eq!(followers.refusal(), None);
            let (ours, theirs) = UnixStream::pair().unwrap();
            followers.add(ours, &[]);
            kept.push(theirs);
        }
        assert!(followers.refusal().is_some());
        let (ours, _theirs) = UnixStream::pair().unwrap();
        followers.add(ours, &[]);
        assert_eq!(followers.len(), MOST);
    }
}
