// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's work on files, which docd(8) does whether or not a window
//! shows it: how far it is, for Atlas's button on the taskbar
//! ([`Watch::share`]), and what the person is told in a notification while
//! no window of Atlas is in front to say it.
//!
//! They are told of three things: work that took long ended, work waits for
//! them, and work was cut off by a crash or a power cut. The latter two are
//! taken back once they no longer hold.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use dukui::{Text, t};
use file_kit::places::Places;
use file_kit::work::{Jobs, JobsNews, words};
use file_work::ask::{End, Row, State};
use file_work::is_in;
use file_work::plan::Act;
use file_work::said::How;
use notifications::{Action, Does, Request, Send};
use window_protocols::shell::{Progress, WHOLE};

use crate::text::english;

/// What the notifications are said to be from.
pub const APP: &str = "Atlas";

/// What the keys of the notifications begin with, before the number of the
/// job.
pub const KEY: &str = "work/";

/// How long work takes at least whose end the person is told of: they still
/// know of what was quicker.
const LONG: Duration = Duration::from_secs(10);

/// How long work waits for the person before they are told. A drive that is
/// slow to come back does not need them.
const PATIENCE: Duration = Duration::from_secs(5);

/// The folder of the drives that were plugged in.
const VOLUMES: &str = "/volumes/";

/// What work needs the person for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// It goes on once they said or did something.
    Answer,
    /// It was cut off, and they go on with it or leave it.
    CutOff,
}

impl Need {
    fn of(row: &Row) -> Option<Need> {
        match row.state {
            State::Before(_) | State::Clashes(_) | State::Held { .. } | State::Locked { .. } => {
                Some(Need::Answer)
            }
            State::CutOff => Some(Need::CutOff),
            State::Waiting
            | State::Running
            | State::Stopping
            | State::Paused
            | State::Asking
            | State::Ended(_) => None,
        }
    }

    fn patience(self) -> Duration {
        match self {
            Need::Answer => PATIENCE,
            Need::CutOff => Duration::ZERO,
        }
    }
}

/// All that docd does for the person, and what they were told of it.
#[derive(Debug, Default)]
pub struct Watch {
    jobs: Jobs,
    /// When each job that is not over was heard of first.
    began: BTreeMap<u64, Instant>,
    /// What jobs need the person for, and since when.
    needs: BTreeMap<u64, (Need, Instant)>,
    /// What the notifications that stand say.
    told: BTreeMap<u64, Need>,
}

impl Watch {
    /// The jobs there are.
    #[must_use]
    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    /// Takes in what docd said, and gives what notifyd is asked for it.
    /// `in_front` is whether a window of Atlas is, which says it all by
    /// itself.
    pub fn hears(
        &mut self,
        news: JobsNews,
        in_front: bool,
        now: Instant,
        places: &Places,
    ) -> Vec<Request> {
        let mut asks = Vec::new();
        if let JobsNews::Row(row) = &news
            && let State::Ended(end) = &row.state
            && let Some(began) = self.began.remove(&row.doing.id)
            && now.duration_since(began) >= LONG
            && end.ended.how == How::Done
            && !in_front
        {
            // It takes the place of what was said of the job before.
            self.told.remove(&row.doing.id);
            asks.push(send(self.ended(row, end, places)));
        }
        self.jobs.hear(news);
        asks.extend(self.look(in_front, now, places));
        asks
    }

    /// Gives what notifyd is asked for what the jobs need now, as after a
    /// while or when another window came to the front.
    pub fn look(&mut self, in_front: bool, now: Instant, places: &Places) -> Vec<Request> {
        let mut needs = BTreeMap::new();
        for row in self.jobs.rows() {
            let id = row.doing.id;
            if let Some(need) = Need::of(row) {
                let same = self.needs.get(&id).filter(|(before, _)| *before == need);
                needs.insert(id, same.copied().unwrap_or((need, now)));
            }
            if !matches!(row.state, State::Ended(_) | State::CutOff) {
                self.began.entry(id).or_insert(now);
            }
        }
        self.needs = needs;
        self.began.retain(|id, _| self.jobs.get(*id).is_some());
        let holds = |id: &u64, need: &Need| self.needs.get(id).is_some_and(|(now, _)| now == need);
        let past = self.told.extract_if(.., |id, need| !holds(id, need));
        let mut asks: Vec<Request> =
            past.map(|(id, _)| Request::Withdraw { key: key(id) }).collect();
        if in_front {
            return asks;
        }
        for (&id, &(need, since)) in &self.needs {
            if since + need.patience() > now || self.told.contains_key(&id) {
                continue;
            }
            let Some(row) = self.jobs.get(id) else { continue };
            self.told.insert(id, need);
            asks.push(send(match need {
                Need::Answer => waits(row, places),
                Need::CutOff => cut_off(row, places),
            }));
        }
        asks
    }

