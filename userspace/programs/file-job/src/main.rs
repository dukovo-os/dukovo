// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! file-job as a program (file-job(8)): the plan comes on its standard
//! input, and what it says goes to its standard output.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::process::ExitCode;

use file_job::start;
use file_job::system::System;
use sysapi::fd;

const USAGE: &str = "usage: file-job [WORDS]";

/// The descriptor whose number is `word`, which whoever started the job
/// left open for it.
fn words(word: &str) -> io::Result<Box<dyn BufRead + Send>> {
    let number = word.parse().map_err(|_| io::Error::other("it is no number of a descriptor"))?;
    Ok(Box::new(BufReader::new(File::from(fd::handed_down(number)?))))
}

fn main() -> ExitCode {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let words = match given.as_slice() {
        [] => None,
        [word] => match words(word) {
            Ok(words) => Some(words),
            Err(e) => {
                eprintln!("file-job: {word:?}: {e}");
                return ExitCode::from(2);
            }
        },
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let from = Box::new(BufReader::new(io::stdin()));
    match start::run(&System, from, words, io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("file-job: {why}");
            ExitCode::FAILURE
        }
    }
}
