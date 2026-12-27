// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window with the month's boards, where a day that was missed can be
//! made up for a week.

use dukui::Sender;
use dukui::prelude::*;
use dukui::style::ControlSize;

use super::book::Book;
use super::window::AppCommand;
use super::words;
use crate::kept::Results;

/// For how many days a missed one can still be made up.
const MADE_UP_DAYS: i64 = 7;

/// The window with the month's boards.
pub(crate) struct Days {
    book: Shared<Book>,
    /// The day that is chosen.
    day: Date,
    /// The game's window, which plays it.
    game: Option<Sender<AppCommand>>,
}

impl Days {
    /// The window with today chosen, whose board `game` plays.
    pub(crate) fn new(game: Sender<AppCommand>) -> Days {
        Days { game: Some(game), ..Days::alone(system::today()) }
    }

    /// The window with `day` chosen and no game's window beside it, which
    /// plays nothing.
    pub(crate) fn alone(day: Date) -> Days {
        Days { book: Shared::of_app(), day, game: None }
    }

    /// Why the chosen day can't be played, if so.
    fn missed(&self) -> Option<Text> {
        match self.day.days_until(system::today()) {
            ..0 => Some(t!("day-to-come")),
            0..=MADE_UP_DAYS => None,
            _ => Some(t!("day-too-long-ago")),
        }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "days")]
pub(crate) enum DaysCommand {
    /// Chooses the day of this date.
    #[command(view)]
    Choose(Date),
    /// Plays the board of the chosen day.
    #[command(not_scriptable)]
    Play,
}

impl Component for Days {
    type Command = DaysCommand;

    fn view(&self) -> Element<DaysCommand> {
        let book = self.book.get();
        let cleared = book.results.days.iter().map(|day| day.day);
        let muted = |words: Text| text(words).color(Token::Muted);
        let content = col![
            calendar(self.day, DaysCommand::Choose)
                .marked(cleared)
                .tiles()
                .align_self(Align::Start),
            muted(so_far(&book.results, self.day)),
            divider(),
            col![text(words::day(self.day)).subheading(), muted(said_of(&book.results, self.day))]
                .spacing(2.0),
            button(DaysCommand::Play)
                .prominent()
                .control_size(ControlSize::Scene)
                .align_self(Align::Start),
        ];
        scroll(content.spacing(14.0))
            .around(Inset::page())
            .model(&self.book)
            .window_title(t!("days-window"))
    }

    fn command_state(&self, command: &DaysCommand) -> CommandState {
        match (command, self.missed()) {
            (DaysCommand::Play, Some(reason)) => CommandState::unavailable(reason),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: DaysCommand, cx: &mut Cx<Days>) {
        match command {
            DaysCommand::Choose(day) => self.day = day,
            DaysCommand::Play => {
                if let Some(game) = &self.game {
                    game.send(AppCommand::PlayDay(self.day));
                }
                cx.close_window();
            }
        }
    }
}

/// How many of the days of the month of `day` were cleared, up to today.
fn so_far(results: &Results, day: Date) -> Text {
    let first = day.first_of_month();
    let today = system::today();
    if first > today {
        return t!("month-to-come");
    }
    // Today counts once it is cleared: a day that has just begun is not missed.
    let over = if results.day(today).is_some() { today } else { today.plus_days(-1).max(first) };
    let last = first.plus_days(i64::from(first.days_in_month()) - 1).min(over);
    let of = first.days_until(last) + 1;
    let cleared = results.days.iter().filter(|kept| (first..=last).contains(&kept.day)).count();
    t!("days-so-far", cleared = cleared, of = of)
}

/// How the board of `day` went.
fn said_of(results: &Results, day: Date) -> Text {
    match results.day(day) {
        None if day > system::today() => t!("day-to-come"),
        None => t!("day-not-played"),
        Some(kept) => match kept.ms {
            Some(ms) => t!("day-cleared-in", time = words::time(u64::from(ms))),
            None => t!("day-cleared"),
        },
    }
}
