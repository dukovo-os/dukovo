// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! code-parser as a program (code-parser(8)): coded(8) starts it for an app,
//! with one end of a socket as its standard input, and the app has the
//! other.
//!
//! What it must not be able to do later it gives up first ([`shut_in`]):
//! every capability but the socket is gone before the first byte of a text
//! comes. The boot test `code-service` has it look for a file and a network.

#![forbid(unsafe_code)]

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;

use code_parser::serve::serve;
use sysapi::process::set_limit;
use sysapi::walls;

/// The way to the app, once this process can reach nothing but it.
fn shut_in() -> io::Result<UnixStream> {
    let stream = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    // A file or a terminal is none.
    stream.peer_addr()?;
    // A crash writes down no memory: the texts are in it.
    set_limit(libc::RLIMIT_CORE as _, 0, 0)?;
    walls::keep_only(&[stream.as_fd()])?;
    Ok(stream)
}

fn main() -> ExitCode {
    let stream = match shut_in() {
        Ok(stream) => stream,
        Err(why) => {
            eprintln!("code-parser: {why}: coded starts it, with a socket");
            return ExitCode::from(2);
        }
    };
    // Nobody hears what a panic says. The app notices that the socket is
    // closed, however this process ends, and asks for another.
    panic::set_hook(Box::new(|_| {}));
    let _ = panic::catch_unwind(AssertUnwindSafe(|| serve(&stream)));
    walls::end()
}
