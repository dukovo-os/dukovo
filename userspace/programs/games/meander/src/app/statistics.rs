// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Statistics window: all games together, and then Classic, the mazes
//! and today's gardens each on a page of its own.
//!
//! It reads the book and changes nothing but by "Start over…", which asks
//! and which Undo takes back.

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::{CanvasCx, Choices, TextTable};

use super::book::{Book, BookCommand};
use super::words;
use crate::kept::{Best, Day, Results};
use crate::mazes;
use crate::rules::{BoardSize, Edges, Speed};

/// The least width of a counted tile.
const TILE: f64 = 118.0;
/// How high the picture of the last games is.
const LAST: f64 = 64.0;

/// A page of the statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub(crate) enum Kind {
    /// All games together.
    #[default]
    All,
    /// The best lists of Classic.
    Classic,
    /// The mazes.
    Mazes,
    /// Today's gardens.
    Today,
}

fn icon(kind: Kind) -> &'static str {
    match kind {
        Kind::All => "input-gaming",
        Kind::Classic => "starred",
        Kind::Mazes => "view-grid",
        Kind::Today => "office-calendar",
    }
}

/// The window.
pub(crate) struct Statistics {
    book: Shared<Book>,
    kind: Kind,
    speed: Speed,
    edges: Edges,
    size: BoardSize,
}

impl Statistics {
    /// The window, with the best list of these Classic choices.
    pub(crate) fn new(speed: Speed, edges: Edges, size: BoardSize) -> Statistics {
        Statistics::of(Kind::All, speed, edges, size)
    }

    /// The same with the page `kind` open.
    pub(crate) fn of(kind: Kind, speed: Speed, edges: Edges, size: BoardSize) -> Statistics {
        Statistics { book: Shared::of_app(), kind, speed, edges, size }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "statistics", uses(BookCommand))]
pub(crate) enum StatisticsCommand {
    /// Shows a page of the statistics.
    #[command(view)]
    Show(Kind),
    /// Shows the best list of this speed.
    #[command(view)]
    Speed(Speed),
    /// Shows the best list of gardens with these sides.
    #[command(view)]
    Edges(Edges),
    /// Shows the best list of gardens of this size.
    #[command(view)]
    Size(BoardSize),
    /// Copies the page's numbers to the clipboard.
    #[command(not_scriptable)]
    CopyAsText,
}

impl Component for Statistics {
    type Command = StatisticsCommand;

