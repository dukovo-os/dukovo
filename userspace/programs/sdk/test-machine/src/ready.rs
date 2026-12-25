// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `machine-ready`: waits until everything a developer uses on the machine
//! is up, so that a snapshot taken after it holds a machine that needs no
//! more time.

use std::fs;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::unix::net::UnixStream;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::{DEVELOPER, patience};

/// How long everything has to come up, or longer where the start so far
/// took long ([`patience`]).
const LIMIT: Duration = Duration::from_secs(120);

/// The time between two looks.
const PAUSE: Duration = Duration::from_millis(200);

/// How long sshd(8) has to take a connection from its own machine.
const CONNECT: Duration = Duration::from_secs(2);

/// What the display shows (radix-sysfs(5)): the program that draws the
/// front is its first line.
const DISPLAY: &str = "/kernel/class/display/state";

/// The sockets of the services that apps are installed and permissions are
/// asked through.
const SERVICES: [(&str, &str); 2] =
    [("authd", accounts::SOCKET), ("bundled", "/system/live/bundled/socket")];

/// Waits until authd, bundled and sshd answer and the desktop of whoever
/// runs this, `developer`, has drawn its first picture.
///
/// # Errors
///
/// What was missing last, if it is not all there in time.
pub fn wait_for_all() -> Result<(), String> {
    wait(patience::at_least(LIMIT), || {
        for (name, socket) in SERVICES {
            UnixStream::connect(socket).map_err(|err| format!("{name} does not answer: {err}"))?;
        }
        let sshd = SocketAddr::from((Ipv4Addr::LOCALHOST, 22));
        TcpStream::connect_timeout(&sshd, CONNECT)
            .map_err(|err| format!("sshd does not answer: {err}"))?;
        let state = fs::read_to_string(DISPLAY).map_err(|err| format!("{DISPLAY}: {err}"))?;
        desktop_shows(&state, sysapi::process::uid(), |process| {
            let status = fs::read_to_string(format!("/processes/{process}/status")).ok()?;
            user_in(&status)
        })
    })
}

/// Asks `missing` what is not there yet, again and again, until it says
/// nothing or `limit` has passed.
fn wait(limit: Duration, missing: impl Fn() -> Result<(), String>) -> Result<(), String> {
    let until = Instant::now() + limit;
    loop {
        let Err(why) = missing() else { return Ok(()) };
        if Instant::now() >= until {
            return Err(format!("not ready after {} s: {why}", limit.as_secs()));
        }
        sleep(PAUSE);
    }
}

/// Whether `state`, the display's, says that a program of the user `uid`
/// drew what is in front. `user_of` tells whose a process is. The sign-in
/// screen is another user's, and a session that has drawn nothing yet has a
/// holder in front and no process.
fn desktop_shows(
    state: &str,
    uid: u32,
    user_of: impl Fn(u32) -> Option<u32>,
) -> Result<(), String> {
    let front = state.lines().next().unwrap_or_default();
    let process = front.strip_prefix("front process ").and_then(|number| number.parse().ok());
    if process.and_then(user_of) == Some(uid) {
        return Ok(());
    }
    // The line is the kernel's, a few words.
    Err(format!("the desktop of {DEVELOPER} has drawn nothing yet (the display says `{front}`)"))
}

/// The user in `status`, a process's as the kernel tells it.
fn user_in(status: &str) -> Option<u32> {
    status.lines().find_map(|line| line.strip_prefix("user: "))?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn the_desktop_shows_once_its_own_program_drew_the_front() {
        // Process 41 is the sign-in's, 77 the person's.
        let user_of = |process| match process {
            41 => Some(101),
            77 => Some(1000),
            _ => None,
        };
        let shows = |state| desktop_shows(state, 1000, user_of);
        assert_eq!(shows("front process 77\nscreen 0 1600x1000\n"), Ok(()));
        for state in
            ["front process 41\n", "front holder\n", "front process 9\n", "front none\n", ""]
        {
            let why = shows(state).unwrap_err();
            assert!(why.starts_with("the desktop of developer has drawn nothing yet"), "{why}");
        }
    }

    #[test]
    fn a_process_is_its_users() {
        assert_eq!(user_in("name: windowd\nparent: 5\nuser: 1000\nlogin: 2 screen\n"), Some(1000));
        assert_eq!(user_in("name: windowd\n"), None);
    }

    #[test]
    fn waiting_ends_when_nothing_is_missing() {
        let looks = Cell::new(0);
        let missing = || {
            looks.set(looks.get() + 1);
            if looks.get() < 3 { Err("sshd".to_string()) } else { Ok(()) }
        };
        assert_eq!(wait(Duration::from_secs(60), missing), Ok(()));
        assert_eq!(looks.get(), 3);
    }

    #[test]
    fn waiting_past_the_limit_says_what_was_missing() {
        let missing = || Err("sshd does not answer".to_string());
        assert_eq!(
            wait(Duration::ZERO, missing),
            Err("not ready after 0 s: sshd does not answer".into())
        );
    }
}
