// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! file-worker as a program (file-worker(8)): one question about one file
//! comes along the socket that is its standard input, and the answer goes
//! back the same way.
//!
//! With the argument `unpack` it unpacks an archive: the answer goes out as
//! it is read, and takes the time it takes.
//!
//! What it must not be able to do later it gives up first ([`shut_in`]):
//! its time is set and every capability but the way back is gone before the
//! file comes, so there is no moment at which a file could be read by a
//! process that can do more. A file that asks for more memory or more time
//! than there is for one ends the process ([`ALLOCATOR`],
//! [`end_after`](sysapi::process::end_after)). Whoever asked hears then that
//! the file is damaged.
//!
//! The boot test `atlas-inside` has the small pictures and the previews of a
//! folder made.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;

use file_inside::unpack::ARGUMENT;
use file_inside::words::{Ask, MEMORY, PROCESSOR, Question};
use file_work::inside::Nothing;
use file_work::wire::Reader;
use file_worker::answer::{Whole, answer};
use file_worker::given::Given;
use file_worker::unpack::unpack;
use sysapi::alloc_limit::Limited;
use sysapi::process::{Who, end_after, set_limit, set_priority};
use sysapi::walls;

/// The memory that the reader of a file may have.
#[global_allocator]
static ALLOCATOR: Limited = Limited::new(MEMORY as usize);

/// How much less than others it gets of a busy processor (nice(1)): what a
/// person does comes before pictures of files.
const NICE: i32 = 5;

/// The way back, once this process can reach nothing but it.
fn shut_in(is_timed: bool) -> io::Result<UnixStream> {
    let stream = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    // A file or a terminal is none.
    stream.peer_addr()?;
    // The C library keeps the time zone that it read. Some archives say what
    // the clock on the wall showed.
    let _ = sysapi::time::utc_offset(0);
    // A crash writes down no memory: the file's contents are in it.
    set_limit(libc::RLIMIT_CORE as _, 0, 0)?;
    if is_timed {
        end_after(PROCESSOR)?;
    }
    set_priority(Who::Process(0), NICE)?;
    walls::keep_only(&[stream.as_fd()])?;
    Ok(stream)
}

/// The question and the file beside it; none when nobody asks any more.
fn asked(stream: &UnixStream) -> io::Result<Option<(Question, OwnedFd)>> {
    let mut reader = Reader::default();
    loop {
        if let Some(line) = reader.line()? {
            let question = serde_json::from_slice(line)?;
            let file = reader.beside(1)?.pop();
            return Ok(file.map(|file| (question, file)));
        }
        if !reader.receive(stream)? {
            return Ok(None);
        }
    }
}

fn work(mut stream: &UnixStream, unpacks: bool) -> io::Result<()> {
    let Some((Question { name, ask }, file)) = asked(stream)? else { return Ok(()) };
    if let Ask::Unpack(how) = &ask {
        if unpacks && let Ok(given) = Given::new(File::from(file), name) {
            // One that panics ends in the middle, which says enough.
            let unpacked = panic::catch_unwind(AssertUnwindSafe(|| unpack(how, given, stream)));
            unpacked.unwrap_or(Ok(()))?;
            let _ = stream.read(&mut [0])?;
        }
        return Ok(());
    }
    // A reader that comes to a place it cannot be in has met a file that
    // is not what it says.
    let whole = panic::catch_unwind(AssertUnwindSafe(|| {
        Given::new(File::from(file), name).map_or_else(Whole::from, |given| answer(&ask, given))
    }));
    whole.unwrap_or_else(|_| Whole::from(Nothing::Damaged)).write(stream)?;
    // Whoever asked ends this process once all is heard, or goes.
    let _ = stream.read(&mut [0])?;
    Ok(())
}

fn main() -> ExitCode {
    let unpacks = std::env::args().nth(1).as_deref() == Some(ARGUMENT);
    let stream = match shut_in(!unpacks) {
        Ok(stream) => stream,
        Err(why) => {
            // Standard error may be gone with the rest.
            eprintln!("file-worker: {why}: the system's programs start it, with a socket");
            return ExitCode::from(2);
        }
    };
    // Nobody hears what a reader's panic says.
    panic::set_hook(Box::new(|_| {}));
    // Whoever asked is gone, or asks something else than this program
    // answers: there is nobody to tell.
    let _ = work(&stream, unpacks);
    walls::end()
}
