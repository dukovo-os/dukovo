// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A findd that says what a test wants.

#![expect(
    clippy::missing_panics_doc,
    reason = "a test ends where something is not as it should be"
)]

use std::io::{self, BufReader};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use file_work::lines;

use crate::ask::{Answer, Answered, Ask, Asked, Done, Hello, Row, VERSION};
use crate::class::Class;
use crate::order::Why;

/// What is said to a question: each answer with the milliseconds before it.
pub type Says = Vec<(u64, Answer)>;

/// Serves `socket` as findd does, for as long as the test's process is
/// there. `says` gives the answers to each question; with none the
/// connection ends.
pub fn findd(socket: impl AsRef<Path>, says: impl Fn(&Ask) -> Says + Send + Sync + 'static) {
    let socket = UnixListener::bind(socket).unwrap();
    let says = Arc::new(says);
    thread::spawn(move || {
        for stream in socket.incoming().flatten() {
            let says = Arc::clone(&says);
            // The other end may be gone at any time.
            thread::spawn(move || serve(&stream, &*says).ok());
        }
    });
}

fn serve(stream: &UnixStream, says: &dyn Fn(&Ask) -> Says) -> io::Result<()> {
    let (mut hears, mut tells) = (BufReader::new(stream), stream);
    let _: Option<Hello> = lines::read(&mut hears)?;
    lines::write(&mut tells, &Hello { version: VERSION })?;
    while let Some(Asked { id, ask }) = lines::read(&mut hears)? {
        let answers = says(&ask);
        if answers.is_empty() {
            return Ok(());
        }
        for (pause, answer) in answers {
            thread::sleep(Duration::from_millis(pause));
            lines::write(&mut tells, &Answered { id, answer })?;
        }
    }
    Ok(())
}

/// The file `name` in `folder`, which was found for `why`.
#[must_use]
pub fn row(folder: &str, name: &str, why: Why) -> Row {
    let path = format!("{folder}/{name}");
    Row { path, class: Class::of(name), size: 1, changed: 7, why, opened: 0 }
}

/// The end of a search that found `found` files.
#[must_use]
pub fn done(found: u64) -> (u64, Answer) {
    (0, Answer::Done(Done { found, ..Done::default() }))
}
