// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a copy is drawn: how large, and how finely.
//!
//! The renderer fills a pixel of a picture that it draws smaller from the
//! four nearest pixels of the picture's own, and skips the others. Letters
//! that are drawn at an eighth of their size so are crumbs. So a copy that
//! is less than half as large as its window is drawn at half the window's
//! size, and from there made smaller in steps of a half at the most: each
//! pixel of a half is the average of four, and none is skipped.
//!
//! The steps are the renderer's work too, whose loops are the fastest there
//! are for it.

use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer, PixmanTexture};
use smithay::backend::renderer::{Bind, Color32F, Frame, Renderer, Texture, TextureFilter};
use smithay::reexports::pixman::{FormatCode, Image};
use smithay::utils::{Logical, Physical, Rectangle, Size, Transform};

use crate::near::Near;
use crate::scene::{Onto, Piece};
use crate::screens::Failed;

/// The most pixels a copy is drawn with before it is made smaller: those of
/// a screen of 3840 by 2160. Only of a window with four times as many are
/// any skipped.
const FINE_MOST: i64 = 3840 * 2160;

/// The part of a pixel that counts for nothing: what is lost in reckoning
/// makes no picture a row larger than it need be.
const LOST: f64 = 0.001;

/// How many bytes a pixel has.
const PIXEL: usize = 4;

/// How many bytes a copy of `size` has.
pub fn bytes(size: Size<i32, Physical>) -> usize {
    size.w.unsigned_abs() as usize * size.h.unsigned_abs() as usize * PIXEL
}

/// How a copy is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// What of the desktop it shows.
    pub area: Rectangle<i32, Logical>,
    /// Its size.
    pub size: Size<i32, Physical>,
    /// How many of its pixels a point of the desktop is across.
    zoom: f64,
    /// The size from which one step more makes it as large as it is, and
    /// how often the picture it is drawn as is halved until it has that.
    last: Size<i32, Physical>,
    halvings: u32,
    /// How the pixels are filled of what is drawn larger than it is.
    filter: TextureFilter,
}

impl Plan {
    /// How the copy of `area` is drawn that has `room` on a screen at
    /// `zoom`: whole, in its shape, and never larger than `area` is there.
    /// `own` is the zoom `area` is drawn for itself. `None` if there is
    /// nothing to draw.
    pub fn of(
        (area, own): (Rectangle<i32, Logical>, f64),
        (room, zoom): (Size<i32, Physical>, f64),
    ) -> Option<Plan> {
        if area.is_empty() || room.is_empty() {
            return None;
        }
        let whole = area.size.to_f64().to_physical(zoom);
        let by = (f64::from(room.w) / whole.w).min(f64::from(room.h) / whole.h).min(1.0);
        let fitted = |length: f64, room: i32| ((length * by).round() as i32).clamp(1, room);
        let size = Size::from((fitted(whole.w, room.w), fitted(whole.h, room.h)));
        // One as large as the window itself looks as that does on a screen
        // of its zoom.
        let same = by == 1.0 && zoom == own && own.fract() == 0.0;
        let filter = if same { TextureFilter::Nearest } else { TextureFilter::Linear };
        let plan = Plan { area, size, zoom: zoom * by, last: size, halvings: 0, filter };
        Some(plan.halved(own))
    }

    /// The same, drawn at half the size of the window, which is drawn for
    /// `own`, if the copy is smaller than that: or as near to it as
    /// [`FINE_MOST`] allows.
    fn halved(self, own: f64) -> Plan {
        // How many times larger that is than the last size.
        let mut times = own / 2.0 / self.zoom;
        let mut plan = self;
        while times >= 2.0 - LOST && plan.pixels() <= FINE_MOST / 4 {
            times /= 2.0;
            plan.halvings += 1;
        }
        let larger = |length: i32| (f64::from(length) * times - LOST).ceil() as i32;
        if !(1.0..2.0).contains(&times) {
            return plan;
        }
        let last = Size::from((larger(self.size.w), larger(self.size.h)));
        let whole = Plan { last, ..plan };
        if whole.pixels() <= FINE_MOST { whole } else { plan }
    }

    /// The same, for what changes all the time: at twice its size at the
    /// most.
    pub fn rough(self) -> Plan {
        let rough = Plan { last: self.size, halvings: 1, ..self };
        if self.pixels() > rough.pixels() { rough } else { self }
    }

