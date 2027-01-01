// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a garden looks: [`Easel`] draws a [`Moment`] of a game in the size,
//! the display's scale and the colors it was set up for.
//!
//! The same easel serves the game's loop (`world`), the pictures on the home
//! page and the mazes' small ones. What a moment holds comes from
//! [`crate::rules::seen::Seen`], and nothing else is drawn.

mod contrast;
mod field;
mod garden;
mod kit;
mod look;
mod plan;
mod snake;
mod still;

#[cfg(test)]
mod tests;

use dukui::layout::{Circle, Path, Point, Rect, Size, Vector};
use dukui::render::{Painter, Pose, Sprite, StrokeStyle};
use dukui::style::{Color, Gradient};

pub(crate) use field::Field;
pub(crate) use garden::Gate;
pub(crate) use look::{Contrast, Look};
pub(crate) use plan::Plan;
pub(crate) use snake::Gliding;
pub(crate) use still::{Place, Still, picture, picture_beside_words};

use contrast::Outlines;
use garden::Garden;
use kit::Kit;
use snake::Skinned;

use crate::rules::{Cell, Player, Tile};

/// How far light reaches by night, in cells: as far as the rules say a cell
/// is seen, and a little for it to fade.
const LIGHT: f64 = 7.6;

/// A golden berry as a frame shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Golden {
    pub(crate) cell: Cell,
    /// How much of its time is left, from 1 to 0.
    pub(crate) left: f64,
    /// How far it has grown, from 0 to 1 and a little beyond.
    pub(crate) grown: f64,
}

/// A game as a frame shows it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment<'a> {
    pub(crate) plan: &'a Plan,
    pub(crate) snakes: &'a [Gliding<'a>],
    /// The berry and how far it has grown.
    pub(crate) berry: Option<(Cell, f64)>,
    pub(crate) golden: Option<Golden>,
    pub(crate) gates: &'a [Gate],
    /// The flowers, and how far the last one has opened.
    pub(crate) flowers: &'a [Cell],
    pub(crate) opened: f64,
    /// How dark it is, from 0 to 1.
    pub(crate) dark: f64,
}

/// The kept pictures for one size of a garden and one look.
pub(crate) struct Easel {
    field: Field,
    look: Look,
    /// The garden's pictures; high contrast has none.
    kit: Option<Kit>,
    bodies: [Skinned; 2],
    /// The light round a head, a lamp and a berry by night.
    light: Sprite,
}

impl Easel {
    pub(crate) fn new(field: Field, look: Look) -> Easel {
        let players = [Player::Leaf, Player::River];
        let bodies = players.map(|player| match look {
            Look::Contrast(contrast) => Skinned::plain(&field, contrast, player),
            look => match look.palette() {
                Some(palette) => Skinned::in_colors(&field, palette, player),
                None => unreachable!("only high contrast has no palette"),
            },
        });
        let kit = look.palette().map(|palette| Kit::new(&field, palette));
        Easel { field, look, kit, bodies, light: light(&field, look) }
    }

    /// Whether it is set up for this.
    pub(crate) fn fits(&self, field: &Field, look: Look) -> bool {
        self.field == *field && self.look == look
    }

    pub(crate) fn field(&self) -> &Field {
        &self.field
    }

    /// The color of points that rise from an eaten berry.
    pub(crate) fn points(&self) -> Color {
        match self.look {
            Look::Contrast(contrast) => contrast.mark,
            look => look.palette().map_or(Color::rgb8(255, 255, 255), |palette| palette.points),
        }
    }

    /// Draws `moment`.
    pub(crate) fn draw(&self, painter: &mut Painter<'_>, moment: &Moment<'_>) {
        let field = &self.field;
        let garden = self.garden();
        // Its own colors and size are in the key by the easel's: another
        // look has another easel, whose backdrops are its own.
        let key = (moment.plan, self.look.name(), field.key());
        painter.backdrop(key, |painter| match (&garden, self.look) {
            (Some(garden), look) => garden.draw(painter, moment.plan, look == Look::Night),
            (None, _) => self.outlines().draw(painter, moment.plan),
        });
        self.flowers(painter, moment);
        for gate in moment.gates {
            painter.part(("gate", gate.cell), |painter| match &garden {
                Some(garden) => garden.gate(painter, moment.plan, *gate),
                None => self.outlines().gate(painter, *gate),
            });
        }
        self.berries(painter, moment);
        if moment.dark > 0.0 {
            self.night(painter, moment);
        }
        if field.wraps {
            painter.clip(&field.place, |painter| self.snakes(painter, moment));
        } else {
            self.snakes(painter, moment);
        }
    }

