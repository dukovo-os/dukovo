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

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use dukui_render::geometry::{Point, Rect, Transform, Vector};
use dukui_render::scene::Scene;

use super::env::{Direction, Inherited};
use super::paint::PaintWalk;
use super::{WindowTree, focus, hit, motion, paint, window_place};
use crate::access;
use crate::cx::picture::Recorded;
use crate::element::Act;
use crate::keymap::Keymap;
use crate::popover::{Ground, Popover, bubble, facing, with_gap};
use crate::reconcile::Retained;
use crate::render::Painter;
use crate::style::Scheme;
use crate::text::Text;
use crate::widget::{AccessCx, Edge, Focus, Surface, SurfaceKind};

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
        // A window shows one teaching tip, the first in the view.
        let mut hinted = false;
        self.each_wanting(&mut |node, path| {
            if let Some(surface) = node.state.as_ref().and_then(|widget| widget.surface()) {
                found.push((path.to_vec(), node.serial, surface));
            }
            if let Some(popover) = &node.modifiers.popover
                && !(popover.hint.is_some() && std::mem::replace(&mut hinted, true))
            {
                let gap = if popover.grab { POPOVER_GAP } else { NOTE_GAP };
                popovers.push((path.to_vec(), popover.placement, gap));
                let surface = popover_surface(popover, node.laid.direction);
                found.push((path.to_vec(), node.serial, surface));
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
                    _ => match popovers.iter().find(|(path, ..)| *path == owner) {
                        Some((_, edge, gap)) => with_gap(place, *edge, *gap),
                        None => place,
                    },
                };
                Some(Declared { owner, serial, anchor, surface })
            })
            .collect()
    }

    /// What the screen reader is told as the teaching tip of the element
    /// at `path` appears, if it has one.
    pub(crate) fn hint_announcement(&self, path: &[usize]) -> Option<Text> {
        let node = focus::node_at(self.root.as_ref()?, path)?;
        let (title, words) = node.modifiers.popover.as_ref()?.hint.as_ref()?;
        let mut written = access::Node::default();
        if let Some(widget) = &node.state {
            let cx = AccessCx { bounds: node.content, keymap: Keymap::default(), menu: false };
            widget.accessibility(&cx, &mut written);
        }
        if let Some(name) = &node.modifiers.accessible_name {
            written.set_name(name.clone());
        }
        let said = match written.words(&self.env) {
            Some(name) => Text::message("dukui-tip-said").arg("name", name),
            None => Text::message("dukui-tip-said-unnamed"),
        };
        Some(said.arg("title", title.clone()).arg("words", words.clone()))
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
        let (mut field, mut first) = (None, None);
        focus::walk(top, &mut layer.to_vec(), &mut |node, path| {
            let focus = focus::focusable(node);
            if focus == Focus::None {
                return;
            }
            first.get_or_insert_with(|| path.to_vec());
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
        let marked = self.marked_within(layer);
        self.set_focus(marked.or(field).or(default).or(first));
    }

    /// Gives the focus where a menu or a popover opens, whose layer is at
    /// `layer`: the element marked `.initial_focus()`, else the first stop.
    pub(crate) fn focus_popup(&mut self, layer: &[usize]) {
        match self.marked_within(layer) {
            Some(marked) => self.set_focus(Some(marked)),
            None => self.focus_within(layer),
        };
    }

    /// Has the root's children from `first` on be drawn on surfaces of
    /// their own, or none of them, and those before `modal` be kept from
    /// the focus by the modal dialog on that one.
    pub(crate) fn set_surfaces_from(&mut self, first: Option<usize>, modal: Option<usize>) {
        self.surfaces_from = first;
        self.modal = modal;
    }

    /// Has Tab go through each of the root's children `beside`, which are
    /// surfaces that leave the keyboard alone, after the widget each is
    /// about, by its serial.
    pub(crate) fn set_beside(&mut self, beside: Vec<(usize, u64)>) {
        self.beside = beside;
    }

    /// The paths of the widgets under `point` that a turn of the wheel there
    /// is for, of the surface `layer` or of the window without its surfaces:
    /// what is only to be looked at scrolls too.
    pub(crate) fn hit_to_scroll(&self, layer: Option<usize>, point: Point) -> Vec<Vec<usize>> {
        self.hit_within(point, layer)
    }

    /// `chain`, the deepest first, without what is in an element that is only
    /// to be looked at.
    pub(super) fn out_of_still(&self, mut chain: Vec<Vec<usize>>) -> Vec<Vec<usize>> {
        let is_still = |path: &Vec<usize>| self.node(path).is_some_and(|n| n.modifiers.still);
        if let Some(outermost) = chain.iter().rposition(is_still) {
            chain.drain(..outermost);
        }
        chain
    }

    /// Whether the element at `path` is in one that is only to be looked at.
    pub(crate) fn is_in_still(&self, path: &[usize]) -> bool {
        (0..path.len()).any(|depth| self.node(&path[..depth]).is_some_and(|n| n.modifiers.still))
    }

    /// The paths of the widgets under `point` of the window, as
    /// [`WindowTree::hit`] finds them, in the root's child `within` alone
    /// when it names one, else in the window without its surfaces.
    pub(super) fn hit_within(&self, point: Point, within: Option<usize>) -> Vec<Vec<usize>> {
        if within.is_none()
            && let Some(raised) = self.hit_raised(point)
        {
            return raised;
        }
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
        self.out_of_still(self.hit_within(point, Some(layer)))
    }

    /// Where the widget at `path` is in the window, in logical pixels.
    pub(crate) fn place_of(&self, path: &[usize]) -> Option<Rect> {
        window_place(self.root.as_ref()?, path)
    }

    /// Paints the widget at `path` and what it holds into a scene of its
    /// own, whose corner is that of `place`: a surface's content, all of it,
    /// with the room its shadow falls in.
    pub(crate) fn paint_surface(&self, path: &[usize], place: Rect) -> Option<Scene> {
        let root = self.root.as_ref()?;
        let ring = self
            .focus()
            .filter(|focused| self.ring_shown() && focused.starts_with(path))
            .and_then(|focused| focus::node_at(root, focused))
            .map(|node| node.serial);
        // A surface's layer fades the whole surface as it opens.
        let layer = path.first().and_then(|first| root.children.get(*first));
        let around = self.region_around(path)?;
        let faded = layer.and_then(|layer| motion::opacity(layer, self.motion.now));
        self.paint_alone(path, place, |walk, node, painter| {
            let walk = PaintWalk { ring, ..*walk };
            match faded {
                Some(opacity) => painter.opacity(opacity as f32, |painter| {
                    paint::paint_node(&walk, node, painter, around);
                }),
                None => paint::paint_node(&walk, node, painter, around),
            }
        })
    }

    /// Records what the widget at `path` and what it holds draw, for a
    /// picture of it: in its region's scheme and with no focus ring. None
    /// when it does not show or takes no room.
    pub(crate) fn record(&self, path: &[usize]) -> Option<Recorded> {
        let root = self.root.as_ref()?;
        // One that does not show has no place in the window.
        window_place(root, path)?;
        let node = focus::node_at(root, path)?;
        let around = self.region_around(path)?;
        let scene = self.paint_alone(path, node.place, |walk, node, painter| {
            paint::paint_node(walk, node, painter, around);
        })?;
        let scale = self.env.device_scale();
        let size =
            (paint::side(node.place.width() * scale), paint::side(node.place.height() * scale));
        (size.0 > 0 && size.1 > 0).then_some(Recorded { scene, size })
    }

    /// What the widget at `path` inherits from the regions around it.
    fn region_around(&self, path: &[usize]) -> Option<Inherited<'_>> {
        match path.split_last() {
            Some((_, above)) => self.region_in(above),
            None => Some(Inherited::root(&self.env)),
        }
    }

    /// What the content of the widget at `path` inherits, from the widget's
    /// own region too.
    pub(super) fn region_in(&self, path: &[usize]) -> Option<Inherited<'_>> {
        let mut node = self.root.as_ref()?;
        let mut inside = Inherited::root(&self.env).inside(&self.env, &node.modifiers);
        for &index in path {
            node = node.children.get(index)?;
            inside = inside.inside(&self.env, &node.modifiers);
        }
        Some(inside)
    }

    /// The scheme that the widget at `path` is drawn in, which a popup it
    /// shows is drawn in too.
    pub(crate) fn scheme_at(&self, path: &[usize]) -> Scheme {
        self.region_in(path).map_or(self.env.scheme, |inside| inside.scheme)
    }

    /// Has `draw` paint the widget at `path`, which is at `place`, into a
    /// scene of its own whose corner is the widget's.
    fn paint_alone(
        &self,
        path: &[usize],
        place: Rect,
        draw: impl FnOnce(&PaintWalk<'_>, &Retained, &mut Painter<'_>),
    ) -> Option<Scene> {
        let node = focus::node_at(self.root.as_ref()?, path)?;
        let mut scene = Scene::new(self.env.device_scale());
        let mut painter = Painter::new(&mut scene, Rect::new(Point::default(), place.size));
        // It draws every row of its lists itself: its scene has no layers for
        // the render thread to compose.
        let walk = PaintWalk {
            env: &self.env,
            ring: None,
            layers: None,
            elements: None,
            raised: None,
            over: None,
            motion: &self.motion,
            over_frame: 0.0,
            stamps: None,
        };
        let to_corner = Transform::translate(Vector::new(-place.origin.x, -place.origin.y));
        painter.transform(to_corner, |painter| draw(&walk, node, painter));
        Some(scene)
    }
}

