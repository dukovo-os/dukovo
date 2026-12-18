// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens as a person sees them (ADR 0890): `hardware check
//! screens` starts screen-check(8) in the desktop, which fills each
//! screen with its pictures and asks the person what they saw, and
//! makes a check of each of its answers.
//!
//! screen-check gives a line for each screen:
//!
//! ```text
//! screen DP-1 1920x1080 whole
//! screen HDMI-A-1 3840x2160 flawed dots,cut
//! screen DP-2 2560x1440 skipped
//! screen DP-3 1920x1200 left
//! ```
//!
//! A screen that was whole passed, each thing that was wrong with one
//! is a finding of its own, and a screen the person skipped, or did not
//! come to, was not checked.

use std::io;
use std::process::{Command, Stdio};

use super::backlight;
use super::check::{Area, Check, Problem};
use crate::util;

/// The program that shows the pictures.
const PROGRAM: &str = "/system/commands/screen-check";

/// The name of the check that says why no screen was looked at.
const NONE: &str = "screens";

/// What is said where there is no desktop to show a picture in.
const NO_DESKTOP: &str =
    "the pictures show in a desktop: start one with `desktop`, and run the check in its terminal";

/// A thing that was wrong with a screen's pictures: the word
/// screen-check has for it, what it is, what is said of it, and whether
/// it fails the check or warns.
const FLAWS: [(&str, Problem, &str, bool); 4] = [
    ("dots", Problem::ScreenDots, "dots that stay dark or lit were seen", false),
    ("lines", Problem::ScreenLines, "lines or bands were seen", true),
    ("uneven", Problem::ScreenUneven, "the color or the brightness was not even", false),
    ("cut", Problem::ScreenCut, "a picture was cut off at an edge", false),
];

/// The checks of the line `line` of screen-check, or `None` for a line
/// that is none of its results.
fn of_line(line: &str) -> Option<Vec<Check>> {
    let mut words = line.split_whitespace();
    let ("screen", name, size, ended) =
        (words.next()?, words.next()?, words.next()?, words.next()?)
    else {
        return None;
    };
    let (width, height) = size.split_once('x')?;
    let (width, height): (u32, u32) = (width.parse().ok()?, height.parse().ok()?);
    let flaws = words.next();
    if words.next().is_some() {
        return None;
    }
    let skipped = |why: &str| Some(vec![Check::skipped(Area::Screens, name, why.to_string())]);
    match (ended, flaws) {
        ("whole", None) => {
            let detail = format!("every picture was whole and even, at {width} by {height}");
            Some(vec![Check::passed(Area::Screens, name, detail)])
        }
        ("skipped", None) => skipped("skipped at the question"),
        ("left", None) => skipped("the check was ended before this screen was answered for"),
        ("flawed", Some(flaws)) => flaws.split(',').map(|flaw| flawed(name, flaw)).collect(),
        _ => None,
    }
}

/// The check of the screen `name` for the flaw screen-check calls
/// `word`, if it is one of its words.
fn flawed(name: &str, word: &str) -> Option<Check> {
    let (_, problem, detail, fails) = FLAWS.into_iter().find(|(flaw, ..)| *flaw == word)?;
    let check = format!("{name} {word}");
    Some(if fails {
        Check::failed(Area::Screens, &check, problem, detail.to_string())
    } else {
        Check::warning(Area::Screens, &check, problem, detail.to_string())
    })
}

/// The checks of what screen-check wrote, `said`. A line that is none
/// of its results is passed over: the program's own messages go to
/// standard error, where the person reads them.
fn of(said: &str) -> Vec<Check> {
    said.lines().filter_map(of_line).flatten().collect()
}

/// The one check of a run in which no screen was looked at, for `why`.
fn none(why: String) -> Vec<Check> {
    vec![Check::skipped(Area::Screens, NONE, why)]
}

/// What screen-check wrote, once it has ended.
fn asked() -> io::Result<String> {
    let child = Command::new(PROGRAM).stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    Ok(String::from_utf8_lossy(&child.wait_with_output()?.stdout).into_owned())
}

