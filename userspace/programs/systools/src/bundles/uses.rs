// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a person last opened each of their apps, and when each app last used
//! what it was allowed while it ran (ADR 1270).
//!
//! By this an app that nobody opened for [`IDLE`] loses what it was allowed,
//! and a person can be told when an app last used what it may. No more is kept
//! than the hour of the last time: not how often, and not what was seen or
//! read.
//!
//! bundled(8) keeps a file for each person, root's alone, in [`FOLDER`]. A
//! file that does not read is as none: what is lost by it is a date.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use manifest::bundle::check_full_id;
use manifest::bundle::permissions::at_use::Kind;

/// Where bundled keeps them: a file for each person, named by their user
/// number.
pub const FOLDER: &str = "/system/state/permission-uses";

/// How long an app that is not opened keeps what it was allowed while it ran.
pub const IDLE: Duration = Duration::from_hours(90 * 24);

/// How exactly a time is kept. An app that uses something all day has the
/// file written once an hour.
const HOUR: u64 = 3600;

/// The most apps one person's file holds: far more than anybody installs.
/// The one that was opened longest ago makes room.
const APPS_MAX: usize = 1024;

/// What is known of one app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    /// When it was last opened, in seconds since 1970.
    pub opened: u64,
    /// When it last used each kind.
    pub used: BTreeMap<Kind, u64>,
}

/// The line of a person who does not want what is allowed taken back from the
/// apps that nobody opens.
const KEEP_IDLE: &str = "keep-idle";

/// One person's apps, by their full IDs, and whether one that nobody opens
/// keeps what it was allowed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    apps: BTreeMap<String, App>,
    keeps_idle: bool,
}

impl Uses {
    /// What the text of a person's file says. A line that is none of these is
    /// passed over.
    pub fn read(text: &str) -> Uses {
        let mut uses = Uses::default();
        for line in text.lines() {
            if line == KEEP_IDLE {
                uses.keeps_idle = true;
                continue;
            }
            let words: Vec<&str> = line.split('\t').collect();
            let [id, what, at] = words[..] else { continue };
            let (Ok(()), Ok(at)) = (check_full_id(id), at.parse()) else { continue };
            let app = uses.apps.entry(id.to_owned()).or_default();
            match what {
                "opened" => app.opened = at,
                _ => app.used.extend(Kind::of(what).map(|kind| (kind, at))),
            }
        }
        uses
    }

    /// The text of the file.
    pub fn text(&self) -> String {
        let mut text = String::new();
        if self.keeps_idle {
            text = format!("{KEEP_IDLE}\n");
        }
        for (id, app) in &self.apps {
            // Writing to a String cannot fail.
            let _ = writeln!(text, "{id}\topened\t{}", app.opened);
            for (kind, at) in &app.used {
                let _ = writeln!(text, "{id}\t{}\t{at}", kind.name());
            }
        }
        text
    }

    fn app(&mut self, id: &str) -> &mut App {
        if !self.apps.contains_key(id) && self.apps.len() >= APPS_MAX {
            let oldest = self.apps.iter().min_by_key(|(_, app)| app.opened);
            if let Some(oldest) = oldest.map(|(id, _)| id.clone()) {
                self.apps.remove(&oldest);
            }
        }
        self.apps.entry(id.to_owned()).or_default()
    }

    /// What is known of the app `id`.
    pub fn app_of(&self, id: &str) -> Option<&App> {
        self.apps.get(id)
    }

    /// Whether an app that nobody opened for [`IDLE`] loses what it was
    /// allowed, which it does until the person says otherwise.
    pub fn takes_back_idle(&self) -> bool {
        !self.keeps_idle
    }

