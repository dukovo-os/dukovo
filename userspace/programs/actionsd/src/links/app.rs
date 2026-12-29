// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's connection, which bundled gave (ADR 1098): frames of the
//! actions protocol ([`dukui_actions_protocol`]) both ways.
//!
//! An app that sends what does not read, or leaves too much unread, is let
//! go: nothing after either is of a known place in the stream.

use std::io::{Read, Write};

use dukui_actions_protocol::frame::{FRAME_MAX, Frames, frame};
use dukui_actions_protocol::{FromApp, ToApp};

use super::{CHUNK, Gone, Waiting, received};

/// The most that waits for an app: two of the largest messages. An app
/// takes its calls as they come, so more waits only for one that is stuck.
const WAITING_MOST: usize = 2 * FRAME_MAX;

/// An app's connection.
#[derive(Debug)]
pub struct App<S> {
    stream: S,
    frames: Frames<FromApp>,
    out: Waiting,
}

impl<S: Read + Write> App<S> {
    /// The app at the other end of `stream`, which does not block.
    pub fn new(stream: S) -> App<S> {
        App { stream, frames: Frames::default(), out: Waiting::new(WAITING_MOST) }
    }

    /// The stream, to be polled.
    pub fn stream(&self) -> &S {
        &self.stream
    }

    /// Reads from the stream once, and gives the messages that are whole.
    ///
    /// # Errors
    ///
    /// [`Gone`] at the stream's end, when the read fails, and for bytes
    /// that are no message.
    pub fn read(&mut self) -> Result<Vec<FromApp>, Gone> {
        let mut chunk = vec![0; CHUNK];
        let count = received(self.stream.read(&mut chunk))?;
        self.frames.take(&chunk[..count]);
        let mut messages = Vec::new();
        while let Some(message) =
            self.frames.message().map_err(|fault| Gone::Protocol(fault.to_string()))?
        {
            messages.push(message);
        }
        Ok(messages)
    }

    /// Puts `message` in what waits for the app.
    ///
    /// # Errors
    ///
    /// [`Gone::Protocol`] for one longer than a frame holds, and
    /// [`Gone::Unread`] when too much waits.
    pub fn send(&mut self, message: &ToApp) -> Result<(), Gone> {
        let bytes = frame(message).map_err(|fault| Gone::Protocol(fault.to_string()))?;
        self.out.push(&bytes)
    }

    /// Whether something waits to be written.
    pub fn wants_write(&self) -> bool {
        self.out.len() > 0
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
    use std::os::unix::net::UnixStream;

    use dukui_actions_protocol::VERSION;

    use super::*;

    fn connected() -> (App<UnixStream>, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (App::new(ours), theirs)
    }

    fn hello() -> FromApp {
        FromApp::Hello { version: VERSION, windows: vec![], documents: vec![], marks: vec![] }
    }

    #[test]
    fn frames_are_read_however_they_are_cut_and_written_whole() {
        let (mut app, theirs) = connected();
        assert_eq!(app.read(), Ok(vec![]), "nothing yet");
        let bytes = frame(&hello()).unwrap();
        let (start, rest) = bytes.split_at(3);
        (&theirs).write_all(start).unwrap();
        assert_eq!(app.read(), Ok(vec![]));
        (&theirs).write_all(rest).unwrap();
        (&theirs).write_all(&bytes).unwrap();
        assert_eq!(app.read(), Ok(vec![hello(), hello()]));

        app.send(&ToApp::Cancel { call: 3 }).unwrap();
        assert!(app.wants_write());
        app.write().unwrap();
        assert!(!app.wants_write());
        let mut frames = Frames::<ToApp>::default();
        let mut chunk = [0; 256];
        let count = (&theirs).read(&mut chunk).unwrap();
        frames.take(&chunk[..count]);
        assert_eq!(frames.message(), Ok(Some(ToApp::Cancel { call: 3 })));
    }

    #[test]
    fn what_is_no_message_ends_the_connection() {
        for bytes in [&[0xff; 8][..], b"\x02\0\0\0{}"] {
            let (mut app, theirs) = connected();
            (&theirs).write_all(bytes).unwrap();
            assert!(matches!(app.read(), Err(Gone::Protocol(_))), "{bytes:?}");
        }
    }

    #[test]
    fn an_app_that_does_not_read_is_let_go() {
        let (mut app, _theirs) = connected();
        let arguments = [("text".to_owned(), "x".repeat(1 << 20).into())].into_iter().collect();
        let prompt = ToApp::Prompt { ask: 1, prompt: "p".into(), arguments };
        let gone = (0..16).find_map(|_| app.send(&prompt).err());
        assert_eq!(gone, Some(Gone::Unread));
    }
}
