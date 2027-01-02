// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small window that asks for the password of an archive. The work holds
//! still until it has it: closing the window leaves it so, and its row has a
//! button that brings this back.
//!
//! docd only passes a password on. Whether it is the right one shows when
//! the archive is read on: the window waits a moment for that, so that a
//! wrong one is said where it was typed.

use std::time::Duration;

use dukui::Attributes;
use dukui::format;
use dukui::icon;
use dukui::prelude::*;
use file_kit::work::{Docd, Failure, words};
use file_work::archive::Password;
use file_work::ask::{Row, Saying, State};
use file_work::plan::Act;
use file_work::split;

use crate::common::Common;

/// How large the window opens, and how small it can be made, in points.
const SIZE: (f64, f64) = (400.0, 190.0);
const LEAST: (f64, f64) = (340.0, 180.0);
/// How large its sign is.
const SIGN: f64 = 32.0;
/// The field, for the keyboard.
const FIELD: &str = "atlas.locked";
/// How long a password that was given is taken for wrong still.
const PATIENCE: Duration = Duration::from_secs(2);

/// The window that asks for the password that the job `job` waits for. There
/// is one for each job.
#[must_use]
pub fn window(common: Shared<Common>, docd: Docd, job: u64) -> Window<Locked> {
    let mut locked = Locked {
        common,
        docd,
        job,
        archive: String::new(),
        wrong: false,
        typed: Secret::default(),
        given: None,
        trouble: None,
    };
    locked.hear();
    Window::new(locked).size(SIZE.0, SIZE.1).min_size(LEAST.0, LEAST.1).unique(("locked", job))
}

/// The window.
pub struct Locked {
    common: Shared<Common>,
    docd: Docd,
    job: u64,
    /// The path of the archive that the job asks about.
    archive: String,
    /// Whether the password that it had last was wrong.
    wrong: bool,
    typed: Secret,
    /// The password that the job tries, if one was given.
    given: Option<Given>,
    trouble: Option<Text>,
}

/// A password that was given to the job.
struct Given {
    /// Until when it may turn out to be wrong.
    until: DateTime,
    /// How many bytes the job had done before.
    bytes: u64,
    /// Whether the job went on with it.
    is_tried: bool,
}

/// What reaches the window.
#[derive(Clone, Debug, PartialEq)]
pub enum LockedCommand {
    /// This was typed.
    Typed(Secret),
    /// The job is to go on with it.
    Go,
    /// The person answers later.
    Later,
    /// The job is to stop.
    Stop,
    /// docd took the answer, or why it did not.
    Told(Result<(), Failure>),
    /// The list of jobs changed.
    Jobs,
    /// The password was not refused for a while.
    Taken,
}

impl Commands for LockedCommand {
    fn id(&self) -> &'static str {
        match self {
            LockedCommand::Typed(_) => "atlas-locked.typed",
            LockedCommand::Go => "atlas-locked.go",
            LockedCommand::Later => "atlas-locked.later",
            LockedCommand::Stop => "atlas-locked.stop",
            LockedCommand::Told(_) => "atlas-locked.told",
            LockedCommand::Jobs => "atlas-locked.jobs",
            LockedCommand::Taken => "atlas-locked.taken",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            LockedCommand::Later => Attributes::new().shortcuts(&["Escape"]),
            LockedCommand::Go => Attributes::new(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            LockedCommand::Typed(_) => t!("atlas-pack-password"),
            LockedCommand::Go => t!("atlas-work-go"),
            LockedCommand::Later => t!("atlas-clash-later"),
            LockedCommand::Stop => t!("atlas-work-stop"),
            _ => return None,
        })
    }
}

impl SetsValue<Secret> for LockedCommand {
    fn with_value(self, value: Secret) -> LockedCommand {
        match self {
            LockedCommand::Typed(_) => LockedCommand::Typed(value),
            other => other,
        }
    }
}

impl Locked {
    fn row(&self) -> Option<Row> {
        self.common.get().jobs().get(self.job).cloned()
    }

    fn say(&mut self, saying: Saying, cx: &mut Cx<Locked>) {
        self.trouble = None;
        let (docd, job) = (self.docd.clone(), self.job);
        cx.spawn(async move { docd.say(job, saying).await }, LockedCommand::Told);
    }

    /// Gives the job what is typed.
    fn give(&mut self, cx: &mut Cx<Locked>) {
        let bytes = self.row().map_or(0, |row| bytes(&row));
        let until = dukui::system::now() + PATIENCE;
        self.given = Some(Given { until, bytes, is_tried: false });
        self.say(Saying::Password(Password(self.typed.expose_secret().to_owned())), cx);
    }

