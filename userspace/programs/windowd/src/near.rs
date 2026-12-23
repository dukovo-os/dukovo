// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of a picture is near the pixels it is drawn for.
//!
//! The renderer counts how far a picture that it draws at another size
//! lies from its frame's corner in sixteen bits and a fraction: a
//! picture whose corner is 32,768 pixels or more from the frame's is
//! drawn from the wrong place, or not at all. A screen 2,560 pixels
//! wide that the magnifier shows sixteen times larger is 40,960 pixels
//! across (ADR 0886), and a window on it lies as far out.
//!
//! So what of a picture lies far outside is left out before the
//! renderer is asked: whole pixels of the picture's own, and wherever
//! it can be as many as are a whole number of the frame's pixels
//! across, so that what is left is drawn as it would be as a part of
//! the whole. A picture that lies near is drawn as it is.
//!
//! A program may have one pixel shown over a whole window, or over tens of
//! thousands of pixels, a size the renderer cannot stretch a picture to
//! and fails at. Of a picture whose own pixels are each wider than the frame,
//! one or two show, and the renderer is given those at a size it can
//! ([`wide`]).

use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::pixman::{PixmanError, PixmanFrame, PixmanRenderer};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::utils::{Buffer, Physical, Rectangle, Scale, Size, Transform};

/// How far outside the pixels it is drawn for a picture may reach and
/// be drawn whole, in pixels.
const FAR: i32 = 8192;

/// How far outside them what is left of a picture that reaches further
/// reaches at the least. With the widest frame there is, this stays
/// well within what the renderer counts.
const KEPT: i32 = 4096;

/// How wide the renderer is given a pixel of a picture that is wider than
/// this: no frame is wider, and it is a power of two, by which the
/// renderer divides exactly.
const WIDEST: i32 = 8192;

/// As [`along`], of a picture whose pixels are each wider than
/// [`WIDEST`], for pixels that are no more than that: the one or the two
/// of them that show, with the edge between two, or the picture's own
/// where that shows, in its place.
fn wide(own: i64, (from, to): (i64, i64), (first, end): (i64, i64)) -> [i32; 4] {
    let drawn = to - from;
    let last = own - 1;
    let pixel_at = |at: i64| ((at - from) * own / drawn).clamp(0, last);
    let (one, other) = (pixel_at(first), pixel_at(end - 1));
    let widest = i64::from(WIDEST);
    let (starts, stops) = if one != other {
        let edge = from + (other * drawn + own / 2) / own;
        (edge - widest, edge + widest)
    } else if one == last && to <= end {
        (to - 2 * widest, to)
    } else if one == 0 && from >= first {
        (from, from + 2 * widest)
    } else {
        let middle = i64::midpoint(first, end);
        (middle - widest, middle + widest)
    };
    // Each is less than a picture's side, or near the pixels it is for.
    [one, last - other, starts, stops].map(|number| number as i32)
}

