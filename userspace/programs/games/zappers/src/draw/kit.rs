// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures a field of one size is drawn with: each thing that flies is
//! drawn once and then only put somewhere, turned, faded or as light.

use dukui::render::{Painter, Sprite};
use dukui::style::Color;

use super::bosses::{self, State};
use super::craft::{self, REACH};
use super::look::{Contrast, Look, PALETTE, Palette};
use super::pen::{Grain, disc, line, shine};
use super::sky;
use crate::rules::seen::SeenBoss;
use crate::rules::{Boss, Kind, Part, Power};

/// How far the light round a small thing reaches, in units.
const LIGHT: f64 = 32.0;
/// How far a drone reaches that is about to fire.
const DRONE: f64 = 31.0;

/// The kinds, in the order in which the rules number them.
const KINDS: [Kind; 4] = [Kind::Dart, Kind::Kite, Kind::Seed, Kind::Prism];
const POWERS: [Power; 5] = [Power::Twin, Power::Fan, Power::Rapid, Power::Shield, Power::Life];

/// The pictures of one kind of drone.
struct Drone {
    calm: Sprite,
    /// While it dives, and so can hit the ship.
    diving: Sprite,
    /// Over it, before it fires.
    bright: Sprite,
}

/// The pictures of a boss.
struct Fight {
    boss: Boss,
    body: Sprite,
    parts: Vec<(Part, [Sprite; 3])>,
    rings: Vec<Sprite>,
}

/// The light of the ship and its bolts, which falls on what is behind it: it makes a
/// bright sky brighter, where a color laid over it would dim it.
pub(super) struct Lights {
    /// That of the ship's engines, round them.
    pub(super) engines: Sprite,
    pub(super) bolt: Sprite,
}

pub(super) struct Kit {
    /// None in high contrast.
    pub(super) lights: Option<Lights>,
    pub(super) ship: Sprite,
    pub(super) shield: Sprite,
    drones: [Drone; 4],
    pub(super) cracks: Sprite,
    pub(super) bolt: Sprite,
    pub(super) shot: Sprite,
    capsules: [Sprite; 5],
    /// A star of the figure whose drone is gone, and one whose drone is
    /// away.
    pub(super) lit: Sprite,
    pub(super) faint: Sprite,
    /// White light of [`LIGHT`] units, to be tinted; in high contrast a ring.
    pub(super) light: Sprite,
    /// A splinter that points up.
    pub(super) splinter: Sprite,
    /// A star that drifts by; none in high contrast.
    pub(super) near: Option<Sprite>,
    fight: Option<Fight>,
}

/// A white line of 2 units round what is dangerous.
fn outline(painter: &mut Painter<'_>, shape: &dukui::layout::Path) {
    painter.stroke(shape, PALETTE.line.edge, &line(5.0));
    painter.stroke(shape, PALETTE.line.white, &line(2.6));
}

impl Kit {
    /// That for `look`. Whatever is dangerous has a white edge if
    /// `outlined`; `boss` is the one of the stage.
    pub(super) fn new(grain: Grain, look: Look, outlined: bool, boss: Option<&SeenBoss>) -> Kit {
        match look {
            Look::Night => Kit::in_colors(grain, &PALETTE, outlined, boss),
            Look::Contrast(colors) => Kit::plain(grain, colors, boss),
        }
    }

