// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui-driver`, the command (dukui-driver(1)): parses the command
//! line and has the driver do what it says.

#![forbid(unsafe_code)]

use std::io::stdout;
use std::process::ExitCode;

use dukui_driver::{Command, run};

const USAGE: &str = "\
usage: dukui-driver windows
       dukui-driver wait APP_ID [SECONDS]
       dukui-driver keys KEY...
       dukui-driver type TEXT
       dukui-driver pointer X Y
       dukui-driver click [left|right|middle]
       dukui-driver scroll up|down|left|right [CLICKS]
       dukui-driver tell NAME LINE";

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if matches!(words.first().map(String::as_str), Some("--help" | "-h")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let command = match Command::parse(&words) {
        Ok(command) => command,
        Err(why) => {
            eprintln!("dukui-driver: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let done = run(command, &mut stdout().lock());
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("dukui-driver: {why}");
            ExitCode::FAILURE
        }
    }
}
