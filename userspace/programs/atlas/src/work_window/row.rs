// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One job as the list shows it: what it does, how it is, how far, what can
//! be said to it, and what folds out under it.

use dukui::prelude::*;
use file_kit::work::{self, words};
use file_work::ask::{End, Row, Saying, State};
use file_work::said::{How, Limits, Why};

use super::{Note, WorkCommand, details, left};
use crate::common::Common;

/// The job of `row`, of which the window knows `note`.
pub(super) fn of(row: &Row, note: &Note, common: &Common) -> Job<WorkCommand> {
    let id = row.doing.id;
    let job = match &row.state {
        State::Ended(end) => {
            Job::plain(words::row_ended(row, end, common.places())).state(came_out(end))
        }
        state => {
            let job = Job::plain(words::doing(row, common.places()));
            job.state(shown(state)).status(words::state(row, common.places()))
        }
    };
    let job = match (work::jobs::progress(row), &row.state) {
        (_, State::CutOff | State::Ended(_)) | (None, State::Running) => job,
        (far, _) => job.fraction(f64::from(far.unwrap_or(0.0))),
    };
    let job =
        buttons(job, row, note).on_delete(WorkCommand::Delete(id)).on_arrows(WorkCommand::Read);
    let below = [limits(row, common), under(row, note)].into_iter().flatten();
    let below: Vec<_> = below.enumerate().map(|(at, part)| part.key(at)).collect();
    if below.is_empty() { job } else { job.below(col(below).spacing(Space::Related)) }
}

/// How the kit shows a job that is `state` and not over. One whose drive went
/// away can go on once it is back, as a paused one.
fn shown(state: &State) -> JobState {
    match state {
        State::Running | State::Stopping | State::Ended(_) => JobState::Running,
        State::Waiting | State::Asking => JobState::Waiting,
        State::Paused | State::Held { .. } | State::CutOff => JobState::Paused,
        State::Before(_) | State::Clashes(_) | State::Locked { .. } => JobState::Asking,
    }
}

/// How a job with this `end` came out.
fn came_out(end: &End) -> JobState {
    match end.ended.how {
        How::Stopped => JobState::Stopped,
        How::Done if end.ended.left > 0 => JobState::Partly,
        How::Done => JobState::Done,
    }
}

/// What the drive cannot keep or has no room for, before the work begins.
fn limits(row: &Row, common: &Common) -> Option<Element<WorkCommand>> {
    let State::Before(limits) = &row.state else { return None };
    let to = row.doing.to.as_deref().unwrap_or("/");
    let lines = words::limits(limits, to, common.places());
    let lines = lines.into_iter().enumerate().map(|(at, line)| text(line).key(at));
    Some(col(lines).spacing(Space::Tight))
}

/// What folds out under the job.
fn under(row: &Row, note: &Note) -> Option<Element<WorkCommand>> {
    let job = row.doing.id;
    let show = move |more| WorkCommand::More(job, more);
    match row.state {
        State::Ended(_) => (row.left > 0).then(|| {
            disclosure(t!("atlas-work-left-title"), note.more, show, || {
                left::list_of(job, &note.left)
            })
        }),
        // Only what runs, or did, has a speed and a file it is at.
        State::Running | State::Paused => {
            Some(disclosure(t!("atlas-work-more"), note.more, show, || details::of(row, note)))
        }
        _ => None,
    }
}

/// `job` with the buttons of `row`. What would be answered by accident with
/// Space is no `go_on`.
fn buttons(job: Job<WorkCommand>, row: &Row, note: &Note) -> Job<WorkCommand> {
    let id = row.doing.id;
    let say = move |saying, words| WorkCommand::Say(id, saying, words);
    let go = |words| say(Saying::Go, words);
    let job = match &row.state {
        State::Running => job.pause(say(Saying::Pause, t!("atlas-work-pause"))),
        State::Waiting => job.button(say(Saying::First, t!("atlas-work-first"))),
        State::Before(limits) => job.button(go(past(limits))),
        State::Clashes(_) | State::Locked { .. } => job.button(WorkCommand::Answer(id)),
        State::Held { why: Why::ServerGone, by_itself: true, .. } => {
            job.go_on(go(t!("atlas-work-try-now")))
        }
        State::Paused | State::Held { .. } => job.go_on(go(t!("atlas-work-go"))),
        State::CutOff => {
            let leave = say(Saying::Seen, t!("atlas-work-leave-it"));
            return job.go_on(go(t!("atlas-work-go"))).stop(leave);
        }
        State::Asking => job,
        State::Stopping => return job,
        State::Ended(_) => {
            let clear = say(Saying::Seen, t!("atlas-work-clear"));
            let may_help = row.left > 0 && !row.administrator && note.left.has_denied();
            let job = if row.left > 0 { job.retry(WorkCommand::TryAgain(id, false)) } else { job };
            let job = if may_help { job.button(WorkCommand::TryAgain(id, true)) } else { job };
            return job.button(clear);
        }
    };
    job.stop(say(Saying::Stop, t!("atlas-work-stop")))
}

/// The words of the button that goes past what cannot be done.
fn past(limits: &Limits) -> Text {
    match (limits.room, limits.too_large_of, limits.renamed_of) {
        (None, count @ 1.., 0) => t!("atlas-work-leave-out", count = count),
        (None, 0, 1..) => t!("atlas-work-use-names"),
        _ => t!("atlas-work-go"),
    }
}
