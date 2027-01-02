// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app and the parser of its code say to each other (ADR 1358), both
//! ways. Neither believes the other, so either may be told anything.
//!
//! A message that is understood is the same when it is written and read
//! again, but for its bytes: a flag has one way to be written. What an app
//! could say goes on to a parser's texts, in parts as a socket brings them,
//! and what the parser answers is understood.

#![forbid(unsafe_code)]
#![no_main]

use std::fs::File;
use std::io::{Seek, Write};
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use code_parser::session::Session;
use dukui_code_protocol::frame::{Reader, put};
use dukui_code_protocol::{FromParser, ToParser};
use libfuzzer_sys::fuzz_target;
use sysapi::memory::MemoryFile;

/// The longest text that is made for a message that names one.
const TEXT_MOST: usize = 64 << 10;

/// How many bytes come at once.
const PART: usize = 61;

/// A file with `length` bytes of JSON, or with none for more than a run has
/// time for: the parser ends the connection then.
fn text(length: usize) -> OwnedFd {
    let length = if length > TEXT_MOST { 0 } else { length };
    let mut file = File::from(MemoryFile::new().and_then(MemoryFile::into_fd).expect("memory"));
    let text = "[1, {\"a\": null}]\n".bytes().cycle().take(length).collect::<Vec<_>>();
    file.write_all(&text).and_then(|()| file.rewind()).expect("room for it");
    file.into()
}

/// What comes in `bytes`, heard as a socket brings it.
fn heard(bytes: &[u8], mut hear: impl FnMut(&[u8]) -> bool) {
    let mut reader = Reader::default();
    for part in bytes.chunks(PART) {
        let received = reader.receive(|to, _| {
            to[..part.len()].copy_from_slice(part);
            Ok(part.len())
        });
        assert!(received.expect("no file came"));
        while let Ok(Some(message)) = reader.message() {
            if !hear(message) {
                return;
            }
        }
    }
}

/// Holds a parser to what an app of another's may say.
fn told(bytes: &[u8]) {
    let mut session = Session::default();
    let mut out = Vec::new();
    heard(bytes, |message| {
        let Ok(message) = ToParser::read(message) else { return false };
        let mut again = Vec::new();
        message.write(&mut again);
        assert_eq!(ToParser::read(&again).as_ref(), Ok(&message));
        let beside = match &message {
            ToParser::Open { length, .. } => Some(text(*length)),
            _ => None,
        };
        let is_kept = session.hear(message, beside, &mut out).is_ok();
        session.work(Instant::now() + Duration::from_millis(1), &mut || false, &mut out);
        is_kept
    });
    while session.has_work() {
        session.work(Instant::now() + Duration::from_secs(1), &mut || false, &mut out);
    }
    heard(&out, |answer| FromParser::read(answer).map(|_| true).expect("an answer is understood"));
}

fuzz_target!(|data: &[u8]| {
    match data.split_first() {
        Some((0, bytes)) => told(bytes),
        Some((_, bytes)) => {
            let Ok(message) = FromParser::read(bytes) else { return };
            let mut again = Vec::new();
            put(&mut again, |out| message.write(out));
            assert_eq!(FromParser::read(&again[4..]), Ok(message));
        }
        None => {}
    }
});
