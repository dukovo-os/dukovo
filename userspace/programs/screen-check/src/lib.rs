// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check of the screens by eye (screen-check(8)): each screen in
//! turn is filled with plain pictures, and the person is asked whether
//! every one was whole and even. `hardware check screens` starts the
//! program and reads how each screen's check ended (hardware(8), ADR
//! 0890).
//!
//! - [`pictures`] is the pictures, each worked out from the screen's
//!   size alone.
//! - [`walk`] is the way through one screen's check, by its keys.
//! - [`page`] is what each step shows and says.
//! - [`desktop`] is the window that fills a screen.
//! - [`said`] is the lines the results are given in.

#![forbid(unsafe_code)]

pub mod desktop;
pub mod keys;
pub mod page;
pub mod pictures;
pub mod said;
pub mod walk;

use desktop::Desktop;
use walk::Answer;

/// What a step of the program gives, or why it could not.
pub type Outcome<T = ()> = Result<T, String>;

/// A screen's name and its pixels across and down.
pub type Named = (String, (u32, u32));

/// The screens to check of those there `are`: the ones `named`, in the
/// order named, or all of them.
///
/// # Errors
///
/// When a screen named is not there, or there is none.
pub fn chosen(are: &[Named], named: &[String]) -> Outcome<Vec<Named>> {
    if are.is_empty() {
        return Err("the desktop has no screen".to_owned());
    }
    if named.is_empty() {
        return Ok(are.to_vec());
    }
    let mut chosen: Vec<Named> = Vec::new();
    for name in named {
        let Some(screen) = are.iter().find(|(other, _)| other == name) else {
            let names: Vec<&str> = are.iter().map(|(name, _)| name.as_str()).collect();
            return Err(format!("no screen is called {name}: there is {}", names.join(", ")));
        };
        // A screen named twice is checked once.
        if !chosen.contains(screen) {
            chosen.push(screen.clone());
        }
    }
    Ok(chosen)
}

/// Checks the screens `named` of `desktop`, or every screen, and gives
/// `ended` the line that says how each one's check ended, as it ends.
///
/// # Errors
///
/// When a screen named is not there, or the window server went away.
pub fn check(desktop: &mut Desktop, named: &[String], mut ended: impl FnMut(String)) -> Outcome {
    let screens = chosen(&desktop.screens(), named)?;
    let mut left = false;
    for (at, (name, size)) in screens.iter().enumerate() {
        // After the person ended the check, the screens that remain
        // were not looked at.
        if left {
            ended(said::line(name, *size, &Answer::Left));
            continue;
        }
        let (screen, answer) = desktop.check(name, (at + 1, screens.len()))?;
        ended(said::line(&screen.name, screen.size, &answer));
        left = answer == Answer::Left;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn screens() -> Vec<Named> {
        vec![("DP-1".to_owned(), (1920, 1080)), ("HDMI-A-1".to_owned(), (3840, 2160))]
    }

    #[test]
    fn every_screen_is_checked_unless_some_are_named() {
        assert_eq!(chosen(&screens(), &[]), Ok(screens()));
        let named = chosen(&screens(), &words("HDMI-A-1 HDMI-A-1")).unwrap();
        assert_eq!(named, [("HDMI-A-1".to_owned(), (3840, 2160))]);
        let both = chosen(&screens(), &words("HDMI-A-1 DP-1")).unwrap();
        assert_eq!(both[0].0, "HDMI-A-1");
        assert_eq!(both[1].0, "DP-1");
    }

    #[test]
    fn a_screen_that_is_not_there_is_said_with_those_that_are() {
        assert_eq!(
            chosen(&screens(), &words("VGA-1")),
            Err("no screen is called VGA-1: there is DP-1, HDMI-A-1".to_owned())
        );
        assert_eq!(chosen(&[], &[]), Err("the desktop has no screen".to_owned()));
    }
}
