// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `display-test`: the display layer (radix-display(2)) on real cards,
//! and the input that follows it (radix-input(2)), for the display and
//! input boot tests.
//!
//! ```text
//! display-test virtio | beat | handover | recall | panic | input SERIAL | cost
//! display-test own-login | new-login | signal-login | peer-listen PATH | peer-connect PATH
//! display-test backlight NAME LEVEL | video-keys SECONDS
//! ```
//!
//! Each word of the first line but the last is one test, which a boot
//! test starts on a machine made for it:
//!
//! - `virtio`: a virtio graphics card of four screens, whose monitors
//!   the host plugs in, resizes and pulls out ([`virtio`]).
//! - `beat`: the beat of each card's pipe, and when a change shows
//!   ([`beat`]).
//! - `handover`: the screens borrowed from consoled, lent on, given back
//!   and left behind by a program that ends ([`handover`]).
//! - `recall`: the front taken back from a borrower with RECALL, and what
//!   the layer refuses ([`recall`]), for `login-sessions`.
//! - `panic`: a kernel panic while a program has the screens
//!   ([`panic`]).
//! - `input`: who hears a key: the holder in front, a holder behind it,
//!   nobody's reader, and what inputd(8) hands out ([`input`]). The
//!   input boot tests tell it what to do on the serial port it is
//!   given, as `display-test input /devices/ttyS1`.
//!
//! The words of the second line are for the boot test `login-sessions`:
//! a process's own login session, the refusal of `new_login`,
//! `start_beside` and `signal_login` to a program that is not authd, and a
//! socket's peer's login session ([`peer`]).
//!
//! `backlight NAME LEVEL` sets a backlight with BACKLIGHT_SET, and
//! `video-keys SECONDS` says the brightness keys of the firmware's video
//! bus, for the boot test `acpi-power` ([`backlight`]).
//!
//! `cost` is for `ob bench`: it prints what a change, a check and a
//! pointer's move cost on each card ([`cost`]), and waits for no key.
//!
//! The program draws test patterns and says in the log what each screen
//! shows (the `display-pattern` library); at each step it waits for a key,
//! which the host presses once it has compared a picture of every
//! screen with what was said. It ends with `display-test: passed` and
//! status 0, or with `display-test: FAILED:` and why, and status 1.

#![forbid(unsafe_code)]

mod backlight;
mod beat;
mod cost;
mod handover;
mod input;
mod panic;
mod peer;
mod recall;
mod rig;
mod stage;
mod virtio;

use std::process::ExitCode;

use display_pattern::said::Said;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let outcome = match words[..] {
        ["virtio"] => virtio::run(),
        ["beat"] => beat::run(),
        ["handover"] => handover::run(),
        ["borrow", seed] => handover::borrow(seed),
        ["recall"] => recall::run(),
        ["peer-listen", path] => peer::listen(path),
        ["peer-connect", path] => peer::connect(path),
        ["own-login"] => peer::own_login(),
        ["new-login"] => peer::new_login(),
        ["signal-login"] => peer::signal_login(),
        ["panic"] => panic::run(),
        ["input", line] => input::run(line),
        ["cost"] => cost::run(),
        ["backlight", name, level] => backlight::run(name, level),
        ["video-keys", seconds] => backlight::video_keys(seconds),
        _ => Err("usage: display-test virtio | beat | handover | recall | panic | input SERIAL | \
                 cost | own-login | new-login | signal-login | peer-listen PATH | \
                 peer-connect PATH | backlight NAME LEVEL | video-keys SECONDS"
            .into()),
    };
    match outcome {
        Ok(()) => {
            rig::say(&Said::Passed);
            ExitCode::SUCCESS
        }
        Err(why) => {
            rig::say(&Said::Failed(why));
            ExitCode::FAILURE
        }
    }
}
