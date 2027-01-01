// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Painting the window's tree into a scene: each node's widget, inside what
//! its modifiers draw around it.
//!
//! A node is drawn moved by its transform and at its opacity; its shadow
//! and its ground are under it, its content is cut to its clip, and its
//! border is over it, each following the clip's outline. A marker from the
//! person's data is a bar along its start edge, inside the clip. A node that
//! does not fit its place is clipped to it, and a debug build draws a
//! hatched edge on it, so the overflow is seen in development.
//!
//! A node that moves at the window's top level is drawn at rest into a
//! layer of its own, which the render thread moves (section 19.3). Only a
//! node nothing above it moves, fades, turns or cuts is lifted, as a layer
//! is drawn over the window's scene with none of that; a node inside a
//! lifted one is drawn in its layer. A layer is drawn over all of the
//! window's scene, so a node that content painted after it covers where
//! it moves is not lifted ([`Lifting::covered`]): it is painted flat, in
//! its place among the window's content.
//!
//! A node that is drawn above all else ([`MotionBook::raises`]) is passed by
//! and noted, and drawn once all others are (`hand.rs`).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::Arc;

use dukui_platform::{Scheme, WindowColor};
use dukui_render::color::Color;
use dukui_render::geometry::{Line, Path, Point, Rect, Size, Vector};
use dukui_render::painter::Shadow;
use dukui_render::scene::Scene;
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::{Resolved, Token, Value};

use super::drawings::Stamps;
use super::env::{Direction, Env, Inherited};
use super::motion::{self, MotionBook};
use super::pass::overflow;
use crate::controls::look::{data_color, item_ground};
use crate::reconcile::Retained;
use crate::render::{ElementLayer, Lift, Painter, ScrollLayer};
use crate::style::{Corner, Elevation, Ground, Outline};
use crate::widget::PaintCx;

/// The width of the debug build's hatched edge, and the distance between
/// its stripes.
const HATCH: f64 = 6.0;

/// How wide a marker's bar is, in logical pixels.
pub(crate) const MARKER: f64 = 3.0;

/// What one paint of the window reads.
pub(crate) struct PaintWalk<'e> {
    pub(crate) env: &'e Env,
    /// The serial of the node the focus ring is drawn around, while it
    /// shows.
    pub(crate) ring: Option<u64>,
    /// Where lists and scrolls put the layers they draw their content
    /// into, when the window's draw so (section 19.3) and nothing above
    /// moves, fades or turns them.
    pub(crate) layers: Option<&'e Scrolls>,
    /// Where moving elements are lifted into layers of their own, when
    /// the window's draw so and nothing above moves, fades, turns or cuts
    /// them.
    pub(crate) elements: Option<&'e Lifting>,
    /// Where the walk notes the nodes drawn above all else, which it passes
    /// by. None where something above moves, fades or turns them, or
    /// scrolls: there they stay among their neighbors.
    pub(crate) raised: Option<&'e RefCell<HashSet<u64>>>,
    /// The window's layers for a list or a scroll that draws into one, so
    /// that what it draws over its rows goes over that ([`PaintCx::paint_over`]).
    pub(crate) over: Option<&'e Scrolls>,
    /// What moving elements show at the time the window is drawn for,
    /// and the elements leaving.
    pub(crate) motion: &'e MotionBook,
    /// How far down the window lies over its own frame, in logical pixels.
    pub(crate) over_frame: f64,
    /// What was drawn so far that others draw alike, where an item in which
    /// nothing changed may also draw again what it drew before
    /// ([`super::drawings`]).
    pub(crate) stamps: Option<&'e Stamps>,
}

impl PaintWalk<'_> {
    /// How many layers were made so far, of each kind.
    pub(super) fn layers_made(&self) -> [usize; 4] {
        let scrolls = self.layers.or(self.over);
        [
            scrolls.map_or(0, Scrolls::count),
            self.elements.map_or(0, |elements| elements.layers.borrow().len()),
            scrolls.map_or(0, |scrolls| scrolls.over_rows.borrow().len()),
            self.raised.map_or(0, |raised| raised.borrow().len()),
        ]
    }

    /// Counts `place` as drawn, for the elements lifted before it.
    pub(super) fn passed(&self, place: Rect) {
        if let Some(elements) = self.elements {
            elements.drawn(place);
        }
    }
}

