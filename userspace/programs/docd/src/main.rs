// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd as a program (docd(8)): authd(8) starts it as the person whose
//! files it serves. What the service does is the library's.

#![forbid(unsafe_code)]

use std::io;
use std::path::Path;
use std::process::ExitCode;

use docd::outside::{Given, Outside};
use docd::report::{report, report_faults};
use file_work::plan::Person;
use sysapi::process;

const USAGE: &str = "usage: docd";

/// The most files docd has open: those that apps have open under
/// `/documents` are its own.
const OPEN_MAX: u64 = 65_536;

/// Has the system let docd open as many files as it may.
fn open_many() -> io::Result<()> {
    let files = libc::RLIMIT_NOFILE as libc::c_int;
    let (soft, hard) = process::limit(files)?;
    process::set_limit(files, soft.max(hard.min(OPEN_MAX)), hard)
}

fn given() -> io::Result<Given> {
    let uid = process::uid();
    let user = sysapi::users::user_by_id(uid)?.ok_or_else(|| io::Error::other("no account"))?;
    let home = user.home.into_os_string().into_string();
    let home = home.map_err(|_| io::Error::other("the home is no text"))?;
    Ok(Given::of(Person { uid, home }, Path::new(accounts::SOCKET)))
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("--version") => {
            println!("docd {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(_) => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    report_faults();
    if let Err(why) = open_many() {
        report(&format!("few files can be open at once: {why}"));
    }
    match given().and_then(Outside::new).and_then(Outside::serve) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            report(&why.to_string());
            ExitCode::FAILURE
        }
    }
}
