// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! windowd: Dukovo's window server, and `desktop`, the command that
//! starts it (desktop(1), ADR 0712).
//!
//! Started as people start it, with a command or with nothing, the
//! program keeps a desktop's session (`keeper`, ADR 0847): it makes the
//! sockets, starts the person's command, and starts itself once more as
//! `windowd --serve`, the window server, which it starts again if that
//! one ends without the person having ended the desktop.
//!
//! The window server borrows the screens from consoled, asks inputd for
//! the keyboards and pointers, and shows the windows of the programs
//! that connect to the desktop's socket, which speak Wayland. A
//! window's pixels are drawn in a picture of the display layer's
//! (radix-display(2)) by pixman, on the processor.

#![forbid(unsafe_code)]

mod apps;
mod banners;
mod borrowed;
mod clients;
mod clipboard;
mod constraints;
mod curve;
mod desktop;
mod devices;
mod keeper;
mod keys;
mod link;
mod manager;
mod notices;
mod panel;
mod picker;
mod places;
mod pointer;
mod scene;
mod screens;
mod session;
mod settings;
mod shell;
mod shm;
mod socket;
mod stamps;
mod tearing;
mod titlebar;
mod windows;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd, RawFd};
use std::os::unix::net::UnixListener;
use std::process::ExitCode;

use display::Holder;
use sysapi::{fd, process, signal, time};

use borrowed::Borrowed;
use desktop::Desktop;
use devices::Devices;
use link::Card;
use notices::Notices;
use session::{AGAIN, END, Ended, RELOAD, Session};
use socket::Listening;

const USAGE: &str = "\
usage: desktop [COMMAND [ARGUMENT]...]
Shows the desktop on the screens, and in it the windows of COMMAND and
of the programs it starts. The desktop ends when COMMAND does, and with
Ctrl+Alt+Backspace. Ctrl+Alt+F1 to F12 show a console; the desktop's own
shows the desktop again.";

/// What the program was started to do.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// To keep a desktop that starts this command, if it names one.
    Desktop(Vec<OsString>),
    /// To serve a desktop that `desktop` keeps, with the descriptors of
    /// these numbers: its socket, the runners' socket, and the pipe to
    /// say on that it is up. `again` if it is not the desktop's first
    /// window server.
    Serve { handed: [RawFd; 3], again: bool },
    /// To say this and end.
    Say(String),
}

/// The numbers `--serve` was given: three, with commas between.
fn handed(numbers: &str) -> Option<[RawFd; 3]> {
    let mut numbers = numbers.split(',').map(str::parse);
    let handed = [numbers.next()?.ok()?, numbers.next()?.ok()?, numbers.next()?.ok()?];
    numbers.next().is_none().then_some(handed)
}

/// What `arguments`, the program's own without its name, ask for.
fn asked(arguments: impl IntoIterator<Item = OsString>) -> Result<Asked, String> {
    let mut arguments = arguments.into_iter().peekable();
    match arguments.peek().and_then(|first| first.to_str()) {
        Some("--help" | "-h") => return Ok(Asked::Say(USAGE.to_owned())),
        Some("--version") => {
            return Ok(Asked::Say(format!("desktop (Dukovo) {}", env!("CARGO_PKG_VERSION"))));
        }
        Some("--serve") => {
            let rest: Vec<OsString> = arguments.skip(1).collect();
            let rest: Vec<&str> = rest.iter().filter_map(|argument| argument.to_str()).collect();
            return match rest.as_slice() {
                [numbers] => handed(numbers).map(|handed| Asked::Serve { handed, again: false }),
                [numbers, "--again"] => {
                    handed(numbers).map(|handed| Asked::Serve { handed, again: true })
                }
                _ => None,
            }
            .ok_or_else(|| {
                format!("`--serve` is how `desktop` starts its window server\n{USAGE}")
            });
        }
        // A command may be named after `--`, as one that starts with a
        // dash is.
        Some("--") => drop(arguments.next()),
        Some(option) if option.starts_with('-') => {
            return Err(format!("unknown option `{option}`\n{USAGE}"));
        }
        _ => {}
    }
    Ok(Asked::Desktop(arguments.collect()))
}

/// Has the signals that end the window server, the one that has it
/// read its settings again, and the one that has it ask to be started
/// again wake the wait. Returns the read end of the pipe they wake it
/// through.
fn catch_signals() -> io::Result<File> {
    let (woken, wakes) = fd::pipe()?;
    fd::set_nonblocking(&woken, true)?;
    fd::set_nonblocking(&wakes, true)?;
    END.wake_through(wakes.try_clone()?)?;
    RELOAD.wake_through(wakes.try_clone()?)?;
    AGAIN.wake_through(wakes)?;
    for ends in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        signal::catch(ends, &END, libc::SA_RESTART)?;
    }
    signal::catch(libc::SIGUSR1, &RELOAD, libc::SA_RESTART)?;
    signal::catch(libc::SIGUSR2, &AGAIN, libc::SA_RESTART)?;
    Ok(File::from(woken))
}

