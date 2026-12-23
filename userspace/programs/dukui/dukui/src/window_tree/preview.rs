// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The preview of a drag (section 16.4 of the design): the dragged rows
//! or element drawn at the pointer, at 80 percent opacity, flat over the
//! window's content.
//!
//! The preview is a window tree of its own, laid out in the size of what
//! is dragged, so its rows look as they do in their list, or at the size
//! it takes for an element an app's `.drag_preview` makes. A layered
//! window draws it, with the drop highlight, in a layer over every
//! scroll and element layer, which a move of the pointer makes again
//! without damaging the window's scene; a flat one paints it into its
//! scene after its content. Either way it is under the surfaces the
//! window's popups are drawn on, so a menu opened during the drag stays
//! above it.

use std::rc::Rc;

use dukui_render::geometry::{Point, Size, Transform, Vector};

use super::env::Inherited;
use super::pass::{self, Pass};
use super::{WindowTree, paint};
use crate::element::Node;
use crate::render::Painter;
use crate::widget::Constraints;

/// How opaque the preview is.
const OPACITY: f32 = 0.8;

/// A preview under way.
pub(super) struct Preview {
    tree: WindowTree,
    /// Where its corner is, in the window.
    at: Point,
}

impl WindowTree {
    /// Shows `view` at the pointer, with its corner at `at` in the
    /// window, laid out in `size`, or at the size it takes within the
    /// window where none is given. Returns the size it was laid out in.
    pub(crate) fn set_drag_preview(
        &mut self,
        view: &Rc<Node>,
        size: Option<Size>,
        at: Point,
    ) -> Size {
        let mut tree = WindowTree::new(self.env.clone());
        tree.show(view);
        let size = size.unwrap_or_else(|| tree.natural_size(Constraints::loose(self.size)));
        tree.layout(size);
        self.preview = Some(Box::new(Preview { tree, at }));
        self.repaint_over();
        size
    }

    /// How high `view` is where it is `width` wide, with this window's look.
    /// It is measured once for as long as none of the three changes.
    pub(crate) fn height_of(&mut self, view: &Rc<Node>, width: f64) -> f64 {
        if let Some((of, at, height)) = &self.measured
            && Rc::ptr_eq(of, view)
            && *at == width
        {
            return *height;
        }
        let mut tree = WindowTree::new(self.env.clone());
        tree.show(view);
        let height = tree.natural_size(Constraints::width(width)).height;
        self.measured = Some((Rc::clone(view), width, height));
        height
    }

    /// The size the view this shows takes within `limits`.
    fn natural_size(&mut self, limits: Constraints) -> Size {
        let Some(root) = &mut self.root else { return Size::new(0.0, 0.0) };
        self.pass += 1;
        let pass = Pass { env: &self.env, number: self.pass, motion: &self.motion };
        let around = Inherited::root(&self.env);
        pass::measure(&pass, root, limits, around).size
    }

    /// Moves the preview's corner to `at`, if one shows.
    pub(crate) fn move_drag_preview(&mut self, at: Point) {
        if let Some(preview) = &mut self.preview
            && preview.at != at
        {
            preview.at = at;
            self.repaint_over();
        }
    }

    /// Takes the preview away.
    pub(crate) fn clear_drag_preview(&mut self) {
        if self.preview.take().is_some() {
            self.repaint_over();
        }
    }

    /// Where the preview is in the window and its size, if one shows, for
    /// a test.
    #[cfg(test)]
    pub(crate) fn drag_preview(&self) -> Option<dukui_render::geometry::Rect> {
        let preview = self.preview.as_ref()?;
        Some(dukui_render::geometry::Rect::new(preview.at, preview.tree.size))
    }

    /// The drop highlight, in the window, if one shows, for a test.
    #[cfg(test)]
    pub(crate) fn drop_highlight(&self) -> Option<dukui_render::geometry::Rect> {
        self.drop_highlight
    }

    /// Paints the whole window again.
    #[cfg(feature = "testing")]
    pub(crate) fn repaint_window(&mut self) {
        self.damage = super::Damage::All;
        self.mark_painted_again();
    }

    /// Paints again what is drawn over the window's content. A layered
    /// window draws it in a layer of its own over the window's scene,
    /// which stays as it was: the paint makes that layer again, and no
    /// pixel of the scene is damaged. A flat window draws it into the
    /// scene, all of which is drawn again.
    pub(super) fn repaint_over(&mut self) {
        if !self.layered {
            self.damage = super::Damage::All;
        }
        self.mark_painted_again();
    }

    fn mark_painted_again(&mut self) {
        if let Some(root) = &mut self.root {
            root.dirty.paint = true;
        }
    }

    /// Draws the preview into `painter`, if one shows.
    pub(super) fn paint_preview(&self, painter: &mut Painter<'_>) {
        let Some(preview) = &self.preview else { return };
        let Some(root) = &preview.tree.root else { return };
        let corner = Transform::translate(Vector::new(preview.at.x, preview.at.y));
        painter.transform(corner, |painter| {
            painter.opacity(OPACITY, |painter| {
                let tree = &preview.tree;
                let walk = paint::PaintWalk {
                    env: &tree.env,
                    ring: None,
                    layers: None,
                    elements: None,
                    over: None,
                    motion: &tree.motion,
                    over_frame: 0.0,
                };
                paint::paint_node(&walk, root, painter, Inherited::root(&tree.env));
            });
        });
    }
}
