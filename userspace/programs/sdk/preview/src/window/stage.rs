// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The stage: how large the picture in the middle of the window is, and
//! what stands over it for what is outside of the app.
//!
//! The picture has the app's window on a piece of desktop. It is as large
//! as the room there is, so that the window can be moved and made larger in
//! it; where the app's window needs more, all of the picture is drawn
//! smaller, until the person asks for its real size and scrolls.

use dukui::layout::Size;
use dukui_host::Room;

use crate::session::picture::Picture;

/// The desktop that shows around the app's window, in points.
const AROUND: f64 = 28.0;
/// The largest and the smallest scale of a picture (`Room::scale`).
const SCALES: (f64, f64) = (1.0, 4.0);
/// The sides a picture has at least and at most, in pixels.
const SIDES: (f64, f64) = (1.0, 8192.0);
/// The steps of Larger and Smaller, in percent.
const ZOOMS: [u32; 9] = [25, 33, 50, 67, 80, 100, 150, 200, 400];

/// The room there is for the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    /// Its size in the window's logical pixels.
    pub size: Size,
    /// The screen's pixels to one of those.
    pub pixels: f64,
    /// The points of the person's desktop to one of those: the size of
    /// their text, by which all of the window is larger, and the app's is
    /// not.
    pub points: f64,
}

/// How large the picture is made and drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fitted {
    /// What the program is told of its room.
    pub room: Room,
    /// How large the picture is drawn, in the window's logical pixels.
    pub drawn: Size,
    /// How large that is, in percent.
    pub zoom: u32,
}

impl Fitted {
    /// How large `picture` is drawn, whose program may not have drawn for
    /// this room yet: as large as it is in the picture.
    pub fn drawn_of(&self, picture: &Picture) -> Size {
        let points = |pixels: u32| f64::from(pixels) / self.room.scale;
        let factor = self.drawn.width / points(self.room.width);
        Size::new(points(picture.width) * factor, points(picture.height) * factor)
    }
}

impl Stage {
    /// The scale of the person's screen, in percent.
    pub fn scale(&self) -> u32 {
        percent(self.pixels / self.points)
    }

    /// Fits a picture that is as large as the room there is.
    pub fn whole(&self) -> Fitted {
        self.fit(None, None, f64::from(self.scale()) / 100.0)
    }

    /// Fits a picture of `scale` pixels to a point into it, for an app whose
    /// window is `window` points large, drawn at `zoom` percent, or if there
    /// is none, so that all of it shows.
    pub fn fit(&self, window: Option<Size>, zoom: Option<u32>, scale: f64) -> Fitted {
        let has = Size::new(self.size.width * self.points, self.size.height * self.points);
        let needs = window.map_or(Size::new(0.0, 0.0), |window| {
            Size::new(window.width + 2.0 * AROUND, window.height + 2.0 * AROUND)
        });
        let whole = (has.width / needs.width).min(has.height / needs.height).min(1.0);
        let factor = zoom.map_or(whole, |zoom| f64::from(zoom) / 100.0).max(0.05);
        let scale = scale.clamp(SCALES.0, SCALES.1);
        // One side of the picture: what there is, or what the window needs,
        // in whole pixels, of which a part of one would not fit.
        let side = |has: f64, needs: f64| {
            (needs.max(has / factor) * scale + 0.01).floor().clamp(SIDES.0, SIDES.1)
        };
        let (width, height) = (side(has.width, needs.width), side(has.height, needs.height));
        let drawn = |pixels: f64| pixels / scale * factor / self.points;
        Fitted {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "each is a whole number of pixels between 1 and 8192"
            )]
            room: Room { width: width as u32, height: height as u32, scale },
            drawn: Size::new(drawn(width), drawn(height)),
            zoom: percent(factor),
        }
    }
}

/// The next step of the zoom from `now` percent, `larger` or smaller, if
/// there is one.
pub fn step(now: u32, larger: bool) -> Option<u32> {
    if larger {
        ZOOMS.into_iter().find(|zoom| *zoom > now)
    } else {
        ZOOMS.into_iter().rev().find(|zoom| *zoom < now)
    }
}

/// `factor` in whole percent.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a scale and a zoom are some hundred percent"
)]
fn percent(factor: f64) -> u32 {
    (factor * 100.0).round().clamp(0.0, 10_000.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(width: f64, height: f64) -> Stage {
        Stage { size: Size::new(width, height), pixels: 2.0, points: 1.0 }
    }

    #[test]
    fn a_window_with_room_around_it_is_drawn_as_large_as_it_is() {
        let fitted = stage(1000.0, 800.0).fit(Some(Size::new(760.0, 480.0)), None, 2.0);
        assert_eq!((fitted.room.width, fitted.room.height), (2000, 1600));
        assert_eq!((fitted.drawn, fitted.zoom), (Size::new(1000.0, 800.0), 100));
    }

    #[test]
    fn a_window_that_needs_more_is_drawn_smaller_with_all_of_the_desktop_around_it() {
        let fitted = stage(408.0, 400.0).fit(Some(Size::new(760.0, 480.0)), None, 2.0);
        assert_eq!(fitted.zoom, 50);
        assert_eq!((fitted.room.width, fitted.room.height), (1632, 1600));
        assert_eq!(fitted.drawn, Size::new(408.0, 400.0));
    }

    #[test]
    fn at_its_real_size_it_is_larger_than_its_place() {
        let fitted = stage(408.0, 400.0).fit(Some(Size::new(760.0, 480.0)), Some(100), 2.0);
        assert_eq!(fitted.drawn, Size::new(816.0, 536.0));
    }

    #[test]
    fn the_persons_larger_text_makes_the_picture_no_larger() {
        let stage = Stage { size: Size::new(500.0, 400.0), pixels: 3.0, points: 1.5 };
        assert_eq!(stage.scale(), 200);
        let fitted = stage.fit(None, None, 2.0);
        assert_eq!((fitted.room.width, fitted.room.height), (1500, 1200));
        assert_eq!(fitted.drawn, Size::new(500.0, 400.0));
    }

    #[test]
    fn a_scale_the_screen_has_not_changes_its_pixels_and_not_its_size() {
        let fitted = stage(500.0, 400.0).fit(None, None, 1.0);
        assert_eq!((fitted.room.width, fitted.room.scale), (500, 1.0));
        assert_eq!(fitted.drawn, Size::new(500.0, 400.0));
    }

    #[test]
    fn a_place_with_no_room_still_has_a_picture() {
        let fitted = stage(0.0, 0.0).fit(Some(Size::new(760.0, 480.0)), None, 2.0);
        assert!(fitted.room.width > 0 && fitted.room.height <= 8192);
    }

    #[test]
    fn larger_and_smaller_go_by_steps_and_end() {
        assert_eq!((step(100, true), step(100, false)), (Some(150), Some(80)));
        assert_eq!((step(72, true), step(72, false)), (Some(80), Some(67)));
        assert_eq!((step(400, true), step(25, false)), (None, None));
    }
}
