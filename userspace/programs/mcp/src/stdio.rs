// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The stdio transport: one message a line, several requests open at
//! once, answers in any order. The caller reads and writes the pipe; what
//! is here splits the bytes into lines of at most [`LINE_MAX`] and gives
//! them to a [`Connection`].

use crate::connection::Connection;
use crate::rpc::{Error, MESSAGE_MAX, Refused};
use crate::server::Server;

/// The longest line read, in bytes, without its newline.
pub const LINE_MAX: usize = MESSAGE_MAX;

/// A client on a pipe.
#[derive(Debug, Default)]
pub struct Stdio {
    /// The client's requests and what waits for it.
    pub connection: Connection,
    /// The line read so far.
    line: Vec<u8>,
    /// The line is too long, and is skipped to its end.
    skipping: bool,
}

impl Stdio {
    /// A pipe that has read nothing.
    pub fn new() -> Stdio {
        Stdio::default()
    }

    /// Reads `bytes` of the client's, and gives how many were taken. That
    /// is all of them unless the connection [is
    /// busy](Connection::is_busy): the caller then sends what waits, and
    /// gives the rest again.
    pub fn read(&mut self, server: &(impl Server + ?Sized), bytes: &[u8]) -> usize {
        let mut taken = 0;
        while taken < bytes.len() {
            if self.connection.is_busy() {
                break;
            }
            let rest = &bytes[taken..];
            let newline = rest.iter().position(|byte| *byte == b'\n');
            let part = &rest[..newline.unwrap_or(rest.len())];
            taken += part.len() + usize::from(newline.is_some());
            if !self.skipping {
                if self.line.len() + part.len() > LINE_MAX {
                    self.line = Vec::new();
                    self.skipping = true;
                    let why = format!("the message is longer than {LINE_MAX} bytes");
                    self.connection.refuse(Refused { id: None, error: Error::invalid(why) });
                } else {
                    self.line.extend_from_slice(part);
                }
            }
            if newline.is_some() {
                let line = std::mem::take(&mut self.line);
                if !std::mem::take(&mut self.skipping) && !line.trim_ascii().is_empty() {
                    // The connection is not busy, so it takes the line.
                    let _ = self.connection.feed(server, &line);
                }
            }
        }
        taken
    }

    /// The next line for the client, newline and all. JSON as written here
    /// holds no newline of its own.
    pub fn write(&mut self) -> Option<Vec<u8>> {
        let mut line = self.connection.next_message()?.to_string().into_bytes();
        line.push(b'\n');
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::connection::QUEUE_MAX;
    use crate::fixtures::Console;

    fn written(pipe: &mut Stdio) -> Vec<Value> {
        std::iter::from_fn(|| pipe.write())
            .map(|line| {
                assert_eq!(line.iter().filter(|byte| **byte == b'\n').count(), 1);
                serde_json::from_slice(&line).expect("JSON")
            })
            .collect()
    }

    const PING: &str = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n";

    #[test]
    fn lines_are_read_however_the_bytes_are_cut() {
        let mut pipe = Stdio::new();
        let sent = format!("\r\n\n{PING}{}", PING.replace(":1,", ":2,"));
        for piece in sent.as_bytes().chunks(7) {
            assert_eq!(pipe.read(&Console, piece), piece.len());
        }
        let ids: Vec<Value> = written(&mut pipe).iter().map(|a| a["id"].clone()).collect();
        assert_eq!(ids, [json!(1), json!(2)]);
    }

    #[test]
    fn a_line_that_is_too_long_is_refused_once_and_skipped() {
        let mut pipe = Stdio::new();
        let long = vec![b'x'; LINE_MAX];
        pipe.read(&Console, &long);
        assert!(written(&mut pipe).is_empty());
        pipe.read(&Console, &long);
        pipe.read(&Console, b"x\n");
        pipe.read(&Console, PING.as_bytes());
        let answers = written(&mut pipe);
        assert_eq!(answers.len(), 2);
        assert_eq!(answers[0]["error"]["code"], crate::rpc::INVALID);
        assert_eq!(answers[1]["result"], json!({}));
    }

    #[test]
    fn a_client_that_does_not_read_is_not_read_from() {
        let mut pipe = Stdio::new();
        let sent = PING.repeat(QUEUE_MAX + 5);
        let taken = pipe.read(&Console, sent.as_bytes());
        assert_eq!(taken, PING.len() * QUEUE_MAX);
        assert_eq!(written(&mut pipe).len(), QUEUE_MAX);
        assert_eq!(pipe.read(&Console, &sent.as_bytes()[taken..]), PING.len() * 5);
    }
}
