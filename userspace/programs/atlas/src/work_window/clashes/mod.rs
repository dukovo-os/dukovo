// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window that asks what becomes of the names a job found taken. The
//! work has done everything else by then and waits: closing the window
//! leaves it waiting, and its row has a button that brings this back.
//!
//! `choices` keeps what was chosen and makes the answer of it, `rows` draws
//! the list of the two files with each name, `same` finds those that hold
//! the same, and `one` is the small question when there is only one.

mod choices;
mod one;
mod rows;
mod same;

use std::collections::{HashMap, HashSet};

use dukui::Attributes;
use dukui::prelude::*;
use file_kit::work::{Docd, Failure};
use file_work::ask::{Saying, State};
use file_work::said::{Choice, Clash};

use crate::common::Common;
pub(super) use choices::Choices;

/// How large the window with the list opens, in points.
const SIZE: (f64, f64) = (842.0, 482.0);
/// How large the one question opens.
const SMALL: (f64, f64) = (340.0, 180.0);
/// How small either can be made.
const LEAST: (f64, f64) = (360.0, 180.0);

/// The window on the `count` names that the job `job` found taken. There is
/// one for each job.
pub(super) fn window(common: Shared<Common>, docd: Docd, job: u64, count: u64) -> Window<Clashes> {
    let size = if count == 1 { SMALL } else { SIZE };
    let clashes = Clashes {
        common,
        docd,
        job,
        found: Found::Reading,
        choices: Choices::default(),
        now: dukui::system::now(),
        trouble: None,
    };
    Window::new(clashes).size(size.0, size.1).min_size(LEAST.0, LEAST.1).unique(job)
}

/// What is known of the names.
enum Found {
    /// docd is being asked.
    Reading,
    /// docd did not say: the bar above says why.
    Unread,
    /// The names, the numbers that are the rows of the list, and where in
    /// them each number stands.
    Read(Vec<Clash>, Vec<u32>, HashMap<u32, usize>),
}

/// What a row offers for its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub(super) enum RowChoice {
    /// The file that is there makes way.
    Replace,
    /// The new one gets another name.
    KeepBoth,
    /// The new one stays where it is.
    LeaveOut,
}

impl From<RowChoice> for Choice {
    fn from(choice: RowChoice) -> Choice {
        match choice {
            RowChoice::Replace => Choice::Replace,
            RowChoice::KeepBoth => Choice::KeepBoth,
            RowChoice::LeaveOut => Choice::LeaveOut,
        }
    }
}

impl From<Choice> for RowChoice {
    fn from(choice: Choice) -> RowChoice {
        match choice {
            Choice::Replace | Choice::ReplaceOlder => RowChoice::Replace,
            Choice::KeepBoth => RowChoice::KeepBoth,
            Choice::LeaveOut => RowChoice::LeaveOut,
        }
    }
}

/// The window on the names of one job.
pub(super) struct Clashes {
    common: Shared<Common>,
    docd: Docd,
    job: u64,
    found: Found,
    choices: Choices,
    /// The instant dates are said beside.
    now: DateTime,
    trouble: Option<Text>,
}

/// What reaches the window.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ClashCommand {
    /// The names were read, or were not.
    Found(Result<Vec<Clash>, Failure>),
    /// The names were found whose two files hold the same.
    Same(HashSet<u32>),
    /// The list of jobs changed.
    Jobs,
    /// One name is to be handled so.
    Set(u32, RowChoice),
    /// All of them are.
    All(Choice),
    /// Whether files that hold the same are left out first.
    LeaveSame(bool),
    /// The answer is given as it stands.
    GoOn,
    /// The only name is handled so, at once.
    One(Choice),
    /// Escape: the only file is left out, and many wait to be asked again.
    Escape,
    /// The whole job ends, asked for under these words.
    Stop(Text),
    /// docd took the answer, or why it did not.
    Told(Result<(), Failure>),
}

impl Commands for ClashCommand {
    fn id(&self) -> &'static str {
        match self {
            ClashCommand::Found(_) => "atlas-clash.found",
            ClashCommand::Same(_) => "atlas-clash.same",
            ClashCommand::Jobs => "atlas-clash.jobs",
            ClashCommand::Set(..) => "atlas-clash.set",
            ClashCommand::All(_) => "atlas-clash.all",
            ClashCommand::LeaveSame(_) => "atlas-clash.leave-same",
            ClashCommand::GoOn => "atlas-clash.go-on",
            ClashCommand::One(_) => "atlas-clash.one",
            ClashCommand::Escape => "atlas-clash.escape",
            ClashCommand::Stop(_) => "atlas-clash.stop",
            ClashCommand::Told(_) => "atlas-clash.told",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ClashCommand::Escape => Attributes::new().shortcuts(&["Escape"]),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            ClashCommand::All(Choice::Replace) => t!("atlas-clash-replace"),
            ClashCommand::All(Choice::KeepBoth) => t!("atlas-clash-keep-both"),
            ClashCommand::All(Choice::LeaveOut) => t!("atlas-clash-leave-out"),
            ClashCommand::All(Choice::ReplaceOlder) => t!("atlas-clash-replace-older"),
            ClashCommand::One(Choice::Replace) => t!("atlas-clash-replace"),
            ClashCommand::One(Choice::KeepBoth) => t!("atlas-clash-keep-both"),
            ClashCommand::One(_) => t!("atlas-clash-leave-out"),
            ClashCommand::LeaveSame(_) => t!("atlas-clash-same"),
            ClashCommand::GoOn => t!("atlas-work-go"),
            ClashCommand::Stop(words) => words.clone(),
            ClashCommand::Escape => t!("atlas-clash-later"),
            _ => return None,
        })
    }
}

