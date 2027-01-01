// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Statistics window: all games together, the best times of a size and
//! a kind, and today's boards, each on a page of its own.
//!
//! It reads the book and changes nothing but by "Start over…", which asks
//! and which Undo takes back.

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::{Choices, TextTable};

use super::book::{Book, BookCommand};
use super::words;
use crate::kept::{Best, Counts, Day, Results};
use crate::pictures;
use crate::preferences::BoardSize;
use crate::rules::Kind;

/// The least width of a counted tile.
const TILE: f64 = 118.0;
/// The days that are listed.
const LAST_DAYS: usize = 31;

/// A page of the statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub(crate) enum Sheet {
    /// All games together.
    #[default]
    All,
    /// The best times of a size and a kind.
    Times,
    /// Today's boards.
    Today,
}

fn icon(sheet: Sheet) -> &'static str {
    match sheet {
        Sheet::All => "input-gaming",
        Sheet::Times => "starred",
        Sheet::Today => "office-calendar",
    }
}

/// The window.
pub(crate) struct Statistics {
    book: Shared<Book>,
    sheet: Sheet,
    size: BoardSize,
    boards: Kind,
}

impl Statistics {
    /// The window, with the best times of `size` and `boards`.
    pub(crate) fn new(size: BoardSize, boards: Kind) -> Statistics {
        Statistics::of(Sheet::All, size, boards)
    }

    /// The same with the page `sheet` open.
    pub(crate) fn of(sheet: Sheet, size: BoardSize, boards: Kind) -> Statistics {
        Statistics { book: Shared::of_app(), sheet, size, boards }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "statistics", uses(BookCommand))]
pub(crate) enum StatisticsCommand {
    /// Shows a page of the statistics.
    #[command(view)]
    Show(Sheet),
    /// Shows the best times of boards of this size.
    #[command(view)]
    Size(BoardSize),
    /// Shows the best times of boards of this kind.
    #[command(view)]
    Boards(Kind),
    /// Copies the page's numbers to the clipboard.
    #[command(not_scriptable)]
    CopyAsText,
}

impl Component for Statistics {
    type Command = StatisticsCommand;

    fn view(&self) -> Element<StatisticsCommand> {
        let rows = Sheet::all().iter().map(|&sheet| nav_item(icon(sheet), sheet.label(), sheet));
        let page = self.page().spacing(14.0);
        let pages = nav_pane(&self.sheet, StatisticsCommand::Show, rows).beside(page);
        let buttons =
            button_row![button(StatisticsCommand::CopyAsText), button(BookCommand::StartOver)];
        col![
            pages.height(Length::Fill),
            divider(),
            buttons.padding(Inset::vertical(11.0).horizontal(16.0))
        ]
        .spacing(0.0)
        .model(&self.book)
        .window_title(t!("statistics-window"))
    }

    fn run(&mut self, command: StatisticsCommand, cx: &mut Cx<Statistics>) {
        match command {
            StatisticsCommand::Show(sheet) => self.sheet = sheet,
            StatisticsCommand::Size(size) => self.size = size,
            StatisticsCommand::Boards(boards) => self.boards = boards,
            StatisticsCommand::CopyAsText => {
                let mut lines = vec![cx.words(&self.sheet.label())];
                let said = |(label, value): &(Text, Text)| {
                    format!("{}: {}", cx.words(label), cx.words(value))
                };
                lines.extend(self.numbers().iter().map(said));
                lines.extend(self.table().map(|table| table.as_text()));
                cx.copy(ClipboardData::text(lines.join("\n")));
                cx.show_note(t!("copied"));
            }
        }
    }
}

impl Statistics {
    fn page(&self) -> Element<StatisticsCommand> {
        let title = text(self.sheet.label()).title();
        let muted = |words: Text| text(words).color(Token::Muted).into_element();
        let tiles =
            || grid_auto(TILE, self.numbers().into_iter().enumerate().map(tile)).spacing(9.0);
        let results = || {
            let table = self.table()?.into_element();
            Some(table.accessible_name(t!("statistics-results")))
        };
        let table = || results().unwrap_or_else(|| muted(t!("no-games-yet")));
        match self.sheet {
            Sheet::All => {
                let book = self.book.get();
                let helped = book.results.helped.played;
                let helped = (helped > 0).then(|| muted(t!("helped-games", games = helped)));
                // Where there are none, the words for the last games say so.
                col![title, tiles(), last_games(&book.results), results(), helped]
            }
            Sheet::Times => {
                let sizes = [BoardSize::Small, BoardSize::Medium, BoardSize::Large];
                let sizes =
                    choice(self.size, StatisticsCommand::Size).of(sizes).label(Choices::label);
                let boards = choice(self.boards, StatisticsCommand::Boards);
                col![title, form![sizes.segmented(), boards.segmented()].spacing(11.0), table()]
            }
            Sheet::Today => col![title, tiles(), table()],
        }
    }

