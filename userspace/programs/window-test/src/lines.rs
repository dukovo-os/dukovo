// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test lines PIPE`: an app that puts lines at a prompt (ADR 1479),
//! for the boot test of the terminal.
//!
//! It is started in a tab and runs the system's shell there, as the terminal
//! does, with a connection of its own. Each line that it reads from the named
//! pipe PIPE it asks the shell to put at the prompt, unchecked, as the shell
//! has to refuse what must not stand there. It says in the log what the shell
//! answers, with the line's number, after the name of its threads:
//!
//! ```text
//! lines: a prompt waits
//! lines: 1 is there
//! lines: 2 is refused
//! lines: 3 is busy
//! ```
//!
//! A line can have any character in it but the line feed that ends it. The
//! program ends with the shell.

use std::fs::{File, OpenOptions};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use laid_line::{Reader, ToShell, ToTerminal, Why};
use window_test::Outcome;

use crate::{ensure, name_thread, say_in_log, write};

/// The system's shell.
const SHELL: &str = "/system/commands/nukesh";

/// What starts the shell with the connection, which comes as its input, as
/// descriptor 5, and the terminal for its input.
const STARTS: &str = r#"exec 5<&0 0<&1; exec "$0" --lines-from 5"#;

/// Runs the shell until it ends, with the lines that come through `pipe`.
pub fn run(pipe: &str) -> Outcome {
    say_in_log("lines")?;
    // Open to write too, so that it does not end with each that writes to it.
    let asked = OpenOptions::new().read(true).write(true).open(pipe);
    let asked = asked.map_err(|err| format!("{pipe}: {err}"))?;
    let (own, shells) = UnixStream::pair().map_err(|err| format!("a connection: {err}"))?;
    let asks = own.try_clone().map_err(|err| format!("the connection again: {err}"))?;
    let mut shell = Command::new(SHELL)
        .args(["-c", STARTS, SHELL])
        .stdin(Stdio::from(OwnedFd::from(shells)))
        .spawn()
        .map_err(|err| format!("{SHELL}: {err}"))?;
    let prompt = Arc::new(AtomicU32::new(0));
    let waits = prompt.clone();
    std::thread::spawn(move || {
        if let Err(why) = name_thread("lines").and_then(|()| ask(asked, asks, &waits)) {
            write(&why);
        }
    });
    hear(own, &prompt)?;
    let ended = shell.wait().map_err(|err| format!("the shell's end: {err}"))?;
    ensure(ended.success(), || format!("the shell: {ended}"))
}

/// Asks over `shell` for each line of `asked`, at the prompt that waited last.
fn ask(asked: File, mut shell: UnixStream, prompt: &AtomicU32) -> Outcome {
    for (number, line) in (1..).zip(BufReader::new(asked).split(b'\n')) {
        let line = line.map_err(|err| format!("the next line: {err}"))?;
        let message = ToShell::Lay {
            number,
            prompt: prompt.load(Ordering::SeqCst),
            text: String::from_utf8_lossy(&line).into_owned(),
            from: "Window Test".to_owned(),
        };
        let sent = shell.write_all(&laid_line::encode(&message));
        sent.map_err(|err| format!("line {number}: {err}"))?;
    }
    Ok(())
}

/// Says what the shell says, until it ends the connection, and keeps the
/// number of the prompt that waited last in `prompt`.
fn hear(mut shell: UnixStream, prompt: &AtomicU32) -> Outcome {
    let mut reader = Reader::default();
    let mut bytes = [0; 1024];
    loop {
        let count = shell.read(&mut bytes).map_err(|err| format!("the shell's answer: {err}"))?;
        if count == 0 {
            return Ok(());
        }
        reader.push(&bytes[..count]);
        while let Some(message) = reader.take().map_err(|_| "the shell says what it may not")? {
            match message {
                ToTerminal::Waits { prompt: waits } => {
                    prompt.store(waits, Ordering::SeqCst);
                    write("a prompt waits");
                }
                ToTerminal::Runs => {}
                ToTerminal::Laid { number } => write(&format!("{number} is there")),
                ToTerminal::Refused { number, why: Why::Line } => {
                    write(&format!("{number} is refused"));
                }
                ToTerminal::Refused { number, why: Why::Busy } => {
                    write(&format!("{number} is busy"));
                }
            }
        }
    }
}
