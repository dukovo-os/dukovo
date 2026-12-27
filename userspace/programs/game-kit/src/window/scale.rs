// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A screen's scale: how many pixels a window unit is.
//!
//! A window's size is in window units, which the window server lays out
//! the desktop in. A screen whose scale is more than one has more pixels
//! than units, and a program that draws at the screen's own pixels
//! (`wp_viewporter` and `wp_fractional_scale_v1`) draws a window of
//! `px(width)` by `px(height)` pixels for one of `width` by `height`
//! units. Without a viewport a picture is as large as it shows, the
//! scale is [`Scale::ONE`], and units are pixels.

/// A screen's scale in 120ths, as `wp_fractional_scale_v1` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale(pub u32);

impl Scale {
    /// A screen whose pixels are window units.
    pub const ONE: Scale = Scale(120);

    /// `units` window units in pixels of the screen, to the nearest,
    /// a half rounded up, as the protocol rounds a surface's size.
    #[must_use]
    pub const fn px(self, units: i32) -> i32 {
        (units * self.0 as i32 + 60).div_euclid(120)
    }

    /// The fewest window units that are `pixels` pixels of the screen
    /// or more.
    #[must_use]
    pub const fn units(self, pixels: i32) -> i32 {
        let scale = self.0 as i32;
        (pixels * 120 - 60 + scale - 1).div_euclid(scale)
    }

    /// A place or a length that need not be whole, from window units to
    /// pixels: where the pointer is, how thick a stroke is.
    #[must_use]
    pub fn pixels(self, units: f64) -> f64 {
        units * f64::from(self.0) / 120.0
    }

    /// How many pixels a window unit is.
    #[must_use]
    pub fn per_unit(self) -> f32 {
        self.0 as f32 / 120.0
    }
}

/// The size in pixels of a window `units` large: at least a pixel each
/// way, so that a window that is asked to be nothing still has a
/// picture.
#[must_use]
pub const fn pixels_of(scale: Scale, units: (i32, i32)) -> (i32, i32) {
    let (wide, high) = (scale.px(units.0), scale.px(units.1));
    (if wide > 1 { wide } else { 1 }, if high > 1 { high } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_of_one_leaves_units_and_pixels_alike() {
        for count in [0, 1, 7, 640, 1920] {
            assert_eq!(Scale::ONE.px(count), count);
            assert_eq!(Scale::ONE.units(count), count);
        }
        assert!((Scale::ONE.per_unit() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn units_become_pixels_to_the_nearest_with_a_half_up() {
        let one_and_a_quarter = Scale(150);
        assert_eq!(one_and_a_quarter.px(100), 125);
        // 3 units are 3.75 pixels, 2 are 2.5.
        assert_eq!(one_and_a_quarter.px(3), 4);
        assert_eq!(one_and_a_quarter.px(2), 3);
        assert_eq!(Scale(240).px(7), 14);
    }

    #[test]
    fn the_units_of_some_pixels_are_the_fewest_that_hold_them() {
        let one_and_a_quarter = Scale(150);
        for pixels in [1, 2, 3, 124, 125, 126, 127, 1000] {
            let units = one_and_a_quarter.units(pixels);
            assert!(one_and_a_quarter.px(units) >= pixels, "{pixels} pixels in {units} units");
            assert!(one_and_a_quarter.px(units - 1) < pixels, "{pixels} pixels in fewer units");
        }
        assert_eq!(one_and_a_quarter.units(125), 100);
    }

    #[test]
    fn a_place_between_units_keeps_its_fraction_in_pixels() {
        assert!((Scale(180).pixels(10.5) - 15.75).abs() < 1e-9);
        assert!((Scale::ONE.pixels(3.25) - 3.25).abs() < 1e-9);
    }

    #[test]
    fn a_window_asked_to_be_nothing_has_a_pixel() {
        assert_eq!(pixels_of(Scale(150), (0, -4)), (1, 1));
        assert_eq!(pixels_of(Scale(150), (100, 40)), (125, 50));
    }
}
