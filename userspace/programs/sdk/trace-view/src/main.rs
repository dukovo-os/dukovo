// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program that `dukovo trace` starts, which is no command of its own:
//! it is told what to show on its standard input ([`Opening`]), asks for
//! another trace on its standard output, and closes when its input ends, as
//! it does when `dukovo` is ended.
#![forbid(unsafe_code)]

use std::io::{self, BufReader};
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;

use dukovo_trace::window::{self, Link};
use trace_model::window::{Opening, Told, next, write};

fn main() -> ExitCode {
    let mut input = BufReader::new(io::stdin());
    let Ok(Some(opening)) = next::<Opening>(&mut input) else {
        eprintln!("error: nothing was said of what to show");
        eprintln!("hint: `dukovo trace` starts this program.");
        return ExitCode::FAILURE;
    };
    let (tells, told) = mpsc::channel();
    let hears = move || {
        while let Ok(Some(one)) = next::<Told>(&mut input) {
            if tells.send(one).is_err() {
                break;
            }
        }
        window::close();
    };
    let link = opening.again.then(|| Link::new(|asked| write(&asked, io::stdout()), told));
    let shown = match thread::Builder::new().name("dukovo-says".into()).spawn(hears) {
        Ok(_) => window::show(opening, link).map_err(|error| error.to_string()),
        Err(why) => Err(why.to_string()),
    };
    match shown {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("error: {why}");
            ExitCode::FAILURE
        }
    }
}
