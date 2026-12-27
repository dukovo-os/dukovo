// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A docd that a test plays: it hears what is asked and answers what the
//! test says, one line at a time.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use file_work::ask::{Answer, Answered, Ask, Asked, Hello, VERSION};
use file_work::inside::{self, Picture};
use file_work::{lines, wire};
use sysapi::memory::MemoryFile;
use sysapi::poll::wait_readable;

use super::Docd;
use crate::scratch::Scratch;

/// How long a test waits for what is to come, however busy the machine is.
const PATIENCE: Duration = Duration::from_secs(20);

/// The docd of a test.
pub(crate) struct Played {
    scratch: Scratch,
    listener: UnixListener,
    stream: Option<UnixStream>,
}

impl Played {
    pub(crate) fn new() -> Played {
        let scratch = Scratch::new();
        let listener = UnixListener::bind(scratch.path("docd")).unwrap();
        Played { scratch, listener, stream: None }
    }

    /// The client of this docd.
    pub(crate) fn docd(&self) -> Docd {
        Docd::new(self.scratch.path("docd"))
    }

    /// Takes the next connection, and says that it knows the words.
    pub(crate) fn accept(&mut self) {
        assert!(wait_readable(self.listener.as_fd(), PATIENCE).unwrap(), "nobody connected");
        self.stream = Some(self.listener.accept().unwrap().0);
        let hello: Hello = serde_json::from_slice(&self.line()).unwrap();
        self.say(&hello);
        assert_eq!(hello.version, VERSION);
    }

    /// What is asked next.
    pub(crate) fn asked(&mut self) -> Asked {
        serde_json::from_slice(&self.line()).unwrap()
    }

    /// The number of the next request, which asks for `ask`.
    pub(crate) fn asked_for(&mut self, ask: &Ask) -> u32 {
        let asked = self.asked();
        assert_eq!(asked.ask, *ask);
        asked.id
    }

    pub(crate) fn answer(&mut self, id: u32, answer: Answer) {
        self.say(&Answered { id, answer });
    }

    /// Answers with a picture of so many pixels, all of one `color`.
    pub(crate) fn answer_picture(&mut self, id: u32, (width, height): (u32, u32), color: [u8; 4]) {
        let mut memory = File::from(MemoryFile::new().and_then(MemoryFile::into_fd).unwrap());
        memory.write_all(&color.repeat((width * height) as usize)).unwrap();
        let picture = Picture { width, height, frames: Vec::new() };
        let answer = Answer::Inside(inside::Answer::Picture(picture));
        let mut line = Vec::new();
        lines::write(&mut line, &Answered { id, answer }).unwrap();
        wire::send(self.stream.as_ref().unwrap(), &line, &[memory.as_fd()]).unwrap();
    }

    /// Ends, as after a crash. The next connection is another docd's.
    pub(crate) fn end(&mut self) {
        self.stream = None;
    }

    fn line(&mut self) -> Vec<u8> {
        let stream = self.stream.as_mut().unwrap();
        let mut line = Vec::new();
        while line.last() != Some(&b'\n') {
            assert!(wait_readable(stream.as_fd(), PATIENCE).unwrap(), "nothing was asked");
            let mut byte = [0];
            assert_eq!(stream.read(&mut byte).unwrap(), 1, "the client ended");
            line.extend(byte);
        }
        assert!(line.len() <= lines::LINE_MAX, "a line of {} bytes", line.len());
        line
    }

    fn say(&mut self, said: &impl serde::Serialize) {
        let mut line = Vec::new();
        lines::write(&mut line, said).unwrap();
        self.stream.as_mut().unwrap().write_all(&line).unwrap();
    }
}

/// Begins `future`, so that what it asks is asked before the test goes on.
pub(crate) fn begin<F: Future>(future: F) -> Pin<Box<F>> {
    let mut future = Box::pin(future);
    let first = future.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    assert!(matches!(first, Poll::Pending), "it was over before anybody answered");
    future
}

/// Waits for `future` to end.
pub(crate) fn finish<F: Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(async { tokio::time::timeout(PATIENCE, future).await }).expect("no answer")
}
