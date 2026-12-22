// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What people read and hear of the battery: battery(1)'s line, the
//! sign-in screen's words for the screen reader, the desktop's level and
//! window list line, and the warning of a low battery. One crate says
//! them all, so that the command, the screen reader and the desktop
//! never give the same battery two accounts.

use crate::{Charge, State};

/// `about 3 h 10 min`, `about 2 h`, `about 25 minutes`, `about 1 minute`,
/// `less than a minute`.
#[must_use]
pub fn about(seconds: u64) -> String {
    let minutes = seconds / 60;
    match minutes {
        0 => "less than a minute".to_string(),
        1 => "about 1 minute".to_string(),
        2..60 => format!("about {minutes} minutes"),
        _ if minutes.is_multiple_of(60) => format!("about {} h", minutes / 60),
        _ => format!("about {} h {:02} min", minutes / 60, minutes % 60),
    }
}

/// battery(1)'s line: `72% on battery, about 3 h 10 min left` (without
/// an estimate `72% on battery`); `72% charging, about 1 h 05 min until
/// full` (or `72% charging`); `100%, full`; `80%, plugged in, not
/// charging`.
#[must_use]
pub fn command(charge: &Charge, seconds: Option<u64>) -> String {
    let percent = charge.percent;
    match charge.state {
        State::Discharging => with_time(format!("{percent}% on battery"), seconds, "left"),
        State::Charging => with_time(format!("{percent}% charging"), seconds, "until full"),
        State::Full | State::NotCharging => still(charge),
    }
}

/// The sign-in screen's battery for the screen reader and when it has the
/// focus: `72%, about 3 h 10 min left` / `72%`; `72%, charging, about 1 h
/// until full` / `72%, charging`; `100%, full`; `80%, plugged in, not
/// charging`.
#[must_use]
pub fn screen(charge: &Charge, seconds: Option<u64>) -> String {
    let percent = charge.percent;
    match charge.state {
        State::Discharging => with_time(format!("{percent}%"), seconds, "left"),
        State::Charging => with_time(format!("{percent}%, charging"), seconds, "until full"),
        State::Full | State::NotCharging => still(charge),
    }
}

/// The on-screen level's words and the desktop's window list line: `On
/// battery, 72%, about 3 h 10 min left` (or `On battery, 72%`);
/// `Charging, 72%`; `Full, 100%`; `Plugged in, 80%, not charging`.
#[must_use]
pub fn level(charge: &Charge, seconds: Option<u64>) -> String {
    let percent = charge.percent;
    match charge.state {
        State::Discharging => with_time(format!("On battery, {percent}%"), seconds, "left"),
        State::Charging => format!("Charging, {percent}%"),
        State::Full => format!("Full, {percent}%"),
        State::NotCharging if charge.on_mains => format!("Plugged in, {percent}%, not charging"),
        State::NotCharging => format!("Not charging, {percent}%"),
    }
}

/// `start`, then the time `seconds` when there is one: `, about 25
/// minutes left`.
fn with_time(start: String, seconds: Option<u64>, end: &str) -> String {
    match seconds {
        Some(seconds) => format!("{start}, {} {end}", about(seconds)),
        None => start,
    }
}

/// What a battery that neither runs down nor charges says: its percent
/// and why it is not changing.
fn still(charge: &Charge) -> String {
    let percent = format!("{}%", charge.percent);
    match charge.state {
        State::Full => format!("{percent}, full"),
        _ if charge.on_mains => format!("{percent}, plugged in, not charging"),
        _ => format!("{percent}, not charging"),
    }
}

/// A low battery's warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// What the notice says first.
    pub title: String,
    /// What to do about it.
    pub body: String,
    /// Whether the notice stays until it is dealt with.
    pub urgent: bool,
}

/// A low battery's warning: at 5% or less, urgent, title `Battery very
/// low: 5%`, body `Plug in now and save your work.`; otherwise title
/// `Battery low: 10%`, body `About 25 minutes left. Plug in soon.`
/// (without an estimate `Plug in soon.`).
#[must_use]
pub fn warning(percent: u8, seconds: Option<u64>) -> Warning {
    if percent <= crate::VERY_LOW {
        return Warning {
            title: format!("Battery very low: {percent}%"),
            body: "Plug in now and save your work.".to_string(),
            urgent: true,
        };
    }
    let body = match seconds {
        Some(seconds) => format!("{} left. Plug in soon.", capitalized(&about(seconds))),
        None => "Plug in soon.".to_string(),
    };
    Warning { title: format!("Battery low: {percent}%"), body, urgent: false }
}