/// The layers one paint's lists and scrolls draw into, which the render
/// thread draws over all of the window's scene, and which of the views
/// content painted after them covers.
#[derive(Default)]
pub(crate) struct Scrolls {
    layers: RefCell<Vec<ScrollLayer>>,
    /// What lists draw over their rows, each over the layers before it.
    over_rows: RefCell<Vec<ElementLayer>>,
    /// Each list and scroll that takes a layer, with where its view is in
    /// the window and whether something is drawn over it.
    views: RefCell<Vec<(u64, Rect, bool)>>,
    /// Those the last paint found covered, which draw into the window's
    /// scene.
    flat: HashSet<u64>,
    /// How much the elements inside the one being painted drew.
    inside: Cell<usize>,
}

impl Scrolls {
    /// Those of a paint in which `flat` draw into the window's scene.
    pub(crate) fn new(flat: HashSet<u64>) -> Scrolls {
        Scrolls { flat, ..Scrolls::default() }
    }

    /// Counts the scroll `serial`, whose view is `view`, as one that takes
    /// a layer. Returns whether it draws into the window's scene for now,
    /// as something is drawn over it.
    pub(crate) fn flat(&self, serial: u64, view: Rect) -> bool {
        // What only meets the view, to a pixel, does not cover it: a line
        // between two panes may be drawn over the last part of one.
        self.views.borrow_mut().push((serial, view.inset(1.0), false));
        self.flat.contains(&serial)
    }

    /// Adds the layer of a list or a scroll.
    pub(crate) fn push(&self, layer: ScrollLayer) {
        self.layers.borrow_mut().push(layer);
    }

    /// Adds what `draw` draws within `area` of the window, at `scale`, over
    /// the layers there are. `serial` keys it.
    pub(crate) fn push_over(
        &self,
        scale: f64,
        (serial, area): (u64, Rect),
        draw: impl FnOnce(&mut Painter<'_>),
    ) {
        let layer = still_layer(scale, serial, self.count(), area, draw);
        self.over_rows.borrow_mut().push(layer);
    }

    /// How many layers there are so far.
    fn count(&self) -> usize {
        self.layers.borrow().len()
    }

    /// Paints an element at `place` in the window with `paint`, and counts
    /// it as drawn over the views before it, where it drew anything itself:
    /// a stack or a spacer over a list hides none of it, nor does the grip
    /// of a split, which is wider than its line.
    fn over(&self, place: Rect, painter: &mut Painter<'_>, paint: impl FnOnce(&mut Painter<'_>)) {
        let before = self.views.borrow().len();
        let start = painter.drawn();
        let beside = self.inside.replace(0);
        paint(painter);
        let all = painter.drawn() - start;
        let itself = all > self.inside.replace(beside + all);
        if !itself || before == 0 {
            return;
        }
        let Some(place) = place.intersect(&painter.extent_from(start)) else { return };
        for (_, view, covered) in self.views.borrow_mut().iter_mut().take(before) {
            *covered |= place.intersect(view).is_some();
        }
    }

    /// The lists and scrolls something is drawn over.
    pub(crate) fn covered(&self) -> HashSet<u64> {
        let views = self.views.borrow();
        views.iter().filter(|(_, _, covered)| *covered).map(|(serial, _, _)| *serial).collect()
    }

    /// The layers, and what is drawn over them, both in paint order.
    pub(crate) fn into_layers(self) -> (Vec<ScrollLayer>, Vec<ElementLayer>) {
        (self.layers.into_inner(), self.over_rows.into_inner())
    }
}

/// The elements one paint lifts into layers of their own, and where the
/// window's content painted after the first of them is.
#[derive(Default)]
pub(crate) struct Lifting {
    /// Each layer, with where its element is drawn as it moves, and how
    /// many places of `later` were drawn before it.
    layers: RefCell<Vec<(ElementLayer, Rect, usize)>>,
    /// Where content is drawn after a layer was lifted, in the window.
    later: RefCell<Vec<Rect>>,
}