    fn in_colors(grain: Grain, palette: &Palette, outlined: bool, boss: Option<&SeenBoss>) -> Kit {
        let (edge, white) = (palette.line.edge, palette.line.white);
        let drone = |kind: Kind| {
            // No more than it needs: all of a sprite is drawn again as it moves.
            let reach = craft::drone_light(kind) + 1.0;
            let body = |with_edge: bool| {
                grain.sprite((reach, reach), |painter| {
                    if with_edge {
                        outline(painter, &craft::drone_shape(kind));
                    }
                    craft::drone(painter, &palette.drones, kind, edge);
                })
            };
            let calm = body(false);
            Drone {
                diving: if outlined { body(true) } else { calm.clone() },
                calm,
                bright: grain.sprite((DRONE, DRONE), |painter| {
                    shine(painter, (0.0, 0.0), DRONE, palette.drones.heart, 0.9);
                    painter.fill(&craft::drone_shape(kind), palette.drones.heart);
                }),
            }
        };
        let (_, engines) = craft::ENGINES;
        Kit {
            lights: Some(Lights {
                engines: grain.light(engines, palette.ship.light, craft::ENGINES_SHINE),
                bolt: grain.light(15.0, palette.ship.bolt, 0.7),
            }),
            ship: grain.sprite((29.0, 42.0), |painter| {
                craft::ship(painter, &palette.ship, edge);
            }),
            shield: grain
                .sprite((39.0, 39.0), |painter| craft::shield(painter, palette.ship.shield)),
            drones: KINDS.map(drone),
            cracks: grain
                .sprite((REACH + 2.0, REACH + 2.0), |painter| craft::cracks(painter, edge)),
            bolt: grain.sprite((3.0, 11.0), |painter| craft::bolt(painter, palette.ship.bolt)),
            shot: grain.sprite((15.0, 15.0), |painter| {
                if outlined {
                    outline(painter, &craft::shot_shape(1.0));
                }
                craft::shot(painter, &palette.drones);
            }),
            capsules: POWERS.map(|power| {
                grain.sprite((31.0, 31.0), |painter| {
                    craft::capsule(painter, &palette.powers, power, true);
                })
            }),
            lit: grain.sprite((15.0, 15.0), |painter| {
                shine(painter, (0.0, 0.0), 15.0, palette.stars.lit, 0.9);
                disc(painter, (0.0, 0.0), 2.6, white);
            }),
            faint: grain.sprite((9.0, 9.0), |painter| {
                shine(painter, (0.0, 0.0), 9.0, palette.stars.figure, 0.3);
                disc(painter, (0.0, 0.0), 1.8, palette.stars.figure.with_alpha(0.55));
            }),
            light: grain.light(LIGHT, white, 0.9),
            splinter: grain.sprite((2.0, 7.0), |painter| {
                let ray = dukui::layout::Rect::new(
                    super::pen::at(-0.8, -6.0),
                    dukui::layout::Size::new(1.6, 12.0),
                );
                painter.fill(&dukui::layout::RoundedRect::new(ray, 0.8), white);
            }),
            near: Some(near(grain.scale, palette)),
            fight: boss.map(|boss| Fight::in_colors(grain, palette, boss)),
        }
    }

    fn plain(grain: Grain, colors: Contrast, boss: Option<&SeenBoss>) -> Kit {
        let Contrast { ground, ink, mark } = colors;
        let drone = |kind: Kind| {
            let shape = craft::drone_shape(kind);
            let body = |color: Color| {
                grain.sprite((DRONE, DRONE), |painter| {
                    painter.fill(&shape, ground);
                    painter.stroke(&shape, color, &line(3.0));
                    if kind == Kind::Prism {
                        disc(painter, (0.0, 0.0), 4.0, color);
                    }
                })
            };
            Drone {
                calm: body(ink),
                diving: body(mark),
                bright: grain.sprite((DRONE, DRONE), |painter| painter.fill(&shape, mark)),
            }
        };
        let dot = |radius: f64, color: Color| {
            grain.sprite((radius, radius), |painter| disc(painter, (0.0, 0.0), radius, color))
        };
        let ring = |radius: f64, width: f64| {
            grain.sprite((radius, radius), |painter| {
                let circle = super::pen::ellipse(
                    (0.0, 0.0),
                    radius - width / 2.0,
                    radius - width / 2.0,
                    0.0,
                );
                painter.stroke(&circle, ink, &line(width));
            })
        };
        let bar = |across: f64, up: f64| {
            grain.sprite((across, up), |painter| {
                let bar = dukui::layout::Rect::new(
                    super::pen::at(-across, -up),
                    dukui::layout::Size::new(2.0 * across, 2.0 * up),
                );
                painter.fill(&bar, ink);
            })
        };
        Kit {
            lights: None,
            ship: grain.sprite((29.0, 29.0), |painter| {
                craft::ship_plain(painter, ink, ground, mark);
            }),
            shield: ring(38.0, 2.5),
            drones: KINDS.map(drone),
            cracks: grain.sprite((REACH + 2.0, REACH + 2.0), |painter| craft::cracks(painter, ink)),
            bolt: bar(2.0, 11.0),
            shot: grain.sprite((8.0, 11.0), |painter| {
                painter.fill(&craft::shot_shape(1.3), mark);
            }),
            capsules: POWERS.map(|power| {
                grain.sprite((20.0, 13.0), |painter| {
                    craft::capsule_plain(painter, ink, ground, power);
                })
            }),
            lit: dot(3.4, ink),
            faint: dot(1.4, ink),
            light: ring(LIGHT, 3.0),
            splinter: bar(1.0, 6.0),
            near: None,
            fight: boss.map(|boss| Fight::plain(grain, colors, boss)),
        }
    }