/// How far a popover is from its element, in logical pixels.
const POPOVER_GAP: f64 = 2.0;

/// The same for one that leaves the keyboard alone, clear of the ring
/// around its element, and how far inside the element's start it begins.
const NOTE_GAP: f64 = 6.0;
const NOTE_INSET: f64 = 6.0;

/// The surface of an open `.popover(..)` of an element that reads in
/// `direction`: its content in a bubble, placed on the side its element
/// prefers. The host makes it again from each new view, before the window
/// tree has that view.
pub(crate) fn popover_surface(popover: &Popover, direction: Direction) -> Surface {
    let edge = popover.placement;
    let toward = popover.arrow.then(|| facing(edge));
    let ground = match popover.at {
        Some(_) => Ground::Sheet,
        None => Ground::Panel { toward, edge: popover.edge, hint: popover.hint.is_some() },
    };
    let (anchor_edge, gravity, offset) = match (popover.grab, edge, direction) {
        // The title stands at the window's left in every language.
        _ if popover.at.is_some() => (Edge::BottomLeft, Edge::BottomRight, (0.0, 0.0)),
        (false, Edge::Bottom, Direction::LeftToRight) => {
            (Edge::BottomLeft, Edge::BottomRight, (NOTE_INSET, 0.0))
        }
        (false, Edge::Bottom, Direction::RightToLeft) => {
            (Edge::BottomRight, Edge::BottomLeft, (-NOTE_INSET, 0.0))
        }
        _ => (edge, edge, (0.0, 0.0)),
    };
    // The content stays as the method built it while its pointer does, so
    // the surface is laid out again only when the method gave another.
    let mut version = DefaultHasher::new();
    let shown = (popover.arrow, popover.edge, popover.grab, anchor_edge as u8);
    (Rc::as_ptr(&popover.content), shown).hash(&mut version);
    Surface {
        content: bubble(ground, Rc::clone(&popover.content)),
        version: version.finish(),
        kind: SurfaceKind::Popup {
            anchor: popover.at,
            anchor_edge,
            gravity,
            offset,
            grab: popover.grab,
            pointer: true,
        },
    }
}
