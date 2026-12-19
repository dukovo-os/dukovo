// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules for the keys a command asks for that `#[derive(Commands)]`
//! and the commands folder's check both apply (sections 9.9 and 16.8 of
//! the design): a global shortcut's one chord and its modifier, and the
//! names of a game controller's buttons. `dukui-macros` and `dukui` both
//! compile this one file (`#[path]`), as they do `interface/shortcut.rs`,
//! so the compiler and the check refuse the same things in the same
//! words. The including module has the shortcut reader as `super::shortcut`.

use super::shortcut::{Shortcut, parse_sequence};

/// Reads `written` as a global shortcut: one chord that holds Ctrl, Alt
/// or Super.
///
/// # Errors
///
/// Why `written` cannot be a global shortcut, in words for the app's
/// author.
pub(crate) fn global_shortcut(written: &str) -> Result<Shortcut, String> {
    let chords = parse_sequence(written)?;
    let [chord] = chords[..] else {
        return Err(format!(
            "Global shortcut `{written}` is a sequence of two chords. A global shortcut is one \
             chord, since windowd keeps its keys and waits for no second one."
        ));
    };
    let held = chord.modifiers;
    if !(held.control || held.alt || held.logo) {
        return Err(format!(
            "Global shortcut `{written}` holds none of Ctrl, Alt or Super. A key with no \
             modifier would be taken from every app, so add one."
        ));
    }
    Ok(chord)
}

/// The buttons of the standard layout (section 16.8) a command may bind
/// alone, or press with a shoulder or a trigger held.
const APP_BUTTONS: [&str; 10] = [
    "North",
    "West",
    "LeftStick",
    "RightStick",
    "LeftPaddle1",
    "LeftPaddle2",
    "RightPaddle1",
    "RightPaddle2",
    "Misc",
    "Touchpad",
];

/// The buttons every window uses the same way, which no command may
/// take: they confirm, go back, move the focus or open the system's menu.
const SYSTEM_BUTTONS: [&str; 9] =
    ["South", "East", "Start", "Back", "Guide", "DpadUp", "DpadDown", "DpadLeft", "DpadRight"];

/// What a command may hold down while it presses another button. A
/// shoulder or a trigger alone pages and switches tabs in every app.
const HELD: [&str; 4] = ["LeftShoulder", "RightShoulder", "LeftTrigger", "RightTrigger"];

/// Reads `written` as a controller binding: an app button, or a chord of
/// a held shoulder or trigger and an app button joined by `+`. It gives
/// the binding in one spelling, the same for any two that are equal.
///
/// # Errors
///
/// Why `written` is no binding an app may have, in words for the app's
/// author.
pub(crate) fn gamepad(written: &str) -> Result<String, String> {
    let parts: Vec<&str> = written.split('+').map(str::trim).collect();
    for part in &parts {
        if ![&APP_BUTTONS[..], &SYSTEM_BUTTONS, &HELD].iter().any(|names| names.contains(part)) {
            return Err(format!(
                "Gamepad binding `{written}` names `{part}`, which is no button of the standard \
                 layout. The buttons are {}.",
                every_button()
            ));
        }
    }
    match parts[..] {
        [button] if APP_BUTTONS.contains(&button) => {}
        [button] if HELD.contains(&button) => {
            return Err(format!(
                "Gamepad binding `{written}` is a shoulder or a trigger alone, which pages and \
                 switches tabs in every app. Hold it with another button, as `{button}+West`."
            ));
        }
        [button] => return Err(system_button(written, button)),
        [held, pressed] => {
            if !HELD.contains(&held) {
                return Err(format!(
                    "Gamepad binding `{written}` holds `{held}`, but only a shoulder or a trigger \
                     can be held for a chord: {}.",
                    HELD.join(", ")
                ));
            }
            if !APP_BUTTONS.contains(&pressed) {
                return Err(system_button(written, pressed));
            }
        }
        _ => {
            return Err(format!(
                "Gamepad binding `{written}` joins more than two buttons. A chord is a held \
                 shoulder or trigger and one pressed button."
            ));
        }
    }
    Ok(parts.join("+"))
}

fn system_button(written: &str, button: &str) -> String {
    format!(
        "Gamepad binding `{written}` takes `{button}`, which does the same in every app (section \
         16.8). An app's buttons are {}, alone or with a shoulder or a trigger held.",
        APP_BUTTONS.map(|name| format!("`{name}`")).join(", ")
    )
}

fn every_button() -> String {
    let mut names: Vec<&str> = [&APP_BUTTONS[..], &SYSTEM_BUTTONS, &HELD].concat();
    names.sort_unstable();
    names.join(", ")
}
