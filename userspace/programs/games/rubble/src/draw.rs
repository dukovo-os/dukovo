// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a wall looks: [`Easel`] draws a [`Moment`] of a game in the size, the
//! display's scale and the look it was set up for.
//!
//! The scene behind is a backdrop, and every brick, ball and splinter is a
//! sprite, so a frame draws again only what moved. What a moment holds comes
//! from [`crate::rules::seen::Seen`] and from what the loop saw happen, and
//! nothing else is drawn.

mod bricks;
mod field;
mod heap;
mod kit;
mod look;
mod places;
mod still;
mod things;

#[cfg(test)]
mod tests;

use dukui::layout::{Point, Rect, Size, Vector};
use dukui::render::{Painter, Pose, Sprite, StrokeStyle};
use dukui::style::Color;

pub(crate) use field::{Field, length, placed};
pub(crate) use heap::{Piece, heap, strewn};
pub(crate) use kit::Dice;
pub(crate) use look::{Look, power_color};
pub(crate) use still::{brick_at, bricks_of, one, picture, rubble, sample, scene, wall};
pub(crate) use things::{ball, capsule, paddle};

use kit::{CLOUD, Kit, LIGHT, STREAK, Shine, WHITE};

use crate::rules::field::{BRICK_HEIGHT, BRICK_WIDTH, HEIGHT, PADDLE_HEIGHT, PADDLE_TOP};
use crate::rules::{Brick, Power};
use crate::walls::{Cell, Material, Place};

/// How far the light of the ball, the paddle's lamp, a capsule and a burst
/// reaches, in the field's lengths, and how strong each is.
const BALL_LIGHT: (f64, f32) = (30.0, 0.5);
const LAMP: (f64, f32) = (0.55, 0.22);
const CAPSULE_LIGHT: (f64, f32) = (30.0, 0.4);
const BURST_LIGHT: (f64, f32) = (34.0, 0.35);
/// How strong the first disc of a trail is.
const TRAIL: f32 = 0.34;

/// A ball, and where it was: the last place first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Flying {
    pub(crate) at: Point,
    pub(crate) trail: Vec<Point>,
}

/// A loose brick on its way down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Loose {
    /// The cell it is from, which its specks go with.
    pub(crate) cell: Cell,
    pub(crate) brick: Brick,
    /// Its middle.
    pub(crate) at: Point,
    pub(crate) turn: f64,
    /// How strong the dust behind it is, from 0 to 1.
    pub(crate) dust: f32,
}

/// A cloud of dust, over a piece that falls or where a brick burst.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cloud {
    pub(crate) at: Point,
    /// How large it is: about a third of its width.
    pub(crate) size: f64,
    pub(crate) faded: f32,
}

/// A splinter of a brick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Splinter {
    pub(crate) at: Point,
    pub(crate) material: Material,
    pub(crate) shape: usize,
    pub(crate) turn: f64,
    pub(crate) faded: f32,
}

/// The light where a ball broke a brick, `faded` as it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Burst {
    pub(crate) at: Point,
    pub(crate) material: Material,
    pub(crate) faded: f32,
}

/// A game as a frame shows it. Places are the field's own lengths.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment<'a> {
    pub(crate) place: Place,
    /// The bricks that stand, row by row.
    pub(crate) bricks: &'a [Option<Brick>],
    pub(crate) heap: &'a [Piece],
    pub(crate) loose: &'a [Loose],
    pub(crate) clouds: &'a [Cloud],
    pub(crate) bursts: &'a [Burst],
    pub(crate) splinters: &'a [Splinter],
    pub(crate) capsules: &'a [(Power, Point)],
    pub(crate) balls: &'a [Flying],
    /// The middle of the paddle and its width.
    pub(crate) paddle: (f64, f64),
}

/// The kept pictures for one size of the field and one look.
pub(crate) struct Easel {
    field: Field,
    look: Look,
    kit: Kit,
    /// The paddle in the width it had last.
    paddle: (f64, Sprite),
}