/// Has the person look at each screen, and gives a check for each
/// answer, and one for the laptop panel's backlight where there is one.
pub(crate) fn run() -> Vec<Check> {
    let mut checks = pictures();
    checks.extend(backlight::run());
    checks
}

/// The checks of the screens' pictures, which a person answers in the
/// desktop.
fn pictures() -> Vec<Check> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|name| name.is_empty()) {
        return none(NO_DESKTOP.to_string());
    }
    match asked() {
        Ok(said) => {
            let checks = of(&said);
            if checks.is_empty() {
                // Why is on standard error, in screen-check's words.
                none("screen-check showed no picture".to_string())
            } else {
                checks
            }
        }
        Err(error) => none(format!("cannot run {PROGRAM}: {}", util::strip_os_error(&error))),
    }
}

#[cfg(test)]
mod tests {
    use super::super::check::Outcome;
    use super::*;

    #[test]
    fn a_screen_that_was_whole_passed_with_its_size() {
        let checks = of("screen DP-1 1920x1080 whole\n");
        assert_eq!(checks.len(), 1);
        assert_eq!(
            checks[0].line(),
            "screens  DP-1                   passed   every picture was whole and even, at 1920 by \
             1080"
        );
    }

    #[test]
    fn each_thing_wrong_with_a_screen_is_a_finding_of_its_own() {
        let checks = of("screen HDMI-A-1 3840x2160 flawed dots,lines,uneven,cut\n");
        let found: Vec<(&str, Outcome, Option<&str>)> = checks
            .iter()
            .map(|check| (check.name.as_str(), check.outcome, check.id.as_deref()))
            .collect();
        assert_eq!(
            found,
            [
                ("HDMI-A-1 dots", Outcome::Warning, Some("HW-181")),
                ("HDMI-A-1 lines", Outcome::Failed, Some("HW-182")),
                ("HDMI-A-1 uneven", Outcome::Warning, Some("HW-183")),
                ("HDMI-A-1 cut", Outcome::Warning, Some("HW-184")),
            ]
        );
        assert_eq!(checks[1].detail, "lines or bands were seen");
        assert!(checks.iter().all(|check| check.area == Area::Screens && check.advice.is_some()));
    }

    #[test]
    fn a_screen_that_was_not_answered_for_was_not_checked() {
        let checks = of("screen DP-2 2560x1440 skipped\nscreen DP-3 1920x1200 left\n");
        assert_eq!(checks.len(), 2);
        assert!(checks.iter().all(|check| check.outcome == Outcome::Skipped));
        assert_eq!(checks[0].detail, "skipped at the question");
        assert_eq!(checks[1].name, "DP-3");
        assert_eq!(checks[1].detail, "the check was ended before this screen was answered for");
    }

    #[test]
    fn every_word_screen_check_has_for_a_flaw_is_known() {
        // The words of screen-check's `Flaw::word`, in its order.
        let words: Vec<&str> = FLAWS.iter().map(|(word, ..)| *word).collect();
        assert_eq!(words, ["dots", "lines", "uneven", "cut"]);
        for (word, problem, ..) in FLAWS {
            assert_eq!(flawed("DP-1", word).and_then(|check| check.id), Some(problem.id().into()));
        }
    }

    #[test]
    fn a_line_that_is_no_result_is_passed_over() {
        for line in [
            "",
            "screen",
            "screen DP-1 1920x1080",
            "screen DP-1 1920 whole",
            "screen DP-1 1920x1080 whole and more",
            "screen DP-1 1920x1080 flawed",
            "screen DP-1 1920x1080 flawed dots,smudges",
            "screen DP-1 1920x1080 broken",
            "window DP-1 1920x1080 whole",
        ] {
            assert_eq!(of_line(line), None, "{line:?}");
        }
        // The results among other lines are taken.
        let checks = of("starting\nscreen DP-1 1920x1080 whole\n\nscreen DP-2 800x600 skipped\n");
        assert_eq!(checks.len(), 2);
    }

    #[test]
    fn where_there_is_no_desktop_the_check_says_to_start_one() {
        let checks = none(NO_DESKTOP.to_string());
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].outcome, Outcome::Skipped);
        assert!(
            checks[0].line().starts_with("screens  screens                skipped  the pictures")
        );
    }
}
