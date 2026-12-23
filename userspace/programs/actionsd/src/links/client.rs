// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A client's connection: its greeting, and then lines.
//!
//! A line longer than [`LINE_MOST`] is skipped to its end and, on a
//! connection that speaks MCP, refused under its request's ID, as the `mcp`
//! crate's own pipe does. A first line that is no greeting ends the
//! connection.
//!
//! [`Client::said`] gives one message at a time, so that the loop can stop
//! taking them: what was read and not given waits for the next call, which
//! no `poll` reports ([`Client::has_more`]).

use std::io::{Read, Write};

use actions::{GREETING_MAX, Greeting};
use mcp::overlong::Overlong;
use mcp::rpc::{self, Error, MESSAGE_LIMIT};

use super::{CHUNK, Gone, Waiting, received};

/// The longest line of a client's, without its newline: the largest message
/// a server of the `mcp` crate takes.
pub const LINE_MOST: usize = MESSAGE_LIMIT;

/// With this much waiting for a client, no more of it is read: a few of the
/// longest answers.
const HELD_AT: usize = 4 << 20;

/// The most that waits for a client. A client that is held still gets the
/// answers of the calls it has open; one that reads none of them is let go,
/// with room for several of the largest, which are about 12 MiB.
const WAITING_MOST: usize = 32 << 20;

/// What a client said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// Its first line.
    Greeting(Greeting),
    /// A line after it, without its newline and not blank.
    Line(Vec<u8>),
}

/// A client's connection.
#[derive(Debug)]
pub struct Client<S> {
    stream: S,
    /// What was read last, and how much of it was taken.
    read: Vec<u8>,
    taken: usize,
    /// The line read so far.
    line: Vec<u8>,
    /// The line, when it is too long and is skipped to its end.
    skipped: Option<Overlong>,
    greeting: Option<Greeting>,
    out: Waiting,
    /// Whether the service wants no more of it for now.
    held: bool,
}

impl<S: Read + Write> Client<S> {
    /// The client at the other end of `stream`, which does not block.
    pub fn new(stream: S) -> Client<S> {
        Client {
            stream,
            read: Vec::new(),
            taken: 0,
            line: Vec::new(),
            skipped: None,
            greeting: None,
            out: Waiting::new(WAITING_MOST),
            held: false,
        }
    }

    /// The stream, to be polled.
    pub fn stream(&self) -> &S {
        &self.stream
    }

    /// Reads no more of the client's, or does again.
    pub fn hold(&mut self, on: bool) {
        self.held = on;
    }

    /// Whether the client's lines are taken now.
    pub fn wants_read(&self) -> bool {
        !self.held && self.out.len() < HELD_AT
    }

    /// Whether [`Client::said`] has something to go on with before the
    /// stream is read again.
    pub fn has_more(&self) -> bool {
        self.taken < self.read.len()
    }

    /// Whether something waits to be written.
    pub fn wants_write(&self) -> bool {
        self.out.len() > 0
    }

    /// Reads from the stream once, when what was read before is all taken.
    ///
    /// # Errors
    ///
    /// [`Gone`] at the stream's end, and when the read fails.
    pub fn read(&mut self) -> Result<(), Gone> {
        if self.has_more() || !self.wants_read() {
            return Ok(());
        }
        self.read.resize(CHUNK, 0);
        self.taken = 0;
        let count = received(self.stream.read(&mut self.read));
        self.read.truncate(*count.as_ref().unwrap_or(&0));
        count.map(drop)
    }

    /// The next thing the client said, of what was read. None when more
    /// has to be read first, or the client is held.
    ///
    /// # Errors
    ///
    /// [`Gone`] for a first line that is no greeting, a line too long on a
    /// connection that cannot be told so, and a refusal that does not fit.
    pub fn said(&mut self) -> Result<Option<Said>, Gone> {
        while self.wants_read() && self.has_more() {
            let rest = &self.read[self.taken..];
            let newline = rest.iter().position(|byte| *byte == b'\n');
            let part = &rest[..newline.unwrap_or(rest.len())];
            self.taken += part.len() + usize::from(newline.is_some());
            let most = if self.greeting.is_some() { LINE_MOST } else { GREETING_MAX };
            if let Some(skipped) = &mut self.skipped {
                skipped.read(part);
            } else if self.line.len() + part.len() > most {
                if !matches!(
                    self.greeting,
                    Some(Greeting::Mcp | Greeting::Plugin(_) | Greeting::Call)
                ) {
                    return Err(Gone::Protocol(format!("a line longer than {most} bytes")));
                }
                let skipped = self.skipped.insert(Overlong::default());
                skipped.read(&std::mem::take(&mut self.line));
                skipped.read(part);
            } else {
                self.line.extend_from_slice(part);
            }
            if newline.is_none() {
                continue;
            }
            let line = std::mem::take(&mut self.line);
            if let Some(skipped) = self.skipped.take() {
                let error = Error::too_long(LINE_MOST);
                let refusal = rpc::answer(skipped.id().as_ref(), Err(error));
                self.send(&refusal.to_string())?;
            } else if self.greeting.is_none() {
                let greeting = Greeting::read(&line)
                    .ok_or_else(|| Gone::Protocol("the first line is no greeting".into()))?;
                self.greeting = Some(greeting.clone());
                return Ok(Some(Said::Greeting(greeting)));
            } else if !line.trim_ascii().is_empty() {
                return Ok(Some(Said::Line(line)));
            }
        }
        Ok(None)
    }