/// The greatest number that divides both `a` and `b`, which are not
/// both nothing.
fn common(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// One way across a picture of `own` pixels that is drawn from the
/// pixel `from` to the pixel `to`, for the pixels from `first` to
/// `end`: how many of its own pixels are left out before and after,
/// and from where to where what is left is drawn. `None` if none of it
/// is near.
fn along(own: i32, (from, to): (i32, i32), (first, end): (i32, i32)) -> Option<[i32; 4]> {
    if own <= 0 || to <= from || to <= first - KEPT || from >= end + KEPT {
        return None;
    }
    let (own, drawn) = (i64::from(own), i64::from(to) - i64::from(from));
    if drawn > own * i64::from(WIDEST) && end - first <= WIDEST {
        let lies = (i64::from(from), i64::from(to));
        return Some(wide(own, lies, (i64::from(first), i64::from(end))));
    }
    // What is left out where the picture reaches `past` pixels beyond
    // the pixels it is drawn for: its own pixels, and how many pixels
    // they are across.
    let left_out = |past: i32| {
        if past <= FAR {
            return (0, 0);
        }
        let mut pixels = i64::from(past - KEPT) * own / drawn;
        // As many as are a whole number of pixels across, if any
        // number so few is: the rest keeps its size exactly.
        let step = own / common(own, drawn);
        if step <= pixels {
            pixels -= pixels % step;
        }
        (pixels as i32, ((pixels * drawn + own / 2) / own) as i32)
    };
    let (before, start) = left_out(first - from);
    let (after, stop) = left_out(to - end);
    Some([before, after, from + start, to - stop])
}

/// What the renderer is given in place of the picture `src`, which is
/// drawn over `dst` turned by `transform`, when it is drawn for the
/// pixels `around` alone: the part of the picture, and where that
/// part lies. `None` if nothing of the picture is near them.
pub fn near(
    src: Rectangle<f64, Buffer>,
    dst: Rectangle<i32, Physical>,
    transform: Transform,
    around: Rectangle<i32, Physical>,
) -> Option<(Rectangle<f64, Buffer>, Rectangle<i32, Physical>)> {
    // The renderer draws from whole pixels: the fewest that hold what
    // it is given.
    let whole: Rectangle<i32, Buffer> = src.to_i32_up();
    // The picture as it lies in the frame: on its side, its rows are
    // across.
    let upright = transform.transform_size(whole.size);
    let across = |own: i32, from: i32, length: i32, first: i32, shown: i32| {
        along(own, (from, from.saturating_add(length)), (first, first.saturating_add(shown)))
    };
    let [left, right, from_x, to_x] =
        across(upright.w, dst.loc.x, dst.size.w, around.loc.x, around.size.w)?;
    let [top, bottom, from_y, to_y] =
        across(upright.h, dst.loc.y, dst.size.h, around.loc.y, around.size.h)?;
    let lies = Rectangle::from_extremities((from_x, from_y), (to_x, to_y));
    if [left, right, top, bottom] == [0; 4] && lies == dst {
        return Some((src, dst));
    }
    let kept = Rectangle::new(
        (left, top).into(),
        (upright.w - left - right, upright.h - top - bottom).into(),
    );
    let mut kept = transform.transform_rect_in(kept, &upright);
    kept.loc += whole.loc;
    Some((kept.to_f64(), lies))
}

/// Draws `element` as [`RenderElement::draw`] does, for the pixels
/// `around` of `frame` alone: of a picture that reaches far outside
/// them the renderer is given the part that is near.
///
/// # Errors
///
/// What the renderer fails with.
pub fn draw<E: RenderElement<PixmanRenderer>>(
    element: &E,
    frame: &mut PixmanFrame<'_, '_>,
    (src, dst): (Rectangle<f64, Buffer>, Rectangle<i32, Physical>),
    damage: &[Rectangle<i32, Physical>],
    opaque_regions: &[Rectangle<i32, Physical>],
    around: Rectangle<i32, Physical>,
) -> Result<(), PixmanError> {
    let Some((part, lies)) = near(src, dst, element.transform(), around) else {
        return Ok(());
    };
    if lies == dst {
        return element.draw(frame, src, dst, damage, opaque_regions);
    }
    // The rectangles are reckoned from where the picture lies.
    let moved = lies.loc - dst.loc;
    let from_part = |rects: &[Rectangle<i32, Physical>]| -> Vec<_> {
        rects.iter().map(|rect| Rectangle::new(rect.loc - moved, rect.size)).collect()
    };
    element.draw(frame, part, lies, &from_part(damage), &from_part(opaque_regions))
}

/// A thing a frame of `frame`'s size is drawn from, of which the
/// renderer is given what is near the frame: all else about it is the
/// thing's own.
#[derive(Debug)]
pub struct Near<'a, E> {
    element: &'a E,
    frame: Size<i32, Physical>,
}

impl<'a, E> Near<'a, E> {
    /// `element`, for a frame of `frame`'s size as it stands upright.
    pub fn new(element: &'a E, frame: Size<i32, Physical>) -> Near<'a, E> {
        Near { element, frame }
    }
}

impl<E: Element> Element for Near<'_, E> {
    fn id(&self) -> &Id {
        self.element.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.element.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.element.src()
    }

    fn transform(&self) -> Transform {
        self.element.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.element.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.element.damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.element.opaque_regions(scale)
    }

    fn alpha(&self) -> f32 {
        self.element.alpha()
    }

    fn kind(&self) -> Kind {
        self.element.kind()
    }
}