    fn garden(&self) -> Option<Garden<'_>> {
        let (kit, palette) = (self.kit.as_ref()?, self.look.palette()?);
        Some(Garden { field: &self.field, palette, kit })
    }

    /// The painter of high contrast. In another look its colors are never
    /// asked for.
    fn outlines(&self) -> Outlines<'_> {
        let plain = Color::rgb8(255, 255, 255);
        let contrast = match self.look {
            Look::Contrast(contrast) => contrast,
            Look::Night | Look::Day => Contrast { ground: plain, ink: plain, mark: plain },
        };
        Outlines { field: &self.field, contrast }
    }

    fn flowers(&self, painter: &mut Painter<'_>, moment: &Moment<'_>) {
        let Some(kit) = &self.kit else { return };
        for (number, &cell) in moment.flowers.iter().enumerate() {
            let last = number + 1 == moment.flowers.len();
            let open = if last { moment.opened } else { 1.0 };
            kit.flower(painter, self.field.middle(cell), number, open, self.field.drawn());
        }
    }

    fn berries(&self, painter: &mut Painter<'_>, moment: &Moment<'_>) {
        let field = &self.field;
        let berry = |painter: &mut Painter<'_>, at: Point, golden: bool, grown: f64| match &self.kit
        {
            Some(kit) => kit.berry(painter, at, golden, grown),
            None => self.outlines().berry(painter, at, golden, grown),
        };
        if let Some((cell, grown)) = moment.berry {
            painter.part("berry", |painter| berry(painter, field.middle(cell), false, grown));
        }
        if let Some(golden) = moment.golden {
            let middle = field.middle(golden.cell);
            painter.part("golden", |painter| {
                berry(painter, middle, true, golden.grown);
                let ring = ring(middle, field.cell * 0.82, golden.left);
                let color = match self.look {
                    Look::Contrast(contrast) => contrast.mark,
                    look => look.palette().map_or(Color::rgb8(255, 255, 255), |own| own.ring),
                };
                painter.stroke(&ring, color, &StrokeStyle::new(2.0 * field.drawn()));
            });
        }
    }

    /// The dark over all but what the heads, the lamps and the berry light.
    fn night(&self, painter: &mut Painter<'_>, moment: &Moment<'_>) {
        let field = &self.field;
        let heads = moment.snakes.iter().filter_map(|snake| snake.head(field));
        let lamps = moment.plan.where_is(|tile| tile == Tile::Lamp);
        let berry = moment.berry.map(|(cell, _)| field.middle(cell));
        let lights: Vec<Point> =
            heads.chain(berry).chain(lamps.map(|cell| field.middle(cell))).collect();
        let whole = Rect::new(Point::new(0.0, 0.0), field.view);
        // What is lit is multiplied by white and the rest by black, of which
        // no picture brings anything back.
        let faint = (1.0 - moment.dark) as f32;
        painter.blend(dukui::render::BlendMode::Multiply, |painter| {
            painter
                .fill(&whole, Color::mix(Color::rgb8(0, 0, 0), Color::rgb8(255, 255, 255), faint));
            for at in lights {
                painter.sprite(&self.light, Pose::at(at).as_light());
            }
        });
    }

    fn snakes(&self, painter: &mut Painter<'_>, moment: &Moment<'_>) {
        let field = &self.field;
        let body = |snake: &Gliding<'_>| &self.bodies[snake.player as usize];
        for snake in moment.snakes {
            body(snake).shadow(painter, field, snake);
        }
        for snake in moment.snakes {
            body(snake).body(painter, field, snake, None);
        }
        // A bridge with something under it is drawn over that again, and so
        // is what goes over the bridge.
        let garden = self.garden();
        for cell in moment.snakes.iter().flat_map(|snake| snake.under()) {
            painter.part(("deck", cell), |painter| match &garden {
                Some(garden) => garden.deck(painter, moment.plan, cell),
                None => self.outlines().deck(painter, moment.plan, cell),
            });
            let over = field.rect(cell).outset(4.0 * field.drawn());
            painter.clip(&over, |painter| {
                for snake in moment.snakes {
                    body(snake).body(painter, field, snake, Some(cell));
                }
            });
        }
    }
}

/// What a light by night lights, white in the middle. In high contrast it
/// ends at once, since nothing there is half seen.
fn light(field: &Field, look: Look) -> Sprite {
    let radius = LIGHT * field.cell;
    let middle = Point::new(radius, radius);
    let white = Color::rgb8(255, 255, 255);
    let [near, far] = if matches!(look, Look::Contrast(_)) { [1.0, 1.0] } else { [0.9, 0.45] };
    let stops = [
        (0.0, white),
        (0.55, white.with_alpha(near)),
        (0.8, white.with_alpha(far)),
        (0.92, white.with_alpha(if far < 1.0 { 0.12 } else { 1.0 })),
        (1.0, white.with_alpha(0.0)),
    ];
    Sprite::draw(Size::new(radius * 2.0, radius * 2.0), field.scale, |painter| {
        painter.fill(&Circle::new(middle, radius), Gradient::radial(middle, radius, stops));
    })
}

/// The part of a ring from its top on, clockwise.
fn ring(middle: Point, radius: f64, part: f64) -> Path {
    let part = part.clamp(0.0, 1.0);
    let at = |part: f64| {
        let angle = part * std::f64::consts::TAU;
        middle + Vector::new(angle.sin() * radius, -angle.cos() * radius)
    };
    let mut path = Path::new();
    path.move_to(at(0.0));
    // Two arcs, since one can't go more than half way round.
    let half = part / 2.0;
    for end in [half, part] {
        path.arc_to(Vector::new(radius, radius), 0.0, false, true, at(end));
    }
    path
}
