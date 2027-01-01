// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of the walls and places, read from `look.toml`, and which of
//! them a window takes: those, or the computer's own in high contrast.

use dukui::style::{Color, ColorFile, Scheme, Token};
use serde::Deserialize;

use crate::rules::Power;
use crate::walls::{Material, Place};

/// A lit, a middle and a shaded color.
pub(crate) type Shades = [Color; 3];

/// The colors of the game. `look.toml` says what each is for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Palette {
    bricks: Bricks,
    pub(crate) places: Places,
    pub(crate) things: Things,
    powers: Powers,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Bricks {
    clay: Shades,
    sandstone: Shades,
    stone: Shades,
    mossy_stone: Shades,
    glass: Shades,
    iron: Shades,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct Places {
    quarry: [Color; 4],
    old_town: [Color; 4],
    glassworks: [Color; 4],
    summit: [Color; 4],
    pub(crate) veil: Color,
    pub(crate) window: Color,
    pub(crate) fire: [Color; 2],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Things {
    pub(crate) ball: Shades,
    pub(crate) edge: Color,
    pub(crate) trail: Color,
    pub(crate) glow: Color,
    pub(crate) paddle: Shades,
    pub(crate) band: Shades,
    pub(crate) lamp: Color,
    pub(crate) dust: Color,
    pub(crate) points: Color,
    pub(crate) mark: Color,
    pub(crate) fault: Color,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Powers {
    wide: Color,
    easy: Color,
    triple: Color,
    catch: Color,
    life: Color,
}

static LOOK: ColorFile<Palette> = ColorFile::new(include_str!("../../look.toml"));

impl Palette {
    /// The colors of a brick of `material`.
    pub(crate) fn brick(&self, material: Material) -> Shades {
        match material {
            Material::Clay => self.bricks.clay,
            Material::Sandstone => self.bricks.sandstone,
            Material::Stone => self.bricks.stone,
            Material::MossyStone => self.bricks.mossy_stone,
            Material::Glass => self.bricks.glass,
            Material::Iron => self.bricks.iron,
        }
    }

    /// The sky of `place`, from its top down.
    pub(crate) fn sky(&self, place: Place) -> [Color; 4] {
        match place {
            Place::Quarry => self.places.quarry,
            Place::OldTown => self.places.old_town,
            Place::Glassworks => self.places.glassworks,
            Place::Summit => self.places.summit,
        }
    }

    /// The color of a capsule with `power` in it.
    pub(crate) fn power(&self, power: Power) -> Color {
        match power {
            Power::Wide => self.powers.wide,
            Power::Easy => self.powers.easy,
            Power::Triple => self.powers.triple,
            Power::Catch => self.powers.catch,
            Power::Life => self.powers.life,
        }
    }
}

/// The color of a capsule with `power` in it, for what stands beside its
/// picture.
pub(crate) fn power_color(power: Power) -> Color {
    LOOK.power(power)
}

/// The three colors high contrast is drawn in: the computer's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contrast {
    pub(crate) ground: Color,
    pub(crate) ink: Color,
    /// What the person has to watch: a ball, a capsule, a plus on a brick.
    pub(crate) mark: Color,
}

/// How a window shows a wall.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Look {
    /// In the colors of `look.toml`.
    Colors(&'static Palette),
    /// In shapes alone.
    Contrast(Contrast),
}

impl Look {
    /// That of a window in `scheme`, whose own colors `color` gives.
    pub(crate) fn of(scheme: Scheme, color: impl Fn(Token) -> Color) -> Look {
        match scheme {
            Scheme::Dark | Scheme::Light => Look::Colors(&LOOK),
            Scheme::HighContrast => Look::Contrast(Contrast {
                ground: color(Token::Background),
                ink: color(Token::Text),
                mark: color(Token::Accent),
            }),
        }
    }

    /// What tells it from another in a key.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Look::Colors(_) => "colors",
            Look::Contrast(_) => "contrast",
        }
    }

    /// The color of words over a place.
    pub(crate) fn words(self) -> Color {
        match self {
            Look::Colors(palette) => palette.things.points,
            Look::Contrast(contrast) => contrast.ink,
        }
    }

    /// The color that says where the builder is.
    pub(crate) fn mark(self) -> Color {
        match self {
            Look::Colors(palette) => palette.things.mark,
            Look::Contrast(contrast) => contrast.mark,
        }
    }

    /// The color of a ring round a brick with a fault.
    pub(crate) fn fault(self) -> Color {
        match self {
            Look::Colors(palette) => palette.things.fault,
            Look::Contrast(contrast) => contrast.mark,
        }
    }
}

impl PartialEq for Look {
    fn eq(&self, other: &Look) -> bool {
        match (self, other) {
            (Look::Colors(_), Look::Colors(_)) => true,
            (Look::Contrast(own), Look::Contrast(others)) => own == others,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::{assert_shape_shows, assert_words_read};

    use super::super::places::veiled;
    use super::*;

    /// Every color of the sky behind a wall and the ball, as it shows.
    fn skies() -> impl Iterator<Item = (Place, Vec<Color>)> {
        Place::ALL.into_iter().map(|place| (place, veiled(&LOOK, place).to_vec()))
    }

    #[test]
    fn what_is_played_with_stands_out_from_every_place() {
        for (place, sky) in skies() {
            let named = |thing: &str| format!("{thing} in {place:?}");
            for material in Material::ALL {
                // A brick stands out by its face or by its light upper edge.
                assert_shape_shows(&named(&format!("{material:?}")), &LOOK.brick(material), &sky);
            }
            assert_shape_shows(&named("a ball"), &LOOK.things.ball, &sky);
            assert_shape_shows(&named("the paddle"), &LOOK.things.paddle, &sky);
            for power in [Power::Wide, Power::Easy, Power::Triple, Power::Catch, Power::Life] {
                let color = LOOK.power(power);
                let edge = Color::mix(color, Color::hex("#FFFFFF"), 0.6);
                assert_shape_shows(&named(&format!("{power:?}")), &[color, edge], &sky);
            }
            for (mark, color) in [("mark", LOOK.things.mark), ("fault", LOOK.things.fault)] {
                assert_shape_shows(&named(mark), &[color], &sky);
            }
        }
    }

    #[test]
    fn points_are_read_over_every_place() {
        for (place, sky) in skies() {
            assert_words_read(&format!("points in {place:?}"), LOOK.things.points, &sky);
        }
    }
}