    /// Puts `line`, which holds no newline, in what waits for the client.
    ///
    /// # Errors
    ///
    /// [`Gone::Unread`] when the client left too much unread.
    pub fn send(&mut self, line: &str) -> Result<(), Gone> {
        self.out.push(line.as_bytes())?;
        self.out.push(b"\n")
    }

    /// Writes what the stream takes now.
    ///
    /// # Errors
    ///
    /// [`Gone`] when the write fails.
    pub fn write(&mut self) -> Result<(), Gone> {
        self.out.write_to(&mut self.stream)
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::os::unix::net::UnixStream;

    use serde_json::{Value, json};

    use super::*;

    fn connected() -> (Client<UnixStream>, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (Client::new(ours), theirs)
    }

    /// What the client says when `theirs` writes `bytes`.
    fn said(
        client: &mut Client<UnixStream>,
        theirs: &UnixStream,
        bytes: &[u8],
    ) -> Result<Vec<Said>, Gone> {
        let mut said = Vec::new();
        for piece in bytes.chunks(CHUNK / 2) {
            (&*theirs).write_all(piece).unwrap();
            client.read()?;
            while let Some(next) = client.said()? {
                said.push(next);
            }
        }
        Ok(said)
    }

    fn line(text: &str) -> Said {
        Said::Line(text.into())
    }

    #[test]
    fn a_greeting_and_then_lines_however_the_bytes_are_cut() {
        let (mut client, theirs) = connected();
        let mut all = Vec::new();
        for byte in b"plugin a%20b\n\n \r\n{}\nx\ny" {
            all.extend(said(&mut client, &theirs, &[*byte]).unwrap());
        }
        let greeting = Said::Greeting(Greeting::Plugin("a b".into()));
        assert_eq!(all, [greeting, line("{}"), line("x")]);
    }

    #[test]
    fn anything_but_a_greeting_first_ends_the_connection() {
        for first in [&b"{}\n"[..], b"mcp x\n", b"\n", &[b'x'; GREETING_MAX + 1]] {
            let (mut client, theirs) = connected();
            assert!(matches!(said(&mut client, &theirs, first), Err(Gone::Protocol(_))));
        }
    }

    #[test]
    fn a_line_too_long_is_refused_under_its_id_and_skipped() {
        let (mut client, mut theirs) = connected();
        said(&mut client, &theirs, b"mcp\n").unwrap();
        let text = "x".repeat(LINE_MOST);
        let long = format!(r#"{{"method":"a","params":"{text}","id":7}}"#);
        let after = said(&mut client, &theirs, format!("{long}\n{{}}\n").as_bytes()).unwrap();
        assert_eq!(after, [line("{}")]);
        client.write().unwrap();
        let mut answer = vec![0; 4096];
        let count = theirs.read(&mut answer).unwrap();
        let answer: Value = serde_json::from_slice(&answer[..count]).unwrap();
        assert_eq!(answer["id"], json!(7));
        assert_eq!(answer["error"]["code"], rpc::INVALID);

        // One whose ID cannot be told has none in its refusal.
        let long = format!("{}\n", "x".repeat(LINE_MOST + 1));
        said(&mut client, &theirs, long.as_bytes()).unwrap();
        client.write().unwrap();
        let mut answer = vec![0; 4096];
        let count = theirs.read(&mut answer).unwrap();
        let answer: Value = serde_json::from_slice(&answer[..count]).unwrap();
        assert_eq!(answer.get("id"), None, "{answer}");
    }

    #[test]
    fn a_line_too_long_ends_a_connection_that_speaks_no_mcp() {
        let (mut client, theirs) = connected();
        said(&mut client, &theirs, b"manage\n").unwrap();
        let long = vec![b'x'; LINE_MOST + 1];
        assert!(matches!(said(&mut client, &theirs, &long), Err(Gone::Protocol(_))));
    }

    #[test]
    fn a_held_client_keeps_what_it_said_until_it_is_taken() {
        let (mut client, theirs) = connected();
        said(&mut client, &theirs, b"mcp\n").unwrap();
        (&theirs).write_all(b"a\nb\n").unwrap();
        client.read().unwrap();
        assert_eq!(client.said(), Ok(Some(line("a"))));
        client.hold(true);
        assert!(!client.wants_read());
        assert_eq!(client.said(), Ok(None));
        assert!(client.has_more());
        client.hold(false);
        assert_eq!(client.said(), Ok(Some(line("b"))));
        assert!(!client.has_more());
    }

    #[test]
    fn a_client_that_does_not_read_is_held_and_then_let_go() {
        let (mut client, theirs) = connected();
        let long = "x".repeat(1 << 20);
        let mut sent = 0;
        let gone = loop {
            if let Err(gone) = client.send(&long) {
                break gone;
            }
            client.write().unwrap();
            sent += 1;
            assert!(sent < 64, "no bound");
        };
        assert_eq!(gone, Gone::Unread);
        assert!(!client.wants_read() && client.wants_write());
        drop(theirs);
        assert!(matches!(client.write(), Err(Gone::Failed(ErrorKind::BrokenPipe))));
    }

    #[test]
    fn the_end_of_the_stream_ends_the_connection() {
        let (mut client, theirs) = connected();
        assert_eq!(client.read(), Ok(()), "nothing yet");
        drop(theirs);
        assert_eq!(client.read(), Err(Gone::Ended));
    }
}