impl Lifting {
    /// Counts `place` in the window as drawn, while a layer before it
    /// would be drawn over it.
    fn drawn(&self, place: Rect) {
        if !self.layers.borrow().is_empty() {
            self.later.borrow_mut().push(place);
        }
    }

    /// The serials of the elements that content painted after them covers
    /// where they move: lifted, they would be drawn over it.
    pub(crate) fn covered(&self) -> Vec<u64> {
        let later = self.later.borrow();
        let layers = self.layers.borrow();
        layers
            .iter()
            .filter(|(_, swept, from)| {
                later[*from..].iter().any(|place| place.intersect(swept).is_some())
            })
            .map(|(layer, _, _)| layer.serial)
            .collect()
    }

    /// The layers, in paint order.
    pub(crate) fn into_layers(self) -> Vec<ElementLayer> {
        self.layers.into_inner().into_iter().map(|(layer, _, _)| layer).collect()
    }
}

/// The focus ring's width and its gap from the element's edge, in logical
/// pixels, as the design spec draws it (`outline: 2px; outline-offset:
/// 2px`).
const RING: f64 = 2.0;
const RING_GAP: f64 = 2.0;

/// A token's color as the painter takes it.
pub(crate) fn color(color: dukui_tokens::Color) -> Color {
    Color::rgb8(color.red, color.green, color.blue).with_alpha(f32::from(color.alpha) / 255.0)
}

/// The color token `name` of `tokens`. Every color token of the spec has
/// a value in a resolved table; a name this crate got wrong draws nothing.
pub(crate) fn color_named(tokens: &Resolved, name: &str) -> Color {
    let found = tokens.color_named(name);
    debug_assert!(found.is_some(), "{name} is no color token");
    found.map_or(Color::rgb8(0, 0, 0).with_alpha(0.0), color)
}

/// The clip of `node`: its own, or its place when it does not fit it or
/// while a size motion lays it out smaller than its content, which would
/// otherwise be drawn over what the motion pushes.
pub(crate) fn clip_of(node: &Retained) -> Option<Outline> {
    let sizing = node.motion.as_deref().is_some_and(motion::NodeMotion::has_size_motion);
    node.modifiers.clip.or((sizing || overflow(node).is_some()).then_some(Outline::Rect))
}

/// Paints `node`, which sits in a region that gives it `around`: moved
/// and faded as its motion has it at the walk's time, while one runs, or
/// lifted into a layer of its own.
pub(crate) fn paint_node(
    walk: &PaintWalk<'_>,
    node: &Retained,
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
) {
    // A surface of its own is no part of the window's scene: it covers
    // nothing there, and its fade is drawn on it, not in a layer here.
    if node.state.as_ref().is_some_and(|widget| widget.apart()) {
        return;
    }
    if let Some(raised) = walk.raised
        && walk.motion.raises(node)
    {
        raised.borrow_mut().insert(node.serial);
        return;
    }
    if lift(walk, node, around) {
        return;
    }
    walk.passed(node.place);
    let transform = motion::transform(node, walk.motion);
    // A layer has a place in the window and all of its opacity.
    let changed = transform.is_some()
        || motion::opacity(node, walk.motion.now).is_some()
        || node.turn.is_some();
    let flat = changed || clip_of(node).is_some();
    let below = PaintWalk {
        layers: walk.layers.filter(|_| !changed),
        elements: walk.elements.filter(|_| !flat),
        raised: walk.raised.filter(|_| !changed),
        ..*walk
    };
    let paint = |painter: &mut Painter<'_>| match transform {
        Some(transform) => {
            painter.transform(transform, |painter| at_opacity(&below, node, painter, around));
        }
        None => at_opacity(&below, node, painter, around),
    };
    let Some(layers) = walk.layers else {
        return super::apart::told(walk.env, node, painter, paint);
    };
    let place = node.place;
    let place = transform.map_or(place, |moved| super::access::bounds(moved, place));
    layers.over(place, painter, paint);
}

