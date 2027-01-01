// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of the sky and of what flies in it, read from `look.toml`, and
//! whether a window takes them: a dark one and a light one do, and high
//! contrast has the computer's own.

use dukui::style::{Color, ColorFile, Scheme};
use serde::Deserialize;

use crate::rules::{Kind, Power};

/// A sky: its top, its foot, and the three lights in it.
pub(crate) type Sky = [Color; 5];

/// The colors of the game. `look.toml` says what each is for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Palette {
    pub(crate) skies: Skies,
    pub(crate) stars: Stars,
    pub(crate) line: Line,
    pub(crate) ship: ShipColors,
    pub(crate) drones: Drones,
    pub(crate) powers: Powers,
    pub(crate) bosses: Bosses,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Skies {
    pub(crate) teal: Sky,
    pub(crate) ice: Sky,
    pub(crate) violet: Sky,
    pub(crate) ember: Sky,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stars {
    pub(crate) cold: Color,
    pub(crate) warm: Color,
    pub(crate) near: Color,
    pub(crate) figure: Color,
    pub(crate) lit: Color,
    pub(crate) gold: Color,
    pub(crate) rim: Color,
    pub(crate) side: Color,
    pub(crate) beyond: Color,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub(crate) edge: Color,
    pub(crate) white: Color,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShipColors {
    pub(crate) hull: [Color; 4],
    pub(crate) left: [Color; 2],
    pub(crate) right: [Color; 2],
    pub(crate) tip: Color,
    pub(crate) glass: [Color; 3],
    pub(crate) flame: [Color; 3],
    pub(crate) light: Color,
    pub(crate) core: [Color; 2],
    pub(crate) shield: Color,
    pub(crate) bolt: Color,
    pub(crate) zap: [Color; 2],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Drones {
    pub(crate) dart: [Color; 4],
    pub(crate) kite: [Color; 4],
    pub(crate) seed: [Color; 4],
    /// Its six faces.
    pub(crate) prism: [Color; 6],
    pub(crate) heart: Color,
    pub(crate) shot: Color,
}

impl Drones {
    /// The light round a drone of `kind`.
    pub(crate) fn light(&self, kind: Kind) -> Color {
        match kind {
            Kind::Dart => self.dart[3],
            Kind::Kite => self.kite[3],
            Kind::Seed => self.seed[3],
            Kind::Prism => self.prism[1],
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Powers {
    twin: Color,
    fan: Color,
    rapid: Color,
    shield: Color,
    life: Color,
    /// What a capsule's color darkens to.
    pub(crate) shade: Color,
}

impl Powers {
    pub(crate) fn of(&self, power: Power) -> Color {
        match power {
            Power::Twin => self.twin,
            Power::Fan => self.fan,
            Power::Rapid => self.rapid,
            Power::Shield => self.shield,
            Power::Life => self.life,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bosses {
    pub(crate) lantern: [Color; 4],
    pub(crate) lamp: [Color; 3],
    pub(crate) loom: [Color; 4],
    pub(crate) threads: [Color; 2],
    pub(crate) shuttle: [Color; 3],
    pub(crate) orrery: [Color; 4],
    pub(crate) moons: [Color; 3],
    pub(crate) core: [Color; 4],
    pub(crate) zenith: [Color; 4],
    pub(crate) hull: [Color; 3],
    pub(crate) turret: Color,
}

/// The game's colors.
pub(crate) static PALETTE: ColorFile<Palette> = ColorFile::new(include_str!("../../look.toml"));

/// The sky over the stage of `number`.
pub(crate) fn sky_of(number: u8) -> &'static Sky {
    let skies = &PALETTE.skies;
    match number {
        0..=5 => &skies.teal,
        6..=10 => &skies.ice,
        13..=15 => &skies.ember,
        _ => &skies.violet,
    }
}

/// The three colors high contrast is drawn in: the computer's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contrast {
    pub(crate) ground: Color,
    pub(crate) ink: Color,
    /// Whatever can hit the ship, and the spot of it that can be hit.
    pub(crate) mark: Color,
}

/// How a window shows the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Look {
    /// In the game's colors, in a light window too.
    Night,
    Contrast(Contrast),
}

impl Look {
    /// That of a window in `scheme`, whose own colors are `contrast`.
    pub(crate) fn of(scheme: Scheme, contrast: impl FnOnce() -> Contrast) -> Look {
        match scheme {
            Scheme::Dark | Scheme::Light => Look::Night,
            Scheme::HighContrast => Look::Contrast(contrast()),
        }
    }

    /// The color of points that rise in the field.
    pub(crate) fn points(self) -> Color {
        match self {
            Look::Night => Color::mix(PALETTE.stars.lit, PALETTE.line.white, 0.5),
            Look::Contrast(colors) => colors.ink,
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::{assert_shape_shows, assert_words_read};

    use super::*;

    /// The grounds something may fly over in `sky`: its top, its foot, and
    /// where two of its lights lie on each other near the foot. The lights
    /// are a fifth of their color, and no more than two meet in a middle.
    fn grounds([top, foot, one, two, three]: Sky) -> Vec<Color> {
        let lit = |light: Color| Color::mix(foot, light, 0.36);
        vec![top, foot, lit(one), lit(two), lit(three)]
    }

    #[test]
    fn what_is_played_with_stands_out_from_every_sky() {
        let Skies { teal, ice, violet, ember } = PALETTE.skies;
        let (ship, drones) = (&PALETTE.ship, &PALETTE.drones);
        for (name, sky) in [("teal", teal), ("ice", ice), ("violet", violet), ("ember", ember)] {
            let grounds = grounds(sky);
            // A thing with a dark edge stands out by its edge or its faces.
            let things = [
                ("ship", &ship.hull[..3]),
                ("core", &ship.core[..]),
                ("bolt", &[ship.bolt][..]),
                ("shot", &[drones.heart, drones.shot][..]),
                ("dart", &drones.dart[..2]),
                ("kite", &drones.kite[..2]),
                ("seed", &drones.seed[..2]),
                ("prism", &drones.prism[..2]),
                ("lit star", &[PALETTE.stars.lit][..]),
            ];
            for (thing, colors) in things {
                assert_shape_shows(&format!("{thing} in {name}"), colors, &grounds);
            }
            assert_words_read(&format!("points in {name}"), PALETTE.stars.lit, &grounds);
        }
    }

    #[test]
    fn every_stage_has_the_sky_of_its_part_of_the_way() {
        let skies = &PALETTE.skies;
        let of = [(5, skies.teal), (10, skies.ice), (12, skies.violet), (15, skies.ember)];
        for (stage, sky) in of.into_iter().chain([(20, skies.violet)]) {
            assert_eq!(*sky_of(stage), sky, "stage {stage}");
        }
    }
}
