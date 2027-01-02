// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Statistics window: a page for each solitaire with what was played
//! and won, the last games, and a row for each way it was played.
//!
//! It reads the book and changes nothing but by "Start over…", which asks
//! and which Undo takes back.

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::{Choices, NavItem, TextTable};

use super::book::{Book, BookCommand};
use super::{scenes, words};
use crate::draw::Side;
use crate::kept::{Results, Tally};
use crate::rules::{ACE, KINDS, KING, Kind, Suit};

/// The least width of a counted tile, and its height.
const TILE: (f64, f64) = (104.0, 94.0);

/// The row of `kind`, with a card of its own before its name.
fn row_of(kind: Kind) -> NavItem<Kind> {
    let (suit, rank) = match kind {
        Kind::Klondike => (Suit::Spades, KING),
        Kind::Spider => (Suit::Spades, 8),
        Kind::FreeCell => (Suit::Hearts, ACE),
        Kind::TriPeaks => (Suit::Diamonds, 7),
        Kind::Pyramid => (Suit::Clubs, 12),
    };
    nav_item("input-gaming", kind.label(), kind).icon_drawn(&kind, move |painter, cx| {
        scenes::icon(painter, cx, Side::Face(suit, rank));
    })
}

/// The window.
pub(crate) struct Statistics {
    book: Shared<Book>,
    kind: Kind,
}

impl Statistics {
    /// The window with the page of `kind` open.
    pub(crate) fn of(kind: Kind) -> Statistics {
        Statistics { book: Shared::of_app(), kind }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "statistics", uses(BookCommand))]
pub(crate) enum StatisticsCommand {
    /// Shows the page of a solitaire.
    #[command(view)]
    Show(Kind),
    /// Copies the page's numbers to the clipboard.
    #[command(not_scriptable)]
    CopyAsText,
}

impl Component for Statistics {
    type Command = StatisticsCommand;

    fn view(&self) -> Element<StatisticsCommand> {
        let rows = KINDS.into_iter().map(row_of);
        let pages = nav_pane(&self.kind, StatisticsCommand::Show, rows).beside(self.page());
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
            StatisticsCommand::CopyAsText => {
                let mut lines = vec![cx.words(&self.kind.label())];
                let said = |(label, value): &(Text, Text)| {
                    format!("{}: {}", cx.words(label), cx.words(value))
                };
                lines.extend(self.numbers().iter().map(said));
                lines.push(self.ways().as_text());
                cx.copy(ClipboardData::text(lines.join("\n")));
                cx.show_note(t!("copied"));
            }
        }
    }
}

impl Statistics {
    fn page(&self) -> Element<StatisticsCommand> {
        let book = self.book.get();
        let results = &book.results;
        let helped = results.helped(self.kind);
        col![
            text(self.kind.label()).title(),
            grid_auto(TILE.0, self.numbers().into_iter().enumerate().map(tile)).spacing(9.0),
            last_games(results, self.kind),
            self.ways().into_element().accessible_name(t!("statistics-results")),
            (helped > 0).then(|| text(t!("helped-games", games = helped)).color(Token::Muted)),
        ]
        .spacing(14.0)
    }

    /// The page's numbers, each with what it counts.
    fn numbers(&self) -> Vec<(Text, Text)> {
        let book = self.book.get();
        let (played, won) = book.results.counts(self.kind);
        let streak = book.results.streak(self.kind);
        let share = if played == 0 { 0.0 } else { f64::from(won) / f64::from(played) };
        let won_words = if played == 0 {
            t!("count-won")
        } else {
            t!("count-won-share", share = format::percent(share))
        };
        vec![
            (t!("count-played"), format::number(played)),
            (won_words, format::number(won)),
            (t!("count-best-streak"), format::number(streak.best)),
            (t!("count-streak"), format::number(streak.now)),
        ]
    }

    /// A row for each way the solitaire was played.
    fn ways(&self) -> TextTable {
        let book = self.book.get();
        let tallies = book.results.tallies.iter().filter(|tally| tally.choice.kind() == self.kind);
        let mut tallies: Vec<&Tally> = tallies.collect();
        tallies.sort_by_key(|tally| std::cmp::Reverse(tally.played));
        let row = |tally: &Tally| {
            [
                words::choices(tally.choice),
                t!("some-of", count = tally.won, of = tally.played),
                tally.fastest_ms.map_or_else(none, words::clock),
                tally.fewest.map_or_else(none, format::number),
            ]
        };
        let titles = [t!("played-as"), t!("won-of"), t!("fastest"), t!("fewest")];
        text_table(titles, tallies.into_iter().map(row))
    }
}

/// Where there is no number.
fn none() -> Text {
    t!("none")
}

fn tile((at, (label, value)): (usize, (Text, Text))) -> Element<StatisticsCommand> {
    figure(label, value).tile().min_height(TILE.1).key(at)
}

/// The last games of `kind`, the newest at the end.
fn last_games(results: &Results, kind: Kind) -> Element<StatisticsCommand> {
    let mut last: Vec<bool> = results.last(kind).collect();
    if last.is_empty() {
        return text(t!("no-games")).color(Token::Muted).into_element();
    }
    last.reverse();
    let (count, won) = (last.len(), last.iter().filter(|won| **won).count());
    let newest = if last.last() == Some(&true) { t!("newest-won") } else { t!("newest-lost") };
    let about = t!("last-games-about", games = count, won = won, newest = newest);
    col![
        text(t!("last-games", games = count)).subheading(),
        outcomes(last, t!("won-letter"), about),
    ]
    .spacing(6.0)
}