    pub(super) fn drone(&self, kind: Kind, dives: bool) -> &Sprite {
        let own = &self.drones[index(&KINDS, kind)];
        if dives { &own.diving } else { &own.calm }
    }

    pub(super) fn bright(&self, kind: Kind) -> &Sprite {
        &self.drones[index(&KINDS, kind)].bright
    }

    pub(super) fn capsule(&self, power: Power) -> &Sprite {
        &self.capsules[index(&POWERS, power)]
    }

    /// The boss it has pictures of.
    pub(super) fn boss(&self) -> Option<Boss> {
        self.fight.as_ref().map(|fight| fight.boss)
    }

    pub(super) fn body(&self) -> Option<&Sprite> {
        self.fight.as_ref().map(|fight| &fight.body)
    }

    pub(super) fn part(&self, part: Part, state: State) -> Option<&Sprite> {
        let parts = &self.fight.as_ref()?.parts;
        let (_, states) = parts.iter().find(|(own, _)| *own == part)?;
        Some(&states[state as usize])
    }

    pub(super) fn ring(&self, number: usize) -> Option<&Sprite> {
        self.fight.as_ref()?.rings.get(number)
    }
}

/// Where `one` is among `all`, which has every one there is.
fn index<T: PartialEq>(all: &[T], one: T) -> usize {
    all.iter().position(|own| *own == one).unwrap_or_default()
}

impl Fight {
    fn in_colors(grain: Grain, palette: &Palette, seen: &SeenBoss) -> Fight {
        Fight::new(
            grain,
            seen,
            |painter| bosses::body(painter, palette, seen.boss),
            |painter, part, state| bosses::part(painter, palette, part, state),
            |painter, ring| bosses::ring(painter, palette, seen.boss, ring),
        )
    }

    fn plain(grain: Grain, colors: Contrast, seen: &SeenBoss) -> Fight {
        Fight::new(
            grain,
            seen,
            |painter| bosses::body_plain(painter, colors, seen.boss),
            |painter, part, state| bosses::part_plain(painter, colors, part, state),
            |painter, ring| bosses::ring_plain(painter, colors, ring),
        )
    }

    fn new(
        grain: Grain,
        seen: &SeenBoss,
        body: impl FnOnce(&mut Painter<'_>),
        part: impl Fn(&mut Painter<'_>, Part, State),
        ring: impl Fn(&mut Painter<'_>, (f64, usize, f64)),
    ) -> Fight {
        let states = |piece: Part| {
            [State::Shut, State::Open, State::Bright].map(|state| {
                grain.sprite(bosses::part_reach(piece), |painter| part(painter, piece, state))
            })
        };
        let circle = |own: &crate::rules::seen::SeenRing| {
            let radius = f64::from(own.radius);
            let shape = (radius, own.gaps.len(), f64::from(own.gap));
            grain.sprite((radius + 8.0, radius + 8.0), |painter| ring(painter, shape))
        };
        Fight {
            boss: seen.boss,
            body: grain.sprite(bosses::reach(seen.boss), body),
            parts: seen.parts.iter().map(|own| (own.part, states(own.part))).collect(),
            rings: seen.rings.iter().map(circle).collect(),
        }
    }
}

/// A near star, in logical pixels: it is as large in every window.
fn near(scale: f64, palette: &Palette) -> Sprite {
    Grain { unit: 1.0, scale }.sprite((14.0, 14.0), |painter| {
        sky::near_star(painter, palette, (0.0, 0.0), 6.0);
    })
}
