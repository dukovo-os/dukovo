// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How to play: a small window with a picture and a sentence for each thing
//! there is to know of the solitaire that is chosen in it.

use dukui::Choices;
use dukui::prelude::*;

use super::scenes::{self, Wears};
use super::words;
use crate::draw::Side;
use crate::preferences::Preferences;
use crate::rules::{Kind, Suit};

/// The width and height of a picture.
const PICTURE: (f64, f64) = (96.0, 60.0);

/// The window with the solitaire it is about.
pub(crate) struct Guide {
    preferences: Shared<Preferences>,
    kind: Kind,
}

impl Guide {
    /// The window about `kind`.
    pub(crate) fn of(kind: Kind) -> Guide {
        Guide { preferences: Shared::of_app(), kind }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "guide")]
pub(crate) enum GuideCommand {
    /// Shows how a solitaire is played.
    #[command(view)]
    Show(Kind),
}

impl Component for Guide {
    type Command = GuideCommand;

    fn view(&self) -> Element<GuideCommand> {
        let wears = Wears::of(&self.preferences.get(), self.kind);
        let rows = lessons(self.kind).into_iter().enumerate().map(|(at, (words, cards))| {
            row![
                scenes::lesson(cards, wears)
                    .width(Length::Fixed(PICTURE.0))
                    .height(Length::Fixed(PICTURE.1)),
                text(words).width(Length::Fill),
            ]
            .spacing(14.0)
            .align(Align::Center)
            .key((words::said(&self.kind.label()), at))
        });
        let content = col![
            text(t!("learn-title")).title(),
            choice(self.kind, GuideCommand::Show).combo().align_self(Align::Start),
            col(rows).spacing(10.0),
            text(t!("learn-keys")).color(Token::Muted),
        ];
        scroll(content.spacing(14.0))
            .around(Inset::page())
            .model(&self.preferences)
            .window_title(t!("learn-window"))
    }

    fn run(&mut self, command: GuideCommand, _: &mut Cx<Guide>) {
        match command {
            GuideCommand::Show(kind) => self.kind = kind,
        }
    }
}

/// Cards on a picture: each with its place from the picture's corner.
type Cards = Vec<(Side, f64, f64)>;

/// Cards from the lowest on, each `step` right and down of the one before.
fn laid(cards: &[(Suit, u8)], (x, y): (f64, f64), (right, down): (f64, f64)) -> Cards {
    let place = |(at, &(suit, rank)): (usize, &(Suit, u8))| {
        (Side::Face(suit, rank), x + right * at as f64, y + down * at as f64)
    };
    cards.iter().enumerate().map(place).collect()
}

/// What there is to know of `kind`, each with its picture.
fn lessons(kind: Kind) -> Vec<(Text, Cards)> {
    use Suit::{Clubs, Diamonds, Hearts, Spades};
    const DOWN: (f64, f64) = (0.0, 10.0);
    const BESIDE: (f64, f64) = (29.0, 0.0);
    let back = |x: f64, y: f64| (Side::Back, x, y);
    match kind {
        Kind::Klondike => vec![
            (
                t!("learn-klondike-build"),
                laid(&[(Clubs, 9), (Hearts, 8), (Spades, 7)], (35.0, 4.0), DOWN),
            ),
            (
                t!("learn-klondike-aces"),
                laid(&[(Spades, 1), (Hearts, 1), (Clubs, 1)], (6.0, 11.0), BESIDE),
            ),
            (t!("learn-klondike-kings"), laid(&[(Hearts, 13), (Clubs, 12)], (35.0, 8.0), DOWN)),
            (
                t!("learn-klondike-stock"),
                [vec![back(18.0, 11.0)], laid(&[(Diamonds, 5)], (50.0, 11.0), DOWN)].concat(),
            ),
        ],
        Kind::Spider => vec![
            (
                t!("learn-spider-build"),
                laid(&[(Spades, 9), (Hearts, 8), (Spades, 7)], (35.0, 4.0), DOWN),
            ),
            (
                t!("learn-spider-together"),
                laid(&[(Spades, 9), (Spades, 8), (Spades, 7)], (35.0, 4.0), DOWN),
            ),
            (
                t!("learn-spider-runs"),
                laid(&[(Spades, 13), (Spades, 12), (Spades, 1)], (6.0, 11.0), BESIDE),
            ),
            (
                t!("learn-spider-rows"),
                (0..4).map(|at| back(20.0 + 9.0 * f64::from(at), 11.0)).collect(),
            ),
        ],
        Kind::FreeCell => vec![
            (
                t!("learn-free-cell-open"),
                laid(&[(Diamonds, 10), (Clubs, 9), (Hearts, 8)], (35.0, 4.0), DOWN),
            ),
            (t!("learn-free-cell-cells"), laid(&[(Spades, 4), (Hearts, 11)], (20.0, 11.0), BESIDE)),
            (
                t!("learn-free-cell-many"),
                laid(&[(Spades, 6), (Diamonds, 5), (Clubs, 4)], (35.0, 4.0), DOWN),
            ),
            (
                t!("learn-free-cell-aces"),
                laid(&[(Spades, 1), (Hearts, 1), (Clubs, 1)], (6.0, 11.0), BESIDE),
            ),
        ],
        Kind::TriPeaks => vec![
            (t!("learn-tri-peaks-next"), laid(&[(Hearts, 7), (Clubs, 8)], (20.0, 11.0), BESIDE)),
            (
                t!("learn-tri-peaks-free"),
                [
                    vec![back(35.0, 4.0)],
                    laid(&[(Spades, 3), (Hearts, 10)], (20.0, 18.0), (30.0, 0.0)),
                ]
                .concat(),
            ),
            (
                t!("learn-tri-peaks-stock"),
                [vec![back(18.0, 11.0)], laid(&[(Diamonds, 12)], (50.0, 11.0), DOWN)].concat(),
            ),
        ],
        Kind::Pyramid => vec![
            (t!("learn-pyramid-pairs"), laid(&[(Hearts, 9), (Spades, 4)], (20.0, 11.0), BESIDE)),
            (t!("learn-pyramid-kings"), laid(&[(Diamonds, 13)], (35.0, 11.0), DOWN)),
            (
                t!("learn-pyramid-free"),
                [
                    laid(&[(Clubs, 6)], (35.0, 4.0), DOWN),
                    laid(&[(Hearts, 12), (Spades, 1)], (20.0, 18.0), (30.0, 0.0)),
                ]
                .concat(),
            ),
            (
                t!("learn-pyramid-stock"),
                [vec![back(18.0, 11.0)], laid(&[(Diamonds, 5)], (50.0, 11.0), DOWN)].concat(),
            ),
        ],
    }
}