/// The notice of an almost empty battery, `seconds` before the machine
/// shuts down, or `sleeps`: title `Battery almost empty: 3%`, body `This
/// computer shuts down in 60 seconds. Plug it in to go on working.`
#[must_use]
pub fn critical(percent: u8, sleeps: bool, seconds: u32) -> Warning {
    let rests = if sleeps { "sleeps" } else { "shuts down" };
    Warning {
        title: format!("Battery almost empty: {percent}%"),
        body: format!("This computer {rests} in {seconds} seconds. Plug it in to go on working."),
        urgent: true,
    }
}

/// `words` with its first letter in capitals.
fn capitalized(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn charge(percent: u8, state: State, on_mains: bool) -> Charge {
        Charge { percent, state, on_mains, energy_uwh: None, full_uwh: None, power_uw: None }
    }

    #[test]
    fn a_time_reads_in_hours_and_minutes() {
        assert_eq!(about(0), "less than a minute");
        assert_eq!(about(59), "less than a minute");
        assert_eq!(about(60), "about 1 minute");
        assert_eq!(about(119), "about 1 minute");
        assert_eq!(about(120), "about 2 minutes");
        assert_eq!(about(1500), "about 25 minutes");
        assert_eq!(about(3599), "about 59 minutes");
        assert_eq!(about(3600), "about 1 h");
        assert_eq!(about(3900), "about 1 h 05 min");
        assert_eq!(about(7200), "about 2 h");
        assert_eq!(about(11_400), "about 3 h 10 min");
    }

    #[test]
    fn the_command_line() {
        let draining = charge(72, State::Discharging, false);
        assert_eq!(command(&draining, Some(11_400)), "72% on battery, about 3 h 10 min left");
        assert_eq!(command(&draining, None), "72% on battery");
        let charging = charge(72, State::Charging, true);
        assert_eq!(command(&charging, Some(3900)), "72% charging, about 1 h 05 min until full");
        assert_eq!(command(&charging, None), "72% charging");
        assert_eq!(command(&charge(100, State::Full, true), None), "100%, full");
        let held = charge(80, State::NotCharging, true);
        assert_eq!(command(&held, Some(5)), "80%, plugged in, not charging");
        assert_eq!(command(&charge(80, State::NotCharging, false), None), "80%, not charging");
    }

    #[test]
    fn the_sign_in_screens_words() {
        let draining = charge(72, State::Discharging, false);
        assert_eq!(screen(&draining, Some(11_400)), "72%, about 3 h 10 min left");
        assert_eq!(screen(&draining, None), "72%");
        let charging = charge(72, State::Charging, true);
        assert_eq!(screen(&charging, Some(3600)), "72%, charging, about 1 h until full");
        assert_eq!(screen(&charging, None), "72%, charging");
        assert_eq!(screen(&charge(100, State::Full, true), None), "100%, full");
        let held = charge(80, State::NotCharging, true);
        assert_eq!(screen(&held, None), "80%, plugged in, not charging");
    }

    #[test]
    fn the_desktops_level() {
        let draining = charge(72, State::Discharging, false);
        assert_eq!(level(&draining, Some(11_400)), "On battery, 72%, about 3 h 10 min left");
        assert_eq!(level(&draining, None), "On battery, 72%");
        let charging = charge(72, State::Charging, true);
        assert_eq!(level(&charging, Some(60)), "Charging, 72%");
        assert_eq!(level(&charge(100, State::Full, true), None), "Full, 100%");
        let held = charge(80, State::NotCharging, true);
        assert_eq!(level(&held, None), "Plugged in, 80%, not charging");
        assert_eq!(level(&charge(80, State::NotCharging, false), None), "Not charging, 80%");
    }

    #[test]
    fn a_low_battery_warns_and_a_very_low_one_is_urgent() {
        assert_eq!(
            warning(5, Some(300)),
            Warning {
                title: "Battery very low: 5%".into(),
                body: "Plug in now and save your work.".into(),
                urgent: true,
            }
        );
        assert!(warning(0, None).urgent);
        let low = warning(10, Some(1500));
        assert_eq!(
            (low.title.as_str(), low.body.as_str(), low.urgent),
            ("Battery low: 10%", "About 25 minutes left. Plug in soon.", false)
        );
        assert_eq!(warning(6, None).body, "Plug in soon.");
        assert_eq!(warning(6, Some(30)).body, "Less than a minute left. Plug in soon.");
    }

    #[test]
    fn an_almost_empty_battery_s_notice_says_what_the_machine_does_and_when() {
        let off = critical(3, false, 60);
        assert_eq!((off.title.as_str(), off.urgent), ("Battery almost empty: 3%", true));
        let words = "This computer shuts down in 60 seconds. Plug it in to go on working.";
        assert_eq!(off.body, words);
        let words = "This computer sleeps in 20 seconds. Plug it in to go on working.";
        assert_eq!(critical(2, true, 20).body, words);
    }
}