    fn view(&self) -> Element<StatisticsCommand> {
        let rows = Kind::all().iter().map(|&kind| nav_item(icon(kind), kind.label(), kind));
        let page = self.page().spacing(14.0);
        let pages = nav_pane(&self.kind, StatisticsCommand::Show, rows).beside(page);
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
            StatisticsCommand::Show(kind) => self.kind = kind,
            StatisticsCommand::Speed(speed) => self.speed = speed,
            StatisticsCommand::Edges(edges) => self.edges = edges,
            StatisticsCommand::Size(size) => self.size = size,
            StatisticsCommand::CopyAsText => {
                let mut lines = vec![cx.words(&self.kind.label())];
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
        let title = text(self.kind.label()).title();
        let muted = |words: Text| text(words).color(Token::Muted).into_element();
        let tiles = grid_auto(TILE, self.numbers().into_iter().enumerate().map(tile)).spacing(9.0);
        let table = self.table().map_or_else(
            || muted(t!("no-games-yet")),
            |table| table.into_element().accessible_name(t!("statistics-results")),
        );
        match self.kind {
            Kind::All => {
                let book = self.book.get();
                let helped = book.results.helped.games;
                let helped = (helped > 0).then(|| muted(t!("helped-games", games = helped)));
                col![title, tiles, last_games(&book.results), helped]
            }
            Kind::Classic => {
                let choices = form![
                    choice(self.speed, StatisticsCommand::Speed).segmented(),
                    choice(self.edges, StatisticsCommand::Edges).segmented(),
                    choice(self.size, StatisticsCommand::Size).segmented(),
                ];
                col![title, choices.spacing(11.0), table]
            }
            Kind::Mazes => col![title, tiles],
            Kind::Today => col![title, tiles, table],
        }
    }

    /// The page's table; none where there is nothing in it.
    fn table(&self) -> Option<TextTable> {
        let book = self.book.get();
        let results = &book.results;
        match self.kind {
            Kind::Classic => {
                let best = results.classic_best(self.size, self.edges, self.speed);
                let titles = [t!("place"), t!("score"), t!("length"), t!("day")];
                table(titles, best.iter().enumerate().map(best_row))
            }
            Kind::Today => {
                let days = results.days.iter().rev().take(LAST_DAYS);
                table([t!("day"), t!("first-game"), t!("best-later")], days.map(day_row))
            }
            Kind::All | Kind::Mazes => None,
        }
    }

    /// The page's numbers, each with what it counts.
    fn numbers(&self) -> Vec<(Text, Text)> {
        let book = self.book.get();
        let results = &book.results;
        match self.kind {
            Kind::All => {
                let counts = &results.unaided;
                vec![
                    (t!("count-games", count = counts.games), format::number(counts.games)),
                    (t!("count-berries", count = counts.berries), format::number(counts.berries)),
                    (t!("count-longest"), format::number(counts.longest)),
                    (t!("count-time"), words::long_time(counts.played_ms)),
                ]
            }
            Kind::Classic => Vec::new(),
            Kind::Mazes => {
                let best = Speed::all().iter().map(|speed| {
                    let points = results.maze_best(*speed);
                    let points = if points == 0 { none() } else { format::number(points) };
                    (t!("count-best-at", speed = speed.label()), points)
                });
                let cleared = results.cleared.len();
                let of = t!("some-of", count = cleared, of = mazes::COUNT);
                std::iter::once((t!("count-cleared"), of)).chain(best).collect()
            }
            Kind::Today => {
                let best = results.days.iter().map(|day| day.first).max().unwrap_or(0);
                let days = results.days.len();
                vec![
                    (t!("count-days", count = days), format::number(days as u32)),
                    (t!("count-best-first"), format::number(best)),
                ]
            }
        }
    }
}

/// The days that are listed.
const LAST_DAYS: usize = 31;

/// Where there is no number.
fn none() -> Text {
    t!("none")
}

fn best_row((at, best): (usize, &Best)) -> [Text; 4] {
    let length = best.when.map_or_else(none, |(length, _)| format::number(length));
    let earlier = || t!("earlier");
    let day = best.when.map_or_else(earlier, |(_, day)| format::date(day, DateStyle::Medium));
    [format::number(at as u32 + 1), format::number(best.points), length, day]
}

fn day_row(day: &Day) -> [Text; 3] {
    let best = day.best.map_or_else(none, format::number);
    [format::date(day.day, DateStyle::Medium), format::number(day.first), best]
}

fn table<const N: usize>(
    titles: [Text; N],
    rows: impl Iterator<Item = [Text; N]>,
) -> Option<TextTable> {
    let mut rows = rows.peekable();
    rows.peek().is_some().then(|| text_table(titles, rows))
}

/// A number on a tile, with what it counts under it.
fn tile((at, (label, value)): (usize, (Text, Text))) -> Element<StatisticsCommand> {
    figure(label, value).tile().key(at)
}

/// The scores of the last games as bars, the newest at the end.
fn last_games(results: &Results) -> Element<StatisticsCommand> {
    if results.last.is_empty() {
        return text(t!("no-games")).color(Token::Muted).into_element();
    }
    let points: Vec<u32> = results.last.iter().rev().map(|game| game.points).collect();
    let most = points.iter().copied().max().unwrap_or(0).max(1);
    let newest = results.last.first().map_or(0, |game| game.points);
    let count = points.len();
    let bars = canvas({
        let points = points.clone();
        move |painter, cx| draw_bars(painter, cx, &points, most)
    });
    col![
        text(t!("last-games", games = count)).subheading(),
        bars.redraw_when(&points)
            .describe(t!("last-games-about", games = count, most = most, newest = newest))
            .height(Length::Fixed(LAST)),
    ]
    .spacing(6.0)
}

/// The room between two bars, and the widest one.
const BAR_GAP: f64 = 4.0;
const BAR: f64 = 24.0;

fn draw_bars(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, points: &[u32], most: u32) {
    let size = cx.size();
    let count = points.len() as f64;
    let width = ((size.width - BAR_GAP * (count - 1.0)) / count).min(BAR);
    for (at, &points) in points.iter().enumerate() {
        let high = (f64::from(points) / f64::from(most) * size.height).max(2.0);
        let left = at as f64 * (width + BAR_GAP);
        let left = if cx.right_to_left() { size.width - left - width } else { left };
        let bar = Rect::new(Point::new(left, size.height - high), Size::new(width, high));
        let newest = at as f64 + 1.0 >= count;
        let color = if newest { Token::Highlight } else { Token::Accent };
        painter.fill(&RoundedRect::new(bar, 2.0), cx.color(color));
    }
}