    /// The size it is drawn at.
    fn first(&self) -> Size<i32, Physical> {
        self.last.upscale(1 << self.halvings)
    }

    /// How many pixels that has.
    fn pixels(&self) -> i64 {
        let first = self.first();
        i64::from(first.w) * i64::from(first.h)
    }

    /// How many pixels a point of the desktop is across at that size.
    pub fn fine(&self) -> f64 {
        let first = self.first();
        // The longer side has lost the least to whole pixels.
        let (larger, own) =
            if self.size.w > self.size.h { (first.w, self.size.w) } else { (first.h, self.size.h) };
        self.zoom * f64::from(larger) / f64::from(own)
    }

    /// The copy at that size, as pieces are laid on a screen.
    pub fn onto(&self) -> Onto {
        Onto::new(self.area, self.fine())
    }

    /// Draws `pieces`, which are from the front to the back and lie as
    /// [`Plan::onto`] says, over `ground`.
    ///
    /// # Errors
    ///
    /// What the renderer fails with.
    pub fn draw(
        &self,
        renderer: &mut PixmanRenderer,
        pieces: &[Piece],
        ground: Color32F,
    ) -> Result<PixmanTexture, Failed> {
        renderer.upscale_filter(self.filter)?;
        let mut size = self.first();
        let mut image = picture(size, false)?;
        {
            let pieces: Vec<_> = pieces.iter().map(|piece| Near::new(piece, size)).collect();
            let mut target = renderer.bind(&mut image)?;
            // A tracker of its own draws all of it, and nothing that is
            // hidden behind another piece.
            let mut tracker = OutputDamageTracker::new(size, self.fine(), Transform::Normal);
            tracker.render_output(renderer, &mut target, 0, &pieces, ground)?;
        }
        for _ in 0..self.halvings {
            size = size.downscale(2);
            image = smaller(renderer, image, size)?;
        }
        if size != self.size {
            image = smaller(renderer, image, self.size)?;
        }
        Ok(PixmanTexture::from(image))
    }
}

/// A picture of `size`: see-through if it is to be `clear`, and otherwise
/// with whatever was in its memory, for one that is then drawn whole.
fn picture(size: Size<i32, Physical>, clear: bool) -> Result<Image<'static, 'static>, PixmanError> {
    let (width, height) = (size.w.unsigned_abs() as usize, size.h.unsigned_abs() as usize);
    Image::new(FormatCode::A8R8G8B8, width, height, clear).map_err(|_| PixmanError::Unsupported)
}

