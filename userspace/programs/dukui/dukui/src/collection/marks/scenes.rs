// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scenes of the small shapes a list's layers hold: a mark's tick and
//! the index's highlight.
//!
//! A layer whose scene is the same scene as last time is not sent to the
//! render thread again (`Layering`), so a shape that looks the same keeps
//! one scene from paint to paint.

use std::cell::RefCell;
use std::sync::Arc;

use dukui_render::scene::Scene;

use crate::layout::{Point, Rect, RoundedRect, Size};
use crate::render::Painter;
use crate::style::Color;

/// What a shape looks like: its color, its size in device pixels, and the
/// scale they are at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub(crate) color: Color,
    pub(crate) size: (u16, u16),
    pub(crate) scale: f64,
}

/// The scenes made for the looks a list's shapes have had.
#[derive(Default)]
pub(crate) struct Scenes(RefCell<Vec<(Look, Arc<Scene>)>>);

impl Scenes {
    /// The scene of a pill, a rectangle with ends as round as its
    /// shorter side allows, that looks like `look`: the one made for the
    /// last pill that looked so.
    pub(crate) fn pill(&self, look: Look) -> Arc<Scene> {
        let mut made = self.0.borrow_mut();
        if let Some((_, scene)) = made.iter().find(|(known, _)| *known == look) {
            return Arc::clone(scene);
        }
        let size =
            Size::new(f64::from(look.size.0) / look.scale, f64::from(look.size.1) / look.scale);
        let rect = Rect::new(Point::new(0.0, 0.0), size);
        let mut scene = Scene::new(look.scale);
        Painter::new(&mut scene, rect)
            .fill(&RoundedRect::new(rect, size.width.min(size.height) / 2.0), look.color);
        let scene = Arc::new(scene);
        // A new size or scale makes every look old; a new color of the
        // same size is one more look.
        made.retain(|(known, _)| known.scale == look.scale && known.size == look.size);
        made.push((look, Arc::clone(&scene)));
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(color: Color, size: (u16, u16)) -> Look {
        Look { color, size, scale: 1.0 }
    }

    #[test]
    fn a_shape_that_looks_the_same_is_the_same_scene() {
        let scenes = Scenes::default();
        let red = look(Color::rgb8(200, 0, 0), (8, 3));
        assert!(Arc::ptr_eq(&scenes.pill(red), &scenes.pill(red)));
        let blue = look(Color::rgb8(0, 0, 200), (8, 3));
        assert!(!Arc::ptr_eq(&scenes.pill(red), &scenes.pill(blue)));
        assert!(Arc::ptr_eq(&scenes.pill(red), &scenes.pill(red)), "another color keeps the first");
    }

    #[test]
    fn a_new_size_makes_the_scenes_made_for_the_old_one_go() {
        let scenes = Scenes::default();
        let small = look(Color::rgb8(200, 0, 0), (8, 3));
        let first = scenes.pill(small);
        scenes.pill(look(Color::rgb8(200, 0, 0), (16, 6)));
        assert!(!Arc::ptr_eq(&first, &scenes.pill(small)));
    }
}
