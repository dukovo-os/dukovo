// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one window with the work under way: a row for each job of the list
//! that docd keeps ([`Common::jobs`](crate::common::Common::jobs)), with
//! what can be said to it.
//!
//! The window holds nothing of a job but what only it knows: which row is
//! unfolded, how fast the bytes went by, and what was left out. `row` draws
//! a job, `details` what folds out under it, `left` what it left out, and
//! `clashes` is the window that asks about names that are
//! taken. When nothing happens to a job, `log docd` says what docd made of
//! it.

mod block;
pub mod clashes;
mod command;
mod details;
mod left;
pub mod locked;
mod row;
mod speed;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::time::Duration;

use dukui::prelude::*;
use dukui::subscription;
use file_kit::work::{self, Docd, Step, words};
use file_work::ask::{Row, Saying, State};

use crate::common::Common;
use crate::look;
use block::Block;
pub use command::WorkCommand;
use left::LeftOut;
use speed::Speed;

/// How large the window opens, in points.
const SIZE: (f64, f64) = (582.0, 412.0);
/// How small it can be made.
const LEAST: (f64, f64) = (420.0, 260.0);
/// How often the speed of a running job is measured.
const MEASURE: Duration = Duration::from_secs(1);

/// What only this window knows of a job.
#[derive(Debug, Default)]
struct Note {
    /// Whether its details show.
    more: bool,
    speed: Speed,
    left: LeftOut,
    /// Whether a second try at what it left out stands for it already.
    tried: bool,
}

/// The window with the work under way.
pub struct WorkWindow {
    common: Shared<Common>,
    docd: Docd,
    /// The numbers of the jobs, the oldest first: the rows.
    jobs: Vec<u64>,
    /// The row that has, or had last, the keyboard.
    chosen: Option<u64>,
    notes: HashMap<u64, Note>,
    /// The job whose stop is asked about.
    confirm: Option<u64>,
    /// Why docd did not take something, until the next thing is said.
    trouble: Option<Text>,
    /// The job that it opened for, if the work opened it. That one may be
    /// off the list before the window is there, or not on it yet.
    opened_for: Option<u64>,
    /// Whether work was under way since it opened.
    saw_work: bool,
    /// Whether the person did anything here: then it stays open.
    used: bool,
    /// Whether the person asked for it, and not the work.
    by_hand: bool,
}

impl WorkWindow {
    /// The window on the work of `common`, which opens since `job` takes a
    /// while and goes with the work. There is one for the program: opening it
    /// again brings it forward.
    #[must_use]
    pub fn window(common: Shared<Common>, job: u64) -> Window<WorkWindow> {
        let docd = common.get().docd().clone();
        WorkWindow { opened_for: Some(job), ..WorkWindow::new(common, docd) }.framed()
    }

    /// The same window, for a person who asked to see it: it stays when the
    /// work is done.
    #[must_use]
    pub fn by_hand(common: Shared<Common>) -> Window<WorkWindow> {
        common.get().note_work_asked_for(true);
        let docd = common.get().docd().clone();
        WorkWindow { by_hand: true, ..WorkWindow::new(common, docd) }.framed()
    }

    /// The window on the work of `common`, which says to `docd` what the
    /// person asks for.
    fn new(common: Shared<Common>, docd: Docd) -> WorkWindow {
        WorkWindow {
            common,
            docd,
            jobs: Vec::new(),
            chosen: None,
            notes: HashMap::new(),
            confirm: None,
            trouble: None,
            opened_for: None,
            saw_work: false,
            used: false,
            by_hand: false,
        }
    }

    fn framed(self) -> Window<WorkWindow> {
        Window::new(self).size(SIZE.0, SIZE.1).min_size(LEAST.0, LEAST.1).unique(())
    }