impl Easel {
    pub(crate) fn new(field: Field, look: Look, paddle: f64) -> Easel {
        let kit = Kit::new(&field, look);
        Easel { paddle: (paddle, kit::paddle(&field, look, paddle)), field, look, kit }
    }

    /// Whether it is set up for this.
    pub(crate) fn fits(&self, field: &Field, look: Look) -> bool {
        self.field == *field && self.look == look
    }

    /// Has the paddle in this width, which powers and help change.
    pub(crate) fn set_paddle(&mut self, width: f64) {
        if self.paddle.0 != width {
            self.paddle = (width, kit::paddle(&self.field, self.look, width));
        }
    }

    pub(crate) fn field(&self) -> &Field {
        &self.field
    }

    pub(crate) fn look(&self) -> Look {
        self.look
    }

    /// Draws `moment`.
    pub(crate) fn draw(&self, painter: &mut Painter<'_>, moment: &Moment<'_>) {
        let key = (moment.place as u8, self.look.name(), self.field.key());
        painter.backdrop(key, |painter| self.behind(painter, moment.place));
        let shine = self.kit.shine.as_ref();
        if let Some(shine) = shine {
            for piece in moment.heap {
                let up = f64::from(HEIGHT) - piece.at.1;
                let at = self.field.at(Point::new(piece.at.0, up));
                painter.sprite(shine.piece(piece), Pose::at(at).turned(piece.turn));
            }
        }
        for (index, brick) in moment.bricks.iter().enumerate() {
            if let Some(brick) = brick {
                let cell = Cell::at(index);
                let corner = self.field.corner(cell);
                painter.sprite(self.kit.brick(*brick, cell), Pose::from_corner(corner));
            }
        }
        if let Some(shine) = shine {
            self.dust(painter, shine, moment);
        }
        for loose in moment.loose {
            let pose = Pose::at(self.field.at(loose.at)).turned(loose.turn);
            painter.sprite(self.kit.brick(loose.brick, loose.cell), pose);
        }
        if let Some(shine) = shine {
            self.bursts(painter, shine, moment);
        }
        for &(power, at) in moment.capsules {
            let at = self.field.at(at);
            if let Some(color) = self.own_light(power) {
                self.light(painter, at, color, CAPSULE_LIGHT, 1.0);
            }
            painter.sprite(self.kit.capsule(power), Pose::at(at));
        }
        self.paddle(painter, moment.paddle);
        for ball in moment.balls {
            self.ball(painter, ball);
        }
    }

    /// The scene, darker beside the field, with a line where a ball bounces
    /// off, and the ground.
    fn behind(&self, painter: &mut Painter<'_>, place: Place) {
        let field = self.field.place();
        let Size { width, height } = self.field.view;
        scene(painter, self.look, self.field.view, place);
        let beside = [
            Rect::new(Point::default(), Size::new(field.left(), height)),
            Rect::new(Point::new(field.right(), 0.0), Size::new(width - field.right(), height)),
            Rect::new(
                field.origin - Vector::new(0.0, field.top()),
                Size::new(field.width(), field.top()),
            ),
        ];
        let line = 1.0 / self.field.scale;
        match self.look {
            Look::Colors(palette) => {
                for part in beside {
                    painter.fill(&part, palette.places.veil.with_alpha(0.34));
                }
                let below = height - field.bottom();
                let ground = Rect::new(Point::new(0.0, field.bottom()), Size::new(width, below));
                painter.fill(&ground, palette.places.veil.with_alpha(0.72));
                let edge = WHITE.with_alpha(0.2);
                for x in [field.left() - line, field.right()] {
                    let side =
                        Rect::new(Point::new(x, field.top()), Size::new(line, field.height()));
                    painter.fill(&side, edge);
                }
                let top = Point::new(field.left(), field.top() - line);
                painter.fill(&Rect::new(top, Size::new(field.width(), line)), edge);
            }
            Look::Contrast(contrast) => {
                let edge = StrokeStyle::new(2.0);
                painter.stroke(&field.inset(1.0), contrast.ink, &edge);
            }
        }
    }

    /// The light of a capsule's color, where there is light.
    fn own_light(&self, power: Power) -> Option<Color> {
        match self.look {
            Look::Colors(palette) => Some(palette.power(power)),
            Look::Contrast(_) => None,
        }
    }

