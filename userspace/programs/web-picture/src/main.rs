// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! web-picture as a program (web-picture(8)): the address of one picture
//! comes on standard input and the picture goes to standard output. It takes
//! no arguments, reads no environment of its own and opens no file.

#![forbid(unsafe_code)]

use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    match web_picture::answer(io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("web-picture: {why}: an app's DukUI starts it, with pipes");
            ExitCode::FAILURE
        }
    }
}
