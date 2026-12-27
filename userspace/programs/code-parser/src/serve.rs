// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's messages, and the work between them.
//!
//! The process has no poll(2) within its walls. It waits in the read of the
//! one socket it has when there is nothing to do, and looks at it without
//! waiting when there is.

use std::io::{self, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use dukui_code_protocol::frame::{FILES_MAX, Reader, put};
use dukui_code_protocol::{FromParser, ToParser};
use sysapi::net::{receive_with_fds, receive_with_fds_now};

use crate::session::Session;

/// How long it works before it listens again: a key that is pressed while a
/// large text is read waits no longer than that.
const SLICE: Duration = Duration::from_millis(1);

/// How often the app hears that a long parse goes on. It ends a parser that
/// says nothing for much longer.
const WORKING: Duration = Duration::from_secs(1);

/// How many reads of the socket come before the work: a few keys at most in
/// practice, and an app that never stops to talk waits for itself.
const AT_ONCE: usize = 64;

/// Answers the app at the other end of `stream` until it is gone.
///
/// # Errors
///
/// What the socket fails with, and `ErrorKind::InvalidData` for an app that
/// does not keep to the protocol.
pub fn serve(mut stream: &UnixStream) -> io::Result<()> {
    let (mut session, mut reader) = (Session::default(), Reader::default());
    let mut out = Vec::new();
    let mut told = Instant::now();
    loop {
        if !session.has_work() {
            let more =
                reader.receive(|to, files| receive_with_fds(stream, to, files, FILES_MAX))?;
            if !more {
                return Ok(());
            }
            told = Instant::now();
        }
        for _ in 0..AT_ONCE {
            while let Some(message) = reader.message()? {
                // The file is not of the same field, but the message
                // borrows the reader whole.
                let message = message.to_vec();
                let message = ToParser::read(&message)?;
                let beside = if message.beside() == 1 { Some(reader.file()?) } else { None };
                session.hear(message, beside, &mut out)?;
            }
            match receive_now(stream, &mut reader)? {
                Some(true) => {}
                Some(false) => return Ok(()),
                None => break,
            }
        }
        // What came is heard above, in the next round. The look for all the
        // folds of a large text goes on for seconds when nothing comes.
        let mut is_called = || {
            let is_told = told.elapsed() < WORKING || says_it_works(stream, &mut told).is_ok();
            !is_told || !matches!(receive_now(stream, &mut reader), Ok(None))
        };
        session.work(Instant::now() + SLICE, &mut is_called, &mut out);
        if out.is_empty() && session.has_work() && told.elapsed() >= WORKING {
            says_it_works(stream, &mut told)?;
        }
        if !out.is_empty() {
            stream.write_all(&out)?;
            out.clear();
            told = Instant::now();
        }
    }
}

/// Tells the app that a long work goes on, which it was told at `told` last.
fn says_it_works(mut stream: &UnixStream, told: &mut Instant) -> io::Result<()> {
    let mut working = Vec::new();
    put(&mut working, |out| FromParser::Working.write(out));
    stream.write_all(&working)?;
    *told = Instant::now();
    Ok(())
}

/// Takes in what waits; none if nothing does, and false at the end.
fn receive_now(stream: &UnixStream, reader: &mut Reader) -> io::Result<Option<bool>> {
    match reader.receive(|to, files| receive_with_fds_now(stream, to, files, FILES_MAX)) {
        Err(why) if why.kind() == ErrorKind::WouldBlock => Ok(None),
        more => more.map(Some),
    }
}
