// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window with the month's deals, where a day that was missed can be made
//! up for a week.

use dukui::prelude::*;
use dukui::style::ControlSize;
use dukui::{Choices, Sender};

use super::book::Book;
use super::window::AppCommand;
use super::words;
use crate::kept::Results;
use crate::rules::{Deal, Kind};
use crate::solver::{self, Stop};

/// The days for which a missed one can be made up.
const MADE_UP_DAYS: i64 = 7;

/// The window with the month's deals.
pub(crate) struct Days {
    book: Shared<Book>,
    /// The day that is chosen.
    day: Date,
    /// The deal of that day, once it is worked out.
    deal: Option<Deal>,
    /// Stops the work on a deal that is not waited for any more.
    stop: Stop,
    /// The game's window, which plays it.
    game: Option<Sender<AppCommand>>,
}

impl Days {
    /// The window with today chosen, whose deal `game` plays.
    pub(crate) fn new(game: Sender<AppCommand>) -> Days {
        Days { game: Some(game), ..Days::alone(system::today()) }
    }

    /// The window with `day` chosen and no game's window beside it, which
    /// plays nothing.
    pub(crate) fn alone(day: Date) -> Days {
        Days { book: Shared::of_app(), day, deal: None, stop: Stop::default(), game: None }
    }

    /// Why the chosen day can't be played, if so.
    fn missed(&self) -> Option<Text> {
        match self.day.days_until(system::today()) {
            ..0 => Some(t!("day-is-to-come")),
            0..=MADE_UP_DAYS => None,
            _ => Some(t!("day-too-long-ago")),
        }
    }

    /// Works out the deal of the chosen day where its number is worth
    /// saying: that of FreeCell alone, which other programs count alike.
    fn work_out(&mut self, cx: &mut Cx<Days>) {
        let day = self.day;
        self.deal = None;
        let stop = self.stop.renew();
        if Kind::of_day(day) == Kind::FreeCell && self.missed().is_none() {
            let work = move || solver::today(day, &stop);
            cx.spawn_blocking(work, move |deal| DaysCommand::WorkedOut(day, deal)).latest("deal");
        }
    }

    /// The chosen day's solitaire, and how it went.
    fn said(&self) -> Text {
        let kind = Kind::of_day(self.day);
        let game = match self.deal {
            Some(deal) => t!("day-deal", game = kind.label(), number = deal.number),
            None => kind.label(),
        };
        let results = &self.book.get().results;
        match results.day(self.day) {
            None if self.day > system::today() => t!("day-to-come", game = game),
            None => t!("day-not-played", game = game),
            Some(day) if day.won => t!("day-won", game = game),
            Some(_) => t!("day-not-won", game = game),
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
    /// Plays the deal of the chosen day.
    #[command(not_scriptable)]
    Play,
    /// The deal of this day was worked out.
    #[command(internal)]
    WorkedOut(Date, Option<Deal>),
}

impl Component for Days {
    type Command = DaysCommand;

    fn start(&self, cx: &mut Cx<Days>) {
        cx.run_next(DaysCommand::Choose(self.day));
    }

    fn view(&self) -> Element<DaysCommand> {
        let book = self.book.get();
        let won = book.results.days.iter().filter(|day| day.won).map(|day| day.day);
        let muted = |words: Text| text(words).color(Token::Muted);
        let content = col![
            calendar(self.day, DaysCommand::Choose).marked(won).tiles().align_self(Align::Start),
            muted(so_far(&book.results, self.day)),
            divider(),
            col![text(words::day(self.day)).subheading(), muted(self.said())].spacing(2.0),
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
            DaysCommand::Choose(day) => {
                self.day = day;
                self.work_out(cx);
            }
            DaysCommand::WorkedOut(day, deal) => {
                if day == self.day {
                    self.deal = deal;
                }
            }
            DaysCommand::Play => {
                if let Some(game) = &self.game {
                    game.send(AppCommand::PlayDay(self.day));
                }
                cx.close_window();
            }
        }
    }
}

/// How many of the days of the month of `day` were won, up to today.
fn so_far(results: &Results, day: Date) -> Text {
    let first = day.first_of_month();
    let today = system::today();
    if first > today {
        return t!("month-to-come");
    }
    // Today counts once it is won: a day that has just begun is not missed.
    let is_won = |day| results.day(day).is_some_and(|kept| kept.won);
    let over = if is_won(today) { today } else { today.plus_days(-1).max(first) };
    let last = first.plus_days(i64::from(first.days_in_month()) - 1).min(over);
    let of = first.days_until(last) + 1;
    let won = (0..of).filter(|&on| is_won(first.plus_days(on))).count();
    t!("days-so-far", won = won, of = of)
}