impl<E: RenderElement<PixmanRenderer>> RenderElement<PixmanRenderer> for Near<'_, E> {
    fn draw(
        &self,
        frame: &mut PixmanFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), PixmanError> {
        let around = Rectangle::from_size(self.frame);
        draw(self.element, frame, (src, dst), damage, opaque_regions, around)
    }

    fn underlying_storage(&self, renderer: &mut PixmanRenderer) -> Option<UnderlyingStorage<'_>> {
        self.element.underlying_storage(renderer)
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::element::utils::CropRenderElement;

    use super::*;

    fn rect<Kind>(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Kind> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// The pixels of a screen of 2,560 by 1,440.
    fn screen() -> Rectangle<i32, Physical> {
        rect(0, 0, 2560, 1440)
    }

    #[test]
    fn a_picture_that_lies_near_is_drawn_as_it_is() {
        let src = Rectangle::new((0.25, 0.0).into(), (319.5, 200.0).into());
        for dst in [rect(100, 100, 640, 400), rect(-8192, -8000, 12000, 9000)] {
            assert_eq!(near(src, dst, Transform::Normal, screen()), Some((src, dst)));
        }
    }

    #[test]
    fn a_picture_that_lies_wholly_far_off_is_not_drawn() {
        let src = rect(0, 0, 320, 200).to_f64();
        for dst in [rect(-9000, 0, 4904, 100), rect(0, 5536, 100, 100), rect(0, 0, 0, 100)] {
            assert_eq!(near(src, dst, Transform::Normal, screen()), None, "{dst:?}");
        }
    }

    #[test]
    fn of_a_picture_that_reaches_far_whole_pixels_are_left_out_and_the_rest_keeps_its_size() {
        // A screen's worth of pixels shown sixteen times larger, from
        // its far corner.
        let src = rect(0, 0, 2560, 1440).to_f64();
        let dst = rect(-38385, -21585, 40960, 23040);
        let (part, lies) = near(src, dst, Transform::Normal, screen()).unwrap();
        // 2,143 pixels are 34,288 across, and what is left begins
        // 4,097 pixels outside.
        assert_eq!(part, rect(2143, 1093, 417, 347).to_f64());
        assert_eq!(lies, rect(-4097, -4097, 6672, 5552));
        assert_eq!(lies.size.w, 417 * 16);
        // At the other side as well, and across alone.
        let dst = rect(-10000, 0, 40960, 1440);
        let src = rect(10, 20, 2560, 90).to_f64();
        let (part, lies) = near(src, dst, Transform::Normal, screen()).unwrap();
        assert_eq!(part, rect(10 + 369, 20, 2560 - 369 - 1519, 90).to_f64());
        assert_eq!(lies, rect(-10000 + 369 * 16, 0, 40960 - (369 + 1519) * 16, 1440));
    }

    #[test]
    fn of_a_picture_with_pixels_wider_than_the_frame_those_that_show_are_as_wide_as_can_be() {
        let near = |own: i32, dst| {
            let near = near(rect(0, 0, own, 90).to_f64(), dst, Transform::Normal, screen());
            let (part, lies) = near.unwrap();
            assert_eq!((part.size.h, lies.loc.y, lies.size.h), (90.0, 0, 90));
            (part.loc.x, part.size.w, lies.loc.x, lies.loc.x + lies.size.w)
        };
        let million = 1 << 20;
        // One pixel, with its edge at the left or at the right in the
        // frame, or with neither.
        assert_eq!(near(1, rect(100, 0, million, 90)), (0.0, 1.0, 100, 100 + 16384));
        assert_eq!(near(1, rect(900 - million, 0, million, 90)), (0.0, 1.0, 900 - 16384, 900));
        assert_eq!(near(1, rect(-5000, 0, i32::MAX, 90)), (0.0, 1.0, 1280 - 8192, 1280 + 8192));
        // Two of four, with the edge between them where it was.
        let lies = rect(1000 - million, 0, 2 * million, 90);
        assert_eq!(near(4, lies), (1.0, 2.0, 1000 - 8192, 1000 + 8192));
        // And of the same four the last alone.
        assert_eq!(near(4, rect(2000 - 2 * million, 0, 2 * million, 90)).0, 3.0);
    }

    #[test]
    fn at_a_size_that_is_no_whole_number_as_many_pixels_go_as_keep_the_size() {
        // Five pixels to two of the picture's own.
        let (part, lies) = near(
            rect(0, 0, 8000, 10).to_f64(),
            rect(-18001, 0, 20000, 25),
            Transform::Normal,
            screen(),
        )
        .unwrap();
        assert_eq!(part, rect(5562, 0, 2438, 10).to_f64());
        assert_eq!(lies, rect(-18001 + 13905, 0, 6095, 25));
        // Where no number of pixels does, to the nearest pixel.
        let (part, lies) = near(
            rect(0, 0, 8001, 10).to_f64(),
            rect(-18001, 0, 20000, 25),
            Transform::Normal,
            screen(),
        )
        .unwrap();
        assert_eq!(part, rect(5562, 0, 2439, 10).to_f64());
        assert_eq!(lies, rect(-18001 + 13903, 0, 6097, 25));
    }

    /// A picture of 300 by 200 pixels that is shown turned.
    struct Turned(Id, Transform, Rectangle<i32, Physical>);

    impl Element for Turned {
        fn id(&self) -> &Id {
            &self.0
        }

        fn current_commit(&self) -> CommitCounter {
            CommitCounter::default()
        }

        fn src(&self) -> Rectangle<f64, Buffer> {
            rect(0, 0, 300, 200).to_f64()
        }

        fn transform(&self) -> Transform {
            self.1
        }

        fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
            self.2
        }
    }

    #[test]
    fn a_turned_picture_loses_the_pixels_that_lie_far_off_as_it_is_shown() {
        let turns = [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ];
        for turn in turns {
            // A hundred times larger, and far off to the left and
            // above.
            let size = turn.transform_size(Size::<i32, Physical>::new(30_000, 20_000));
            let dst = Rectangle::new((-20_050, -12_030).into(), size);
            let turned = Turned(Id::new(), turn, dst);
            let (part, lies) = near(turned.src(), dst, turn, screen()).unwrap();
            assert_ne!(lies, dst, "{turn:?}");
            // The part that the renderer's own cut gives for where
            // what is left lies.
            let cut = CropRenderElement::from_element(turned, 1.0, lies).unwrap();
            assert_eq!(cut.src(), part, "{turn:?}");
        }
    }
}
