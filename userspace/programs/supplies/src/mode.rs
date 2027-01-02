// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The power mode (ADR 1209): the three of tune(8)'s profiles that the desktop
//! offers under names of their own, and how sessiond(8) says which one is on.

pub use consent::Asker;
use serde::{Deserialize, Serialize};

/// A power mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// The battery lasts longest.
    Saver,
    /// As fast as it is asked to be, and at rest otherwise.
    Balanced,
    /// As fast as it can be.
    Full,
}

impl Mode {
    /// All of them, in the order a press goes through them.
    pub const ALL: [Mode; 3] = [Mode::Saver, Mode::Balanced, Mode::Full];

    /// Its name in a request, `saver`, `balanced` or `full`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Mode::Saver => "saver",
            Mode::Balanced => "balanced",
            Mode::Full => "full",
        }
    }

    /// The mode of the name `name`.
    #[must_use]
    pub fn of(name: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// The tune(8) profile it is.
    #[must_use]
    pub fn profile(self) -> &'static str {
        match self {
            Mode::Saver => "power-saver",
            Mode::Balanced => "balanced",
            Mode::Full => "performance",
        }
    }

    /// The mode whose profile is `profile`.
    #[must_use]
    pub fn of_profile(profile: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.profile() == profile)
    }

    /// The one that a press goes on to.
    #[must_use]
    pub fn next(self) -> Mode {
        match self {
            Mode::Saver => Mode::Balanced,
            Mode::Balanced => Mode::Full,
            Mode::Full => Mode::Saver,
        }
    }
}

/// What sessiond answers to `power-mode`: a line of JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    /// The tune(8) profile in use, which may be one an administrator chose
    /// that is no mode.
    pub profile: String,
    /// The person may change it.
    pub may_change: bool,
    /// The last change that the person who asks, or a program of theirs, made
    /// since the computer started, while the mode is still what it became.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<Changed>,
}

/// A change of the power mode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    /// When it was made, in seconds since 1970.
    pub at: u64,
    /// The mode before it.
    pub from: Mode,
    /// The mode that it chose, which is not the one in use while a low battery
    /// saves power.
    pub to: Mode,
    /// The AI client that asked for it, unless the person did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<Asker>,
}

impl Now {
    /// The mode that is on, if the profile is one's.
    #[must_use]
    pub fn mode(&self) -> Option<Mode> {
        Mode::of_profile(&self.profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_is_found_by_its_name_and_its_profile_and_a_press_comes_round() {
        for mode in Mode::ALL {
            assert_eq!(Mode::of(mode.name()), Some(mode));
            assert_eq!(Mode::of_profile(mode.profile()), Some(mode));
            assert_eq!(mode.next().next().next(), mode);
            assert_ne!(mode.next(), mode);
        }
        assert_eq!(Mode::of("turbo"), None);
    }

    #[test]
    fn an_administrator_s_own_profile_is_no_mode() {
        let line = r#"{"profile":"storage-server","may_change":false}"#;
        let now: Now = serde_json::from_str(line).unwrap();
        assert_eq!(now.mode(), None);
        assert_eq!(serde_json::to_string(&now).unwrap(), line);
    }
}