    /// The job changed: it asks again, goes on, or is gone.
    fn follow(&mut self, cx: &mut Cx<Locked>) {
        self.hear();
        let row = self.row();
        match (row.as_ref().map(|row| &row.state), &mut self.given) {
            (Some(State::Locked { .. }), Some(given)) if given.is_tried => {
                self.given = None;
                self.typed = Secret::default();
                cx.focus(FIELD);
            }
            (Some(State::Locked { .. }), _) => {}
            (Some(State::Running | State::Waiting), Some(given)) => {
                given.is_tried = true;
                if row.is_some_and(|row| bytes(&row) > given.bytes) {
                    cx.close_window();
                }
            }
            // It ended, or was answered or stopped from elsewhere.
            _ => cx.close_window(),
        }
    }

    /// Takes in what the job asks for, if it asks.
    fn hear(&mut self) {
        if let Some(State::Locked { path, wrong }) = self.row().map(|row| row.state) {
            (self.archive, self.wrong) = (path, wrong);
        }
    }

    fn title(&self) -> Text {
        match self.row() {
            Some(row) => super::short(&row, &self.common.get()),
            None => t!("atlas-work-title-none"),
        }
    }
}

/// How many bytes the job of `row` has done.
fn bytes(row: &Row) -> u64 {
    row.progress.as_ref().map_or(0, |progress| progress.bytes)
}

impl Component for Locked {
    type Command = LockedCommand;

    fn view(&self) -> Element<LockedCommand> {
        let trouble = self.trouble.clone().map(|why| info_bar(InfoKind::Error, why));
        let name = split(&self.archive).map_or(&*self.archive, |(_, name)| name);
        let name = format::file_name(name).into_owned();
        let wrong = self.wrong && self.given.is_none();
        let packs = self.row().is_some_and(|row| matches!(row.doing.act, Act::Pack(_)));
        let below = if packs { t!("atlas-locked-pack") } else { t!("atlas-locked-below") };
        let sign = icon::decorative("lock")
            .into_element()
            .width(Length::Fixed(SIGN))
            .height(Length::Fixed(SIGN));
        let field = password_field(&self.typed, LockedCommand::Typed)
            .error(wrong.then(|| t!("atlas-locked-wrong")))
            .on_submit(LockedCommand::Go)
            .into_element()
            .id(FIELD)
            .initial_focus()
            .width(Length::Fill);
        let said = col![
            text(t!("atlas-locked", name = name)).heading().into_element(),
            text(below).caption().into_element(),
            field,
        ]
        .spacing(Space::Related)
        .width(Length::Fill);
        let buttons =
            row![spacer(), button(LockedCommand::Stop), button(LockedCommand::Go).primary(),];
        let body = col![
            row![sign, said].spacing(Space::Unrelated).align(Align::Start),
            spacer(),
            buttons.spacing(Space::Related),
        ]
        .spacing(Space::Unrelated)
        .padding(Space::Margin);
        col![trouble, body.height(Length::Fill)]
            .spacing(0.0)
            .window_title(self.title())
            .offer(LockedCommand::Later)
    }

    fn run(&mut self, command: LockedCommand, cx: &mut Cx<Locked>) {
        match command {
            LockedCommand::Typed(typed) => self.typed = typed,
            LockedCommand::Go if self.typed.is_empty() || self.given.is_some() => {}
            LockedCommand::Go => self.give(cx),
            LockedCommand::Later | LockedCommand::Taken => cx.close_window(),
            LockedCommand::Stop => self.say(Saying::Stop, cx),
            LockedCommand::Told(Ok(())) => {}
            LockedCommand::Told(Err(failure)) => {
                self.given = None;
                self.trouble = Some(words::refused(&failure, self.common.get().places()));
            }
            LockedCommand::Jobs => self.follow(cx),
        }
    }

    fn command_state(&self, command: &LockedCommand) -> CommandState {
        match command {
            LockedCommand::Go if self.given.is_some() => {
                CommandState::unavailable(t!("atlas-locked-tries"))
            }
            LockedCommand::Go if self.typed.is_empty() => {
                CommandState::unavailable(t!("atlas-locked-empty"))
            }
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<LockedCommand> {
        let until = self.given.as_ref().filter(|given| given.is_tried).map(|given| given.until);
        subscriptions![
            subscription::changes(&self.common, LockedCommand::Jobs),
            until.map(|until| subscription::at(until, |_| LockedCommand::Taken)),
        ]
    }
}
