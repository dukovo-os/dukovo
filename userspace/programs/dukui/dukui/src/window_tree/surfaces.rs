// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The surfaces of their own a window's widgets show (sections 20.2 and
//! 20.3):
//! which widgets show one, and the parts of the tree each is drawn from.
//!
//! A surface's content stays in the window's one tree, under a child of
//! the root the window's host adds for it, so its state, focus, commands
//! and screen-reader nodes are the window's. Those children are drawn on
//! their surfaces, not in the window: the window's own hit-testing passes
//! them by, and each is hit-tested and painted alone. When a popup takes
//! the pointer the window should have, compare [`WindowTree::hit`] with
//! the host's surface layers (`host::surfaces`).

use std::rc::Rc;

use dukui_render::geometry::{Point, Rect, Transform, Vector};
use dukui_render::scene::Scene;

use super::env::Inherited;
use super::{WindowTree, focus, hit, motion, paint, window_place};
use crate::element::Act;
use crate::popover::{Ground, Popover, bubble, facing, with_gap};
use crate::render::Painter;
use crate::widget::{Focus, Surface, SurfaceKind};

/// A surface a widget of the window shows.
pub(crate) struct Declared {
    /// The path of the widget, which is sent the surface's dismissal;
    /// empty for a surface of the host's own.
    pub(crate) owner: Vec<usize>,
    /// The serial of that widget, which it keeps wherever a later view
    /// has it.
    pub(crate) serial: u64,
    /// The rectangle the surface is placed against, in the window's
    /// logical pixels: the widget's place, or the part of it the
    /// surface names.
    pub(crate) anchor: Rect,
    pub(crate) surface: Surface,
}

impl WindowTree {
    /// The surfaces the window's widgets show, in reading order, so the
    /// surface of a widget in another surface (a submenu's) follows that
    /// one's.
    pub(crate) fn surfaces(&self) -> Vec<Declared> {
        let Some(root) = self.root.as_ref() else { return Vec::new() };
        let mut found = Vec::new();
        let mut popovers = Vec::new();
        focus::walk(root, &mut Vec::new(), &mut |node, path| {
            if let Some(surface) = node.state.as_ref().and_then(|widget| widget.surface()) {
                found.push((path.to_vec(), node.serial, surface));
            }
            if let Some(popover) = &node.modifiers.popover {
                popovers.push((path.to_vec(), popover.placement));
                found.push((path.to_vec(), node.serial, popover_surface(popover)));
            }
        });
        found
            .into_iter()
            .filter_map(|(owner, serial, surface)| {
                let place = window_place(root, &owner)?;
                let anchor = match surface.kind {
                    SurfaceKind::Popup { anchor: Some(part), .. } => Rect::new(
                        place.origin + Vector::new(part.origin.x, part.origin.y),
                        part.size,
                    ),
                    // The gap is in the anchor, not in an offset, which the
                    // window server would not turn over when it flips the
                    // popup.
                    _ => match popovers.iter().find(|(path, _)| *path == owner) {
                        Some((_, edge)) => with_gap(place, *edge, POPOVER_GAP),
                        None => place,
                    },
                };
                Some(Declared { owner, serial, anchor, surface })
            })
            .collect()
    }

    /// The command that dismisses the popover of the element at `path`.
    pub(crate) fn popover_dismissal(&self, path: &[usize]) -> Option<Act> {
        let node = focus::node_at(self.root.as_ref()?, path)?;
        node.modifiers.popover.as_ref().map(|popover| popover.dismiss.clone())
    }

    /// Gives the focus where a dialog opens (section 20.3): the element
    /// the app marked `.initial_focus()`, else the first text field, else
    /// the default button, else the first stop. `layer` is the path of the
    /// dialog's surface layer.
    pub(crate) fn focus_dialog(&mut self, layer: &[usize]) {
        let Some(root) = self.root.as_ref() else { return };
        let Some(top) = focus::node_at(root, layer) else { return };
        let (mut marked, mut field, mut first) = (None, None, None);
        focus::walk(top, &mut layer.to_vec(), &mut |node, path| {
            let focus = focus::focusable(node);
            if focus == Focus::None {
                return;
            }
            first.get_or_insert_with(|| path.to_vec());
            if node.modifiers.initial_focus {
                marked.get_or_insert_with(|| path.to_vec());
            }
            let types = node.state.as_ref().is_some_and(|widget| widget.text_input().is_some());
            if focus == Focus::Stop && types {
                field.get_or_insert_with(|| path.to_vec());
            }
        });
        let frame: Vec<usize> = layer.iter().copied().chain([0]).collect();
        let default = focus::node_at(root, &frame)
            .and_then(|node| crate::dialog::default_of(&**node.state.as_ref()?))
            .map(|below| frame.iter().copied().chain(below).collect::<Vec<usize>>())
            .filter(|path| {
                focus::node_at(root, path).is_some_and(|node| focus::focusable(node) != Focus::None)
            });
        // A dialog with nothing to focus takes the focus from the window
        // all the same: what the person types is not the window's.
        self.set_focus(marked.or(field).or(default).or(first));
    }