/// Records `node`, which moves at the window's top level, at rest into a
/// layer of its own, as far out as its shadow and focus ring reach, if
/// the walk lifts it. Returns whether it did.
fn lift(walk: &PaintWalk<'_>, node: &Retained, around: Inherited<'_>) -> bool {
    let (Some(layers), Some(elements)) = (walk.layers, walk.elements) else { return false };
    let Some(motion) = node.motion.as_deref().filter(|_| walk.motion.lifts_node(node)) else {
        return false;
    };
    let layer = layer_of(walk, (node, motion), around, layers.count());
    // Where it is drawn now and where it comes to rest, between which its
    // layer moves; what it draws past its place is left out, as two rows
    // that meet would otherwise always cover each other.
    let place = node.place;
    let now = motion::transform(node, walk.motion)
        .map_or(place, |transform| super::access::bounds(transform, place));
    let rest = node.transform.map_or(place, |transform| super::access::bounds(transform, place));
    let from = elements.later.borrow().len();
    elements.layers.borrow_mut().push((layer, now.union(&rest), from));
    true
}

/// The layer of `node`, which moves as `motion` has it, over the first
/// `after` scroll layers: it at rest, as far out as its shadow and its focus
/// ring reach.
pub(super) fn layer_of(
    walk: &PaintWalk<'_>,
    (node, motion): (&Retained, &motion::NodeMotion),
    around: Inherited<'_>,
    after: usize,
) -> ElementLayer {
    let scale = walk.env.device_scale();
    let tokens = around.inside(walk.env, &node.modifiers).tokens;
    let outer = node.place.outset(reach(elevation_of(node, walk.motion), tokens));
    // The corner on a whole device pixel, so the layer's pixels land as
    // the window's would.
    let corner = ((outer.left() * scale).floor(), (outer.top() * scale).floor());
    let origin = Point::new(corner.0 / scale, corner.1 / scale);
    let area = Size::new(outer.right() - origin.x, outer.bottom() - origin.y);
    let size = (side(area.width * scale), side(area.height * scale));
    // Nothing in it changed since the last paint, at the same place: the
    // render thread keeps the layer's pixels.
    let kept = walk
        .motion
        .layer_scenes
        .get(&node.serial)
        .filter(|kept| !node.dirty.paint && kept.corner == corner && kept.size == size);
    let scene = match kept {
        Some(kept) => Arc::clone(&kept.scene),
        None => {
            let mut scene = Scene::new(scale);
            let mut layer = Painter::new(&mut scene, Rect::new(Point::default(), area));
            let inside =
                PaintWalk { layers: None, elements: None, raised: None, over: None, ..*walk };
            let to_corner =
                dukui_render::geometry::Transform::translate(Vector::new(-origin.x, -origin.y));
            layer.transform(to_corner, |layer| framed(&inside, node, layer, around));
            Arc::new(scene)
        }
    };
    let anchor = node
        .modifiers
        .anchor_point
        .map_or(node.place.center(), |point| node.place.origin + Vector::new(point.x, point.y));
    ElementLayer {
        serial: node.serial,
        after,
        scene,
        corner,
        size,
        anchor: ((anchor.x - origin.x) * scale, (anchor.y - origin.y) * scale),
        lifts: motion::layer_values(motion, walk.motion, corner, scale),
        held: walk.motion.in_hand(node).is_some(),
        delay: motion.waits(walk.motion.now),
    }
}

/// Set in the serial of a layer that no moving element was lifted into, as
/// the window's own overlay's and those over a list's rows.
pub(crate) const OVER: u64 = 1 << 63;

