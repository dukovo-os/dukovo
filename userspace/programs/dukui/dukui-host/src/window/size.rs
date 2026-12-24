// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How large the window is for the size an app asks for, and what it is
//! called.
//!
//! A stage counts in points of a quarter's step ([`Zoom`]), and the
//! developer's system in a scale of its own: sizes go from one to the
//! other in pixels, always up, so that no point of the app's is cut.

use dukui_platform::{Limits, Size};
use window_frame::Zoom;
use winit::dpi::PhysicalSize;

use crate::desk::Dress;

/// The wallpaper that shows around a framed window, in points on each side:
/// room for its shadow, and for a menu that reaches over its edge.
const AROUND: u32 = 24;

/// The smallest window, in points, which its own frame can still be held by.
const LEAST: Size = Size { width: 64, height: 32 };

/// The longest side a window is told it may have, in pixels, where the app
/// has no limit that way.
const MOST: u32 = 16_384;

/// How much of a screen a new window takes at most, in tenths: the rest is
/// for the system's own bars and the window's title.
const TENTHS: u64 = 9;

/// What the app asked for. Only what is new is done: a size the person gave
/// the window stays until the app asks for another.
#[derive(Debug, Default)]
pub(super) struct Asked {
    size: Option<Size>,
    /// The sizes the app's first window can have.
    pub limits: Limits,
}

impl Asked {
    /// The app asks for this. Gives the size where it is another than
    /// before, and whether the limits are.
    pub fn ask(&mut self, size: Size, limits: Limits) -> (Option<Size>, bool) {
        let limited = std::mem::replace(&mut self.limits, limits) != limits;
        let sized = self.size.replace(size) != Some(size);
        (sized.then_some(size), limited)
    }
}

/// How much of a title the system is told, in letters.
const TITLE_MOST: usize = 256;

/// `points` in pixels, up to the next whole one.
fn pixels(points: u32, zoom: Zoom) -> u32 {
    (f64::from(points) * zoom.number()).ceil().min(f64::from(MOST)) as u32
}

fn pixels_of(size: Size, zoom: Zoom) -> PhysicalSize<u32> {
    PhysicalSize::new(pixels(size.width, zoom), pixels(size.height, zoom))
}

/// The size of a window that shows an app's window of `size`, on a screen
/// of `screen` pixels.
pub(super) fn window(
    dress: Dress,
    size: Size,
    zoom: Zoom,
    screen: Option<PhysicalSize<u32>>,
) -> PhysicalSize<u32> {
    let around = match dress {
        Dress::Dukovo => 2 * AROUND,
        Dress::Bare => 0,
    };
    let side = |points: u32, least: u32| points.saturating_add(around).max(least);
    let whole =
        Size { width: side(size.width, LEAST.width), height: side(size.height, LEAST.height) };
    let wanted = pixels_of(whole, zoom);
    let Some(screen) = screen.filter(|screen| screen.width > 0 && screen.height > 0) else {
        return wanted;
    };
    let within = |side: u32, screen: u32| {
        side.min(u32::try_from(u64::from(screen) * TENTHS / 10).unwrap_or(side)).max(1)
    };
    PhysicalSize::new(within(wanted.width, screen.width), within(wanted.height, screen.height))
}

/// The least and the largest size of a window whose app's window has
/// `limits`, of which the least counts where they contradict each other: the
/// system may refuse them so. The wallpaper around a framed one can be any
/// size.
pub(super) fn limits(
    dress: Dress,
    limits: Limits,
    zoom: Zoom,
) -> (PhysicalSize<u32>, Option<PhysicalSize<u32>>) {
    if dress == Dress::Dukovo {
        return (pixels_of(LEAST, zoom), None);
    }
    let raised = |size: Size, least: Size| Size {
        width: size.width.max(least.width),
        height: size.height.max(least.height),
    };
    let least = raised(limits.min.unwrap_or_default(), LEAST);
    let most = limits.max.filter(|most| *most != Size::default()).map(|most| {
        let side = |side: u32| if side == 0 { MOST } else { side };
        raised(Size { width: side(most.width), height: side(most.height) }, least)
    });
    (pixels_of(least, zoom), most.map(|most| pixels_of(most, zoom)))
}

