// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Linear and radial gradients (section 15.6 of the DukUI design) and the
//! color ramp the renderer paints them with.
//!
//! A gradient blends its stops in the space it names, Oklab by default. The
//! renderer's pipeline interpolates sRGB values linearly, so `Gradient::ramp`
//! samples the blend in the gradient's space densely enough that the straight
//! lines between neighboring ramp stops stay within half an 8-bit step of it.

use std::cell::RefCell;
use std::rc::Rc;

use crate::color::{Color, ColorSpace};
use crate::geometry::Point;

/// How far a ramp's straight segments may stray from the true blend: a
/// quarter of an 8-bit step, half the step the pipeline stores, measured at
/// seven points per segment so what lies between them stays within the full
/// half step.
const RAMP_TOLERANCE: f32 = 0.25 / 255.0;

/// The most times a segment of the ramp is halved: 16384 pieces. Only a
/// corner in the blend, where a channel meets 0 or 1 in gamut mapping, goes
/// that deep.
const RAMP_DEPTH: u32 = 14;

/// The most ramps kept from one painting to the next: a window paints few
/// gradients, and the same ones again and again.
const RAMPS_KEPT: usize = 16;

thread_local! {
    /// The ramps last asked for, the latest at the end.
    static RAMPS: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// Stops of an offset and a non-premultiplied sRGB color with its opacity.
type Ramp = Rc<[(f32, [f32; 4])]>;

/// A ramp, with what it was made of.
struct Kept {
    stops: Vec<(f64, Color)>,
    space: ColorSpace,
    ramp: Ramp,
}

/// The shape of a gradient's colors in the plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Linear { from: Point, to: Point },
    Radial { center: Point, radius: f64 },
}

/// Describes colors that change along a line or out from a point.
///
/// ```
/// use dukui_render::color::{Color, ColorSpace};
/// use dukui_render::geometry::Point;
/// use dukui_render::gradient::Gradient;
///
/// let sky = Gradient::linear(
///     Point { x: 0.0, y: 0.0 },
///     Point { x: 0.0, y: 100.0 },
///     [(0.0, Color::hex("#0000ff")), (1.0, Color::hex("#ffff00"))],
/// )
/// .interpolate(ColorSpace::LinearSrgb);
/// ```
#[derive(Clone, Debug)]
pub struct Gradient {
    kind: Kind,
    stops: Vec<(f64, Color)>,
    space: ColorSpace,
}

impl Gradient {
    /// A gradient along the line from `from` to `to`, with stops at offsets
    /// from 0 (at `from`) to 1 (at `to`). Offsets outside 0 to 1 are held
    /// inside it, and an offset below its predecessor's is raised to it.
    #[must_use]
    pub fn linear(from: Point, to: Point, stops: impl AsRef<[(f64, Color)]>) -> Self {
        Self::new(Kind::Linear { from, to }, stops.as_ref())
    }

    /// A gradient out from `center`, with stops at offsets from 0 (at the
    /// center) to 1 (at `radius` away).
    #[must_use]
    pub fn radial(center: Point, radius: f64, stops: impl AsRef<[(f64, Color)]>) -> Self {
        Self::new(Kind::Radial { center, radius }, stops.as_ref())
    }

    fn new(kind: Kind, stops: &[(f64, Color)]) -> Self {
        let mut floor = 0.0_f64;
        let stops = stops
            .iter()
            .map(|&(offset, color)| {
                // A NaN sits at the stop before it, and never becomes the next one's floor.
                floor = if offset.is_nan() { floor } else { offset.clamp(floor, 1.0) };
                (floor, color)
            })
            .collect();
        Self { kind, stops, space: ColorSpace::default() }
    }

    /// Where the gradient starts and ends, in logical pixels.
    pub(crate) const fn kind(&self) -> Kind {
        self.kind
    }

    /// The gradient blending its stops in `space` instead of Oklab.
    #[must_use]
    pub fn interpolate(self, space: ColorSpace) -> Self {
        Self { space, ..self }
    }

