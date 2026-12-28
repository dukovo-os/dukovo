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

/// One person's apps, by their full IDs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uses(BTreeMap<String, App>);

impl Uses {
    /// What the text of a person's file says. A line that is none of these is
    /// passed over.
    pub fn read(text: &str) -> Uses {
        let mut uses = Uses::default();
        for line in text.lines() {
            let words: Vec<&str> = line.split('\t').collect();
            let [id, what, at] = words[..] else { continue };
            let (Ok(()), Ok(at)) = (check_full_id(id), at.parse()) else { continue };
            let app = uses.0.entry(id.to_owned()).or_default();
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
        for (id, app) in &self.0 {
            // Writing to a String cannot fail.
            let _ = writeln!(text, "{id}\topened\t{}", app.opened);
            for (kind, at) in &app.used {
                let _ = writeln!(text, "{id}\t{}\t{at}", kind.name());
            }
        }
        text
    }

    fn app(&mut self, id: &str) -> &mut App {
        if !self.0.contains_key(id) && self.0.len() >= APPS_MAX {
            let oldest = self.0.iter().min_by_key(|(_, app)| app.opened);
            if let Some(oldest) = oldest.map(|(id, _)| id.clone()) {
                self.0.remove(&oldest);
            }
        }
        self.0.entry(id.to_owned()).or_default()
    }

    /// The person opened the app `id` at `now`. Returns whether that is
    /// another hour than what is kept.
    pub fn opened(&mut self, id: &str, now: u64) -> bool {
        let at = now / HOUR * HOUR;
        std::mem::replace(&mut self.app(id).opened, at) != at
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
        let last = self.0.get(id).map_or(0, |app| app.opened).max(since);
        now.saturating_sub(last) > IDLE.as_secs()
    }

    /// Forgets the app `id`: whether anything was known of it.
    pub fn forget(&mut self, id: &str) -> bool {
        self.0.remove(id).is_some()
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
        assert!(uses.opened(MEETING, 5 * DAY + 59));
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
    fn what_happens_again_in_the_same_hour_is_no_news() {
        let mut uses = Uses::default();
        assert!(uses.used(MEETING, Kind::ScreenCapture, DAY));
        assert!(!uses.used(MEETING, Kind::ScreenCapture, DAY + HOUR - 1));
        assert!(uses.used(MEETING, Kind::ScreenCapture, DAY + HOUR));
        assert!(uses.opened(MEETING, DAY));
        assert!(!uses.opened(MEETING, DAY + 1));
    }

    #[test]
    fn an_app_is_idle_ninety_days_after_it_was_opened_or_allowed() {
        let mut uses = Uses::default();
        assert!(!uses.is_idle(MEETING, 10 * DAY, 100 * DAY));
        assert!(uses.is_idle(MEETING, 10 * DAY, 101 * DAY));
        uses.opened(MEETING, 50 * DAY);
        assert!(!uses.is_idle(MEETING, 10 * DAY, 140 * DAY));
        assert!(uses.is_idle(MEETING, 10 * DAY, 141 * DAY));
        // A clock that was set back makes none idle.
        assert!(!uses.is_idle(MEETING, 10 * DAY, DAY));
    }

    #[test]
    fn a_file_holds_so_many_apps_and_the_one_opened_longest_ago_makes_room() {
        let mut uses = Uses::default();
        for number in 0..=APPS_MAX as u64 {
            uses.opened(&format!("org.example.n{number}"), (number + 1) * HOUR);
        }
        assert_eq!(uses.0.len(), APPS_MAX);
        assert!(!uses.0.contains_key("org.example.n0") && uses.0.contains_key("org.example.n1"));
    }
}
