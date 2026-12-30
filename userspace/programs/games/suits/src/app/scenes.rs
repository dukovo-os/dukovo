// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures on the pages: the table behind them, a small table of each
//! solitaire, the backs and the cloths.

use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::prelude::*;
use dukui::{Canvas, CanvasCx, Weight};

use crate::draw::{self, Deck, Dress, Look, Side, card_height};
use crate::preferences::{Back, Cloth, Preferences};
use crate::rules::{ACE, KING, Kind, SUITS, Suit};

const JACK: u8 = 11;
const QUEEN: u8 = 12;

/// The least width of a window that has room for cards beside its title.
const WITH_CARDS: f64 = 700.0;
/// The cards beside the title: how wide they are, how far from the end of
/// the window and from its top.
const BESIDE: f64 = 100.0;
const CARDS: [(Side, f64, f64); 3] = [
    (Side::Face(Suit::Spades, QUEEN), 348.0, 20.0),
    (Side::Face(Suit::Hearts, KING), 244.0, 14.0),
    (Side::Face(Suit::Diamonds, ACE), 140.0, 22.0),
];

/// How the person has the deck look, for the pictures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wears {
    pub(super) four: bool,
    pub(super) back: Back,
    pub(super) cloth: Cloth,
}

impl Wears {
    /// What `preferences` say for `kind`.
    pub(super) fn of(preferences: &Preferences, kind: Kind) -> Wears {
        Wears {
            four: preferences.four_colors,
            back: preferences.back,
            cloth: preferences.cloth(kind),
        }
    }
}

/// Draws one card of a picture, `width` wide, with its corner at `at`.
fn card(
    painter: &mut Painter<'_>,
    cx: &CanvasCx<'_, '_>,
    (side, at): (Side, Point),
    width: f64,
    wears: Wears,
) {
    let dress = Dress { look: Look::of(cx.scheme()), four: wears.four, back: wears.back };
    Deck::of(dress, width, cx.scale()).draw(painter, cx, side, at, true);
}

/// The cloth behind the home page, as large as the window, with three cards
/// on it where they leave room for the title.
pub(super) fn behind<C>(wears: Wears) -> Canvas<C> {
    canvas(move |painter, cx| {
        let size = cx.size();
        draw::cloth(painter, size, wears.cloth, Look::of(cx.scheme()));
        if size.width < WITH_CARDS {
            return;
        }
        for (side, from_end, top) in CARDS {
            let left = if cx.right_to_left() { from_end - BESIDE } else { size.width - from_end };
            card(painter, cx, (side, Point::new(left, top)), BESIDE, wears);
        }
    })
    .redraw_when(&wears)
}

/// The small table of `kind`: the width of its cards, and each of them on a
/// picture 166 wide and 108 high.
fn small_table(kind: Kind) -> (f64, Vec<(Side, Point)>) {
    // The order in which open cards come, which only has to look mixed.
    let mixed = |rank: usize, suit: usize| {
        const RANKS: [u8; 11] = [KING, 8, QUEEN, JACK, 6, ACE, 3, 9, 5, 7, 2];
        Side::Face(SUITS[suit % 4], RANKS[rank % 11])
    };
    let mut cards = Vec::new();
    let mut lay = |side, x: f64, y: f64| cards.push((side, Point::new(x, y)));
    let of = |at: usize| at as f64;
    let width = match kind {
        Kind::Klondike => {
            lay(Side::Back, 8.0, 6.0);
            lay(Side::Face(Suit::Diamonds, 9), 28.0, 6.0);
            lay(Side::Face(Suit::Spades, ACE), 68.0, 6.0);
            lay(Side::Face(Suit::Hearts, 2), 88.0, 6.0);
            for column in 0..7 {
                let x = 8.0 + 20.0 * of(column);
                for card in 0..column {
                    lay(Side::Back, x, 34.0 + 2.2 * of(card));
                }
                lay(mixed(column * 2, column), x, 34.0 + 2.2 * of(column));
            }
            17.0
        }
        Kind::Spider => {
            for column in 0..10 {
                let (x, down) = (6.0 + 14.0 * of(column), if column < 4 { 5 } else { 4 });
                for card in 0..down {
                    lay(Side::Back, x, 10.0 + 2.2 * of(card));
                }
                lay(mixed(column, 0), x, 10.0 + 2.2 * of(down));
            }
            12.0
        }
        Kind::FreeCell => {
            for (at, card) in
                [(0, mixed(4, 1)), (1, mixed(7, 0)), (4, mixed(5, 3)), (5, mixed(10, 2))]
            {
                lay(card, 7.0 + 17.4 * of(at), 5.0);
            }
            for column in 0..8 {
                for row in 0..if column < 4 { 7 } else { 6 } {
                    let x = 7.0 + 17.4 * of(column);
                    lay(mixed(column + row, column * 3 + row), x, 32.0 + 5.5 * of(row));
                }
            }
            15.0
        }
        Kind::TriPeaks => {
            for peak in 0..3 {
                for row in 0..3 {
                    for at in 0..=row {
                        let x = 24.0 + 42.0 * of(peak) + 14.0 * of(at) - 7.0 * of(row);
                        lay(Side::Back, x, 10.0 + 11.0 * of(row));
                    }
                }
            }
            for at in 0..10 {
                lay(mixed(at, at), 3.0 + 14.0 * of(at), 43.0);
            }
            lay(Side::Back, 60.0, 74.0);
            lay(Side::Face(Suit::Hearts, 7), 78.0, 74.0);
            13.0
        }
        Kind::Pyramid => {
            for row in 0..7 {
                for at in 0..=row {
                    let x = 67.0 - 8.5 * of(row) + 17.0 * of(at);
                    lay(mixed(row * 3 + at, row + at), x, 6.0 + 11.0 * of(row));
                }
            }
            15.0
        }
    };
    (width, cards)
}