    /// The ramp the renderer paints: stops of an offset and a non-premultiplied
    /// sRGB color with its opacity, so the pipeline's linear interpolation of
    /// sRGB values between neighbors lands within half an 8-bit step of the
    /// blend in the gradient's space. Each color goes through
    /// `Color::to_standard`. A ramp asked for lately is kept.
    #[must_use]
    pub(crate) fn ramp(&self) -> Ramp {
        RAMPS.with_borrow_mut(|kept| {
            let same = |kept: &Kept| kept.space == self.space && kept.stops == self.stops;
            let found = match kept.iter().position(same) {
                Some(at) => kept.remove(at),
                None => {
                    let ramp = self.new_ramp().into();
                    Kept { stops: self.stops.clone(), space: self.space, ramp }
                }
            };
            if kept.len() == RAMPS_KEPT {
                kept.remove(0);
            }
            let ramp = Rc::clone(&found.ramp);
            kept.push(found);
            ramp
        })
    }

    /// The gradient's ramp, made anew.
    fn new_ramp(&self) -> Vec<(f32, [f32; 4])> {
        let standard = |color: Color| color.to_standard();
        let Some(&(first_offset, first)) = self.stops.first() else {
            return Vec::new();
        };
        let mut ramp = vec![(first_offset as f32, standard(first))];
        for pair in self.stops.windows(2) {
            let ((start, from), (end, to)) = (pair[0], pair[1]);
            if end > start {
                let ends = (standard(from), standard(to));
                self.refine((start, end), (from, to), (0.0, 1.0), ends, 0, &mut ramp);
            }
            ramp.push((end as f32, standard(to)));
        }
        ramp
    }

    /// Adds the ramp stops strictly inside `span` (the parameters `0..1` of
    /// the blend from `colors.0` to `colors.1`), halving it while its
    /// straight line stays off the blend.
    fn refine(
        &self,
        offsets: (f64, f64),
        colors: (Color, Color),
        span: (f64, f64),
        ends: ([f32; 4], [f32; 4]),
        depth: u32,
        ramp: &mut Vec<(f32, [f32; 4])>,
    ) {
        let blend = |u: f64| Color::mix_in(colors.0, colors.1, u as f32, self.space).to_standard();
        let straight = |fraction: f64| lerp_premultiplied(ends.0, ends.1, fraction as f32);
        let strays = [0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875].iter().any(|&fraction| {
            let truth = blend(span.0 + (span.1 - span.0) * fraction);
            let line = straight(fraction);
            truth.iter().zip(line).any(|(a, b)| (a - b).abs() > RAMP_TOLERANCE)
        });
        if !strays || depth >= RAMP_DEPTH {
            return;
        }
        let middle = (span.0 + span.1) / 2.0;
        let middle_color = blend(middle);
        let offset = offsets.0 + (offsets.1 - offsets.0) * middle;
        self.refine(offsets, colors, (span.0, middle), (ends.0, middle_color), depth + 1, ramp);
        ramp.push((offset as f32, middle_color));
        self.refine(offsets, colors, (middle, span.1), (middle_color, ends.1), depth + 1, ramp);
    }
}

