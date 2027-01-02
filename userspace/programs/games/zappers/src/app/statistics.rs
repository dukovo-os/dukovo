// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Statistics window: all games together, and then the stages, the sky
//! and Endless each on a page of its own.
//!
//! It reads the book and changes nothing but by "Start over…", which asks
//! and which Undo takes back.

use dukui::clipboard::ClipboardData;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::{CanvasCx, Choices, TextTable};

use super::book::{Book, BookCommand};
use super::words;
use crate::kept::{Best, Results, Way};
use crate::rules::Speed;
use crate::stages;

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
    /// The best lists of the twenty stages.
    Stages,
    /// The figures in the sky.
    Sky,
    /// The best lists of Endless.
    Endless,
}

fn icon(kind: Kind) -> &'static str {
    match kind {
        Kind::All => "input-gaming",
        Kind::Stages => "view-list-details",
        Kind::Sky => "starred",
        Kind::Endless => "view-refresh",
    }
}

/// The window.
pub(crate) struct Statistics {
    book: Shared<Book>,
    kind: Kind,
    speed: Speed,
}

impl Statistics {
    /// The window, with the best lists at `speed`.
    pub(crate) fn new(speed: Speed) -> Statistics {
        Statistics::of(Kind::All, speed)
    }

    /// The same with the page `kind` open.
    pub(crate) fn of(kind: Kind, speed: Speed) -> Statistics {
        Statistics { book: Shared::of_app(), kind, speed }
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
        let speed = || form![choice(self.speed, StatisticsCommand::Speed).segmented()];
        let book = self.book.get();
        match self.kind {
            Kind::All => {
                let helped = book.results.helped.games;
                let helped = (helped > 0).then(|| muted(t!("helped-games", games = helped)));
                col![title, tiles, last_games(&book.results), helped]
            }
            Kind::Stages => {
                let earlier = book.results.earlier.iter().find(|best| best.0 == self.speed);
                let earlier =
                    earlier.map(|(_, points)| muted(t!("earlier-best", points = *points)));
                col![title, speed(), table, earlier]
            }
            Kind::Sky => col![title, tiles, table],
            Kind::Endless => col![title, muted(t!("endless-about")), speed(), table],
        }
    }

    /// The page's table; none where there is nothing in it.
    fn table(&self) -> Option<TextTable> {
        let book = self.book.get();
        let results = &book.results;
        let list = |way: Way| {
            let titles = [t!("place"), t!("score"), t!("stage"), t!("day")];
            let rows = results.best_list(way, self.speed).iter().enumerate();
            table(titles, rows.map(best_row))
        };
        match self.kind {
            Kind::All => None,
            Kind::Stages => list(Way::Stages),
            Kind::Endless => list(Way::Endless),
            Kind::Sky => {
                let rows = results.sky.iter().map(|figure| {
                    let best = if figure.best == 0 { none() } else { format::number(figure.best) };
                    let gold = if figure.gold { t!("yes") } else { none() };
                    [words::stage(figure.stage), gold, best]
                });
                table([t!("stage"), t!("gold"), t!("best-alone")], rows)
            }
        }
    }

    /// The page's numbers, each with what it counts.
    fn numbers(&self) -> Vec<(Text, Text)> {
        let book = self.book.get();
        let results = &book.results;
        match self.kind {
            Kind::All => {
                let counts = &results.unaided;
                let most = results.lists.iter().filter_map(|list| list.best.first());
                let most = most.map(|best| best.points).max().unwrap_or(0);
                vec![
                    (t!("count-games", count = counts.games), format::number(counts.games)),
                    (t!("count-stages", count = counts.stages), format::number(counts.stages)),
                    (t!("count-best"), format::number(most)),
                    (t!("count-time"), words::long_time(counts.played_ms)),
                ]
            }
            Kind::Sky => vec![
                (t!("count-figures"), t!("some-of", count = results.sky.len(), of = stages::COUNT)),
                (t!("count-gold"), format::number(results.gold())),
            ],
            Kind::Stages | Kind::Endless => Vec::new(),
        }
    }
}

/// Where there is nothing to say.
fn none() -> Text {
    t!("none")
}

fn best_row((at, best): (usize, &Best)) -> [Text; 4] {
    [
        format::number(at as u32 + 1),
        format::number(best.points),
        words::stage_in(best.stage, best.round),
        format::date(best.day, DateStyle::Medium),
    ]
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
