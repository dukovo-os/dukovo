// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Statistics window: all games together, the best of the journey, its
//! levels, and the person's own walls, each on a page of its own.
//!
//! It reads the book and changes nothing but by "Start over…", which asks
//! and which Undo takes back.

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::{CanvasCx, Choices, TextTable};

use super::book::{Book, BookCommand};
use super::shelf::Shelf;
use super::words;
use crate::kept::{Best, Results};
use crate::levels;
use crate::rules::Speed;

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
    /// The best games of the journey.
    Journey,
    /// What each level brought.
    Levels,
    /// The person's own walls.
    Walls,
}

fn icon(kind: Kind) -> &'static str {
    match kind {
        Kind::All => "input-gaming",
        Kind::Journey => "starred",
        Kind::Levels => "view-grid",
        Kind::Walls => "folder",
    }
}

/// The window.
pub(crate) struct Statistics {
    book: Shared<Book>,
    shelf: Shared<Shelf>,
    kind: Kind,
    speed: Speed,
}

impl Statistics {
    /// The window with the page `kind` open, and the best list of `speed`.
    pub(crate) fn of(kind: Kind, speed: Speed) -> Statistics {
        Statistics { book: Shared::of_app(), shelf: Shared::of_app(), kind, speed }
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
        .model(&self.shelf)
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
        let numbers = self.numbers().into_iter().enumerate();
        let tiles = numbers.map(|(at, (label, value))| figure(label, value).tile().key(at));
        let tiles = grid_auto(TILE, tiles).spacing(9.0);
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
            Kind::Journey => {
                let speed = form![choice(self.speed, StatisticsCommand::Speed).segmented()];
                col![title, tiles, speed, table]
            }
            Kind::Levels | Kind::Walls => col![title, tiles, table],
        }
    }

    /// The page's table; none where there is nothing in it.
    fn table(&self) -> Option<TextTable> {
        let book = self.book.get();
        let results = &book.results;
        match self.kind {
            Kind::All => None,
            Kind::Journey => {
                let earlier = results.earlier.iter().filter(|one| one.speed == self.speed);
                let earlier = earlier.map(|one| {
                    let level = format::number(one.level);
                    [none(), format::number(one.points), level, t!("earlier")]
                });
                let best = results.journey_at(self.speed).enumerate().map(best_row);
                let titles = [t!("place"), t!("score"), t!("level"), t!("day")];
                table(titles, best.chain(earlier))
            }
            Kind::Levels => {
                let level = |number: u8| {
                    let level = results.level(number)?;
                    let name = words::level_name(number);
                    let points =
                        if level.points > 0 { format::number(level.points) } else { none() };
                    let name = t!("level-named", level = number, name = name);
                    Some([name, points, format::number(level.fall)])
                };
                let titles = [t!("level"), t!("score"), t!("largest-fall")];
                table(titles, (1..=levels::COUNT).filter_map(level))
            }
            Kind::Walls => {
                let shelf = self.shelf.get();
                let walls = shelf.sorted().into_iter().filter_map(|(id, wall)| {
                    let kept = results.wall(id).filter(|kept| kept.points > 0)?;
                    let cleared = if kept.cleared { t!("yes") } else { t!("no") };
                    Some([Text::data(wall.name()), format::number(kept.points), cleared])
                });
                let walls: Vec<_> = walls.collect();
                table([t!("wall"), t!("score"), t!("cleared")], walls.into_iter())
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
                let bricks = |count: u64| format::number(u32::try_from(count).unwrap_or(u32::MAX));
                vec![
                    (t!("count-games", count = counts.games), format::number(counts.games)),
                    (t!("count-broken"), bricks(counts.broken)),
                    (t!("count-fallen"), bricks(counts.fallen)),
                    (t!("count-largest-fall"), format::number(counts.largest_fall)),
                    (t!("count-time"), words::long_time(counts.played_ms)),
                ]
            }
            Kind::Journey => {
                let reached = t!("some-of", count = results.reached, of = levels::COUNT);
                let best = Speed::ALL.into_iter().map(|speed| {
                    let points = match book.best(speed) {
                        0 => none(),
                        points => format::number(points),
                    };
                    (t!("count-best-at", speed = speed.label()), points)
                });
                std::iter::once((t!("count-reached"), reached)).chain(best).collect()
            }
            Kind::Levels => {
                let cleared = t!("some-of", count = results.levels.len(), of = levels::COUNT);
                vec![(t!("count-cleared"), cleared)]
            }
            Kind::Walls => {
                let count = self.shelf.get().sorted().len() as u32;
                vec![(t!("count-walls", count = count), format::number(count))]
            }
        }
    }
}

/// Where there is no number.
fn none() -> Text {
    t!("none")
}

fn best_row((at, best): (usize, &Best)) -> [Text; 4] {
    let level = format::number(u32::from(best.level));
    let day = format::date(best.day, DateStyle::Medium);
    [format::number(at as u32 + 1), format::number(best.points), level, day]
}

fn table<const N: usize>(
    titles: [Text; N],
    rows: impl Iterator<Item = [Text; N]>,
) -> Option<TextTable> {
    let mut rows = rows.peekable();
    rows.peek().is_some().then(|| text_table(titles, rows))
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