/// A layer that stays where it is, over the first `after` scroll layers:
/// what `draw` draws within `area` of the window.
pub(crate) fn still_layer(
    scale: f64,
    serial: u64,
    after: usize,
    area: Rect,
    draw: impl FnOnce(&mut Painter<'_>),
) -> ElementLayer {
    // The corner on a whole device pixel, as a lifted element's is.
    let corner = ((area.left() * scale).floor(), (area.top() * scale).floor());
    let origin = Point::new(corner.0 / scale, corner.1 / scale);
    let size = Size::new(area.right() - origin.x, area.bottom() - origin.y);
    let mut scene = Scene::new(scale);
    let mut layer = Painter::new(&mut scene, Rect::new(Point::default(), size));
    let to_corner = dukui_render::geometry::Transform::translate(Vector::new(-origin.x, -origin.y));
    layer.transform(to_corner, draw);
    let still = |rest| Lift { rest, moving: None };
    ElementLayer {
        serial: serial | OVER,
        after,
        scene: Arc::new(scene),
        corner,
        size: (side(size.width * scale), side(size.height * scale)),
        anchor: (0.0, 0.0),
        lifts: [still(corner.0), still(corner.1), still(1.0), still(1.0), still(0.0)],
        held: false,
        delay: 0,
    }
}

/// How high `node` is over its ground: as its `.shadow(..)` says, or
/// floating while it is above all else.
fn elevation_of(node: &Retained, motion: &MotionBook) -> Option<Elevation> {
    node.modifiers.shadow.or_else(|| motion.raises(node).then_some(Elevation::Floating))
}

/// How far beyond its place a node draws that is `elevation` high, in
/// logical pixels: its focus ring, and its shadow's blur, spread and offset.
pub(super) fn reach(elevation: Option<Elevation>, tokens: &Resolved) -> f64 {
    let ring = RING_GAP + RING;
    let Some(token) = elevation.and_then(Elevation::token) else { return ring };
    let Some(Value::Shadow(layers)) = tokens.get(token) else { return ring };
    layers
        .iter()
        .map(|layer| {
            let moved = f64::from(layer.across.abs().max(layer.down.abs()));
            2.0 * f64::from(layer.blur) + f64::from(layer.spread).max(0.0) + moved
        })
        .fold(ring, f64::max)
}

/// `length` device pixels as a layer's side, whole and within a `u16`.
pub(super) fn side(length: f64) -> u16 {
    // A float's cast saturates, so a side past the renderer's limit is the
    // limit.
    length.ceil().max(0.0) as u16
}

/// Paints `node`, which left the view, at its last place as its leaving
/// motion has it, cut to the height it has left while it shrinks.
fn paint_leaving(
    walk: &PaintWalk<'_>,
    node: &Retained,
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
) {
    if lift(walk, node, around) {
        return;
    }
    match motion::leaving_clip(node, walk.motion.now) {
        Some(clip) => painter.clip(&clip, |painter| paint_node(walk, node, painter, around)),
        None => paint_node(walk, node, painter, around),
    }
}

fn at_opacity(
    walk: &PaintWalk<'_>,
    node: &Retained,
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
) {
    match motion::opacity(node, walk.motion.now) {
        Some(opacity) => {
            painter.opacity(opacity as f32, |painter| framed(walk, node, painter, around));
        }
        None => framed(walk, node, painter, around),
    }
}

/// Draws the shadow, the ground, the clipped content, the border and the overflow's
/// hatch of `node`.
fn framed(walk: &PaintWalk<'_>, node: &Retained, painter: &mut Painter<'_>, around: Inherited<'_>) {
    let modifiers = &node.modifiers;
    let inside = around.inside(walk.env, modifiers);
    if !node.has_cast.take() {
        shadow_of(node, elevation_of(node, walk.motion), painter, inside);
    }
    if modifiers.glass {
        draw_glass(walk, painter, node.place, inside);
    }
    if let Some(ground) = modifiers.ground {
        draw_ground(painter, ground, node, inside);
    }
    let content = |painter: &mut Painter<'_>| {
        match node.turn {
            Some(turn) => painter.transform(turn, |painter| widget(walk, node, painter, inside)),
            None => widget(walk, node, painter, inside),
        }
        if let Some(marker) = modifiers.marker {
            draw_marker(painter, node, marker.in_scheme(inside.tokens), inside.tokens);
        }
        // A child leaving is drawn over the children that stay.
        for leaving in walk.motion.leaving_from(node.serial) {
            paint_leaving(walk, leaving, painter, inside);
        }
    };
    match clip_of(node) {
        Some(clip) => painter.clip(&clip.path(node.place, inside.tokens), content),
        None => content(painter),
    }
    if let Some(border) = modifiers.border {
        let (token, width) = border.line();
        if let Some(elements) = walk.elements {
            edges(elements, node.place, width);
        }
        let inset =
            modifiers.clip.unwrap_or_default().path(node.place.inset(width / 2.0), inside.tokens);
        painter.stroke(&inset, color_named(inside.tokens, token), &StrokeStyle::new(width));
    }
    if walk.ring == Some(node.serial) && !modifiers.own_ring {
        // The ring follows the element's outline, grown by its gap and half
        // its width, so its inner edge stands RING_GAP off the element. What
        // has no outline has the ring of a button.
        let ring = node.place.outset(RING_GAP + RING / 2.0);
        if let Some(elements) = walk.elements {
            edges(elements, node.place.outset(RING_GAP + RING), RING_GAP + RING);
        }
        let outline = modifiers.clip.or(modifiers.ring);
        let outline = outline.unwrap_or(Outline::Rounded(Corner::Button));
        let path = outline.path(ring, inside.tokens);
        painter.stroke(&path, color_named(inside.tokens, "focus"), &StrokeStyle::new(RING));
    }
    if cfg!(debug_assertions)
        && let Some(wanted) = overflow(node)
    {
        hatch(painter, node, wanted);
    }
}