    /// Has [`Uses::takes_back_idle`] be `on`. Returns whether it was not.
    pub fn set_takes_back_idle(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.keeps_idle, !on) == on
    }

    /// The person opened the app `id` at `now`, or has it open still. Returns
    /// whether that is another hour than what is kept. By a clock that no server
    /// set (`is_set`), it is never earlier than what is kept.
    pub fn opened(&mut self, id: &str, now: u64, is_set: bool) -> bool {
        let app = self.app(id);
        let at = now / HOUR * HOUR;
        let at = if is_set { at } else { at.max(app.opened) };
        std::mem::replace(&mut app.opened, at) != at
    }

    /// The app `id` used `kind` at `now`. Returns whether that is another
    /// hour than what is kept.
    pub fn used(&mut self, id: &str, kind: Kind, now: u64) -> bool {
        let at = now / HOUR * HOUR;
        self.app(id).used.insert(kind, at) != Some(at)
    }

    /// Whether at `now` nobody has opened the app `id` for [`IDLE`], nor
    /// allowed it anything, which was `since`.
    pub fn is_idle(&self, id: &str, since: u64, now: u64) -> bool {
        let last = self.apps.get(id).map_or(0, |app| app.opened).max(since);
        now.saturating_sub(last) > IDLE.as_secs()
    }

    /// Forgets the app `id`: whether anything was known of it.
    pub fn forget(&mut self, id: &str) -> bool {
        self.apps.remove(id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEETING: &str = "org.lantern.meeting";
    const DAY: u64 = 24 * HOUR;

    #[test]
    fn a_file_reads_as_it_was_written_and_a_line_that_does_not_read_is_passed_over() {
        let mut uses = Uses::default();
        assert!(uses.opened(MEETING, 5 * DAY + 59, true));
        assert!(uses.used(MEETING, Kind::ScreenCapture, 5 * DAY + HOUR));
        let text = uses.text();
        assert_eq!(
            text,
            format!(
                "{MEETING}\topened\t{}\n{MEETING}\tscreen.capture\t{}\n",
                5 * DAY,
                5 * DAY + HOUR
            )
        );
        assert_eq!(Uses::read(&text), uses);
        let more = format!("{text}../x\topened\t7\n{MEETING}\tscreen.capture\tnow\n\n{MEETING}\n");
        assert_eq!(Uses::read(&more), uses);
    }

    #[test]
    fn idle_apps_lose_what_they_were_allowed_until_the_person_says_otherwise() {
        let mut uses = Uses::default();
        assert!(uses.takes_back_idle() && Uses::read("").takes_back_idle());
        assert!(!uses.set_takes_back_idle(true), "no news");
        assert!(uses.set_takes_back_idle(false));
        uses.opened(MEETING, DAY, true);
        let read = Uses::read(&uses.text());
        assert!(!read.takes_back_idle() && read == uses);
        assert!(uses.set_takes_back_idle(true) && !uses.text().contains(KEEP_IDLE));
    }

    #[test]
    fn what_happens_again_in_the_same_hour_is_no_news() {
        let mut uses = Uses::default();
        assert!(uses.used(MEETING, Kind::ScreenCapture, DAY));
        assert!(!uses.used(MEETING, Kind::ScreenCapture, DAY + HOUR - 1));
        assert!(uses.used(MEETING, Kind::ScreenCapture, DAY + HOUR));
        assert!(uses.opened(MEETING, DAY, true));
        assert!(!uses.opened(MEETING, DAY + 1, true));
    }

    #[test]
    fn an_app_is_idle_ninety_days_after_it_was_opened_or_allowed() {
        let mut uses = Uses::default();
        assert!(!uses.is_idle(MEETING, 10 * DAY, 100 * DAY));
        assert!(uses.is_idle(MEETING, 10 * DAY, 101 * DAY));
        uses.opened(MEETING, 50 * DAY, true);
        assert!(!uses.is_idle(MEETING, 10 * DAY, 140 * DAY));
        assert!(uses.is_idle(MEETING, 10 * DAY, 141 * DAY));
        // A clock that was set back makes none idle.
        assert!(!uses.is_idle(MEETING, 10 * DAY, DAY));
    }

    #[test]
    fn a_clock_that_nobody_set_moves_no_date_back_and_one_that_is_set_mends_it() {
        let mut uses = Uses::default();
        uses.opened(MEETING, 100 * DAY, true);
        assert!(!uses.opened(MEETING, DAY, false), "a clock without a battery");
        assert!(uses.opened(MEETING, 9000 * DAY, false), "a clock far ahead");
        assert!(uses.opened(MEETING, 101 * DAY, true));
        assert!(uses.is_idle(MEETING, 0, 192 * DAY));
    }

    #[test]
    fn a_file_holds_so_many_apps_and_the_one_opened_longest_ago_makes_room() {
        let mut uses = Uses::default();
        for number in 0..=APPS_MAX as u64 {
            uses.opened(&format!("org.example.n{number}"), (number + 1) * HOUR, true);
        }
        assert_eq!(uses.apps.len(), APPS_MAX);
        assert!(uses.app_of("org.example.n0").is_none() && uses.app_of("org.example.n1").is_some());
    }
}