/// The width that the small tables are drawn for.
const DRAWN: f64 = 158.0;

/// The picture of `kind` on its card, which says when a game is under way.
pub(super) fn way<C>(kind: Kind, wears: Wears, under_way: bool) -> Canvas<C> {
    canvas(move |painter, cx| {
        let size = cx.size();
        draw::cloth(painter, size, wears.cloth, Look::of(cx.scheme()));
        let (width, cards) = small_table(kind);
        let aside = ((size.width - DRAWN) / 2.0).max(0.0);
        for (side, at) in cards {
            card(painter, cx, (side, Point::new(at.x + aside, at.y)), width, wears);
        }
        if under_way {
            badge(painter, cx, &format::in_words(&t!("under-way")));
        }
    })
    .redraw_when(&(kind, wears, under_way))
}

/// A few words on an amber ground at the picture's upper end.
fn badge(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, words: &str) {
    let style = TextStyle::body().size(11.0).weight(Weight::Semibold);
    let layout = cx.layout_text(words, &style, None);
    let size = Size::new(layout.width() + 16.0, layout.height() + 1.0);
    let left = if cx.right_to_left() { 7.0 } else { cx.size().width - size.width - 7.0 };
    let place = Rect::new(Point::new(left, 7.0), size);
    let amber = cx.color(Token::Highlight);
    painter.fill(&RoundedRect::new(place, size.height / 2.0), amber);
    let ink = on(amber, [cx.color(Token::Text), cx.color(Token::Background)]);
    cx.draw_text(painter, &layout, Point::new(place.left() + 8.0, place.top() + 0.5), ink);
}

/// The one of two colors that is further from `ground` in lightness.
fn on(ground: Color, [one, other]: [Color; 2]) -> Color {
    if one.contrast(ground) >= other.contrast(ground) { one } else { other }
}

/// The back that `wears` say, on a card `width` wide.
pub(super) fn back<C>(width: f64, wears: Wears) -> Element<C> {
    let room = Size::new(width + 2.0 * draw::MARGIN, card_height(width) + 2.0 * draw::MARGIN);
    canvas(move |painter, cx| {
        let dress = Dress { look: looks(cx), four: wears.four, back: wears.back };
        let at = Point::new(draw::MARGIN, draw::MARGIN);
        Deck::of(dress, width, cx.scale()).draw(painter, cx, Side::Back, at, true);
    })
    .redraw_when(&wears)
    .width(Length::Fixed(room.width))
    .height(Length::Fixed(room.height))
}

/// Draws the card that shows `side` as an icon.
pub(super) fn icon(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, side: Side) {
    let size = cx.size();
    let width = (size.height / 1.42).floor();
    let dress = Dress { look: Look::of(cx.scheme()), four: false, back: Back::default() };
    let at = Point::new((size.width - width) / 2.0, 0.0);
    Deck::of(dress, width, cx.scale()).draw(painter, cx, side, at, false);
}

/// A piece of `cloth`.
pub(super) fn swatch<C>(cloth: Cloth) -> Canvas<C> {
    canvas(move |painter, cx| draw::cloth(painter, cx.size(), cloth, looks(cx))).redraw_when(&cloth)
}

/// How what there is to choose looks: with high contrast, in which the table
/// is black and every back striped, as it is without.
fn looks(cx: &CanvasCx<'_, '_>) -> Look {
    match Look::of(cx.scheme()) {
        Look::Contrast => Look::Night,
        look => look,
    }
}

/// Some cards beside one another on a piece of the cloth, for a sentence of
/// How to play. Each lies `across` and `down` from the picture's corner.
pub(super) fn lesson<C>(cards: Vec<(Side, f64, f64)>, wears: Wears) -> Canvas<C> {
    const WIDTH: f64 = 26.0;
    let key = cards.iter().map(|&(side, x, y)| (side, x as i32, y as i32)).collect::<Vec<_>>();
    canvas(move |painter, cx| {
        draw::cloth(painter, cx.size(), wears.cloth, Look::of(cx.scheme()));
        for &(side, x, y) in &cards {
            card(painter, cx, (side, Point::new(x, y)), WIDTH, wears);
        }
    })
    .redraw_when(&(key, wears))
}
