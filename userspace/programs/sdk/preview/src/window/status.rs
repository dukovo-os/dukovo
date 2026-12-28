// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The status line: what shows and since when, and what can be done with
//! it.

use std::time::{Duration, SystemTime};

use dukui::prelude::*;

use super::command::PreviewCommand;
use super::viewing::View;
use super::words::{Look, said};
use super::{Width, Window};
use crate::session::Since;
use crate::session::screen::{Kept, Lost, Starts, Trouble};

/// The words of the status line: what is so, more about it, and what can be
/// done.
struct Line {
    first: (Text, Look),
    more: Option<Text>,
    /// Of the variants, beside what is so of the preview.
    also: Option<(Text, Look)>,
    hint: Option<Text>,
}

impl<S: Starts + 'static> Window<S> {
    pub(super) fn status(&self, width: Width) -> Element<PreviewCommand> {
        let Line { first: (first, look), more, also, hint } = self.line(width);
        let hint = hint.filter(|_| width == Width::Wide);
        status_bar![
            said(first, look),
            more.map(|more| said(more, Look::Quiet)),
            also.map(|(also, look)| said(also, look)),
            spacer(),
            hint.map(|hint| said(hint, Look::Quiet)),
        ]
    }

    fn line(&self, width: Width) -> Line {
        if let Some(line) = self.wrong() {
            return line;
        }
        match self.viewing.get().view {
            View::One | View::Reader => self.shown(width),
            View::All => self.variants_line(width),
            View::Differences => self.differences_line(),
        }
    }

    /// That the code does not build, or the app does not run.
    fn wrong(&self) -> Option<Line> {
        let session = &self.session;
        let first = if let Some(problem) = session.builds().wrong.first() {
            match &problem.file {
                Some(file) => t!("status-does-not-build", file = path(session.short(file))),
                None => t!("status-app-does-not-build"),
            }
        } else {
            match session.screen().trouble()? {
                Trouble::NotStarted(_) => t!("status-not-started"),
                Trouble::Ended(_) => t!("status-ended"),
                Trouble::Closed => t!("status-closed"),
                Trouble::Silent => t!("status-silent"),
            }
        };
        let more = session.since().map(|since| t!("status-looked-so", at = clock(since.at)));
        // An error of Cargo's own may name no file.
        let has_place = session.builds().wrong.iter().any(|problem| problem.file.is_some());
        let hint = has_place.then(|| t!("status-press-the-error"));
        Some(Line { first: (first, Look::Bad), more, also: None, hint })
    }

    /// What shows and since when.
    fn shown(&self, width: Width) -> Line {
        let session = &self.session;
        let builds = session.builds();
        let more = if let Some(kept) = session.screen().kept() {
            Some(kept_words(kept))
        } else if !session.follows() {
            Some(t!("status-does-not-follow"))
        } else if builds.now.is_some() && session.since().is_some() {
            Some(t!("status-builds"))
        } else {
            session.since().and_then(|since| self.after_saving(since, width))
        };
        let first = match session.since() {
            Some(since) => t!("status-shown", at = clock(since.at)),
            None => t!("status-builds-first"),
        };
        let hint = session
            .since()
            .map(|_| if self.is_inside { t!("status-leave") } else { t!("status-alive") });
        Line { first: (first, Look::Strong), more, also: None, hint }
    }

    /// How long after the person saved it was there.
    fn after_saving(&self, since: &Since, width: Width) -> Option<Text> {
        let seconds = seconds(since.after()?);
        let files = &since.change.as_ref()?.files;
        if width != Width::Wide {
            return Some(t!("status-after", seconds = seconds));
        }
        Some(match &files[..] {
            [file] => {
                t!("status-after-saving", seconds = seconds, file = path(self.session.short(file)))
            }
            files => t!("status-after-saving-files", seconds = seconds, count = files.len()),
        })
    }

    fn variants_line(&self, width: Width) -> Line {
        let grid = self.session.grid();
        let (count, wrong) = (grid.cells().len(), self.to_look_at());
        let also = if grid.failed().is_some() {
            (t!("status-variants-failed"), Look::Bad)
        } else if grid.is_asking() {
            (t!("status-variants-draws"), Look::Quiet)
        } else if wrong > 0 {
            (t!("status-variants-to-look-at", count = count, wrong = wrong), Look::Warn)
        } else {
            (t!("status-variants", count = count), Look::Quiet)
        };
        let line = self.shown(width);
        let more = line.more.filter(|_| width != Width::Narrow);
        let hint = (count > 0).then(|| t!("status-enter-opens"));
        Line { more, also: Some(also), hint, ..line }
    }

    fn differences_line(&self) -> Line {
        let golden = self.session.golden();
        let seen = golden.seen();
        let more = seen
            .compared
            .map(|(at, took)| t!("status-compared", at = clock(at), seconds = seconds(took)));
        let first = if golden.failed().is_some() {
            (t!("status-not-compared"), Look::Bad)
        } else if golden.is_looking() && seen.differing.is_empty() {
            (t!("status-compares"), Look::Strong)
        } else if seen.count == 0 {
            (t!("differences-no-pictures"), Look::Strong)
        } else {
            let differing = seen.differing.len();
            let look = if differing > 0 { Look::Warn } else { Look::Strong };
            (t!("status-differing", count = differing, all = seen.count), look)
        };
        let hint = self.chosen_difference();
        // Whole in one argument, a command keeps its order from right to left.
        let command = |name: &str| format!("dukovo test --accept {name}");
        let hint = hint.map(|chosen| t!("status-accept", command = command(&chosen.name)));
        Line { first, more, also: None, hint }
    }
}

/// What of what the person did is in the app that shows.
fn kept_words(kept: &Kept) -> Text {
    match kept {
        Kept::UpTo { step, steps, why: Some(why) } => {
            t!("status-kept-up-to-since", step = *step, steps = *steps, why = why.as_str())
        }
        Kept::UpTo { step, steps, why: None } => {
            t!("status-kept-up-to", step = *step, steps = *steps)
        }
        Kept::Otherwise { after } => t!("status-kept-otherwise", step = *after),
        Kept::Nothing(lost) => match lost {
            Lost::NotSaved(why) | Lost::Foreign(why) => {
                t!("status-kept-nothing-since", why = why.as_str())
            }
            Lost::Hangs => t!("status-kept-nothing-hung"),
            Lost::Stopped(_) => t!("status-kept-nothing-stopped"),
            Lost::Ended(_) => t!("status-kept-nothing-ended"),
            Lost::Endless => t!("status-kept-nothing-endless"),
        },
    }
}

/// `at` as a clock on the wall shows it, with its seconds.
pub(super) fn clock(at: SystemTime) -> i64 {
    let time = DateTime::from(at).time();
    let minutes = i64::from(time.hour()) * 60 + i64::from(time.minute());
    (minutes * 60 + i64::from(time.second())) * 1000
}

/// `time` in seconds, with one digit after the point.
fn seconds(time: Duration) -> f64 {
    (time.as_secs_f64() * 10.0).round() / 10.0
}

/// `file` as the person knows it.
pub(super) fn path(file: &std::path::Path) -> String {
    file.display().to_string()
}
