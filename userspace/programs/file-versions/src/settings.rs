// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! snap.toml(5): the places that get snapshots, and how many are kept.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file, which the snap service reads.
pub const SETTINGS: &str = "/system/settings/snap.toml";

/// How many of the latest hours, days and weeks that have a snapshot keep
/// their newest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Rule {
    /// The hours; with none, a snapshot is made once a day.
    pub hourly: usize,
    /// The days.
    pub daily: usize,
    /// The weeks, Monday to Sunday.
    pub weekly: usize,
}

/// The file as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    places: Option<Vec<String>>,
    hourly: Option<usize>,
    daily: Option<usize>,
    weekly: Option<usize>,
}

/// What the file says, with the defaults for what it leaves out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settings {
    /// The places, each the top folder of a Btrfs subvolume.
    pub places: Vec<String>,
    /// What is kept of each.
    #[serde(flatten)]
    pub rule: Rule,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            places: ["/users", "/shared", "/system/settings"].map(String::from).to_vec(),
            rule: Rule { hourly: 24, daily: 7, weekly: 4 },
        }
    }
}

impl Settings {
    /// The settings in `text`.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn parse(text: &str) -> Result<Settings, String> {
        let written: Written = toml::from_str(text).map_err(|err| err.to_string())?;
        let default = Settings::default();
        Ok(Settings {
            places: written.places.unwrap_or(default.places),
            rule: Rule {
                hourly: written.hourly.unwrap_or(default.rule.hourly),
                daily: written.daily.unwrap_or(default.rule.daily),
                weekly: written.weekly.unwrap_or(default.rule.weekly),
            },
        })
    }

    /// The settings in [`SETTINGS`], or the defaults if there is no such
    /// file.
    ///
    /// # Errors
    ///
    /// What the system says when it cannot be read, and
    /// [`ErrorKind::InvalidData`] with what is wrong with it.
    pub fn read() -> io::Result<Settings> {
        Settings::read_at(Path::new(SETTINGS))
    }

    /// The settings in `file` likewise.
    ///
    /// # Errors
    ///
    /// Those of [`Settings::read`].
    pub fn read_at(file: &Path) -> io::Result<Settings> {
        match fs::read_to_string(file) {
            Ok(text) => {
                Settings::parse(&text).map_err(|why| io::Error::new(ErrorKind::InvalidData, why))
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Settings::default()),
            Err(err) => Err(err),
        }
    }
}

#[cfg(test)]
mod known;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_take_the_defaults_for_what_they_leave_out() {
        assert_eq!(Settings::parse("").unwrap(), Settings::default());
        let set = Settings::parse("places = [\"/users\", \"/volumes/sdb1\"]\ndaily = 3\n").unwrap();
        assert_eq!(set.places, ["/users", "/volumes/sdb1"]);
        assert_eq!(set.rule, Rule { hourly: 24, daily: 3, weekly: 4 });
        assert!(Settings::parse("monthly = 2\n").is_err());
        // The file the system ships says what the defaults are.
        let shipped = include_str!("../../../defaults/snap.toml");
        assert_eq!(Settings::parse(shipped).unwrap(), Settings::default());
    }
}
