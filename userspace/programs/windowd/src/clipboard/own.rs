// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! windowd's own copy, a picture of the screen (ADR 1211) or the code of a
//! color on it, written out for the programs that paste it.
//!
//! A pipe takes some of the bytes and then waits for its reader, which may
//! never read on. So each paste is written on a thread of its own, there
//! are a few of them at once at most, and a reader has a bounded time for
//! each piece. One that is not served finds its pipe closed.

use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::{AsFd as _, OwnedFd};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sysapi::poll::{PollFd, poll};

use crate::screen_picture::saving::Png;

/// The kind of data a picture is.
pub const KIND: &str = "image/png";

/// The kinds of data that words are.
pub const WORDS: [&str; 3] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

/// How many programs are written to at once: a person pastes into one, and
/// a program that watches the clipboard may read it too.
const WRITING_MOST: usize = 8;

/// How long a reader has to take the next piece.
const PIECE_TIME: Duration = Duration::from_secs(10);

/// How many bytes are written at a time: a pipe that is told to have room
/// takes as many without waiting.
const PIECE: usize = libc::PIPE_BUF;

/// The programs that are written to now.
static WRITING: AtomicUsize = AtomicUsize::new(0);

/// One of [`WRITING_MOST`], for as long as it is there.
struct Turn;

impl Turn {
    fn take() -> Option<Turn> {
        let more = |count: usize| (count < WRITING_MOST).then_some(count + 1);
        WRITING.try_update(Ordering::Relaxed, Ordering::Relaxed, more).ok().map(|_| Turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        WRITING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Writes `png`, the bytes of a picture or of words, into `pipe` and closes it, without waiting for it here.
pub fn write(png: &Png, pipe: &OwnedFd) {
    let Some(turn) = Turn::take() else {
        return eprintln!(
            "desktop: a paste of windowd's own copy is passed over: too many are under way"
        );
    };
    let Ok(pipe) = pipe.try_clone() else { return };
    let png = png.clone();
    let writes = move || {
        let _turn = turn;
        // A reader that has enough closes its end, and needs no more.
        let _ = write_all(&png, pipe);
    };
    if let Err(why) = std::thread::Builder::new().name("paste".to_owned()).spawn(writes) {
        eprintln!("desktop: windowd's own copy could not be pasted: {why}");
    }
}

/// Writes `bytes` into `pipe`, waiting [`PIECE_TIME`] at most for room.
fn write_all(bytes: &[u8], pipe: OwnedFd) -> io::Result<()> {
    let mut pipe = File::from(pipe);
    for piece in bytes.chunks(PIECE) {
        let mut fds = [PollFd::new(pipe.as_fd(), libc::POLLOUT)];
        if poll(&mut fds, Some(PIECE_TIME))? == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        pipe.write_all(piece)?;
    }
    Ok(())
}