    /// Takes in how the list of jobs is now.
    fn follow(&mut self, cx: &mut Cx<WorkWindow>) {
        let common = self.common.get();
        let jobs = common.jobs();
        let rows = jobs.rows().to_vec();
        let is_over = self.opened_for.is_some_and(|job| jobs.is_off(job));
        self.saw_work |= is_over || jobs.under_way().next().is_some();
        drop(common);
        self.jobs = rows.iter().map(|row| row.doing.id).collect();
        self.notes.retain(|job, _| self.jobs.contains(job));
        for row in &rows {
            self.follow_job(row, cx);
        }
        self.keep_a_row_chosen(cx);
        let is_kept = self.used || self.common.get().is_work_asked_for();
        if self.jobs.is_empty() && self.saw_work && !is_kept {
            cx.close_window();
        }
    }

    /// Asks for what the job of `row` left out, once it ended. The names it
    /// waits for an answer about are asked about by the window that the work
    /// was asked for in: a question that opened from here, where nobody did
    /// anything, would open behind this window.
    fn follow_job(&mut self, row: &Row, cx: &mut Cx<WorkWindow>) {
        let job = row.doing.id;
        let note = self.notes.entry(job).or_default();
        if row.state != State::Running {
            note.speed.rest();
        }
        match row.state {
            State::Ended(_) if row.left > 0 && note.left.is_unasked() => {
                note.left = LeftOut::Reading;
                let docd = self.docd.clone();
                cx.spawn(async move { docd.left(job).await }, move |left| {
                    WorkCommand::Left(job, left)
                });
            }
            _ => {}
        }
    }

    /// Opens the window that asks about the `count` names taken in `job`.
    fn ask_about_names(&self, job: u64, count: u64, cx: &mut Cx<WorkWindow>) {
        cx.open_window(clashes::window(self.common.clone(), self.docd.clone(), job, count));
    }

    fn ask_for_password(&self, job: u64, cx: &mut Cx<WorkWindow>) {
        cx.open_window(locked::window(self.common.clone(), self.docd.clone(), job));
    }

    /// The keyboard is always on some row, if there is one.
    fn keep_a_row_chosen(&mut self, cx: &mut Cx<WorkWindow>) {
        if !self.chosen.is_some_and(|job| self.jobs.contains(&job)) {
            self.chosen = self.jobs.first().copied();
            if let Some(job) = self.chosen {
                cx.focus(Block::id(job));
            }
        }
    }

    /// The arrows: from the row of `job` to the next one, or the one before.
    fn walk(&mut self, job: u64, down: bool, cx: &mut Cx<WorkWindow>) {
        let Some(at) = self.jobs.iter().position(|&other| other == job) else { return };
        let next = if down { at.checked_add(1) } else { at.checked_sub(1) };
        if let Some(&next) = next.and_then(|next| self.jobs.get(next)) {
            self.chosen = Some(next);
            cx.focus(Block::id(next));
        }
    }

    fn row_of(&self, job: u64) -> Option<Row> {
        self.common.get().jobs().get(job).cloned()
    }

    /// Says `saying` to the job `job`.
    fn say(&mut self, job: u64, saying: Saying, cx: &mut Cx<WorkWindow>) {
        self.trouble = None;
        let docd = self.docd.clone();
        cx.spawn(async move { docd.say(job, saying).await }, WorkCommand::Told);
    }

    /// Does what the job `job` left out once more.
    fn again(&mut self, job: u64, administrator: bool, cx: &mut Cx<WorkWindow>) {
        self.trouble = None;
        let told = self.docd.again(job, administrator);
        cx.stream(told, move |step| WorkCommand::Again(job, step));
    }

    /// docd told something of the second try at what `job` left out.
    fn tried_again(&mut self, job: u64, step: Step, cx: &mut Cx<WorkWindow>) {
        match step {
            Step::Names { job, count } => self.ask_about_names(job, count, cx),
            Step::Locked { job } => self.ask_for_password(job, cx),
            // The new job stands for what was left: the old row has said its
            // part. A job tells its end after its number.
            Step::Job(_) | Step::GoesOn | Step::Ended(_) => {
                let note = self.notes.entry(job).or_default();
                if !std::mem::replace(&mut note.tried, true) {
                    self.say(job, Saying::Seen, cx);
                }
            }
            // Somebody who closed the prompt needs no word of it.
            Step::Refused(failure) if failure.is_canceled() => {}
            Step::Refused(failure) => self.refused(&failure),
            Step::Lost => self.trouble = Some(words::lost()),
        }
    }