/// The pipeline's blend of two non-premultiplied colors: premultiplied by
/// opacity, mixed, and divided by the mixed opacity again.
fn lerp_premultiplied(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let alpha = a[3] + (b[3] - a[3]) * t;
    let channel = |i: usize| {
        let premultiplied = a[i] * a[3] + (b[i] * b[3] - a[i] * a[3]) * t;
        if alpha > 0.0 { premultiplied / alpha } else { a[i] + (b[i] - a[i]) * t }
    };
    [channel(0), channel(1), channel(2), alpha]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: Point = Point { x: 0.0, y: 0.0 };

    /// The ramp's straight-line color at `offset`, as the pipeline gives it.
    fn painted(ramp: &[(f32, [f32; 4])], offset: f32) -> [f32; 4] {
        let after = ramp.iter().position(|&(o, _)| o >= offset).unwrap_or(ramp.len() - 1);
        let before = after.saturating_sub(1);
        let ((o0, c0), (o1, c1)) = (ramp[before], ramp[after]);
        if o1 <= o0 {
            return c1;
        }
        lerp_premultiplied(c0, c1, ((offset - o0) / (o1 - o0)).clamp(0.0, 1.0))
    }

    fn worst_error(gradient: &Gradient) -> f32 {
        let ramp = gradient.ramp();
        let (start, end) = (gradient.stops[0], gradient.stops[1]);
        let mut worst = 0.0_f32;
        for i in 0..=2000 {
            let t = f64::from(i) / 2000.0;
            let truth = Color::mix_in(start.1, end.1, t as f32, gradient.space).to_standard();
            let offset = (start.0 + (end.0 - start.0) * t) as f32;
            let line = painted(&ramp, offset);
            for (a, b) in truth.iter().zip(line) {
                worst = worst.max((a - b).abs());
            }
        }
        worst
    }

    #[test]
    fn blue_to_yellow_in_oklab_stays_within_half_a_step_of_the_blend() {
        let gradient = Gradient::linear(
            ORIGIN,
            Point { x: 100.0, y: 0.0 },
            [(0.0, Color::hex("#0000ff")), (1.0, Color::hex("#ffff00"))],
        );
        assert!(worst_error(&gradient) <= 0.5 / 255.0);
        assert!(gradient.ramp().len() > 3, "Oklab bends away from the straight line");
    }

    #[test]
    fn every_space_and_a_wide_gamut_pair_stays_within_half_a_step() {
        let stops = [
            (0.2, Color::display_p3(1.0, 0.0, 0.0)),
            (0.9, Color::display_p3(0.1, 0.3, 1.0).with_alpha(0.4)),
        ];
        for space in
            [ColorSpace::Srgb, ColorSpace::LinearSrgb, ColorSpace::Oklab, ColorSpace::DisplayP3]
        {
            let gradient = Gradient::radial(ORIGIN, 50.0, stops).interpolate(space);
            let worst = worst_error(&gradient);
            assert!(worst <= 0.5 / 255.0, "{space:?} {worst}");
        }
    }

    #[test]
    fn a_gradient_into_hdr_white_stays_within_half_a_step() {
        let gradient = Gradient::linear(
            ORIGIN,
            Point { x: 1.0, y: 0.0 },
            [(0.0, Color::linear(0.2, 0.2, 0.2)), (1.0, Color::linear(4.0, 4.0, 4.0))],
        )
        .interpolate(ColorSpace::LinearSrgb);
        let worst = worst_error(&gradient);
        assert!(worst <= 0.5 / 255.0, "{worst}");
    }

    #[test]
    fn a_gradient_in_the_srgb_space_needs_no_extra_stops() {
        let gradient = Gradient::linear(
            ORIGIN,
            Point { x: 1.0, y: 0.0 },
            [(0.0, Color::rgb8(0, 0, 0)), (1.0, Color::rgb8(255, 255, 255))],
        )
        .interpolate(ColorSpace::Srgb);
        assert_eq!(gradient.ramp().len(), 2);
    }

    #[test]
    fn offsets_are_held_in_order_and_hard_stops_are_kept() {
        let red = Color::rgb8(255, 0, 0);
        let blue = Color::rgb8(0, 0, 255);
        let gradient = Gradient::linear(ORIGIN, ORIGIN, [(0.5, red), (0.25, blue), (2.0, red)]);
        let offsets: Vec<f32> = gradient.ramp().iter().map(|&(o, _)| o).collect();
        assert_eq!(offsets.first(), Some(&0.5));
        assert_eq!(offsets.last(), Some(&1.0));
        assert!(offsets.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(gradient.ramp()[1].1, blue.to_standard());
        assert_eq!(gradient.ramp()[0].0, gradient.ramp()[1].0);
    }

    #[test]
    fn a_stop_whose_offset_is_not_a_number_sits_at_the_one_before_it() {
        let (red, blue) = (Color::rgb8(255, 0, 0), Color::rgb8(0, 0, 255));
        let stops = [(f64::NAN, red), (0.5, blue), (f64::NAN, red), (1.0, blue)];
        let gradient = Gradient::linear(ORIGIN, ORIGIN, stops);
        let offsets: Vec<f64> = gradient.stops.iter().map(|(offset, _)| *offset).collect();
        assert_eq!(offsets, [0.0, 0.5, 0.5, 1.0]);
    }

    #[test]
    fn no_stops_give_no_ramp() {
        assert!(Gradient::linear(ORIGIN, ORIGIN, []).ramp().is_empty());
    }
}
