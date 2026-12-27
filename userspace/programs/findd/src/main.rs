// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! findd as a program (findd(8)): docd(8) starts it as the person whose
//! files it finds. What the service does is the library's.

#![forbid(unsafe_code)]

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::sync::Arc;

use findd::inside::Every;
use findd::keeper::Times;
use findd::power::Places;
use findd::recent::recent;
use findd::report::{report, report_faults};
use findd::service::{Given, place, serve, socket};
use findd::shared::Shared;
use settings_file::files;

const USAGE: &str = "usage: findd";

fn find() -> io::Result<()> {
    let starter = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let socket = socket(&starter)?;
    let uid = sysapi::process::uid();
    let user = sysapi::users::user_by_id(uid)?.ok_or_else(|| io::Error::other("no account"))?;
    let home = user.home.to_str().ok_or_else(|| io::Error::other("the home is no text"))?;
    let given = Given {
        uid,
        home: home.to_owned(),
        settings: (files::SYSTEM.into(), user.home.join(files::PERSONAL)),
        power: Places::default(),
        times: Times::default(),
    };
    let docd = file_work::allow::socket(uid);
    let recent = Box::new(move || recent(&docd));
    let shared = Shared::new(place(uid), given.rules(), Box::new(Every::default()), recent);
    serve(&socket, &starter, &given, &Arc::new(shared))
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("--version") => {
            println!("findd {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(_) => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    report_faults();
    match find() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            report(&why.to_string());
            ExitCode::FAILURE
        }
    }
}
