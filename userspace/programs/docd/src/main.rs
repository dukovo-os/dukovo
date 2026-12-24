// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd as a program (docd(8)): authd(8) starts it as the person whose
//! files it serves. What the service does is the library's.

#![forbid(unsafe_code)]

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use docd::authd::Authd;
use docd::looks::Looks;
use docd::looks::kept::{self, Kept};
use docd::outside::{Given, Outside};
use docd::process::file_job;
use docd::report::{report, report_faults};
use docd::trash::Trash;
use file_inside::Workers;
use file_work::plan::Person;
use settings_file::files;
use sysapi::{lineage, net};

const USAGE: &str = "usage: docd";

/// Where docd keeps what it writes down, in the person's home.
const STATE: &str = ".local/state/files";

/// What timed(8) says of the clock.
const CLOCK: &str = "/system/live/timed/status";

fn given() -> io::Result<Given> {
    let uid = sysapi::process::uid();
    let user = sysapi::users::user_by_id(uid)?.ok_or_else(|| io::Error::other("no account"))?;
    let home = PathBuf::from(&user.home);
    let state = home.join(STATE);
    let home_text = home.to_str().ok_or_else(|| io::Error::other("the home is no text"))?;
    let person = Person { uid, home: home_text.to_owned() };
    let settings = (files::SYSTEM.into(), home.join(files::PERSONAL));
    let trash = Trash {
        person: person.clone(),
        known: state.join("trash.json"),
        settings: settings.clone(),
        clock: CLOCK.into(),
        turn: Arc::default(),
    };
    Ok(Given {
        person,
        state,
        trash,
        authd: Authd::at(Path::new(accounts::SOCKET)),
        start: Box::new(file_job),
        looks: Looks::new(Workers::new(), Kept::new(kept::folder(uid)), settings),
        peer: |stream| {
            let process = u32::try_from(lineage::peer(stream)?).unwrap_or_default();
            Ok((process, net::peer_user(stream)?))
        },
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
    match given().and_then(Outside::new).and_then(Outside::serve) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            report(&why.to_string());
            ExitCode::FAILURE
        }
    }
}