    /// The page's numbers, each with what it counts.
    fn numbers(&self) -> Vec<(Text, Text)> {
        let book = self.book.get();
        let results = &book.results;
        match self.sheet {
            Sheet::All => {
                let Counts { played, won } = results.all();
                let share = f64::from(won) / f64::from(played.max(1));
                vec![
                    (t!("count-games", count = played), format::number(played)),
                    (t!("count-cleared", share = format::percent(share)), format::number(won)),
                    (
                        t!("count-pictures", of = pictures::COUNT),
                        format::number(results.pictures.len()),
                    ),
                    (t!("count-time"), words::long_time(results.played_ms)),
                ]
            }
            Sheet::Times => Vec::new(),
            Sheet::Today => {
                let days = results.days.len();
                let best = results.days.iter().filter_map(|day| day.ms).min();
                vec![
                    (t!("count-days", count = days), format::number(days as u32)),
                    (t!("count-fastest"), best.map_or_else(none, time)),
                ]
            }
        }
    }

    /// The page's table; none where there is nothing in it.
    fn table(&self) -> Option<TextTable> {
        let book = self.book.get();
        let results = &book.results;
        match self.sheet {
            Sheet::All => {
                let lists = words::LISTS.into_iter().filter_map(|(size, kind)| {
                    let list = results.list(size, kind)?;
                    let best = list.best.first().map_or_else(none, |best| time(best.ms));
                    let won = Counts { played: list.played, won: list.won };
                    Some([words::size_and_kind(size, kind), won_of(won), best])
                });
                let yours = Some(results.yours)
                    .filter(|yours| yours.played > 0)
                    .map(|yours| [BoardSize::Yours.label(), won_of(yours), none()]);
                table([t!("boards"), t!("cleared"), t!("fastest")], lists.chain(yours))
            }
            Sheet::Times => {
                let row = |(at, best): (usize, &Best)| {
                    let day = format::date(best.day, DateStyle::Medium);
                    [format::number(at as u32 + 1), time(best.ms), day]
                };
                let best = results.best(self.size, self.boards).iter().enumerate();
                table([t!("place"), t!("time"), t!("day")], best.map(row))
            }
            Sheet::Today => {
                let days = results.days.iter().rev().take(LAST_DAYS);
                table([t!("day"), t!("time")], days.map(day_row))
            }
        }
    }
}

fn table<const N: usize>(
    titles: [Text; N],
    rows: impl Iterator<Item = [Text; N]>,
) -> Option<TextTable> {
    let mut rows = rows.peekable();
    rows.peek().is_some().then(|| text_table(titles, rows))
}

/// Where there is no number.
fn none() -> Text {
    t!("none")
}

fn time(ms: u32) -> Text {
    words::time(u64::from(ms))
}

fn won_of(Counts { played, won }: Counts) -> Text {
    t!("some-of", count = won, of = played)
}

fn day_row(day: &Day) -> [Text; 2] {
    let time = day.ms.map_or_else(|| t!("with-help-alone"), time);
    [format::date(day.day, DateStyle::Medium), time]
}

/// A number on a tile, with what it counts under it.
fn tile((at, (label, value)): (usize, (Text, Text))) -> Element<StatisticsCommand> {
    figure(label, value).tile().key(at)
}

/// The last games, the newest at the end.
fn last_games(results: &Results) -> Element<StatisticsCommand> {
    if results.last.is_empty() {
        return text(t!("no-games")).color(Token::Muted).into_element();
    }
    let won: Vec<bool> = results.last.iter().rev().map(|game| game.won).collect();
    let (count, cleared) = (won.len(), won.iter().filter(|won| **won).count());
    let about = t!("last-games-about", games = count, cleared = cleared);
    col![text(t!("last-games", games = count)).subheading(), outcomes(won, t!("won-mark"), about),]
        .spacing(6.0)
}
