// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The stdio transport: one message a line, several requests open at
//! once, answers in any order. The caller reads and writes the pipe; what
//! is here splits the bytes into lines and gives them to a [`Connection`].
//!
//! A line is as long as the server takes
//! ([`Server::message_max`]), without its newline. A longer one is skipped
//! to its end and refused, under its request's ID when it has one.
//!
//! A server reads the pipe only while [`Stdio::read`] takes all it is
//! given. When some is left over, too much waits for the client: the server
//! keeps the rest and stops reading, and gives the rest again once it has
//! sent some of what [`Stdio::write`] gives.

use crate::connection::Connection;
use crate::overlong::Overlong;
use crate::rpc::{Error, Refused};
use crate::server::{Server, message_max};

/// A client on a pipe.
#[derive(Debug, Default)]
pub struct Stdio {
    /// The client's requests and what waits for it.
    pub connection: Connection,
    /// The line read so far.
    line: Vec<u8>,
    /// The line, when it is too long and is skipped to its end.
    skipped: Option<Overlong>,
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
        let most = message_max(server);
        let mut taken = 0;
        while taken < bytes.len() {
            if self.connection.is_busy() {
                break;
            }
            let rest = &bytes[taken..];
            let newline = rest.iter().position(|byte| *byte == b'\n');
            let part = &rest[..newline.unwrap_or(rest.len())];
            taken += part.len() + usize::from(newline.is_some());
            if let Some(skipped) = &mut self.skipped {
                skipped.read(part);
            } else if self.line.len() + part.len() > most {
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
                let error = Error::too_long(most);
                self.connection.refuse(Refused { id: skipped.id(), error });
            } else if !line.trim_ascii().is_empty() {
                // The connection is not busy, so it takes the line.
                let _ = self.connection.feed(server, &line);
            }
        }
        taken
    }

    /// The next line for the client, newline and all. JSON as written here
    /// holds no newline of its own.
    pub fn write(&mut self) -> Option<Vec<u8>> {
        let mut line = self.connection.next_message()?.into_bytes();
        line.push(b'\n');
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::connection::QUEUE_MAX;
    use crate::fixtures::{Console, Everything};
    use crate::rpc::{MESSAGE_LIMIT, MESSAGE_MAX};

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
        let long = vec![b'x'; MESSAGE_MAX];
        pipe.read(&Console, &long);
        assert!(written(&mut pipe).is_empty());
        pipe.read(&Console, &long);
        pipe.read(&Console, b"x\n");
        pipe.read(&Console, PING.as_bytes());
        let answers = written(&mut pipe);
        assert_eq!(answers.len(), 2);
        assert_eq!(answers[0]["error"]["code"], crate::rpc::INVALID);
        // No revision's schema has an ID that is null.
        assert!(answers[0].get("id").is_none(), "{}", answers[0]);
        assert_eq!(answers[1]["result"], json!({}));
    }

    /// A call as the common client libraries write it, its ID last, of
    /// `length` bytes and a newline.
    fn long_call(length: usize) -> String {
        let call = |text: &str| {
            format!(
                r#"{{"method":"tools/call","params":{{"name":"notes","arguments":{{"text":"{text}"}}}},"jsonrpc":"2.0","id":"call 1"}}"#
            )
        };
        call(&"x".repeat(length - call("").len())) + "\n"
    }

    #[test]
    fn a_call_past_the_server_s_limit_is_refused_under_its_own_id() {
        let server = Everything::new();
        for (server, most) in
            [(&Console as &dyn Server, MESSAGE_MAX), (&server as &dyn Server, MESSAGE_LIMIT)]
        {
            let mut pipe = Stdio::new();
            pipe.read(server, long_call(most).as_bytes());
            let asked = pipe.connection.next_event().is_some();
            let refused = written(&mut pipe);
            // The console has no such tool, and says so of a call it read.
            assert!(asked || refused[0]["error"]["code"] == crate::rpc::PARAMS);

            let mut pipe = Stdio::new();
            for piece in long_call(most + 1).as_bytes().chunks(4096) {
                pipe.read(server, piece);
            }
            let refused = written(&mut pipe);
            assert_eq!(refused.len(), 1);
            assert_eq!(refused[0]["id"], "call 1");
            assert_eq!(refused[0]["error"]["code"], crate::rpc::INVALID);
            let why = refused[0]["error"]["message"].as_str().expect("a message");
            assert!(why.contains(&format!("{most} bytes")), "{why}");
            pipe.read(server, PING.as_bytes());
            assert_eq!(written(&mut pipe)[0]["result"], json!({}));
        }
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