/// `image` at `size`, which is no less than half of its own.
fn smaller(
    renderer: &mut PixmanRenderer,
    image: Image<'static, 'static>,
    size: Size<i32, Physical>,
) -> Result<Image<'static, 'static>, PixmanError> {
    let mut drawn = picture(size, true)?;
    let mut target = renderer.bind(&mut drawn)?;
    let mut frame = renderer.render(&mut target, size, Transform::Normal)?;
    let (all, image) = (Rectangle::from_size(size), PixmanTexture::from(image));
    let own = Rectangle::from_size(image.size().to_f64());
    frame.render_texture_from_to(&image, own, all, &[all], &[], Transform::Normal, 1.0)?;
    // pixman has drawn by the time it returns: nothing to wait for.
    let _ = frame.finish()?;
    drop(target);
    Ok(drawn)
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::ExportMem;

    use super::*;

    /// The copy of a window of `size` points for a box of `room`, all at a
    /// zoom of one.
    fn plan(size: (i32, i32), room: (i32, i32)) -> Plan {
        let area = Rectangle::new((40, 30).into(), size.into());
        Plan::of((area, 1.0), (room.into(), 1.0)).unwrap()
    }

    #[test]
    fn a_copy_is_whole_in_its_own_shape_and_never_larger_than_the_window() {
        assert_eq!(plan((1920, 1080), (240, 240)).size, (240, 135).into());
        assert_eq!(plan((300, 900), (240, 240)).size, (80, 240).into());
        assert_eq!(plan((100, 50), (240, 240)).size, (100, 50).into());
        // A window that is nearly a line has a pixel still.
        assert_eq!(plan((9000, 1), (100, 100)).size, (100, 1).into());
        // On a screen at two a window has twice the pixels.
        let area = Rectangle::from_size((100, 50).into());
        let on_two = Plan::of((area, 1.0), ((240, 240).into(), 2.0)).unwrap();
        assert_eq!(on_two.size, (200, 100).into());
    }

    #[test]
    fn a_box_or_a_window_of_no_size_has_no_copy() {
        let (some, none) = (Rectangle::from_size((9, 9).into()), Rectangle::default());
        assert_eq!(Plan::of((some, 1.0), ((0, 9).into(), 1.0)), None);
        assert_eq!(Plan::of((none, 1.0), ((9, 9).into(), 1.0)), None);
    }

    #[test]
    fn a_window_is_drawn_at_half_its_size_and_then_made_smaller_by_half_at_the_most() {
        for (length, first, last) in [
            (240, 240, 240),
            (480, 240, 240),
            (500, 250, 250),
            (900, 450, 450),
            (960, 480, 240),
            (1080, 540, 270),
            (1920, 960, 240),
            (1921, 964, 241),
        ] {
            let plan = plan((length, length), (240, 240));
            assert_eq!((plan.first().w, plan.last.w), (first, last), "{length}");
            assert!(plan.fine() >= 0.4999, "{length}");
            assert!(plan.last.w < 2 * plan.size.w, "{length}");
        }
        // The zoom the window is drawn for counts, and not the box's.
        let area = Rectangle::from_size((480, 480).into());
        let of_two = Plan::of((area, 2.0), ((240, 240).into(), 1.0)).unwrap();
        assert_eq!(of_two.first(), (480, 480).into());
    }

    #[test]
    fn all_of_a_window_that_is_nearly_a_line_is_in_its_copy() {
        for size in [(2000, 13), (13, 2000)] {
            let plan = plan(size, (100, 100));
            let first = plan.first();
            let needs = |length: i32| f64::from(length) * plan.fine();
            assert!(needs(size.0) <= f64::from(first.w) + 0.5, "{plan:?}");
            assert!(needs(size.1) <= f64::from(first.h) + 0.5, "{plan:?}");
        }
    }

    #[test]
    fn what_changes_all_the_time_is_drawn_at_twice_its_size_at_the_most() {
        for (length, first) in [(240, 240), (500, 250), (960, 480), (1920, 480)] {
            assert_eq!(plan((length, length), (240, 240)).rough().first().w, first, "{length}");
        }
    }

    #[test]
    fn a_huge_window_is_drawn_with_no_more_pixels_than_a_large_screen_has() {
        let huge = plan((1 << 20, 1 << 20), (1000, 1000));
        assert!(huge.size == (1000, 1000).into() && huge.pixels() <= FINE_MOST, "{huge:?}");
        let large = plan((1 << 14, 1 << 14), (4000, 4000));
        assert_eq!(large.first(), large.size);
        // Nor is one that is as long as numbers go.
        let long = plan((i32::MAX, 1), (1000, 1000));
        assert!(long.size == (1000, 1).into() && long.pixels() <= FINE_MOST, "{long:?}");
    }

    #[test]
    fn a_half_has_the_average_of_every_four_pixels() {
        let mut renderer = PixmanRenderer::new().unwrap();
        renderer.upscale_filter(TextureFilter::Linear).unwrap();
        let mut image = picture((4, 2).into(), true).unwrap();
        let mut target = renderer.bind(&mut image).unwrap();
        let mut frame = renderer.render(&mut target, (4, 2).into(), Transform::Normal).unwrap();
        // White in one of four, and in three.
        for (x, y) in [(0, 0), (2, 0), (3, 0), (3, 1)] {
            let pixel = Rectangle::new((x, y).into(), (1, 1).into());
            frame.clear(Color32F::new(1.0, 1.0, 1.0, 1.0), &[pixel]).unwrap();
        }
        drop(frame);
        drop(target);
        let mut half = smaller(&mut renderer, image, (2, 1).into()).unwrap();
        let target = renderer.bind(&mut half).unwrap();
        let all = Rectangle::from_size((2, 1).into());
        let copy = renderer.copy_framebuffer(&target, all, Fourcc::Argb8888).unwrap();
        assert_eq!(renderer.map_texture(&copy).unwrap(), [63, 63, 63, 63, 191, 191, 191, 191]);
    }
}
