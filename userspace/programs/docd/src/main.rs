// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd as a program (docd(8)): authd(8) starts it as the person whose
//! files it serves. What the service does is the library's.

#![forbid(unsafe_code)]

use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use docd::authd::Authd;
use docd::bundled::Bundled;
use docd::outside::{Apps, Given, Outside};
use docd::process::file_job;
use docd::report::{report, report_faults};
use docd::trash::Trash;
use file_work::plan::Person;
use settings_file::{desktop, files};
use sysapi::{lineage, net, process};

const USAGE: &str = "usage: docd";

/// Where docd keeps what it writes down, in the person's home.
const STATE: &str = ".local/state/files";

/// What timed(8) says of the clock.
const CLOCK: &str = "/system/live/timed/status";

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
    let home = PathBuf::from(&user.home);
    let state = home.join(STATE);
    let home_text = home.to_str().ok_or_else(|| io::Error::other("the home is no text"))?;
    let person = Person { uid, home: home_text.to_owned() };
    let trash = Trash {
        person: person.clone(),
        known: state.join("trash.json"),
        settings: (files::SYSTEM.into(), home.join(files::PERSONAL)),
        clock: CLOCK.into(),
        turn: Arc::default(),
    };
    let authd = Authd::at(Path::new(accounts::SOCKET));
    let bundled = Arc::new(Bundled::of(authd.clone()));
    let knows = bundled.clone();
    let name = move |stream: &UnixStream| {
        let lineage = lineage::of(stream)?;
        let numbers: Vec<u64> = lineage.processes.iter().map(|process| process.number).collect();
        knows.app_of(&numbers)
    };
    Ok(Given {
        person,
        state,
        trash,
        authd,
        start: Box::new(file_job),
        peer: |stream| {
            let process = u32::try_from(lineage::peer(stream)?).unwrap_or_default();
            Ok((process, net::peer_user(stream)?))
        },
        apps: Apps { keep: lineage::keep, name: Box::new(name) },
        bundled,
        desktop: (desktop::SYSTEM.into(), home.join(desktop::PERSONAL)),
    })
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