/// Counts the edges of `place`, `width` wide, as drawn after the content
/// inside it: a border or a ring, which a layer lifted from that content
/// would cover only where it crosses them.
fn edges(elements: &Lifting, place: Rect, width: f64) {
    let (left, top, right, bottom) = (place.left(), place.top(), place.right(), place.bottom());
    for edge in [
        Rect::new(Point::new(left, top), Size::new(place.width(), width)),
        Rect::new(Point::new(left, bottom - width), Size::new(place.width(), width)),
        Rect::new(Point::new(left, top), Size::new(width, place.height())),
        Rect::new(Point::new(right - width, top), Size::new(width, place.height())),
    ] {
        elements.drawn(edge);
    }
}

fn widget(walk: &PaintWalk<'_>, node: &Retained, painter: &mut Painter<'_>, inside: Inherited<'_>) {
    let Some(widget) = &node.state else { return };
    let mut cx = PaintCx {
        walk,
        children: &node.children,
        stash: &node.stash,
        bounds: node.content.snapped(walk.env.device_scale()),
        edges: node.place,
        inherited: inside,
        ringed: walk.ring == Some(node.serial),
        serial: node.serial,
    };
    #[cfg(feature = "testing")]
    painter.drawn_by(node.serial, |painter| widget.paint(&mut cx, painter));
    #[cfg(not(feature = "testing"))]
    widget.paint(&mut cx, painter);
}

/// How much of the window color's intensity the ground of `.extend_glass()`
/// takes in the light theme, whose frames are paler.
const GLASS_LIGHT: f32 = 0.7;

/// Fills `place` with the pane's color, tinted with the window color as
/// the frame over it is, so that the two are one. It has no tint in high
/// contrast and when the person reduces transparency. Where the window
/// server draws the frame under it, the frame is its ground.
fn draw_glass(walk: &PaintWalk<'_>, painter: &mut Painter<'_>, place: Rect, inside: Inherited<'_>) {
    if place.top() < walk.over_frame {
        return;
    }
    let pane = color_named(inside.tokens, Token::Pane.name()).with_alpha(1.0);
    let WindowColor { rgb: [red, green, blue], intensity } = walk.env.window_color;
    let share = f32::from(intensity) / 100.0;
    let share = match inside.scheme {
        _ if walk.env.reduce_transparency => 0.0,
        Scheme::Dark => share,
        Scheme::Light => share * GLASS_LIGHT,
        Scheme::HighContrast => 0.0,
    };
    painter.fill(&place, Color::mix(pane, Color::rgb8(red, green, blue), share));
}

/// Draws `node`'s marker, in `color` lightened or darkened as far as 3:1
/// with the ground needs, as a bar along the edge its lines start from.
fn draw_marker(painter: &mut Painter<'_>, node: &Retained, color: Color, tokens: &Resolved) {
    let place = node.place;
    let left = match node.laid.direction {
        Direction::LeftToRight => place.left(),
        Direction::RightToLeft => place.right() - MARKER,
    };
    let bar = Rect::new(Point::new(left, place.top()), Size::new(MARKER, place.height()));
    let ground = color_named(tokens, Token::Background.name());
    painter.fill(&bar, data_color(color, ground));
}