    /// Has the root's children from `first` on be drawn on surfaces of
    /// their own, or none of them, and those before `modal` be kept from
    /// the focus by the modal dialog on that one.
    pub(crate) fn set_surfaces_from(&mut self, first: Option<usize>, modal: Option<usize>) {
        self.surfaces_from = first;
        self.modal = modal;
    }

    /// The paths of the widgets under `point` of the window, as
    /// [`WindowTree::hit`] finds them, in the root's child `within` alone
    /// when it names one, else in the window without its surfaces.
    pub(super) fn hit_within(&self, point: Point, within: Option<usize>) -> Vec<Vec<usize>> {
        let mut found = Vec::new();
        let Some(root) = &self.root else { return found };
        let Some(first) = within.or(self.surfaces_from) else {
            hit::hit(&self.env, root, point, &mut Vec::new(), &mut found);
            return found;
        };
        // The root is the host's stack, which is neither moved nor
        // clipped, so its children are asked as `hit` asks them.
        for (index, child) in root.children.iter().enumerate().rev() {
            let asked = match within {
                Some(layer) => index == layer,
                None => index < first,
            };
            if !asked || !child.laid.placed {
                continue;
            }
            let mut path = vec![index];
            if hit::hit(&self.env, child, point, &mut path, &mut found) {
                found.push(Vec::new());
                return found;
            }
        }
        if within.is_none() && root.place.contains(point) {
            found.push(Vec::new());
        }
        found
    }

    /// The paths of the widgets under `point` of the surface drawn from
    /// the root's child `layer`, in the window's logical pixels.
    pub(crate) fn hit_layer(&self, layer: usize, point: Point) -> Vec<Vec<usize>> {
        self.hit_within(point, Some(layer))
    }

    /// Where the widget at `path` is in the window, in logical pixels.
    pub(crate) fn place_of(&self, path: &[usize]) -> Option<Rect> {
        window_place(self.root.as_ref()?, path)
    }

    /// Paints the widget at `path` and what it holds into a scene of its
    /// own whose corner is the widget's: a surface's content, all of it.
    pub(crate) fn paint_surface(&self, path: &[usize]) -> Option<Scene> {
        let root = self.root.as_ref()?;
        let node = focus::node_at(root, path)?;
        let place = window_place(root, path)?;
        let mut scene = Scene::new(self.env.device_scale());
        let mut painter = Painter::new(&mut scene, Rect::new(Point::default(), place.size));
        let ring = self
            .focus()
            .filter(|focused| self.ring_shown() && focused.starts_with(path))
            .and_then(|focused| focus::node_at(root, focused))
            .map(|node| node.serial);
        // The surface draws every row of its lists itself: its scene has
        // no layers for the render thread to compose.
        let walk = paint::PaintWalk {
            env: &self.env,
            ring,
            layers: None,
            elements: None,
            over: None,
            motion: &self.motion,
            over_frame: 0.0,
            repeats: false,
        };
        let to_corner = Transform::translate(Vector::new(-place.origin.x, -place.origin.y));
        // A surface's layer fades the whole surface as it opens.
        let layer = path.first().and_then(|first| root.children.get(*first));
        let faded = layer.and_then(|layer| motion::opacity(layer, self.motion.now));
        painter.transform(to_corner, |painter| match faded {
            Some(opacity) => painter.opacity(opacity as f32, |painter| {
                paint::paint_node(&walk, node, painter, Inherited::root(&self.env));
            }),
            None => paint::paint_node(&walk, node, painter, Inherited::root(&self.env)),
        });
        Some(scene)
    }
}

/// How far a popover is from its element, in logical pixels.
const POPOVER_GAP: f64 = 2.0;

/// The surface of an open `.popover(..)`: its content in a bubble, placed
/// on the side its element prefers. The host makes it again from each new
/// view, before the window tree has that view.
pub(crate) fn popover_surface(popover: &Popover) -> Surface {
    let ground = Ground::Panel { toward: popover.arrow.then(|| facing(popover.placement)) };
    let edge = popover.placement;
    // The content stays as the method built it while its pointer does, so
    // the surface is laid out again only when the method gave another.
    let version = Rc::as_ptr(&popover.content) as usize as u64
        ^ (u64::from(popover.arrow) << 63)
        ^ ((edge as u64) << 56);
    Surface {
        content: bubble(ground, Rc::clone(&popover.content)),
        version,
        kind: SurfaceKind::Popup {
            anchor: None,
            anchor_edge: edge,
            gravity: edge,
            offset: (0.0, 0.0),
            grab: true,
            pointer: true,
        },
    }
}