    fn refused(&mut self, failure: &work::Failure) {
        self.trouble = Some(words::refused(failure, self.common.get().places()));
    }

    /// Space: pauses the job, or has it go on.
    fn pause_or_go(&mut self, job: u64, cx: &mut Cx<WorkWindow>) {
        if let Some(saying) = self.row_of(job).and_then(|row| space(&row)) {
            self.say(job, saying, cx);
        }
    }

    /// Delete: takes the row of `job` away. What would lose something is
    /// asked about first.
    fn delete(&mut self, job: u64, cx: &mut Cx<WorkWindow>) {
        let Some(row) = self.row_of(job) else { return };
        match row.state {
            State::Ended(_) => self.say(job, Saying::Seen, cx),
            State::Stopping => {}
            State::CutOff => self.confirm = Some(job),
            _ if begun(&row) => self.confirm = Some(job),
            _ => self.say(job, Saying::Stop, cx),
        }
    }

    /// The question before a stop was answered.
    fn confirmed(&mut self, stop: bool, cx: &mut Cx<WorkWindow>) {
        let Some(job) = self.confirm.take() else { return };
        let state = self.common.get().jobs().get(job).map(|row| row.state.clone());
        match state {
            Some(State::CutOff) if stop => self.say(job, Saying::Seen, cx),
            // One that ended meanwhile has nothing to stop.
            Some(State::Ended(_)) | None => {}
            Some(_) if stop => self.say(job, Saying::Stop, cx),
            Some(_) => {}
        }
        cx.focus(Block::id(job));
    }

    /// Measures how fast each running job goes.
    fn measure(&mut self, now: DateTime) {
        let common = self.common.get();
        for row in common.jobs().rows() {
            if let Some(progress) = &row.progress
                && row.state == State::Running
            {
                self.notes.entry(row.doing.id).or_default().speed.sample(now, progress.bytes);
            }
        }
    }

    /// The window's title. The taskbar shows how far the work is by itself,
    /// also with no window of Atlas open.
    fn title(&self) -> Text {
        let common = self.common.get();
        let Some(first) = common.jobs().under_way().next() else {
            return t!("atlas-work-title-none");
        };
        let what = short(first, &common);
        match work::jobs::progress(first) {
            Some(done) => {
                let percent = (f64::from(done).min(row::MOST) * 100.0).floor() as u64;
                t!("atlas-work-title", what = what, percent = percent)
            }
            None => what,
        }
    }

    /// The rows, or that there are none.
    fn rows(&self) -> Element<WorkCommand> {
        if self.jobs.is_empty() {
            let none = text(t!("atlas-work-none"));
            return col![spacer(), none, spacer()].align(Align::Center).width(Length::Fill);
        }
        let rows = col(self.jobs.iter().map(|&job| self.row(job))).spacing(0.0);
        scroll(rows).into_element()
    }

    /// The line at the foot: that closing loses nothing, and the button.
    fn foot() -> Element<WorkCommand> {
        let row = row![
            text(t!("atlas-work-closing")).caption().width(Length::Fill),
            button(WorkCommand::Close),
        ];
        look::foot(row.align(Align::Center).spacing(Space::Unrelated))
    }

    /// The question before a stop that loses something.
    fn question(&self) -> Option<Dialog<WorkCommand>> {
        let job = self.confirm?;
        let cut_off = self.common.get().jobs().get(job)?.state == State::CutOff;
        let (large, below) = if cut_off {
            (t!("atlas-work-leave-question"), t!("atlas-work-leave-question-below"))
        } else {
            (t!("atlas-work-stop-question"), t!("atlas-work-stop-question-below"))
        };
        Some(
            task_dialog(large)
                .content(below)
                .button(WorkCommand::Confirm(true))
                .on_cancel(WorkCommand::Confirm(false))
                .cancel_words(t!("atlas-work-keep")),
        )
    }
}

