// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures on the pages: the sky behind them, a stage's figure, the
//! small ships on the strip and those of How to play.

use dukui::layout::{Point, Rect, Size, Vector};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::Color;
use dukui::{Canvas, CanvasCx};

use crate::draw::{
    Contrast, Drawn, Look, PALETTE, Planet, capsule_picture, drone_picture, figure_places,
    paint_figure, paint_sky, plain_drone, plain_ship, ship_picture,
};
use crate::rules::{Kind, Power};
use crate::stages;

/// The seed of the sky behind the pages.
const SEED: u32 = 33;

/// How the window around a canvas shows the sky.
pub(super) fn look(cx: &CanvasCx<'_, '_>) -> Look {
    Look::of(cx.scheme(), || Contrast {
        ground: cx.color(Token::Background),
        ink: cx.color(Token::Text),
        mark: cx.color(Token::Accent),
    })
}

/// The sky behind the pages, where wanted `with_planet`, one that rises at
/// its end. It needs a description, or is only behind something.
pub(super) fn sky<C>(with_planet: bool) -> Canvas<C> {
    canvas(move |painter, cx| {
        let view = cx.size();
        if let Look::Contrast(colors) = look(cx) {
            painter.fill(&Rect::new(Point::new(0.0, 0.0), view), colors.ground);
            return;
        }
        let large = view.height.max(view.width * 0.62);
        let radius = large * 0.9;
        // Under no word: those stand at the start of the line.
        let x = if cx.right_to_left() { 0.0 } else { view.width };
        let planet = Planet { x, y: view.height + radius * 0.83, radius };
        let planet = with_planet.then_some(planet);
        paint_sky(painter, &PALETTE, &PALETTE.skies.violet, view, (SEED, planet, true));
    })
    .redraw_when(&with_planet)
}

/// The figure of `stage`, its stars lit as `lit` says of each place. Its
/// lines are faint until all are.
pub(super) fn figure<C>(stage: u8, lit: &[bool]) -> Canvas<C> {
    let key = (stage, lit.to_vec());
    let lit = lit.to_vec();
    canvas(move |painter, cx| {
        let Ok(stage) = stages::stage(stage) else { return };
        let (size, around) = (cx.size(), 9.0);
        let room = Size::new(size.width - 2.0 * around, size.height - 2.0 * around);
        let places: Vec<Point> = figure_places(stage, room)
            .into_iter()
            .map(|place| place + Vector::new(around, around))
            .collect();
        let night = look(cx) == Look::Night;
        let color = if night { PALETTE.stars.figure } else { cx.color(Token::Text) };
        let all = lit.iter().all(|lit| *lit);
        let drawn = Drawn {
            color,
            strength: 0.9,
            size: 0.8,
            glows: night,
            line: if all { 1.0 } else { 0.55 },
        };
        paint_figure(painter, &places, &stage.lines, drawn, |star| {
            lit.get(star).copied().unwrap_or_default()
        });
    })
    .redraw_when(&key)
    .describe(t!("figure-picture"))
}

/// A picture that `draw` draws in the colors of the night or, in high
/// contrast, `plain` in the computer's own.
fn small<C>(
    draw: impl Fn(&mut Painter<'_>, Point) + 'static,
    plain: impl Fn(&mut Painter<'_>, Point, Contrast) + 'static,
) -> Canvas<C> {
    canvas(move |painter, cx| {
        let middle = Point::new(cx.size().width / 2.0, cx.size().height / 2.0);
        match look(cx) {
            Look::Night => draw(painter, middle),
            Look::Contrast(colors) => plain(painter, middle, colors),
        }
    })
    .redraw_when(&())
}

/// A ship as the strip counts them.
pub(super) fn small_ship<C: 'static>() -> Element<C> {
    small(
        |painter, middle| ship_picture(painter, &PALETTE, middle + Vector::new(0.0, -1.0), 0.36),
        |painter, middle, colors| plain_ship(painter, colors, middle, 0.36),
    )
    .describe(t!("ship"))
    .width(Length::Fixed(22.0))
    .height(Length::Fixed(24.0))
}

/// What a row of How to play is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lesson {
    Move,
    Dive,
    Catch,
    Clear,
}

impl Lesson {
    pub(super) const ALL: [Lesson; 4] = [Lesson::Move, Lesson::Dive, Lesson::Catch, Lesson::Clear];
}

/// The picture of `lesson`, on a piece of the night.
pub(super) fn lesson<C>(lesson: Lesson) -> Canvas<C> {
    let ground = |painter: &mut Painter<'_>, middle: Point, color: Color| {
        let all = Rect::new(Point::new(0.0, 0.0), Size::new(2.0 * middle.x, 2.0 * middle.y));
        painter.fill(&dukui::layout::RoundedRect::new(all, 5.0), color);
    };
    let night = PALETTE.skies.violet[0];
    let picture = small(
        move |painter, middle| {
            ground(painter, middle, night);
            match lesson {
                Lesson::Move => {
                    let up = middle + Vector::new(0.0, -2.0);
                    ship_picture(painter, &PALETTE, up, 0.55);
                }
                Lesson::Dive => drone_picture(painter, &PALETTE, Kind::Dart, middle, 0.95),
                Lesson::Catch => capsule_picture(painter, &PALETTE, Power::Rapid, middle, 0.95),
                Lesson::Clear => chevron(painter, middle, PALETTE.stars.figure, true),
            }
        },
        move |painter, middle, colors| {
            ground(painter, middle, colors.ground);
            match lesson {
                Lesson::Move => plain_ship(painter, colors, middle, 0.55),
                Lesson::Dive => plain_drone(painter, colors, Kind::Dart, middle, 0.95),
                Lesson::Catch => capsule_picture(painter, &PALETTE, Power::Rapid, middle, 0.95),
                Lesson::Clear => chevron(painter, middle, colors.ink, false),
            }
        },
    );
    picture.describe(match lesson {
        Lesson::Move => t!("ship"),
        Lesson::Dive => t!("drone"),
        Lesson::Catch => t!("capsule"),
        Lesson::Clear => t!("figure-picture"),
    })
}

/// The figure of the stage Chevron, joined up.
fn chevron(painter: &mut Painter<'_>, middle: Point, color: Color, glows: bool) {
    let Ok(stage) = stages::stage(12) else { return };
    let room = Size::new(middle.x * 2.0 - 14.0, middle.y * 2.0 - 12.0);
    let places: Vec<Point> =
        figure_places(stage, room).into_iter().map(|place| place + Vector::new(7.0, 6.0)).collect();
    let drawn = Drawn { color, strength: 0.95, size: 0.65, glows, line: 1.0 };
    paint_figure(painter, &places, &stage.lines, drawn, |_| true);
}
