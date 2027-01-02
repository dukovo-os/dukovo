// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an account chose about its notifications, which notifyd keeps.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use consent::Asker;
use serde::{Deserialize, Serialize};

use crate::note::Group;

/// An account's settings, and what holds now by them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Do not disturb.
    pub do_not_disturb: DoNotDisturb,
    /// How long notifications are kept.
    pub history: History,
    /// Each sender whose notifications the account had or chose about.
    pub apps: BTreeMap<Group, App>,
}

/// Do not disturb: no banner shows meanwhile, but of what is critical.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DoNotDisturb {
    /// It is on now, for this reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<Quiet>,
    /// When it is on by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
    /// Whether it is on while a window fills a screen.
    pub full_screen: bool,
    /// The last time it was turned on or off by hand, while that holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turned: Option<Turned>,
}

/// Do not disturb was turned on or off by hand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turned {
    /// When, in seconds since 1970, UTC.
    pub at: i64,
    /// Whether it was turned from on to off. A choice that has it stay on,
    /// where the schedule or a full screen had it on, is told as from off.
    pub was_on: bool,
    /// The AI client that asked for it, unless the person did it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<Asker>,
}

impl Default for DoNotDisturb {
    fn default() -> DoNotDisturb {
        DoNotDisturb { now: None, schedule: None, full_screen: true, turned: None }
    }
}

/// Do not disturb while it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quiet {
    /// Why it is on.
    pub why: Why,
    /// When it ends by itself, in seconds since 1970, UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

/// Why do not disturb is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// The person turned it on.
    Person,
    /// The schedule says so.
    Schedule,
    /// A window fills a screen.
    FullScreen,
}

/// The hours of do not disturb, in the computer's time zone. They begin at
/// `from` on each of `days` and end at the next `to`, which may be past
/// midnight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    /// From 1 for Monday to 7.
    pub days: Vec<u8>,
    /// When it begins.
    pub from: Minute,
    /// When it ends.
    pub to: Minute,
}

impl Schedule {
    /// Every night from 22:00 to 7:00, which a schedule that is turned on
    /// for the first time has.
    #[must_use]
    pub fn nights() -> Schedule {
        Schedule { days: (1..=7).collect(), from: Minute(22 * 60), to: Minute(7 * 60) }
    }

    /// Why it is no schedule, if it is none.
    ///
    /// # Errors
    ///
    /// The reason, as the person who set it is told.
    pub fn check(&self) -> Result<(), String> {
        if self.days.is_empty() || self.days.iter().any(|day| !(1..=7).contains(day)) {
            return Err("the days are numbered from 1, Monday, to 7, and one is needed".into());
        }
        if self.from == self.to {
            return Err("it begins and ends at the same time".into());
        }
        Ok(())
    }
}

/// A minute of the day, written `22:00`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Minute(u16);

impl Minute {
    /// The minute `minute` of the hour `hour`, if the day has it.
    pub fn new(hour: u16, minute: u16) -> Option<Minute> {
        (hour < 24 && minute < 60).then_some(Minute(hour * 60 + minute))
    }

    /// How many minutes after midnight it is.
    pub fn of_day(self) -> u16 {
        self.0
    }
}

impl fmt::Display for Minute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.0 / 60, self.0 % 60)
    }
}

impl TryFrom<String> for Minute {
    type Error = String;

    fn try_from(text: String) -> Result<Minute, String> {
        let digits = |part: &str| {
            let whole = part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
            whole.then(|| part.parse().ok()).flatten()
        };
        text.split_once(':')
            .and_then(|(hour, minute)| Minute::new(digits(hour)?, digits(minute)?))
            .ok_or_else(|| format!("{text:?} is no time of day, such as 22:00"))
    }
}

impl From<Minute> for String {
    fn from(minute: Minute) -> String {
        minute.to_string()
    }
}

/// How long the account's notifications are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum History {
    /// Two weeks, and through a restart.
    #[default]
    Kept,
    /// Until the person signs out, and never on the disk.
    Session,
    /// Not at all: one is gone when its banner is.
    Off,
}

/// The choice about one sender's notifications.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    /// How they show; none until the person chose, which is as
    /// [`Show::Banner`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show: Option<Show>,
    /// Whether its critical ones count as such. Only an app whose manifest
    /// asks for that, and the system, can send one.
    pub critical: bool,
    /// Whether it can send critical ones.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub may_be_critical: bool,
    /// Its kinds of notices that the person turned off, by the IDs that its
    /// manifest has for them. They stay while the app is gone and through its
    /// versions, also one that lacks the kind for a while.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub kinds_off: BTreeSet<String>,
}

impl Default for App {
    fn default() -> App {
        App { show: None, critical: true, may_be_critical: false, kinds_off: BTreeSet::new() }
    }
}

/// How a sender's notifications show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    /// As a banner, and in the center.
    Banner,
    /// In the center alone.
    Center,
    /// Not at all. The system's critical ones show whatever is chosen.
    Off,
}

/// One change of an account's settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Change {
    /// Do not disturb, on or off.
    DoNotDisturb(Switch),
    /// The same, as an AI client asked, which [`DoNotDisturb::turned`] says
    /// then.
    DoNotDisturbFor {
        /// On or off.
        to: Switch,
        /// Who asked.
        client: Asker,
    },
    /// Do not disturb as it was before it was turned by hand the last time.
    DoNotDisturbBack,
    /// When do not disturb is on by itself; none for never.
    Schedule(Option<Schedule>),
    /// Whether do not disturb is on while a window fills a screen.
    FullScreen(bool),
    /// How long notifications are kept.
    History(History),
    /// How one sender's show.
    Show {
        /// Whose.
        app: Group,
        /// How.
        show: Show,
    },
    /// Whether one sender's critical ones count as such.
    Critical {
        /// Whose.
        app: Group,
        /// They do.
        on: bool,
    },
    /// Whether one sender's notices of a kind come at all.
    Kind {
        /// Whose.
        app: Group,
        /// Which, by its ID.
        kind: String,
        /// They do.
        on: bool,
    },
}

/// Do not disturb, by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Switch {
    /// Off, also in hours that the schedule has it on in: until they end.
    Off,
    /// On until it is turned off.
    On,
    /// On for an hour.
    Hour,
    /// On until seven the next morning.
    Tomorrow,
}
