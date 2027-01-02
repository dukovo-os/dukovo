// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! actionsd as a program (actionsd(8)): the four descriptors windowd(1)
//! starts it with, and what it reads once of the system. What the service
//! does is the library's.

#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::{OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::ExitCode;

use actionsd::broker::{Broker, Here};
use actionsd::catalog;
use actionsd::desktop::Desktop;
use actionsd::outside::{Given, Kernel, Outside, Stopped, now};
use actionsd::report::{report, report_faults};
use actionsd::store::Store;
use sysapi::dir::Dir;
use sysapi::lineage::{self, FileId};
use sysapi::signal;

const USAGE: &str = "usage: actionsd CLIENTS,STORE,APPS,DESKTOP";

/// The command every client runs, and the shell that vouches for what the
/// person types. A connection from any other file is nobody's. The command
/// that runs apps asks through the first for runs that reach an app's data.
const ACTIONS: &str = "/system/commands/actions";
const BUNDLE: &str = "/system/commands/bundle";
const SHELL: &str = "/system/commands/nukesh";

/// Settings, which shows the person what clients may do and did, and the
/// service that starts it.
const SETTINGS: &str = "/system/commands/settings";
const AUTHD: &str = "/system/commands/authd";

/// The commands an administrator can also set.
const MANAGED: &str = "/system/resources/actions/managed";

/// The queries of the system's apps that are relaxed for one conversation
/// alone, in the same form.
const IN_CONVERSATION: &str = "/system/resources/actions/in-conversation";

/// The system's terminal, as cards name it.
const TERMINAL: (&str, &str) = ("org.dukovo.terminal", "Terminal");

/// The numbers of the four descriptors: the socket clients connect to, the
/// folder of the person's store, the connection to bundled(8) and the one
/// to the desktop.
///
/// # Errors
///
/// What is wrong with the command line.
fn descriptors(words: &[String]) -> Result<[RawFd; 4], String> {
    let [word] = words else {
        return Err("the desktop starts it, with its connections".into());
    };
    let numbers: Result<Vec<RawFd>, _> = word.split(',').map(str::parse).collect();
    let numbers = numbers.map_err(|_| format!("{word:?} is no list of descriptors"))?;
    numbers.try_into().map_err(|_| "it takes four descriptors".into())
}

/// The commands of the list `text`, one a line: an app's ID, a space and
/// the action's ID.
fn listed(text: &str) -> Vec<(String, String)> {
    let lines = text.lines().map(str::trim).filter(|line| !line.starts_with('#'));
    let entries = lines.filter_map(|line| line.split_once(' '));
    entries.map(|(app, action)| (app.into(), action.trim().into())).collect()
}

fn file(path: &str) -> io::Result<FileId> {
    let metadata = fs::metadata(path);
    metadata.map(|metadata| FileId::of(&metadata)).map_err(|why| named(path, &why))
}

/// The error `why`, with what it is about.
fn named(what: &str, why: &io::Error) -> io::Error {
    io::Error::new(why.kind(), format!("{what}: {why}"))
}

/// What the service is told once of the system and the account.
fn here() -> io::Result<Here> {
    let account = sysapi::process::uid();
    let user = sysapi::users::user_by_id(account)?;
    let name = user.map(|user| user.name);
    let list = |path| fs::read_to_string(path).map_err(|why| named(path, &why));
    let (id, terminal) = TERMINAL;
    Ok(Here {
        account,
        account_name: name.unwrap_or_else(|| account.to_string()),
        actions: file(ACTIONS)?,
        bundle: file(BUNDLE)?,
        shell: file(SHELL)?,
        settings: file(SETTINGS).ok(),
        authd: file(AUTHD).ok(),
        terminal: consent::App { id: id.into(), name: terminal.into() },
        managed: listed(&list(MANAGED)?),
        in_conversation: listed(&list(IN_CONVERSATION)?),
        run: sysapi::random::bytes()?,
    })
}

/// Has the service outlive the signal by which a sign-out asks every
/// program of the session to end: it ends a moment later, with its
/// connection to the desktop, and keeps what changed first.
fn outlives_sign_out() -> io::Result<()> {
    signal::ignore(libc::SIGHUP)
}

/// Serves, until what it needs is gone.
fn serve(numbers: [RawFd; 4], languages: &OsStr) -> Result<Infallible, Stopped> {
    let said = |why: io::Error| why.to_string();
    outlives_sign_out().map_err(said)?;
    let mut given: Vec<OwnedFd> = Vec::new();
    for number in numbers {
        let one = sysapi::fd::handed_down(number)
            .map_err(|why| format!("descriptor {number} was not handed down: {why}"))?;
        given.push(one);
    }
    let [clients, store, bundled, desktop] =
        given.try_into().map_err(|_| "it takes four descriptors".to_owned())?;
    let clients = UnixListener::from(clients);
    // From here on this process pays for what the kernel notes of each
    // client, and not whoever made the socket.
    lineage::keep(&clients).map_err(said)?;
    let store = Store::new(Dir::from(store));
    let reads = Box::new(catalog::read_file);
    let broker = Broker::open(here().map_err(said)?, store, reads, now())
        .map_err(|why| format!("the log of what clients did does not open: {why}"))?;
    let given = Given {
        clients,
        bundled: UnixStream::from(bundled),
        desktop: Desktop::new(UnixStream::from(desktop))?,
        languages: catalog::languages(&languages.to_string_lossy()),
    };
    Outside::new(broker, given, Kernel::HERE).map_err(said)?.serve()
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.first().map(String::as_str) {
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("--version") => {
            println!("actionsd {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let numbers = match descriptors(&words) {
        Ok(numbers) => numbers,
        Err(why) => {
            eprintln!("actionsd: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    report_faults();
    match serve(numbers, &std::env::var_os("LANGUAGE").unwrap_or_default()) {
        Err(Stopped::Desktop) => ExitCode::SUCCESS,
        Err(Stopped::Failed(why)) => {
            report(&why);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_the_numbers_of_four_descriptors() {
        let read = |words: &[&str]| {
            descriptors(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(read(&["5,6,7,8"]), Ok([5, 6, 7, 8]));
        for wrong in [&[][..], &["5,6,7"], &["5,6,7,8,9"], &["5,6,7,x"], &["5", "6", "7", "8"]] {
            assert!(read(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_sign_out_s_signal_ends_nothing() {
        outlives_sign_out().unwrap();
        let does = signal::disposition(libc::SIGHUP).unwrap();
        assert_eq!(does, signal::Disposition::Ignored);
    }

    #[test]
    fn a_list_names_an_app_and_a_command_a_line() {
        let list = "# A note.\n\norg.dukovo.settings display.set-scale\n  org.dukovo.files a.b \n";
        let named = [("org.dukovo.settings", "display.set-scale"), ("org.dukovo.files", "a.b")];
        assert_eq!(listed(list), named.map(|(app, id)| (app.to_owned(), id.to_owned())));
        // The list that ships holds only notes.
        assert_eq!(listed(include_str!("../../../actions/managed")), []);
        let briefly = listed(include_str!("../../../actions/in-conversation"));
        assert_eq!(briefly, [("org.dukovo.desktop".into(), "desktop.notifications".into())]);
    }
}
