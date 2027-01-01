// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The deck at one size: each face and the back as a sprite, drawn when it
//! is first shown.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dukui::CanvasCx;
use dukui::layout::{Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, Shadow, Sprite, Transform};
use dukui::style::Color;

use super::face;
use super::look::Look;
use crate::preferences::Back;
use crate::rules::{Card, Suit};

/// The room around a card that its shadow takes, in logical pixels.
pub(crate) const MARGIN: f64 = 6.0;

/// How many decks are kept drawn: the table's, the home page's sizes and
/// one before a change of the window's size.
const MOST_DECKS: usize = 8;

thread_local! {
    /// The decks that were shown last, the latest last. A view is made anew
    /// each time and has no place of its own to keep them.
    static DECKS: RefCell<Vec<Rc<Deck>>> = const { RefCell::new(Vec::new()) };
}

/// The height of a card `width` wide.
pub(crate) fn card_height(width: f64) -> f64 {
    (width * 1.42).round()
}

/// The outline of a card `width` wide whose corner is `at`.
pub(crate) fn card_shape(at: Point, width: f64) -> RoundedRect {
    RoundedRect::new(Rect::new(at, Size::new(width, card_height(width))), width * 0.075)
}

/// How a deck looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dress {
    pub(crate) look: Look,
    /// Whether each suit has a color of its own.
    pub(crate) four: bool,
    pub(crate) back: Back,
}

/// The side of a card that is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Side {
    Face(Suit, u8),
    Back,
}

impl Side {
    pub(crate) fn of(card: Card) -> Side {
        Side::Face(card.suit, card.rank)
    }
}

/// The deck in one dress, at one size, for one display.
#[derive(Debug)]
pub(crate) struct Deck {
    dress: Dress,
    width: f64,
    scale: f64,
    /// Each card with its shadow and without.
    sprites: RefCell<HashMap<(Side, bool), Sprite>>,
}

impl Deck {
    /// The deck in `dress`, its cards `width` wide, on a display of `scale`
    /// device pixels to a logical one.
    pub(crate) fn of(dress: Dress, width: f64, scale: f64) -> Rc<Deck> {
        DECKS.with_borrow_mut(|decks| {
            let fits =
                |deck: &Rc<Deck>| deck.dress == dress && deck.width == width && deck.scale == scale;
            let deck = match decks.iter().position(fits) {
                Some(at) => decks.remove(at),
                None => {
                    if decks.len() == MOST_DECKS {
                        decks.remove(0);
                    }
                    Rc::new(Deck { dress, width, scale, sprites: RefCell::default() })
                }
            };
            decks.push(Rc::clone(&deck));
            deck
        })
    }

    /// The card that shows `side`, with the shadow it casts on what it lies
    /// on where it is `shadowed`: its corner is [`MARGIN`] from the sprite's.
    fn sprite(&self, cx: &CanvasCx<'_, '_>, side: Side, shadowed: bool) -> Sprite {
        let mut sprites = self.sprites.borrow_mut();
        let sprite = sprites.entry((side, shadowed)).or_insert_with(|| {
            let (w, dress) = (self.width, self.dress);
            let room = Size::new(w + 2.0 * MARGIN, card_height(w) + 2.0 * MARGIN);
            Sprite::draw(room, self.scale, |painter| {
                let place = Transform::translate(Vector::new(MARGIN, MARGIN));
                painter.transform(place, |painter| {
                    if shadowed && dress.look != Look::Contrast {
                        lying(painter, w);
                    }
                    match side {
                        Side::Face(suit, rank) => {
                            face::face(painter, cx, w, (suit, rank), (dress.look, dress.four));
                        }
                        Side::Back => face::back(painter, w, dress.back, dress.look),
                    }
                });
            })
        });
        sprite.clone()
    }

    /// Draws the card that shows `side` with its corner at `at`, `shadowed`
    /// unless it lies right on another.
    pub(crate) fn draw(
        &self,
        painter: &mut Painter<'_>,
        cx: &CanvasCx<'_, '_>,
        side: Side,
        at: Point,
        shadowed: bool,
    ) {
        // A sprite is posed by its middle.
        let middle = Point::new(at.x + self.width / 2.0, at.y + card_height(self.width) / 2.0);
        painter.sprite(&self.sprite(cx, side, shadowed), middle);
    }
}

/// The shadow of a card `width` wide that lies on the table.
fn lying(painter: &mut Painter<'_>, width: f64) {
    let shadow = Shadow::new(Vector::new(0.0, 1.5), 4.0, Color::rgb8(0, 0, 0).with_alpha(0.45));
    painter.shadow(&card_shape(Point::default(), width), &shadow);
}

#[cfg(test)]
mod tests {
    use dukui::prelude::*;
    use dukui::testing::{TestApp, Variants};

    use super::super::cloth::cloth;
    use super::*;
    use crate::app::AppCommand;
    use crate::preferences::Cloth;
    use crate::rules::{KING, SUITS};

    /// All 52 cards and the four backs, `width` wide, a suit a row.
    struct Sheet {
        width: f64,
        dress: Dress,
    }

    impl Component for Sheet {
        type Command = AppCommand;

        fn view(&self) -> Element<AppCommand> {
            let Sheet { width, dress } = *self;
            canvas(move |painter, cx| {
                cloth(painter, cx.size(), Cloth::Tide, dress.look);
                let deck = Deck::of(dress, width, cx.scale());
                for (row, (suit, back)) in (0_u8..).zip(SUITS.into_iter().zip(Back::ALL)) {
                    let at = |place: u8| {
                        Point::new(
                            8.0 + f64::from(place) * (width + 8.0),
                            8.0 + f64::from(row) * (card_height(width) + 8.0),
                        )
                    };
                    for rank in 1..=KING {
                        deck.draw(painter, cx, Side::Face(suit, rank), at(rank - 1), true);
                    }
                    let backs = Deck::of(Dress { back, ..dress }, width, cx.scale());
                    backs.draw(painter, cx, Side::Back, at(KING), true);
                }
            })
            .describe(Text::verbatim("The deck"))
            .into_element()
        }

        fn run(&mut self, _: AppCommand, _: &mut Cx<Self>) {}
    }

    fn sheet(width: f64, dress: Dress) -> TestApp {
        let (across, down) = (14.0 * (width + 8.0) + 8.0, 4.0 * (card_height(width) + 8.0) + 8.0);
        let app = App::new("org.dukovo.suits");
        let mut test = TestApp::new(app.window(move || Window::new(Sheet { width, dress })));
        test.resize(across as u32, down as u32);
        test
    }

    fn dress(look: Look, four: bool) -> Dress {
        Dress { look, four, back: Back::Tide }
    }

    #[test]
    fn the_whole_deck_reads_at_three_sizes() {
        let night = dress(Look::Night, false);
        sheet(104.0, night).snapshot_in("deck-large", Variants::DEFAULT.as_checksums());
        sheet(72.0, night).snapshot("deck-middle");
        sheet(44.0, night).snapshot("deck-small");
        let four = dress(Look::Day, true);
        sheet(72.0, four).snapshot_in("deck-four-colors", Variants::DEFAULT.as_checksums());
        sheet(44.0, four).snapshot("deck-four-colors-small");
        sheet(72.0, dress(Look::Contrast, false)).snapshot("deck-contrast");
    }
}
