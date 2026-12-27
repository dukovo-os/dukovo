// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What file-worker(8) says of a file that anyone may have written, and
//! what the program that asked takes of it (ADR 1229): a picture, a
//! preview, its words, or all that an archive has.
//!
//! What a reader says keeps to the rules that the program that asked holds
//! it to, whatever is in the file, and that program gets through whatever
//! else a worker could say, once a file has it do as its author likes. A
//! reader may panic in a crate of others, which ends no more than its own
//! process there, but not in its own code. `ob test fuzz` runs it under a cap
//! on any one allocation, so a reader that makes room for what a file claims
//! fails the run.

#![forbid(unsafe_code)]
#![no_main]

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom, Write};
use std::os::unix::net::UnixStream;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, Once};
use std::thread;

use file_inside::unpack::{Piece, Unpacking};
use file_inside::words::{Ask, Said};
use file_inside::{Worker, Workers};
use file_work::archive::{Password, Unpack};
use file_work::inside::Answer;
use file_worker::answer::answer;
use file_worker::given::Given;
use file_worker::unpack::unpack;
use libfuzzer_sys::fuzz_target;
use sysapi::memory::MemoryFile;

/// The longest side of a picture that is asked for.
const SIDE: u32 = 64;

/// How many bytes of words are asked for.
const WORDS_MOST: usize = 4096;

/// How many bytes that come out of an archive are heard. A small one can
/// hold any number.
const UNPACKED_MOST: usize = 8 << 20;

/// The password of the locked archives in file-worker's tests.
const PASSWORD: &str = "secret";

/// Lets a panic in a crate of others go on, as the program does, and ends
/// the run at one in the readers themselves.
fn hear_of_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let ends = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let is_of_others = info.location().is_some_and(|at| {
                let file = at.file();
                file.contains("/registry/") || file.contains("/patched/")
            });
            if !is_of_others {
                ends(info);
            }
        }));
    });
}

/// A file with `bytes`.
fn file(bytes: &[u8]) -> File {
    let memory = MemoryFile::new().and_then(MemoryFile::into_fd).expect("memory for a file");
    let mut file = File::from(memory);
    file.write_all(bytes).and_then(|()| file.seek(SeekFrom::Start(0))).expect("room for it");
    file
}

/// The question that `which` stands for.
fn question(which: u8) -> Ask {
    match which {
        0 => Ask::Picture { side: SIDE },
        1 => Ask::Preview { side: SIDE },
        _ => Ask::Words { most: WORDS_MOST },
    }
}

/// What a worker says to `ask`, and whether it is more than that there is
/// nothing. None where it panics.
fn answered(ask: &Ask, file: &File, name: &str) -> Option<(Vec<u8>, bool)> {
    let given = Given::new(file.try_clone().ok()?, name.to_owned()).ok()?;
    let whole = panic::catch_unwind(AssertUnwindSafe(|| answer(ask, given))).ok()?;
    let is_something = !matches!(whole.said, Said::Inside(Answer::Nothing(_)));
    let mut said = Vec::new();
    whole.write(&mut said).expect("there is memory for it");
    Some((said, is_something))
}

/// Whether the program that asks `ask` takes what a worker says, `said`.
fn is_taken(ask: &Ask, file: &File, name: &str, said: Vec<u8>) -> bool {
    let (here, there) = UnixStream::pair().expect("a pair of sockets");
    let says = thread::spawn(move || {
        // An end that closes with the question unread takes the answer along.
        BufReader::new(&there).read_until(b'\n', &mut Vec::new())?;
        (&there).write_all(&said)
    });
    let here = Mutex::new(Some(here));
    let workers = Workers::with(Box::new(move || {
        let stream = here.lock().expect("one thread").take();
        Ok(Worker::played(stream.expect("one question")))
    }));
    let is_taken = match *ask {
        Ask::Picture { side } => workers.picture(file, name, side).is_ok(),
        Ask::Preview { side } => workers.preview(file, name, side).is_ok(),
        _ => workers.words(file, name, WORDS_MOST).is_ok(),
    };
    // It fails where the program left in the middle of what it refused.
    let _ = says.join().expect("the thread only writes");
    is_taken
}

/// Hears all that comes out of an archive, or enough of it.
fn hear(mut unpacking: Unpacking) -> io::Result<()> {
    let mut bytes = 0;
    while bytes < UNPACKED_MOST {
        match unpacking.hear()? {
            Piece::Over(_) => break,
            Piece::Bytes(more) => bytes += more.len(),
            _ => {}
        }
    }
    Ok(())
}

/// Takes all out of the archive `file`.
fn take_out(file: &File, name: &str, how: Unpack) {
    let (here, there) = UnixStream::pair().expect("a pair of sockets");
    let Some(given) = file.try_clone().ok().and_then(|f| Given::new(f, name.to_owned()).ok())
    else {
        return;
    };
    let says = thread::spawn(move || {
        panic::catch_unwind(AssertUnwindSafe(|| unpack(&how, given, &there))).is_ok()
    });
    let heard = hear(Unpacking::played(here));
    let went_through = says.join().is_ok_and(|went| went);
    assert!(heard.is_ok() || !went_through, "what an unpacker says is taken: {heard:?}");
}

/// Hears an archive from a worker that says `said`.
fn hear_nonsense(said: Vec<u8>) {
    let (here, there) = UnixStream::pair().expect("a pair of sockets");
    let says = thread::spawn(move || (&there).write_all(&said));
    let _ = hear(Unpacking::played(here));
    let _ = says.join().expect("the thread only writes");
}

fuzz_target!(|data: &[u8]| {
    hear_of_panics();
    let Some((&which, rest)) = data.split_first() else { return };
    let mut parts = rest.splitn(2, |&byte| byte == 0);
    let [name, bytes] = [(); 2].map(|()| parts.next().unwrap_or_default());
    let name = String::from_utf8_lossy(name);
    let file = file(bytes);
    let is_nonsense = which & 8 != 0;
    match which % 4 {
        3 if is_nonsense => hear_nonsense(bytes.to_vec()),
        3 => {
            let password = (which & 4 != 0).then(|| Password(PASSWORD.into()));
            take_out(&file, &name, Unpack { names: None, password });
        }
        which if is_nonsense => {
            is_taken(&question(which), &file, &name, bytes.to_vec());
        }
        which => {
            let ask = question(which);
            let Some((said, is_something)) = answered(&ask, &file, &name) else { return };
            assert_eq!(is_taken(&ask, &file, &name, said), is_something, "what is said is taken");
        }
    }
});