/// What the window is called: the app's title on one line, with a star
/// before it for changes not saved, where the system has no mark of its own
/// for them.
pub(super) fn title(title: &str, star: bool) -> String {
    let letters = title.chars().map(|letter| if letter.is_control() { ' ' } else { letter });
    star.then_some('*').into_iter().chain(letters).take(TITLE_MOST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Zoom = Zoom::ONE;

    fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    #[test]
    fn a_window_holds_every_point_of_the_app_s() {
        let half = Zoom::nearest(1.5);
        let told = window(Dress::Bare, size(401, 300), half, None);
        assert_eq!(told, PhysicalSize::new(602, 450));
        assert!(f64::from(told.width) / half.number() >= 401.0);
    }

    #[test]
    fn a_framed_window_has_wallpaper_on_each_side() {
        let told = window(Dress::Dukovo, size(400, 300), Zoom::nearest(2.0), None);
        assert_eq!(told, PhysicalSize::new(896, 696));
    }

    #[test]
    fn a_window_opens_no_larger_than_its_screen_has_room_for() {
        let screen = Some(PhysicalSize::new(1000, 800));
        let told = window(Dress::Bare, size(2000, 300), ONE, screen);
        assert_eq!(told, PhysicalSize::new(900, 300));
        let unknown = window(Dress::Bare, size(2000, 300), ONE, Some(PhysicalSize::new(0, 0)));
        assert_eq!(unknown, PhysicalSize::new(2000, 300));
        let absurd = window(Dress::Dukovo, size(u32::MAX, 0), ONE, None);
        assert_eq!(absurd, PhysicalSize::new(MOST, 48));
    }

    #[test]
    fn the_app_s_limits_are_the_window_s_where_nothing_is_around_it() {
        let app =
            Limits { min: Some(size(200, 100)), max: Some(size(400, 0)), ..Limits::default() };
        let two = Zoom::nearest(2.0);
        let (least, most) = limits(Dress::Bare, app, two);
        assert_eq!(least, PhysicalSize::new(400, 200));
        assert_eq!(most, Some(PhysicalSize::new(800, MOST)), "it is as high as the person likes");
        assert_eq!(limits(Dress::Dukovo, app, two), (PhysicalSize::new(128, 64), None));
        let none = limits(Dress::Bare, Limits::default(), ONE);
        assert_eq!(none, (PhysicalSize::new(64, 32), None));
    }

    #[test]
    fn limits_that_contradict_each_other_leave_the_least() {
        let app =
            Limits { min: Some(size(200, 400)), max: Some(size(100, 500)), ..Limits::default() };
        let (least, most) = limits(Dress::Bare, app, ONE);
        assert_eq!(least, PhysicalSize::new(200, 400));
        assert_eq!(most, Some(PhysicalSize::new(200, 500)));
    }

    #[test]
    fn the_person_s_size_stays_until_the_app_asks_for_another() {
        let mut asked = Asked::default();
        let limited = Limits { min: Some(size(200, 100)), ..Limits::default() };
        assert_eq!(asked.ask(size(400, 300), limited), (Some(size(400, 300)), true));
        assert_eq!(asked.ask(size(400, 300), limited), (None, false));
        assert_eq!(asked.ask(size(400, 300), Limits::default()), (None, true));
        assert_eq!(asked.ask(size(500, 300), Limits::default()), (Some(size(500, 300)), false));
    }

    #[test]
    fn a_title_is_one_line_with_a_star_for_changes_not_saved() {
        assert_eq!(title("Notes", false), "Notes");
        assert_eq!(title("Shopping\nlist", true), "*Shopping list");
        assert_eq!(title(&"ä".repeat(1000), false).chars().count(), TITLE_MOST);
    }
}