    /// Light of `color` round `at`, `part` of its strength.
    fn light(
        &self,
        painter: &mut Painter<'_>,
        at: Point,
        color: Color,
        (reach, strength): (f64, f32),
        part: f32,
    ) {
        if let Some(shine) = &self.kit.shine {
            let pose = Pose::at(at).sized(reach / LIGHT).tinted(color);
            painter.sprite(&shine.light, pose.faded(strength * part).as_light());
        }
    }

    /// The dust behind what falls, which hangs in the air as the bricks turn.
    fn dust(&self, painter: &mut Painter<'_>, shine: &Shine, moment: &Moment<'_>) {
        // It ends a little under the top of its brick.
        let up = f64::from(BRICK_HEIGHT) / 2.0 - 4.0 + STREAK / 2.0;
        for loose in moment.loose.iter().filter(|loose| loose.dust > 0.0) {
            let at = self.field.at(loose.at - Vector::new(0.0, up));
            painter.sprite(&shine.streak, Pose::at(at).faded(loose.dust));
        }
        for cloud in moment.clouds {
            let pose = Pose::at(self.field.at(cloud.at)).sized(cloud.size / CLOUD);
            painter.sprite(&shine.cloud, pose.faded(cloud.faded));
        }
    }

    fn bursts(&self, painter: &mut Painter<'_>, shine: &Shine, moment: &Moment<'_>) {
        if let Look::Colors(palette) = self.look {
            for burst in moment.bursts {
                let [lit, ..] = palette.brick(burst.material);
                self.light(painter, self.field.at(burst.at), lit, BURST_LIGHT, burst.faded);
            }
        }
        for splinter in moment.splinters {
            let pose = Pose::at(self.field.at(splinter.at)).turned(splinter.turn);
            let sprite = shine.shard(splinter.material, splinter.shape);
            painter.sprite(sprite, pose.faded(splinter.faded));
        }
    }

    fn paddle(&self, painter: &mut Painter<'_>, (at, width): (f64, f64)) {
        let height = f64::from(PADDLE_HEIGHT);
        let top = f64::from(PADDLE_TOP);
        if let Look::Colors(palette) = self.look {
            let under = self.field.at(Point::new(at, top + height));
            let (part, strength) = LAMP;
            self.light(painter, under, palette.things.lamp, (width * part, strength), 1.0);
        }
        let middle = self.field.at(Point::new(at, top + height / 2.0));
        painter.sprite(&self.paddle.1, Pose::at(middle));
    }

    fn ball(&self, painter: &mut Painter<'_>, ball: &Flying) {
        let at = self.field.at(ball.at);
        if let (Some(shine), Look::Colors(palette)) = (&self.kit.shine, self.look) {
            let count = ball.trail.len() as f64;
            for (number, &was) in ball.trail.iter().enumerate().rev() {
                let left = 1.0 - (number as f64 + 1.0) / (count + 1.0);
                let pose = Pose::at(self.field.at(was)).sized(0.3 + 0.62 * left);
                painter.sprite(&shine.dot, pose.faded(TRAIL * (left * left) as f32));
            }
            self.light(painter, at, palette.things.glow, BALL_LIGHT, 1.0);
        }
        painter.sprite(&self.kit.ball, Pose::at(at));
    }
}

/// The middle of `bricks` on the field, where they stood.
pub(crate) fn middle_of(bricks: &[(Cell, Brick)]) -> Point {
    let columns = bricks.iter().map(|(cell, _)| cell.column);
    let rows = bricks.iter().map(|(cell, _)| cell.row);
    let half = |least: Option<u8>, most: Option<u8>| {
        f64::from(least.unwrap_or(0) + most.unwrap_or(0) + 1) / 2.0
    };
    let (x, y) = (half(columns.clone().min(), columns.max()), half(rows.clone().min(), rows.max()));
    let top = f64::from(crate::rules::field::WALL_TOP);
    Point::new(x * f64::from(BRICK_WIDTH), top + y * f64::from(BRICK_HEIGHT))
}
