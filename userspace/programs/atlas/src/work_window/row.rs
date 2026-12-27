// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The row of one job: what it does, how it is, its bar, what can be said
//! to it, and what folds out under it.

use dukui::prelude::*;
use dukui::style::Token;
use file_kit::work::{self, words};
use file_work::ask::{Row, Saying, State};
use file_work::said::{Limits, Why};

use super::block::Block;
use super::left::LeftOut;
use super::{Note, WorkCommand, WorkWindow, details, left, separator_line};
use crate::common::Common;

/// The most a bar shows of work that is not over: it is full only when the
/// work is done, and then it is gone.
pub(super) const MOST: f64 = 0.99;

impl WorkWindow {
    /// The row of `job`.
    pub(super) fn row(&self, job: u64) -> Element<WorkCommand> {
        let common = self.common.get();
        let Some(row) = common.jobs().get(job) else { return Element::empty() };
        let unknown = Note::default();
        let note = self.notes.get(&job).unwrap_or(&unknown);
        let state = words::state(row, common.places());
        let state = text(state).style(TextStyle::body().size(13.5)).color(Token::Instruction);
        let bar = bar_of(row).map(|(done, held)| {
            progress(done.min(MOST)).paused(held).into_element().width(Length::Fill)
        });
        let middle =
            col![state, limits(row, &common), bar].spacing(Space::Label).width(Length::Fill);
        let buttons = buttons(row, &note.left).enumerate();
        let buttons = buttons.map(|(at, command)| button(command).key(at));
        let buttons = dukui::prelude::row(buttons).spacing(Space::Related);
        let doing = words::doing(row, common.places());
        // The names of the files and folders stand out. What is undone is
        // said in one piece.
        let line = text(doing.clone());
        let line = if row.back { line } else { line.filled_in(Token::Link) };
        let content = col![
            col![line, row![middle, buttons].spacing(12.0).align(Align::Center)]
                .spacing(Space::Tight),
            under(row, note, &common),
        ];
        let content =
            content.spacing(Space::Related).padding(Inset::vertical(10.0).horizontal(14.0));
        let content = col![content, separator_line()].spacing(0.0);
        Block::holding(job, doing, content)
    }
}

/// How far the bar of `row` is and whether it holds still, if it has one.
/// Work that is over has none: how it ended is said in words.
fn bar_of(row: &Row) -> Option<(f64, bool)> {
    let held = match row.state {
        State::Ended(_) | State::CutOff => return None,
        State::Paused
        | State::Held { .. }
        | State::Before(_)
        | State::Clashes(_)
        | State::Locked { .. } => true,
        State::Waiting | State::Running | State::Stopping | State::Asking => false,
    };
    Some((f64::from(work::jobs::progress(row).unwrap_or(0.0)), held))
}

/// What the drive cannot keep or has no room for, before the work begins.
fn limits(row: &Row, common: &Common) -> Option<Element<WorkCommand>> {
    let State::Before(limits) = &row.state else { return None };
    let to = row.doing.to.as_deref().unwrap_or("/");
    let lines = words::limits(limits, to, common.places(), common.units());
    let lines = lines.into_iter().enumerate().map(|(at, line)| text(line).key(at));
    Some(col(lines).spacing(Space::Tight))
}

/// What folds out under the row.
fn under(row: &Row, note: &Note, common: &Common) -> Option<Element<WorkCommand>> {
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
            Some(disclosure(t!("atlas-work-more"), note.more, show, || {
                details::of(row, note, common)
            }))
        }
        _ => None,
    }
}

/// The buttons of `row`, each a command.
fn buttons(row: &Row, left: &LeftOut) -> impl Iterator<Item = WorkCommand> {
    let job = row.doing.id;
    let say = move |saying, words| WorkCommand::Say(job, saying, words);
    let stop = say(Saying::Stop, t!("atlas-work-stop"));
    let go = |words| say(Saying::Go, words);
    let both = |first| [Some(first), Some(stop.clone()), None];
    let buttons = match &row.state {
        State::Running => both(say(Saying::Pause, t!("atlas-work-pause"))),
        State::Waiting => both(say(Saying::First, t!("atlas-work-first"))),
        State::Paused => both(go(t!("atlas-work-go"))),
        State::Before(limits) => both(go(past(limits))),
        State::Clashes(_) | State::Locked { .. } => both(WorkCommand::Answer(job)),
        State::Held { why: Why::ServerGone, by_itself: true, .. } => {
            both(go(t!("atlas-work-try-now")))
        }
        State::Held { .. } => both(go(t!("atlas-work-go"))),
        State::Asking => [Some(stop.clone()), None, None],
        State::Stopping => [None, None, None],
        State::Ended(_) => {
            let again = (row.left > 0).then_some(WorkCommand::TryAgain(job, false));
            let may_help = !row.administrator && left.has_denied();
            let administrator = may_help.then_some(WorkCommand::TryAgain(job, true));
            [again, administrator, Some(say(Saying::Seen, t!("atlas-work-clear")))]
        }
        State::CutOff => [
            Some(go(t!("atlas-work-go"))),
            Some(say(Saying::Seen, t!("atlas-work-leave-it"))),
            None,
        ],
    };
    buttons.into_iter().flatten()
}

/// The words of the button that goes past what cannot be done.
fn past(limits: &Limits) -> Text {
    match (limits.room, limits.too_large_of, limits.renamed_of) {
        (None, count @ 1.., 0) => t!("atlas-work-leave-out", count = count),
        (None, 0, 1..) => t!("atlas-work-use-names"),
        _ => t!("atlas-work-go"),
    }
}