impl SetsValue<bool> for ClashCommand {
    fn with_value(self, value: bool) -> ClashCommand {
        match self {
            ClashCommand::LeaveSame(_) => ClashCommand::LeaveSame(value),
            other => other,
        }
    }
}

impl SetsValue<RowChoice> for ClashCommand {
    fn with_value(self, value: RowChoice) -> ClashCommand {
        match self {
            ClashCommand::Set(id, _) => ClashCommand::Set(id, value),
            other => other,
        }
    }
}

impl Clashes {
    /// The names, once they are read.
    fn all(&self) -> &[Clash] {
        match &self.found {
            Found::Read(all, _, _) => all,
            Found::Reading | Found::Unread => &[],
        }
    }

    fn ids(&self) -> &[u32] {
        match &self.found {
            Found::Read(_, ids, _) => ids,
            Found::Reading | Found::Unread => &[],
        }
    }

    fn get(&self, id: u32) -> Option<&Clash> {
        match &self.found {
            Found::Read(all, _, at) => at.get(&id).and_then(|&at| all.get(at)),
            Found::Reading | Found::Unread => None,
        }
    }

    fn found(&mut self, found: Result<Vec<Clash>, Failure>, cx: &mut Cx<Clashes>) {
        match found {
            Ok(all) => {
                let ids = all.iter().map(|clash| clash.id).collect::<Vec<_>>();
                let at = ids.iter().enumerate().map(|(at, &id)| (id, at)).collect();
                if ids.len() > 1 {
                    cx.focus(rows::LIST);
                    let pairs = same::pairs(&all);
                    cx.spawn_blocking(move || same::among(&pairs), ClashCommand::Same);
                }
                self.found = Found::Read(all, ids, at);
            }
            Err(failure) => {
                self.found = Found::Unread;
                self.refused(&failure);
            }
        }
    }

    fn refused(&mut self, failure: &Failure) {
        self.trouble = Some(file_kit::work::words::refused(failure, self.common.get().places()));
    }

    fn answer(&mut self, saying: Saying, cx: &mut Cx<Clashes>) {
        self.trouble = None;
        let (docd, job) = (self.docd.clone(), self.job);
        cx.spawn(async move { docd.say(job, saying).await }, ClashCommand::Told);
    }

    /// The job was answered from elsewhere, stopped or gone: there is
    /// nothing left to ask.
    fn follow(&mut self, cx: &mut Cx<Clashes>) {
        let state = self.common.get().jobs().get(self.job).map(|row| row.state.clone());
        if !matches!(state, Some(State::Clashes(_))) {
            cx.close_window();
        }
    }

    /// What the job does, as the window's title.
    fn title(&self) -> Text {
        let common = self.common.get();
        match common.jobs().get(self.job) {
            Some(row) => super::short(row, &common),
            None => t!("atlas-work-title-none"),
        }
    }
}

impl Component for Clashes {
    type Command = ClashCommand;

    fn view(&self) -> Element<ClashCommand> {
        let trouble = self.trouble.clone().map(|why| info_bar(InfoKind::Error, why));
        let body = match &self.found {
            Found::Reading => col![text(t!("atlas-clash-reading")).caption()]
                .padding(Space::Margin)
                .into_element(),
            Found::Unread => {
                col![spacer(), row![spacer(), button(ClashCommand::Escape)]].padding(Space::Margin)
            }
            Found::Read(all, ..) if all.len() == 1 => self.one(),
            Found::Read(..) => Clashes::many(),
        };
        col![trouble, body.height(Length::Fill)]
            .spacing(0.0)
            .window_title(self.title())
            .offer(ClashCommand::Escape)
    }

    fn start(&self, cx: &mut Cx<Clashes>) {
        let (docd, job) = (self.docd.clone(), self.job);
        cx.spawn(async move { docd.clashes(job).await }, ClashCommand::Found);
    }

    fn run(&mut self, command: ClashCommand, cx: &mut Cx<Clashes>) {
        match command {
            ClashCommand::Found(found) => self.found(found, cx),
            ClashCommand::Same(same) => self.choices.same = same,
            ClashCommand::Jobs => self.follow(cx),
            ClashCommand::Set(id, choice) => self.choices.set(id, choice.into()),
            ClashCommand::All(choice) => self.choices.set_all(choice),
            ClashCommand::LeaveSame(leave) => self.choices.leave_same = leave,
            ClashCommand::GoOn => {
                let answer = self.choices.answer(self.all());
                self.answer(Saying::Answer(answer), cx);
            }
            ClashCommand::One(choice) => {
                self.answer(Saying::Answer(choices::for_all(choice)), cx);
            }
            ClashCommand::Escape if self.all().len() == 1 => {
                self.answer(Saying::Answer(choices::for_all(Choice::LeaveOut)), cx);
            }
            ClashCommand::Escape => cx.close_window(),
            ClashCommand::Stop(_) => self.answer(Saying::Stop, cx),
            ClashCommand::Told(Ok(())) => cx.close_window(),
            ClashCommand::Told(Err(failure)) => self.refused(&failure),
        }
    }

    fn subscriptions(&self) -> Subscriptions<ClashCommand> {
        subscriptions![subscription::changes(&self.common, ClashCommand::Jobs)]
    }
}