    /// When to look again, while no window of Atlas is in front.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        let untold = self.needs.iter().filter(|(id, _)| !self.told.contains_key(id));
        untold.map(|(_, (need, since))| *since + need.patience()).min()
    }

    /// How far all work together is, for Atlas's button; none while nothing
    /// is under way.
    #[must_use]
    pub fn share(&self) -> Option<(Progress, u32)> {
        let share = self.jobs.progress()?;
        let mut jobs = self.jobs.under_way();
        let stands = |row: &Row| row.state == State::Paused || Need::of(row).is_some();
        let kind = if jobs.all(stands) { Progress::Paused } else { Progress::Normal };
        Some((kind, (share.clamp(0.0, 1.0) * WHOLE as f32) as u32))
    }

    /// The notification that the job of `row` came to its `end`.
    fn ended(&self, row: &Row, end: &End, places: &Places) -> Send {
        let title = words::row_ended(row, end, places);
        if end.ended.left > 0 {
            // It stays in the list, with what it left out.
            let show = button("show", &t!("show-window"), Does::ShowWork);
            return notice(row, &title, None, vec![show], true);
        }
        let to = row.doing.to.as_deref();
        let goes = matches!(row.doing.act, Act::Copy | Act::Move) && !row.back;
        let Some(to) = to.filter(|_| goes) else {
            return notice(row, &title, None, Vec::new(), false);
        };
        let open = button("open", &t!("open"), Does::OpenFolder(to.to_owned()));
        let Some(name) = volume(to) else { return notice(row, &title, None, vec![open], true) };
        let drive = format!("{VOLUMES}{name}");
        let uses = |other: &Row| {
            let folders = [&other.doing.from, &other.doing.to];
            other.doing.id != row.doing.id
                && folders.into_iter().flatten().any(|folder| is_in(folder, &drive))
        };
        // All was written to the drive when the job ended.
        let is_free = !self.jobs.under_way().any(uses);
        let eject = button("eject", &t!("eject"), Does::Eject(name.to_owned()));
        notice(row, &title, is_free.then(|| t!("work-take-it-out")), vec![open, eject], true)
    }
}

/// The name of the drive that `folder` is on, if that was plugged in.
fn volume(folder: &str) -> Option<&str> {
    folder.strip_prefix(VOLUMES)?.split('/').next().filter(|name| !name.is_empty())
}

/// The notification that the job of `row` waits for the person.
fn waits(row: &Row, places: &Places) -> Send {
    let show = button("show", &t!("show-window"), Does::ShowWork);
    notice(row, &words::doing(row, places), Some(words::state(row, places)), vec![show], true)
}

/// The notification that the job of `row` was cut off.
fn cut_off(row: &Row, places: &Places) -> Send {
    let id = row.doing.id;
    let buttons = vec![
        button("go-on", &t!("work-go-on"), Does::GoOn(id)),
        button("leave-it", &t!("work-leave-it"), Does::LeaveIt(id)),
    ];
    let to = row.doing.to.as_ref().filter(|_| !row.back).map(|to| match volume(to) {
        Some(_) => places.drive_words(to),
        None => places.words(to),
    });
    let title = match (&row.doing.act, to) {
        (Act::Copy, Some(to)) => t!("work-copy-cut-off", to = to),
        (Act::Move, Some(to)) => t!("work-move-cut-off", to = to),
        _ => return notice(row, &words::cut_off(row, places), None, buttons, false),
    };
    let progress = row.progress.clone().unwrap_or_default();
    let of = progress.of.max(row.doing.count);
    let whole = t!("work-whole", done = progress.done, of = of);
    notice(row, &title, Some(whole), buttons, false)
}

/// A notification about the job of `row`. A press on it does what the first
/// of its `buttons` does, if that `opens` something.
fn notice(row: &Row, title: &Text, body: Option<Text>, buttons: Vec<Action>, opens: bool) -> Send {
    Send {
        title: english(title),
        body: body.map_or_default(|body| english(&body)),
        app: Some(APP.to_owned()),
        key: Some(key(row.doing.id)),
        open: buttons.first().filter(|_| opens).map(|first| first.id.clone()),
        actions: buttons,
        ..Send::default()
    }
}

/// A button that has the desktop do `does`.
pub(super) fn button(id: &str, words: &Text, does: Does) -> Action {
    Action { id: id.to_owned(), label: english(words), does: Some(does) }
}

pub(super) fn send(notice: Send) -> Request {
    Request::Send(Box::new(notice))
}

fn key(job: u64) -> String {
    format!("{KEY}{job}")
}

#[cfg(test)]
mod tests;