/// Draws the `ground` of `node`, in the outline it is clipped to.
fn draw_ground(painter: &mut Painter<'_>, ground: Ground, node: &Retained, inside: Inherited<'_>) {
    let outline = node.modifiers.clip.unwrap_or(ground.outline());
    let shape = |inset: f64| outline.path(node.place.inset(inset), inside.tokens);
    match ground {
        Ground::Pane => painter.fill(&shape(0.0), color(inside.tokens.color(Token::Pane))),
        Ground::Chosen => item_ground(painter, inside, &node.place, true, shape),
    }
}

/// Draws the shadow of `node`, which [`paint_node`] then leaves out: called
/// for every one of the nodes that stand side by side before any of them is
/// painted, it keeps the shadow of each off the faces of the others. One that
/// moves, turns or fades takes its shadow with it, as does a surface of its
/// own.
pub(crate) fn cast_shadow(
    walk: &PaintWalk<'_>,
    node: &Retained,
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
) {
    let elevation = node.modifiers.shadow;
    if elevation.is_none() || !node.laid.placed || node.has_cast.get() {
        return;
    }
    let changed = node.turn.is_some()
        || node.state.as_ref().is_some_and(|widget| widget.apart())
        || motion::transform(node, walk.motion).is_some()
        || motion::opacity(node, walk.motion.now).is_some()
        || walk.motion.raises(node)
        || walk.motion.lifts_node(node);
    if !changed {
        shadow_of(node, elevation, painter, around.inside(walk.env, &node.modifiers));
        node.has_cast.set(true);
    }
}

fn shadow_of(
    node: &Retained,
    elevation: Option<Elevation>,
    painter: &mut Painter<'_>,
    inside: Inherited<'_>,
) {
    let Some(token) = elevation.and_then(Elevation::token) else { return };
    let shape = |spread: f64| {
        let outline = node.modifiers.clip.unwrap_or_default();
        outline.path(node.place.outset(spread), inside.tokens)
    };
    draw_shadow(painter, shape, inside.tokens.get(token));
}

/// Draws each layer of the shadow token's value under an element whose
/// outline, grown by a layer's spread, `shape` gives.
pub(super) fn draw_shadow(
    painter: &mut Painter<'_>,
    shape: impl Fn(f64) -> Path,
    value: Option<&Value>,
) {
    let Some(Value::Shadow(layers)) = value else { return };
    for layer in layers {
        let shape = shape(f64::from(layer.spread));
        let offset = Vector::new(f64::from(layer.across), f64::from(layer.down));
        painter.shadow(&shape, &Shadow::new(offset, f64::from(layer.blur), color(layer.color)));
    }
}

/// Stripes along the end edges where `node`, which wanted `wanted`, does
/// not fit its place.
fn hatch(painter: &mut Painter<'_>, node: &Retained, wanted: Size) {
    let place = node.place;
    let has = node.laid.relative.size;
    let mut bands = Vec::new();
    if wanted.width > has.width {
        let left = match node.laid.direction {
            Direction::LeftToRight => place.right() - HATCH,
            Direction::RightToLeft => place.left(),
        };
        bands.push(Rect::new(Point::new(left, place.top()), Size::new(HATCH, place.height())));
    }
    if wanted.height > has.height {
        let top = place.bottom() - HATCH;
        bands.push(Rect::new(Point::new(place.left(), top), Size::new(place.width(), HATCH)));
    }
    let stripe = Color::rgb8(0xE0, 0x30, 0x30);
    for band in bands {
        painter.clip(&band, |painter| {
            let reach = band.width() + band.height();
            let mut along = -reach;
            while along < reach {
                let from = Point::new(band.left() + along, band.bottom());
                let to = Point::new(band.left() + along + band.height(), band.top());
                painter.stroke(&Line::new(from, to), stripe, &StrokeStyle::new(1.5));
                along += HATCH;
            }
        });
    }
}
