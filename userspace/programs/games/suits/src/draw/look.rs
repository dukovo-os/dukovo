// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of the deck and the table, read from `look.toml`, and which
//! of them a window takes: the night's, the day's, or high contrast's.

use dukui::style::{ByScheme, Color, ColorFile, Scheme};
use serde::Deserialize;

use crate::preferences::{Back, Cloth};
use crate::rules::Suit;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    paper: Paper,
    inks: Inks,
    dresses: Dresses,
    backs: Backs,
    cloths: Cloths,
    /// Lines and marks on the cloth.
    spots: ByScheme<Color>,
}

/// What a card's face is printed on.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Paper {
    pub(crate) faces: [Color; 3],
    pub(crate) edge: Color,
    pub(crate) sun: Color,
}

/// The four suits' ranks and marks.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inks {
    two: [Color; 4],
    four: [Color; 4],
    contrast: [Color; 4],
}

/// A figure's robe, lining, gold, skin and hair.
pub(crate) type FigureColors = [Color; 5];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dresses {
    spades: FigureColors,
    hearts: FigureColors,
    diamonds: FigureColors,
    clubs: FigureColors,
}

/// A back's lit corner, shaded corner, circles and gold.
pub(crate) type BackColors = [Color; 4];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backs {
    tide: BackColors,
    ember: BackColors,
    slate: BackColors,
    fern: BackColors,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cloths {
    tide: [Color; 4],
    pine: [Color; 4],
    plum: [Color; 4],
    walnut: [Color; 4],
}

static COLORS: ColorFile<Colors> = ColorFile::new(include_str!("../../look.toml"));

/// How a window shows the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Look {
    /// By night, for a dark window.
    Night,
    /// By day, for a light one.
    Day,
    /// Black and white, for a window in high contrast.
    Contrast,
}

impl Look {
    /// That of a window in `scheme`.
    pub(crate) fn of(scheme: Scheme) -> Look {
        match scheme {
            Scheme::Dark => Look::Night,
            Scheme::Light => Look::Day,
            Scheme::HighContrast => Look::Contrast,
        }
    }

    /// Lines and marks on the cloth.
    pub(crate) fn spot(self) -> Color {
        match self {
            Look::Night => COLORS.spots.dark,
            Look::Day => COLORS.spots.light,
            Look::Contrast => Color::rgb8(255, 255, 255),
        }
    }

    /// `suit`'s ink, in `four` colors or in two.
    pub(crate) fn ink(self, suit: Suit, four: bool) -> Color {
        let inks = match self {
            Look::Contrast if !four => &COLORS.inks.contrast,
            _ if four => &COLORS.inks.four,
            _ => &COLORS.inks.two,
        };
        inks[place(suit)]
    }

    /// `cloth` in the lamp's light and away from it.
    pub(crate) fn cloth(self, cloth: Cloth) -> [Color; 2] {
        let cloths = &COLORS.cloths;
        let [lit, shaded, by_day, shaded_by_day] = match cloth {
            Cloth::Tide => cloths.tide,
            Cloth::Pine => cloths.pine,
            Cloth::Plum => cloths.plum,
            Cloth::Walnut => cloths.walnut,
        };
        match self {
            Look::Night => [lit, shaded],
            Look::Day => [by_day, shaded_by_day],
            Look::Contrast => [Color::rgb8(0, 0, 0); 2],
        }
    }
}

fn place(suit: Suit) -> usize {
    match suit {
        Suit::Spades => 0,
        Suit::Hearts => 1,
        Suit::Diamonds => 2,
        Suit::Clubs => 3,
    }
}

pub(crate) fn paper() -> &'static Paper {
    &COLORS.paper
}

/// What `suit`'s king, queen and jack wear.
pub(crate) fn figure(suit: Suit) -> &'static FigureColors {
    let dresses = &COLORS.dresses;
    [&dresses.spades, &dresses.hearts, &dresses.diamonds, &dresses.clubs][place(suit)]
}

pub(crate) fn back(back: Back) -> &'static BackColors {
    match back {
        Back::Tide => &COLORS.backs.tide,
        Back::Ember => &COLORS.backs.ember,
        Back::Slate => &COLORS.backs.slate,
        Back::Fern => &COLORS.backs.fern,
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::{assert_shape_shows, assert_words_read};

    use super::*;
    use crate::rules::SUITS;

    const LOOKS: [Look; 3] = [Look::Night, Look::Day, Look::Contrast];

    #[test]
    fn every_mark_reads_on_the_paper() {
        for look in LOOKS {
            for four in [false, true] {
                for suit in SUITS {
                    let what = format!("{suit:?} for {look:?}");
                    assert_words_read(&what, look.ink(suit, four), &paper().faces);
                }
            }
        }
    }

    #[test]
    fn an_empty_place_shows_on_every_cloth() {
        for look in LOOKS {
            for cloth in Cloth::ALL {
                let what = format!("a place on {cloth:?} for {look:?}");
                assert_words_read(&what, look.spot(), &look.cloth(cloth));
            }
        }
    }

    #[test]
    fn a_card_stands_out_from_every_cloth() {
        for cloth in Cloth::ALL {
            let what = format!("a card on {cloth:?}");
            assert_shape_shows(&what, &paper().faces[2..], &Look::Night.cloth(cloth));
        }
    }
}
