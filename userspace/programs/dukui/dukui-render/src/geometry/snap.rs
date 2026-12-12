// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Snapping to a window's device pixels (section 35.5 of the DukUI design).
//!
//! Layout works in logical pixels; at the end of layout each place is
//! snapped at the window's scale (1, 1.25, 1.5, 2 and the rest), so an edge
//! never falls between two device pixels. Each edge rounds on its own: two
//! rectangles that share an edge in layout still share it afterward, and a
//! line one logical pixel wide is exactly one device pixel at scale 1 and
//! two at scale 2.

use super::{Point, Rect, Size, Vector};

/// The whole device pixel nearest to `logical` at `scale`; halves go up, so
/// shifting a place by a whole device pixel shifts its snapped place the same.
fn device_pixel(logical: f64, scale: f64) -> f64 {
    libm::floor(logical * scale + 0.5)
}

impl Point {
    /// The point in device pixels, each coordinate a whole number.
    #[must_use]
    pub fn to_device(self, scale: f64) -> Point {
        Point::new(device_pixel(self.x, scale), device_pixel(self.y, scale))
    }

    /// The nearest point that lies on a device pixel's corner, in logical pixels.
    #[must_use]
    pub fn snapped(self, scale: f64) -> Point {
        let device = self.to_device(scale);
        Point::new(device.x / scale, device.y / scale)
    }
}

impl Vector {
    /// The offset in whole device pixels, which is what a scroll offset is
    /// (section 35.5).
    #[must_use]
    pub fn to_device(self, scale: f64) -> Vector {
        Vector::new(device_pixel(self.x, scale), device_pixel(self.y, scale))
    }

    /// The nearest offset of a whole number of device pixels, in logical pixels.
    #[must_use]
    pub fn snapped(self, scale: f64) -> Vector {
        let device = self.to_device(scale);
        Vector::new(device.x / scale, device.y / scale)
    }
}

impl Rect {
    /// The rectangle in device pixels, with all four edges on whole numbers.
    #[must_use]
    pub fn to_device(&self, scale: f64) -> Rect {
        let left = device_pixel(self.left(), scale);
        let top = device_pixel(self.top(), scale);
        let right = device_pixel(self.right(), scale);
        let bottom = device_pixel(self.bottom(), scale);
        Rect::new(Point::new(left, top), Size::new(right - left, bottom - top))
    }

    /// The rectangle with every edge moved to its nearest device pixel, in
    /// logical pixels.
    #[must_use]
    pub fn snapped(&self, scale: f64) -> Rect {
        let device = self.to_device(scale);
        Rect::new(
            Point::new(device.left() / scale, device.top() / scale),
            Size::new(device.size.width / scale, device.size.height / scale),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scales of section 35.5, and a few more that displays report.
    const SCALES: [f64; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect::new(Point::new(x, y), Size::new(width, height))
    }

    #[test]
    fn every_edge_lands_on_a_whole_device_pixel_at_every_scale() {
        for scale in SCALES {
            for start in [0.0, 0.3, 7.77, 13.5, 99.99, -4.2] {
                let device = rect(start, start / 2.0, 10.3, 5.1).to_device(scale);
                for edge in [device.left(), device.top(), device.right(), device.bottom()] {
                    assert_eq!(edge, libm::floor(edge), "scale {scale}, start {start}");
                }
            }
        }
    }

    #[test]
    fn a_line_one_point_wide_is_one_device_pixel_per_scale_unit_at_1_and_2() {
        for scale in [1.0, 2.0] {
            for x in 0..40 {
                let line = rect(f64::from(x) * 0.5, 0.0, 1.0, 20.0).to_device(scale);
                assert_eq!(line.size.width, scale, "scale {scale}, x {x}");
            }
        }
    }

    #[test]
    fn rects_that_share_an_edge_still_share_it_after_snapping() {
        for scale in SCALES {
            let left = rect(0.0, 0.0, 33.3, 10.0);
            let right = rect(33.3, 0.0, 20.1, 10.0);
            let (l, r) = (left.to_device(scale), right.to_device(scale));
            assert_eq!(l.right(), r.left(), "scale {scale}");
        }
    }

    #[test]
    fn at_1_25_a_rect_from_10_to_20_points_is_12_5_wide_and_snaps_to_13_pixels() {
        let device = rect(10.0, 0.0, 10.0, 8.0).to_device(1.25);
        assert_eq!(device, rect(13.0, 0.0, 12.0, 10.0));
    }

    #[test]
    fn at_1_5_a_rect_from_1_to_4_points_spans_pixel_2_to_6() {
        let device = rect(1.0, 1.0, 3.0, 3.0).to_device(1.5);
        assert_eq!(device, rect(2.0, 2.0, 4.0, 4.0));
    }

    #[test]
    fn a_snapped_rect_snaps_to_itself() {
        for scale in SCALES {
            let once = rect(3.3, 4.4, 17.7, 8.8).snapped(scale);
            assert_eq!(once.snapped(scale), once, "scale {scale}");
        }
    }

    #[test]
    fn a_point_and_an_offset_snap_to_whole_device_pixels() {
        assert_eq!(Point::new(1.1, 2.9).to_device(1.5), Point::new(2.0, 4.0));
        assert_eq!(Vector::new(0.4, -0.4).to_device(2.0), Vector::new(1.0, -1.0));
        assert_eq!(Vector::new(10.3, 0.0).snapped(1.0), Vector::new(10.0, 0.0));
        assert_eq!(Point::new(0.9, 0.0).snapped(2.0), Point::new(1.0, 0.0));
    }

    #[test]
    fn a_place_a_whole_device_pixel_over_snaps_a_whole_device_pixel_over() {
        for scale in SCALES {
            let near = Point::new(2.37, 0.0).to_device(scale);
            let far = Point::new(2.37 + 4.0 / scale, 0.0).to_device(scale);
            assert_eq!(far.x - near.x, 4.0, "scale {scale}");
        }
    }
}
