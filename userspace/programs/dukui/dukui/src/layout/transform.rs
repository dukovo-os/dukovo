// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Transform`: an element moved, sized and turned without moving anything
//! around it (section 11.5 of the design), as a zoomable view or a gesture
//! keeps it.
//!
//! It is DukUI's own value, an offset, a scale and a rotation, which an app
//! can read and change one part at a time. The painter and hit-testing use
//! `dukui_render`'s affine matrix, which [`Transform::about`] makes for an
//! element's center.

use dukui_render::geometry::{self, Point, Size, Vector};

/// Moves, sizes and turns an element: scale by `scale` and turn by `rotation` about the element's
/// center (or its `.anchor_point`), then move by `offset`. The default is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// How far it moves, in logical pixels.
    pub offset: Vector,
    /// How much it is sized, 1 for as laid out.
    pub scale: f64,
    /// How far it turns clockwise, in degrees.
    pub rotation: f64,
}

impl Default for Transform {
    fn default() -> Transform {
        Transform { offset: Vector::new(0.0, 0.0), scale: 1.0, rotation: 0.0 }
    }
}

impl Transform {
    /// The transform with its scale multiplied by `factor` and its offset
    /// changed so that what shows at `point`, a point in an element of
    /// `size` measured from its top-left corner, stays under it: a double
    /// tap's point, the pointer for Ctrl with the wheel, or the center for
    /// Zoom In from a menu.
    ///
    /// The element's size is asked for because the scale is about its
    /// center: how far the offset moves depends on where the point lies
    /// from there.
    #[must_use]
    pub fn zoomed_about(&self, point: Point, factor: f64, size: Size) -> Transform {
        let center = Point::new(size.width / 2.0, size.height / 2.0);
        let from_center = point - center;
        Transform {
            offset: from_center * (1.0 - factor) + self.offset * factor,
            scale: self.scale * factor,
            rotation: self.rotation,
        }
    }

    /// The transform with its offset moved as little as it can so that
    /// content of size `content`, centered in a frame of size `frame` when
    /// not moved, covers the frame on each axis where at this scale it is
    /// larger than the frame, and is centered on each axis where it is
    /// smaller: a zoomed photo never shows empty space at an edge.
    #[must_use]
    pub fn clamped_to(&self, content: Size, frame: Size) -> Transform {
        let axis = |offset: f64, content: f64, frame: f64| {
            let reach = (content * self.scale - frame) / 2.0;
            // A scale that is no number has no edges to hold to either.
            if reach > 0.0 { offset.clamp(-reach, reach) } else { 0.0 }
        };
        Transform {
            offset: Vector::new(
                axis(self.offset.x, content.width, frame.width),
                axis(self.offset.y, content.height, frame.height),
            ),
            ..*self
        }
    }

    pub(crate) fn is_identity(&self) -> bool {
        *self == Transform::default()
    }

    /// The painter's matrix for the transform about `anchor`, a point in
    /// the window.
    pub(crate) fn about(&self, anchor: Point) -> geometry::Transform {
        let to_anchor = Vector::new(anchor.x, anchor.y);
        geometry::Transform::translate(-to_anchor)
            .then(&geometry::Transform::scale(self.scale))
            .then(&geometry::Transform::rotate(self.rotation.to_radians()))
            .then(&geometry::Transform::translate(to_anchor + self.offset))
    }
}

#[cfg(test)]
mod tests {
    use dukui_render::geometry::{Point, Size, Vector};

    use super::Transform;

    fn close(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9
    }

    #[test]
    fn the_default_is_the_identity() {
        let identity = Transform::default();
        assert!(identity.is_identity());
        let moved = identity.about(Point::new(50.0, 50.0)).apply(Point::new(3.0, 4.0));
        assert!(close(moved, Point::new(3.0, 4.0)));
    }

    #[test]
    fn it_turns_and_sizes_about_the_anchor_then_moves() {
        let t = Transform { offset: Vector::new(10.0, 0.0), scale: 2.0, rotation: 90.0 };
        let matrix = t.about(Point::new(50.0, 50.0));
        // The anchor stays, then moves by the offset.
        assert!(close(matrix.apply(Point::new(50.0, 50.0)), Point::new(60.0, 50.0)));
        // A point right of the anchor goes below it, twice as far.
        assert!(close(matrix.apply(Point::new(60.0, 50.0)), Point::new(60.0, 70.0)));
    }

    #[test]
    fn zooming_about_a_point_keeps_what_shows_there_under_it() {
        let size = Size::new(400.0, 300.0);
        let start = Transform { offset: Vector::new(-30.0, 12.0), scale: 1.5, rotation: 0.0 };
        let point = Point::new(310.0, 40.0);
        let center = Point::new(200.0, 150.0);
        let shown = |t: &Transform, p: Point| t.about(center).apply(p);
        let content_under = start.about(center).inverse().unwrap().apply(point);
        let zoomed = start.zoomed_about(point, 2.5, size);
        assert_eq!(zoomed.scale, 3.75);
        assert!(close(shown(&zoomed, content_under), point));
    }

    #[test]
    fn clamping_covers_a_larger_frame_and_centers_a_smaller_one() {
        let content = Size::new(400.0, 300.0);
        let frame = Size::new(400.0, 300.0);
        let wide = Transform { offset: Vector::new(500.0, -20.0), scale: 2.0, rotation: 0.0 };
        // At twice the size the content reaches 200 px past each side, and
        // 150 px past the top and bottom.
        let clamped = wide.clamped_to(content, frame);
        assert_eq!(clamped.offset, Vector::new(200.0, -20.0));
        let small = Transform { offset: Vector::new(40.0, 40.0), scale: 0.5, rotation: 0.0 };
        assert_eq!(small.clamped_to(content, frame).offset, Vector::new(0.0, 0.0));
        let none = Transform { scale: f64::NAN, ..wide };
        assert_eq!(none.clamped_to(content, frame).offset, Vector::new(0.0, 0.0));
    }
}
