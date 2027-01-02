// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! web-picture as a program (web-picture(8)): the address of one picture
//! comes on standard input and the picture goes to standard output. It takes
//! no arguments and reads no environment of its own. It reads the trusted
//! certificates and the resolver's address, and then lets go of all but the
//! internet, before the first byte that somebody else wrote.

#![forbid(unsafe_code)]

use std::io;
use std::os::fd::AsFd as _;
use std::process::ExitCode;

use sysapi::walls;
use web_picture::Web;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("web-picture: {why}: an app's DukUI starts it, with pipes");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let web = Web::of_system();
    let (from, to, said) = (io::stdin(), io::stdout(), io::stderr());
    walls::keep_internet(&[from.as_fd(), to.as_fd(), said.as_fd()])?;
    web.answer(from.lock(), to.lock())
}
