// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A figure of stars as a small picture: on the home page's sky, beside the
//! field, and on the card of a cleared stage.

use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::style::Color;

use super::pen::{at, corners, disc, line, shine};
use crate::rules::Place;
use crate::stages::Stage;

/// How a figure is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) color: Color,
    /// How strong it is, from 0 to 1.
    pub(crate) strength: f32,
    /// How large its stars are; 1 in the field.
    pub(crate) size: f64,
    /// Whether light is round its stars; high contrast has none.
    pub(crate) glows: bool,
    /// How strong its lines are beside its stars, from 0 to 1.
    pub(crate) line: f32,
}

/// The stars of `stage` in a box of `room` at zero, as large as they go and
/// in its middle.
pub(crate) fn places(stage: &Stage, room: Size) -> Vec<Point> {
    let numbers = |place: &Place| (f64::from(place.x), f64::from(place.y));
    let (mut least, mut most) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for (x, y) in stage.stars.iter().map(numbers) {
        least = (least.0.min(x), least.1.min(y));
        most = (most.0.max(x), most.1.max(y));
    }
    let (across, down) = ((most.0 - least.0).max(1.0), (most.1 - least.1).max(1.0));
    let unit = (room.width / across).min(room.height / down);
    let (left, top) = ((room.width - across * unit) / 2.0, (room.height - down * unit) / 2.0);
    let shown = |(x, y): (f64, f64)| at(left + (x - least.0) * unit, top + (y - least.1) * unit);
    stage.stars.iter().map(numbers).map(shown).collect()
}

/// Draws the stars at `places` and `lines` between them. `lit` says of each
/// star whether it shines; the others are faint.
pub(crate) fn paint(
    painter: &mut Painter<'_>,
    places: &[Point],
    lines: &[(u8, u8)],
    drawn: Drawn,
    lit: impl Fn(usize) -> bool,
) {
    let Drawn { color, strength, size, .. } = drawn;
    for &(from, to) in lines {
        let ends = [from, to].map(|star| places.get(usize::from(star)).copied());
        let [Some(from), Some(to)] = ends else { continue };
        let path = corners(&[(from.x, from.y), (to.x, to.y)]);
        let faint = color.with_alpha(0.65 * strength * drawn.line);
        painter.stroke(&path, faint, &line(1.2 * size.max(0.8)));
    }
    for (number, place) in places.iter().enumerate() {
        let strength = if lit(number) { strength } else { strength * 0.35 };
        let place = (place.x, place.y);
        if drawn.glows {
            shine(painter, place, 13.0 * size, color, 0.8 * strength);
        }
        let white =
            Color::mix(color, Color::rgb8(255, 255, 255), if drawn.glows { 1.0 } else { 0.0 });
        disc(painter, place, 2.3 * size, white.with_alpha(strength));
    }
}