/// Serves a desktop to the window server's end, with the descriptors
/// `desktop` handed down as the numbers `handed`. `again` if the
/// desktop had a window server before this one, whose session this one
/// puts back (ADR 0848).
fn serve(handed: [RawFd; 3], again: bool) -> Result<ExitCode, String> {
    let taken = |number: RawFd| {
        let why = |err| format!("`desktop` starts the window server: descriptor {number}: {err}");
        fd::handed_down(number).map_err(why)
    };
    let [listener, runners, says_up]: [OwnedFd; 3] =
        [taken(handed[0])?, taken(handed[1])?, taken(handed[2])?];
    let listening = Listening::new(UnixListener::from(listener), UnixListener::from(runners))
        .map_err(|err| format!("the socket for the programs: {err}"))?;
    let layout = keymap::chosen().unwrap_or_else(|why| {
        eprintln!("desktop: {why}; the keys type in English (US)");
        keymap::DEFAULT.to_owned()
    });
    let woken = catch_signals().map_err(|err| format!("the signals could not be caught: {err}"))?;
    let (borrowed, lent) = Borrowed::ask()?;
    let card = Card::new(lent).map_err(|err| format!("the display layer: {err}"))?;
    let devices = Devices::ask(card.as_fd()).map_err(|err| format!("inputd: {err}"))?;
    let mut desktop = Desktop::new(Holder::new(card), &layout).map_err(|err| err.to_string())?;
    if let Some(file) = places::personal() {
        desktop.keep_places(file, again.then(time::monotonic_ns));
    }
    let mut session = Session {
        desktop,
        devices,
        borrowed,
        listening,
        woken,
        inputd_there: true,
        personal: settings::personal(),
        notices: Notices::new(process::euid(), time::monotonic_ns()),
    };
    // The desktop is up: `desktop` starts the person's command in it.
    // A `desktop` that is gone is not there to be told.
    let _ = fd::write(&says_up, b"up\n");
    drop(says_up);
    let ended = session.run();
    session.end(ended.as_ref().ok().copied());
    ended.map(|ended| match ended {
        Ended::ByPerson => ExitCode::SUCCESS,
        Ended::ToStartAgain => ExitCode::from(keeper::AGAIN),
    })
}

fn main() -> ExitCode {
    let ran = asked(std::env::args_os().skip(1)).and_then(|asked| match asked {
        Asked::Desktop(command) => keeper::run(command),
        Asked::Serve { handed, again } => serve(handed, again),
        Asked::Say(text) => {
            println!("{text}");
            Ok(ExitCode::SUCCESS)
        }
    });
    ran.unwrap_or_else(|why| {
        eprintln!("desktop: {why}");
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod arguments {
    use super::*;

    fn asked_with(arguments: &[&str]) -> Result<Asked, String> {
        asked(arguments.iter().map(OsString::from))
    }

    #[test]
    fn a_command_is_every_argument_and_may_follow_two_dashes() {
        assert_eq!(asked_with(&[]), Ok(Asked::Desktop(vec![])));
        let command = |words: &[&str]| Asked::Desktop(words.iter().map(OsString::from).collect());
        assert_eq!(asked_with(&["sh", "-c", "exit 3"]), Ok(command(&["sh", "-c", "exit 3"])));
        assert_eq!(asked_with(&["--", "-odd", "--serve"]), Ok(command(&["-odd", "--serve"])));
        assert_eq!(asked_with(&["sh", "--help"]), Ok(command(&["sh", "--help"])));
        assert!(asked_with(&["--nothing"]).unwrap_err().starts_with("unknown option `--nothing`"));
        assert!(matches!(asked_with(&["--help"]), Ok(Asked::Say(text)) if text == USAGE));
        assert!(matches!(asked_with(&["--version"]), Ok(Asked::Say(text))
            if text.starts_with("desktop (Dukovo) ")));
    }

    #[test]
    fn the_window_server_is_started_with_three_numbers_and_perhaps_again() {
        let serve = |again| Ok(Asked::Serve { handed: [5, 6, 9], again });
        assert_eq!(asked_with(&["--serve", "5,6,9"]), serve(false));
        assert_eq!(asked_with(&["--serve", "5,6,9", "--again"]), serve(true));
        for wrong in [
            &["--serve"][..],
            &["--serve", "5,6"],
            &["--serve", "5,6,7,8"],
            &["--serve", "5,6,x"],
            &["--serve", "5,6,7", "--once"],
            &["--serve", "--again", "5,6,7"],
            &["--serve", "5,6,7", "--again", "sh"],
        ] {
            let why = asked_with(wrong).unwrap_err();
            assert!(why.starts_with("`--serve` is how `desktop` starts"), "{wrong:?}: {why}");
        }
    }
}
