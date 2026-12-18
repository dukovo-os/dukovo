// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! battery(1): how full the machine's batteries are, what they are doing
//! and how long they last at the power drawn now, in one line or as one
//! line of JSON. The files are the kernel's `/kernel/class/power_supply`
//! (radix-sysfs(5)), taken together and put into words by the supplies
//! crate, as sessiond(8)'s sign-in screen and the desktop say them.
//!
//! When the line is wrong, `hardware power` shows each supply's own files'
//! values, which this adds up.

use std::path::Path;

use serde::Serialize;
use supplies::{Charge, State, words};

use crate::args::{Arg, Args};
use crate::util::{Fail, fail};

/// What `battery --json` says. With no battery everything after `format`
/// is `null`.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Document {
    /// The version of this document: 1.
    format: u32,
    /// How full the batteries are, in percent.
    percent: Option<u8>,
    /// `charging`, `discharging`, `full` or `not-charging`.
    state: Option<State>,
    /// Whether an adapter powers the machine.
    on_mains: Option<bool>,
    /// Seconds until empty, while discharging, at the power drawn now.
    seconds_left: Option<u64>,
    /// Seconds until full, while charging, at the power drawn now.
    seconds_to_full: Option<u64>,
}

impl Document {
    /// What `charge` says, or the document of a machine with no battery.
    fn of(charge: Option<&Charge>) -> Document {
        let Some(charge) = charge else {
            return Document {
                format: 1,
                percent: None,
                state: None,
                on_mains: None,
                seconds_left: None,
                seconds_to_full: None,
            };
        };
        let seconds = charge.seconds_now();
        Document {
            format: 1,
            percent: Some(charge.percent),
            state: Some(charge.state),
            on_mains: Some(charge.on_mains),
            seconds_left: seconds.filter(|_| charge.state == State::Discharging),
            seconds_to_full: seconds.filter(|_| charge.state == State::Charging),
        }
    }
}

/// The line `battery` prints for the batteries in `root`.
fn line(root: &Path, json: bool) -> Result<String, Fail> {
    let charge = supplies::charge(root);
    if json {
        return serde_json::to_string(&Document::of(charge.as_ref()))
            .map_err(|why| fail(format!("cannot write JSON: {why}")));
    }
    Ok(match charge {
        Some(charge) => words::command(&charge, charge.seconds_now()),
        None => "No battery.".to_string(),
    })
}

/// battery(1).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    println!("{}", line(Path::new(supplies::POWER_SUPPLY), json)?);
    Ok(0)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    /// A power_supply folder with `supplies`, each a name and its files.
    fn root(name: &str, supplies: &[(&str, &[(&str, &str)])]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("battery-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for (supply, files) in supplies {
            fs::create_dir_all(root.join(supply)).unwrap();
            for (file, value) in *files {
                fs::write(root.join(supply).join(file), format!("{value}\n")).unwrap();
            }
        }
        root
    }

    fn battery(status: &str) -> Vec<(&str, &str)> {
        vec![
            ("type", "Battery"),
            ("status", status),
            ("energy_now", "36000000"),
            ("energy_full", "50000000"),
            ("power_now", "10000000"),
        ]
    }

    #[test]
    fn a_battery_running_down_says_how_long_it_lasts() {
        let files = battery("Discharging");
        let dir = root("down", &[("BAT0", &files)]);
        assert_eq!(line(&dir, false).unwrap(), "72% on battery, about 3 h 36 min left");
        assert_eq!(
            line(&dir, true).unwrap(),
            r#"{"format":1,"percent":72,"state":"discharging","on_mains":false,"seconds_left":12960,"seconds_to_full":null}"#
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_battery_charging_says_how_long_until_full() {
        let files = battery("Charging");
        let ac = [("type", "Mains"), ("online", "1")];
        let dir = root("up", &[("AC", &ac), ("BAT0", &files)]);
        assert_eq!(line(&dir, false).unwrap(), "72% charging, about 1 h 24 min until full");
        assert_eq!(
            line(&dir, true).unwrap(),
            r#"{"format":1,"percent":72,"state":"charging","on_mains":true,"seconds_left":null,"seconds_to_full":5040}"#
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_full_battery_says_so_and_has_no_time() {
        let files = battery("Full");
        let ac = [("type", "Mains"), ("online", "1")];
        let dir = root("full", &[("AC", &ac), ("BAT0", &files)]);
        assert_eq!(line(&dir, false).unwrap(), "72%, full");
        assert!(
            line(&dir, true).unwrap().ends_with(r#""seconds_left":null,"seconds_to_full":null}"#)
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn without_a_battery_there_is_none_and_the_json_is_null() {
        let ac = [("type", "Mains"), ("online", "1")];
        let dir = root("none", &[("AC", &ac)]);
        assert_eq!(line(&dir, false).unwrap(), "No battery.");
        assert_eq!(
            line(&dir, true).unwrap(),
            r#"{"format":1,"percent":null,"state":null,"on_mains":null,"seconds_left":null,"seconds_to_full":null}"#
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unknown_option_is_a_mistake_in_the_command_line() {
        let run = |words: &[&str]| {
            main(&mut Args::new("battery", words.iter().map(Into::into).collect()))
        };
        for wrong in [&["--fast"][..], &["now"], &["-j"]] {
            assert!(run(wrong).unwrap_err().usage, "{wrong:?}");
        }
    }
}