/// What Space says to the job of `row`, if it says anything.
fn space(row: &Row) -> Option<Saying> {
    match row.state {
        State::Running => Some(Saying::Pause),
        State::Paused | State::Held { .. } | State::CutOff => Some(Saying::Go),
        _ => None,
    }
}

/// Whether a stop of the job of `row` would throw something away: the part
/// of the file it is at.
fn begun(row: &Row) -> bool {
    row.progress.as_ref().is_some_and(|progress| progress.bytes > 0)
}

/// What a job does without where it comes from: "Copying 14 items to
/// SANDISK", which a window's title has room for.
fn short(row: &Row, common: &Common) -> Text {
    let mut row = row.clone();
    row.doing.from = None;
    words::doing(&row, common.places())
}

impl Component for WorkWindow {
    type Command = WorkCommand;

    fn view(&self) -> Element<WorkCommand> {
        let trouble = self.trouble.clone().map(|why| info_bar(InfoKind::Error, why));
        col![trouble, self.rows().height(Length::Fill), WorkWindow::foot()]
            .spacing(0.0)
            .window_title(self.title())
            .dialog(self.question())
            .offer(WorkCommand::Close)
    }

    fn start(&self, cx: &mut Cx<WorkWindow>) {
        // Only a window that opens comes here, and not one that brought
        // another forward: that one hears of it through `common`.
        self.common.get().note_work_asked_for(self.by_hand);
        // What the list holds already is followed as each change is.
        cx.spawn(async {}, |()| WorkCommand::Jobs);
    }

    fn run(&mut self, command: WorkCommand, cx: &mut Cx<WorkWindow>) {
        self.used |= command.is_the_persons();
        match command {
            WorkCommand::Close => cx.close_window(),
            WorkCommand::Jobs => self.follow(cx),
            WorkCommand::Tick(now) => self.measure(now),
            WorkCommand::Choose(job) => self.chosen = Some(job),
            WorkCommand::Walk(job, down) => self.walk(job, down, cx),
            WorkCommand::PauseOrGo(job) => self.pause_or_go(job, cx),
            WorkCommand::Delete(job) => self.delete(job, cx),
            WorkCommand::Confirm(stop) => self.confirmed(stop, cx),
            WorkCommand::Say(job, saying, _) => self.say(job, saying, cx),
            WorkCommand::Again(job, step) => self.tried_again(job, step, cx),
            WorkCommand::TryAgain(job, administrator) => self.again(job, administrator, cx),
            WorkCommand::Answer(job) => {
                let state = self.common.get().jobs().get(job).map(|row| row.state.clone());
                match state {
                    Some(State::Clashes(count)) => self.ask_about_names(job, count, cx),
                    Some(State::Locked { .. }) => self.ask_for_password(job, cx),
                    _ => {}
                }
            }
            WorkCommand::More(job, more) => self.notes.entry(job).or_default().more = more,
            WorkCommand::Left(job, Ok(left)) => {
                self.notes.entry(job).or_default().left = LeftOut::read(left);
            }
            WorkCommand::Left(job, Err(failure)) => {
                self.notes.entry(job).or_default().left = LeftOut::Unread;
                self.refused(&failure);
            }
            WorkCommand::CopyList(job) => self.copy_list(job, cx),
            WorkCommand::Told(Ok(())) => {}
            WorkCommand::Told(Err(failure)) => self.refused(&failure),
        }
    }

    fn subscriptions(&self) -> Subscriptions<WorkCommand> {
        let runs = self.common.get().jobs().rows().iter().any(|row| row.state == State::Running);
        subscriptions![
            subscription::changes(&self.common, WorkCommand::Jobs),
            runs.then(|| subscription::every(MEASURE, WorkCommand::Tick)),
        ]
    }
}

/// A line across the window, between two parts of it.
fn separator_line<C: Commands>() -> Element<C> {
    canvas(|painter, cx| {
        let line = Rect::new(Point::new(0.0, 0.0), Size::new(cx.size().width, 1.0));
        painter.fill(&line, cx.color(dukui::style::Token::Border));
    })
    .into_element()
    .height(Length::Fixed(1.0))
    .width(Length::Fill)
}
