// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! keysd(8): speaks to the security keys and smart cards that are plugged
//! in, for the programs that ask it on its socket (ADR 0989).
//!
//! It has a thread for each device (`daemon::worker`), for each connection
//! (`daemon::connection`), one that waits for devices to come and go and
//! one that waits for another person to come to the screen. All of them wait
//! for as long as nothing happens. What was asked and how it ended is in the
//! log, as `keysd: user 1000, process 712: unlock on card0: pin-wrong`.
//! The boot test `security-keys` covers it.

#![forbid(unsafe_code)]

mod daemon;

use std::io;
use std::os::fd::AsFd as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;

use sysapi::at_screen::AtScreen;
use sysapi::device_changes::DeviceChanges;
use sysapi::lineage;
use sysapi::poll::{PollFd, poll};
use sysapi::signal::{self, Caught};
use sysapi::wake::Wake;

use daemon::bus::Usb;
use daemon::connection::Times;
use daemon::people::{Present, Who};
use daemon::server::Server;
use daemon::worker::Around;
use keysd::protocol::SOCKET;

const USAGE: &str = "usage: keysd";
const HELP: &str = "Speaks to the security keys and smart cards that are plugged in, for the
programs that use them. Spark runs it as the keysd service: see keysd(8).
What a person does with a key or card is security-key(1).";

static STOP: Caught = Caught::new();

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => match serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("keysd: {why}");
                ExitCode::FAILURE
            }
        },
        ["--help" | "-h"] => {
            println!("{USAGE}\n\n{HELP}");
            ExitCode::SUCCESS
        }
        ["--version"] => {
            println!("keysd {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The socket at `path`, to which everybody may connect.
fn listen(path: &str) -> io::Result<UnixListener> {
    if let Some(folder) = Path::new(path).parent() {
        std::fs::create_dir_all(folder)?;
    }
    // One that an earlier keysd left, if there is one.
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    lineage::keep(&listener)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Keeps `server`'s devices those that are plugged in.
fn follow_devices(server: &Server, mut changes: DeviceChanges) {
    loop {
        changes.wait(None, None);
        changes.note();
        server.look();
    }
}

/// Tells `server` whenever another person is at the screen, or nobody.
fn follow_people(server: &Server, present: &Present, mut at_screen: AtScreen) {
    loop {
        present.front(at_screen.read());
        server.people_changed();
        // Without sessiond's folder nobody is ever there.
        let Some(changes) = at_screen.changes() else { return };
        // A wait that a signal ended looks once more.
        let _ = poll(&mut [PollFd::new(changes, libc::POLLIN)], None);
    }
}

/// Serves until it is told to stop. An error says what could not be done,
/// and on what.
fn serve() -> Result<(), String> {
    let failed = |what: &str, err: io::Error| format!("{what}: {err}");
    // A program that goes away must not end keysd: the write to it fails
    // instead.
    signal::ignore(libc::SIGPIPE).map_err(|err| failed("SIGPIPE", err))?;
    let wake = Wake::on_each(&[&STOP]).map_err(|err| failed("cannot wait for signals", err))?;
    signal::catch(libc::SIGTERM, &STOP, 0).map_err(|err| failed("SIGTERM", err))?;

    let present = Arc::new(Present::default());
    let mut at_screen = AtScreen::open(|line| eprintln!("keysd: {line}"));
    present.front(at_screen.read());
    let server =
        Server::new(Around { bus: Arc::new(Usb), people: present.clone() }, Times::default());
    let mut changes = DeviceChanges::open(|line| eprintln!("keysd: {line}"));
    changes.note();
    server.look();
    let listener = listen(SOCKET).map_err(|err| failed(SOCKET, err))?;
    let started = |err: io::Error| failed("cannot start a thread", err);
    let served = Arc::clone(&server);
    thread::Builder::new()
        .name("devices".into())
        .spawn(move || follow_devices(&served, changes))
        .map_err(started)?;
    let served = Arc::clone(&server);
    thread::Builder::new()
        .name("people".into())
        .spawn(move || follow_people(&served, &present, at_screen))
        .map_err(started)?;
    println!("keysd: ready");
    loop {
        let mut fds =
            [PollFd::new(listener.as_fd(), libc::POLLIN), PollFd::new(wake.fd(), libc::POLLIN)];
        let polled = poll(&mut fds, None);
        wake.after(&polled, fds[1].revents());
        if STOP.take() {
            server.stop();
            return Ok(());
        }
        match listener.accept() {
            Ok((stream, _)) => match Who::of(&stream) {
                Ok(who) => server.take(stream, who),
                Err(err) => eprintln!("keysd: a program that the kernel does not know: {err}"),
            },
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                        | io::ErrorKind::ConnectionAborted
                ) => {}
            Err(err) => return Err(failed(SOCKET, err)),
        }
    }
}
