// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test keys`: the program's part of the boot test of the
//! desktop's aids for the keyboard: sticky keys, mouse keys, and the
//! key that closes the notifications (desktop(1), KEYS; ADRs 0889 and
//! 0893).
//!
//! The program shows two windows and says each step. The host then
//! presses keys, one at a time and each let go before the next, and the
//! program waits for what the keys should do, as its windows hear it:
//!
//! | Step | The host then | The program waits until |
//! |---|---|---|
//! | `two` | presses Shift five times, then Alt, then Tab | the first window is the one worked in: Alt held for Tab |
//! | `stuck` | presses Shift five times, then Alt, then Tab | the first window hears Tab, and is still the one worked in |
//! | `unstuck` | puts the pointer on the first window | the window hears where |
//! | `pointed` | presses Alt+Left Shift+Num Lock, and 6 of the number pad three times | the pointer is three pixels to the right |
//! | `moved` | presses 5 of the pad | the left button went down and up |
//! | `pressed` | presses Minus of the pad, then 5 | the right button went down and up |
//! | `right` | presses Alt+Left Shift+Num Lock, then 6 of the pad | the window hears the pad's 6 as a key |
//! | `walked` | presses Super+Shift+N, compares the screen, and presses the space bar | the space bar |
//! | `noticed` | waits for the notification, presses Super+Shift+N, compares the screen, and presses the space bar | the space bar |
//!
//! Before `two` the program has the keys repeat only after two seconds,
//! so that a key the host presses is a tap to mouse keys however slowly
//! the machine runs. At `walked` the desktop's own notices show, which
//! said that sticky keys and mouse keys went on and off: the key closes
//! all of them at once, and the host compares the screen with what the
//! program says, which is the screen without them. Before `noticed` the
//! program sends a notification that stays until it is closed, the only
//! one then, and the host compares again once the key has closed it.

use std::process::Command;

use window_test::{Client, Heard, Outcome};

use crate::windows::{Desk, FIRST, SECOND, settle_and_hear};
use crate::{BTN_LEFT, ensure};

/// The Linux codes of Tab, of the number pad's 6 and of the right
/// button (input(2)).
const KEY_TAB: u32 = 15;
const KEY_KP6: u32 = 77;
const BTN_RIGHT: u32 = 0x111;

/// The settings the program writes, and the keys' repeat they have:
/// after two seconds, the longest the settings take.
const SETTINGS: &str = "{\"keyboard\": {\"repeat_delay_ms\": 2000, \"repeat_rate\": 14}}\n";
const REPEAT: (i32, i32) = (2000, 14);

/// How many times the host presses the pad's 6, each a pixel.
const TAPS: f64 = 3.0;

/// How near the pointer is to a place it is told at: a window is told
/// places in 256ths of a pixel.
const NEAR: f64 = 0.02;

/// The command that sends a notification that stays until it is
/// closed.
const NOTIFY: [&str; 5] = [
    "/system/commands/notify-send",
    "-t",
    "0",
    "The keys were walked",
    "Super+Shift+N closes this.",
];

/// Waits until a window hears the pointer at a place `there` holds
/// for, and gives the place. `what` names what is waited for.
fn pointer(desk: &mut Desk, what: &str, there: impl Fn((f64, f64)) -> bool) -> Outcome<(f64, f64)> {
    let mut at = (0.0, 0.0);
    desk.listen(what, |heard| match *heard {
        Heard::Enter(x, y) | Heard::Motion(x, y) if there((x, y)) => {
            at = (x, y);
            true
        }
        _ => false,
    })?;
    Ok(at)
}

/// Waits until a window hears the button `code` go down and then up.
fn pressed(desk: &mut Desk, what: &str, code: u32) -> Outcome {
    for pressed in [true, false] {
        let button = Heard::Button { code, pressed };
        desk.listen(what, |heard| *heard == button)?;
    }
    Ok(())
}

/// Goes through the steps.
pub fn run() -> Outcome {
    let screens = Client::of_environment()?.screens();
    let [screen] = &screens[..] else {
        return Err(format!("the steps are for one screen, and the desktop has {screens:?}"));
    };
    let mut desk = Desk::on(vec![screen.clone()]);
    desk.open(0, FIRST)?;
    settle_and_hear(&mut desk.front().client, SETTINGS, REPEAT)?;
    desk.open(1, SECOND)?;
    desk.panes[0].await_active(false)?;
    desk.at_step("two")?;

    // Sticky keys on: Alt held for Tab, which goes to the window used
    // before. The first is in front again.
    desk.listen_until("the first window's turn", |desk| desk.panes[0].active)?;
    desk.panes[1].await_active(false)?;
    desk.panes.swap(0, 1);
    desk.at_step("stuck")?;

    // Sticky keys off: Tab is a key of the program's, and no window's
    // turn changes.
    let tab = Heard::Key { code: KEY_TAB, pressed: true };
    desk.listen("Tab as a key of the program's", |heard| *heard == tab)?;
    ensure(desk.front().active && !desk.panes[0].active, || {
        "Tab changed the window worked in with sticky keys off".to_owned()
    })?;
    desk.at_step("unstuck")?;

    // Mouse keys: the pad moves the pointer a pixel a tap, and presses
    // the button that is chosen.
    let at = pointer(&mut desk, "the pointer on the first window", |_| true)?;
    desk.at_step("pointed")?;
    let moved = |(x, y): (f64, f64)| (x - at.0 - TAPS).abs() < NEAR && (y - at.1).abs() < NEAR;
    pointer(&mut desk, "the pointer three pixels to the right", moved)?;
    desk.at_step("moved")?;
    pressed(&mut desk, "the left button from the pad's 5", BTN_LEFT)?;
    desk.at_step("pressed")?;
    pressed(&mut desk, "the right button from the pad's 5", BTN_RIGHT)?;
    desk.at_step("right")?;

    // Mouse keys off: the pad's keys are the program's again.
    let six = Heard::Key { code: KEY_KP6, pressed: true };
    desk.listen("the pad's 6 as a key of the program's", |heard| *heard == six)?;
    // The desktop's notices of the keys above, which the host's key
    // closes together.
    desk.step("walked")?;

    // A notification that stays, which the host's key closes.
    let [command, arguments @ ..] = NOTIFY;
    let sent = Command::new(command).args(arguments).status();
    let sent = sent.map_err(|err| format!("{command}: {err}"))?;
    ensure(sent.success(), || format!("{}: {sent}", NOTIFY.join(" ")))?;
    desk.step("noticed")
}
