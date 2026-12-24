// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A launcher of the person's own (the `launchers` crate, launchers(5)):
//! any text is read as its file, and any bytes as the command that travels
//! to authd(8), and nothing panics. What is read passes the checks that a
//! write makes, is written as a file that reads the same with nothing wrong
//! in it, and its command comes out of its bytes as it went in. What is said
//! of a mistake is short and fits a terminal.

#![forbid(unsafe_code)]
#![no_main]

use launchers::own::{self, Own};
use launchers::run::Command;
use libfuzzer_sys::fuzz_target;

/// The longest line said of a mistake.
const LINE_MOST: usize = 600;

fn said(line: &str) {
    assert!(line.len() <= LINE_MOST && !line.chars().any(char::is_control), "{line:?}");
}

fuzz_target!(|data: &[u8]| {
    if let Ok(command) = Command::from_bytes(data) {
        assert_eq!(command.check(), Ok(()));
        assert_eq!(command.to_bytes(), data);
        // A launcher made of it can be written, under a name of its own.
        let made = Own::of(command, false, &[]);
        assert_eq!(own::file_of(&made.id()), Some(made.file.as_str()));
        let other = Own::of(made.command.clone(), false, std::slice::from_ref(&made));
        assert_ne!(made.file, other.file);
        if made.check().is_ok() {
            assert_eq!(Own::parse(&made.file, &made.text()), Ok((made, Vec::new())));
        }
    }

    match Own::parse("fuzz", &String::from_utf8_lossy(data)) {
        Err(why) => said(&why),
        Ok((own, wrong)) => {
            wrong.iter().for_each(|line| said(line));
            assert_eq!(own.check(), Ok(()));
            assert_eq!(Command::from_bytes(&own.command.to_bytes()).as_ref(), Ok(&own.command));
            assert_eq!(own.launcher().id, "own/fuzz");
            assert_eq!(Own::parse("fuzz", &own.text()), Ok((own, Vec::new())));
        }
    }
});
