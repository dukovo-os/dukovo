// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One layout pass (section 11.2 of the design): constraints down, sizes
//! up, places from the parent.
//!
//! [`lay_out`] applies a node's own modifiers around its widget's layout:
//! its lengths, smallest and largest sizes and aspect ratio narrow the
//! room, its padding and quarter turns change the room the widget sees,
//! and the widget's answer is cut to the room. A widget that wants more
//! than the room is clipped, and a debug build hatches its edge and logs it
//! once, naming it.
//!
//! [`measure`] keeps each child's sizes for the pass, so a parent asking
//! again with the same constraints costs nothing, and a subtree that did
//! not change and is asked under last pass's constraints is not laid out
//! at all. A child asked under a third set of constraints in one layout of
//! its parent is a bug, which fails a debug build: measuring again and
//! again is what makes nested layouts slow. A parent that is itself laid
//! out twice in a pass asks again, and each of its layouts is held to the
//! rule alone.
//!
//! [`settle`] runs once the root is laid out: it turns the places each
//! parent gave (from its start corner, unsnapped) into places in the
//! window, mirrored in right-to-left regions and snapped to device pixels,
//! and works out each node's transform.

use std::f64::consts::FRAC_PI_2;
use std::rc::Rc;

use dukui_render::geometry::{self, Point, Rect, Size, Vector};

use super::env::{Direction, Env, Inherited};
use super::motion::MotionBook;
use crate::layout::{Align, Sides};
use crate::log;
use crate::modifiers::Modifiers;
use crate::reconcile::Retained;
use crate::widget::{Constraints, LayoutCx, Length};

/// How far a size may be from its place and still fit it, and pass it
/// before that counts as an overflow: the rounding of sums of lengths.
const SLACK: f64 = 1e-6;

/// One pass over a window's tree.
pub(crate) struct Pass<'e> {
    pub(crate) env: &'e Env,
    pub(crate) number: u64,
    /// What the window's elements last showed, and its motion's time.
    pub(crate) motion: &'e MotionBook,
}

/// What a node answered under a set of constraints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Measure {
    /// Its size, which meets the constraints.
    pub(crate) size: Size,
    /// The size it wanted: larger than `size` when it could not fit.
    pub(crate) wanted: Size,
}

impl Laid {
    /// The constraints it was measured under in the pass that last laid it
    /// out, with its answers.
    #[cfg(feature = "testing")]
    pub(crate) fn measured(&self) -> impl Iterator<Item = (Constraints, Measure)> + '_ {
        self.measured.iter().copied()
    }
}

/// What the layout passes left on a node.
#[derive(Debug, Default)]
pub(crate) struct Laid {
    /// The pass `measured` belongs to.
    pass: u64,
    /// The sizes asked of it in that pass, by constraints.
    measured: Vec<(Constraints, Measure)>,
    /// The constraints its parent's running layout asked it under.
    asked: Vec<Constraints>,
    /// The size the last measure in pass `pass` gave it, which a custom
    /// widget's `place_child` places it at.
    latest: Option<Size>,
    /// The constraints its subtree is arranged for, and its answer.
    pub(crate) arranged: Option<(Constraints, Measure)>,
    /// The size its widget chose, before a quarter turn.
    pub(crate) content: Size,
    /// Its padding on each side.
    pub(crate) padding: Sides,
    /// Which way its content runs.
    pub(crate) direction: Direction,
    /// Where its parent placed it, from the parent's start corner.
    pub(crate) relative: Rect,
    /// How far a scroll that holds it as its content moved it: `relative`
    /// is moved by it, and the motion book follows the place before it, as
    /// a scroll follows the person and has no animation of its own.
    pub(crate) scrolled: Vector,
    /// Whether its parent placed it in the last layout.
    pub(crate) placed: bool,
    /// Whether its children's places mirror.
    pub(crate) mirrors: bool,
    /// How many children it had when it was laid out.
    pub(crate) children: usize,
    /// Whether a debug build has logged it overflowing.
    pub(crate) overflow_logged: bool,
    /// Whether `settle` has placed it in the window.
    pub(crate) settled: bool,
}

/// Child `node`'s answer under `room`, laying it out only when this pass
/// has not asked it that yet and its arrangement is not already for it.
pub(crate) fn measure(
    pass: &Pass<'_>,
    node: &mut Retained,
    room: Constraints,
    around: Inherited<'_>,
) -> Measure {
    if node.laid.pass != pass.number {
        node.laid.pass = pass.number;
        node.laid.measured.clear();
        node.laid.asked.clear();
        node.laid.latest = None;
    }
    if !node.laid.asked.contains(&room) {
        if node.laid.asked.len() == 2 {
            log::bug(format_args!(
                "{} was asked its size under a third set of constraints in one layout of its \
                 parent ({room:?}); a layout may measure a child under two at most",
                node.name
            ));
        }
        node.laid.asked.push(room);
    }
    if let Some((_, measure)) = node.laid.measured.iter().find(|(asked, _)| *asked == room) {
        node.laid.latest = Some(measure.size);
        return *measure;
    }
    let measure = match node.laid.arranged {
        Some((arranged, measure)) if arranged == room && !node.dirty.layout => measure,
        Some(_) | None => lay_out(pass, node, room, around),
    };
    node.laid.measured.push((room, measure));
    node.laid.latest = Some(measure.size);
    measure
}

/// Has `node` lay itself out again also for the room it was asked for before
/// in this pass, as what it places its children by changed in between.
pub(crate) fn lay_out_anew(node: &mut Retained) {
    node.laid.measured.clear();
    node.dirty.layout = true;
    node.dirty.paint = true;
}

/// The size the last measure of `node` in `pass` gave it, if it was
/// measured in that pass.
#[cfg_attr(
    not(feature = "unstable-widget-api"),
    expect(dead_code, reason = "a custom widget's `place_child` is its one caller")
)]
pub(crate) fn last_measured(pass: &Pass<'_>, node: &Retained) -> Option<Size> {
    node.laid.latest.filter(|_| node.laid.pass == pass.number)
}

/// Places child `node` at `origin` at `size`, laying it out again for the
/// constraints that gave `size` when its arrangement is for others. A
/// size smaller than one the child chose keeps that arrangement and clips
/// the child to `size`, which is how a line clips a child from its end
/// without measuring it a third time.
pub(crate) fn place(
    pass: &Pass<'_>,
    node: &mut Retained,
    origin: Point,
    size: Size,
    around: Inherited<'_>,
) {
    if node.laid.pass != pass.number {
        measure(pass, node, Constraints::tight(size), around);
    }
    let is_as_measured = |measure: &Measure| {
        (measure.size.width - size.width).abs() < SLACK
            && (measure.size.height - size.height).abs() < SLACK
    };
    if !node.laid.arranged.is_some_and(|(_, measure)| is_as_measured(&measure)) {
        let measured = &node.laid.measured;
        // What the child chose in an earlier layout of its parent is no
        // answer to this one's room: a scroll lays its content out again in
        // less of it once its bar shows.
        let is_chosen_now = |(room, measure): &&(Constraints, Measure)| {
            node.laid.asked.contains(room)
                && measure.size.width >= size.width
                && measure.size.height >= size.height
        };
        let asked = measured
            .iter()
            .find(|(_, measure)| is_as_measured(measure))
            .or_else(|| measured.iter().rev().find(is_chosen_now));
        let room = match asked {
            Some((room, _)) => *room,
            None => {
                let room = Constraints::tight(size);
                measure(pass, node, room, around);
                room
            }
        };
        if node.laid.arranged.map(|(arranged, _)| arranged) != Some(room) {
            lay_out(pass, node, room, around);
        }
    }
    node.laid.relative = Rect::new(origin, size);
    node.laid.scrolled = Vector::default();
    node.laid.placed = true;
}

/// Lays `node` out under `room`: its modifiers around its widget. While
/// a size motion runs on it, it is laid out again at the size the motion
/// has, within `room`, and answers that.
pub(crate) fn lay_out(
    pass: &Pass<'_>,
    node: &mut Retained,
    room: Constraints,
    around: Inherited<'_>,
) -> Measure {
    let first = node.laid.arranged.is_none();
    let natural = lay_out_once(pass, node, room, around);
    let sized = pass.motion.sized(node, (room, natural.size), first, pass.env.device_scale());
    if sized == natural.size {
        return natural;
    }
    let shown = room.fit(sized);
    lay_out_once(pass, node, Constraints::tight(shown), around);
    let measure = Measure { size: shown, wanted: shown };
    node.laid.arranged = Some((room, measure));
    measure
}

/// Lays `node` out under `room` once, at the size its widget chooses.
fn lay_out_once(
    pass: &Pass<'_>,
    node: &mut Retained,
    room: Constraints,
    around: Inherited<'_>,
) -> Measure {
    measure!(crate::measure::laid_out());
    let modifiers = Rc::clone(&node.modifiers);
    let inside = around.inside(pass.env, &modifiers);
    let outer = outer_room(&modifiers, room);
    let padding = modifiers.padding.map_or_default(|inset| inset.px(inside.tokens));
    let turned = modifiers.turns() % 2 == 1;
    let pads = padding.both();
    let mut inner = outer.deflate(pads.width, pads.height);
    if turned {
        inner = inner.swapped();
    }
    for child in &mut node.children {
        child.laid.placed = false;
        child.laid.asked.clear();
    }
    let Retained { state, children, laid, serial, .. } = node;
    let widget = state.as_mut().expect("the window tree builds every node before laying it out");
    let mut cx = LayoutCx {
        pass,
        serial: *serial,
        children,
        inherited: inside,
        modifiers: &modifiers,
        mirrors: inside.direction == Direction::RightToLeft,
    };
    let content = widget.layout(&mut cx, inner);
    laid.mirrors = cx.mirrors;
    laid.content = content;
    laid.padding = padding;
    laid.direction = inside.direction;
    laid.children = node.children.len();
    let turned_content = if turned { Size::new(content.height, content.width) } else { content };
    let wanted = Size::new(turned_content.width + pads.width, turned_content.height + pads.height);
    let measure = Measure { size: outer.fit(wanted), wanted };
    node.laid.arranged = Some((room, measure));
    node.dirty.layout = false;
    node.drawing.forget();
    measure
}

/// The room a node with `modifiers` has inside `room`: its length, its
/// smallest and largest sizes and its aspect ratio, within what the parent
/// allows, which always wins.
fn outer_room(modifiers: &Modifiers, room: Constraints) -> Constraints {
    let (min_width, max_width) = axis_room(
        modifiers.width,
        modifiers.min_width,
        modifiers.max_width,
        room.min.width,
        room.max.width,
    );
    let (min_height, max_height) = axis_room(
        modifiers.height,
        modifiers.min_height,
        modifiers.max_height,
        room.min.height,
        room.max.height,
    );
    let outer = Constraints {
        min: Size::new(min_width, min_height),
        max: Size::new(max_width, max_height),
    };
    match modifiers.aspect_ratio {
        Some(ratio) if ratio > 0.0 && ratio.is_finite() => Constraints::tight(shaped(outer, ratio)),
        Some(_) | None => outer,
    }
}

/// One axis of [`outer_room`]: the smallest and the largest length.
fn axis_room(
    length: Length,
    least: Option<f64>,
    most: Option<f64>,
    min: f64,
    max: f64,
) -> (f64, f64) {
    let (mut low, mut high) = match length {
        Length::Fixed(px) => {
            let px = px.max(min).min(max);
            (px, px)
        }
        // Filling a room with no end would be infinite: such a length
        // shrinks to its content, as it does in a scroll.
        Length::Fill | Length::Share(_) if max.is_finite() => (max, max),
        Length::Fill | Length::Share(_) | Length::Shrink => (min, max),
    };
    if let Some(least) = least {
        low = low.max(least).min(high);
    }
    if let Some(most) = most {
        high = high.min(most).max(low);
    }
    (low, high)
}

/// The largest size of width over height `ratio` within `room`, or, when
/// the room has no end, the smallest that meets its smallest size.
fn shaped(room: Constraints, ratio: f64) -> Size {
    let mut width = room.max.width.min(room.max.height * ratio);
    if width.is_infinite() {
        width = room.min.width.max(room.min.height * ratio);
    }
    room.fit(Size::new(width, width / ratio))
}

/// Where `node`'s first line of text sits, from its outer top, as it was
/// last laid out.
pub(crate) fn baseline(node: &Retained) -> Option<f64> {
    if node.modifiers.turns() != 0 {
        return None;
    }
    let widget = node.state.as_ref()?;
    Some(widget.baseline()? + node.laid.padding.top)
}

/// Gives `node` and the nodes below it their places in the window: `outer`
/// is where its parent placed it, unsnapped, `within` the top-left corner
/// of its parent's content, and `around` the direction it sits in. Each
/// place is snapped to device pixels at `scale`, edge by edge, so two
/// places that meet in layout meet on the screen. `book` follows the
/// changes of the nodes that move.
pub(crate) fn settle(
    book: &mut MotionBook,
    node: &mut Retained,
    (outer, within): (Rect, Point),
    scale: f64,
    around: Direction,
) {
    let modifiers = Rc::clone(&node.modifiers);
    node.place = outer.snapped(scale);
    node.content = content_place(node, outer, around);
    let turns = modifiers.turns();
    node.turn = (turns != 0).then(|| about(outer.center(), f64::from(turns) * FRAC_PI_2));
    node.transform = modifiers.moves().then(|| {
        let anchor = modifiers
            .anchor_point
            .map_or(outer.center(), |point| outer.origin + Vector::new(point.x, point.y));
        modifiers.combined().about(anchor)
    });
    let first = !std::mem::replace(&mut node.laid.settled, true);
    let relative = Point::new(outer.origin.x - within.x, outer.origin.y - within.y);
    book.settled(node, relative, scale, first);
    let mirrors = node.laid.mirrors;
    let direction = node.laid.direction;
    let content = node.content;
    let origin = content.origin;
    for child in node.children.iter_mut().filter(|child| child.laid.placed) {
        let window = child_place(child, content, mirrors);
        let scrolled = child.laid.scrolled;
        let unscrolled = Vector::new(if mirrors { -scrolled.x } else { scrolled.x }, scrolled.y);
        settle(book, child, (window, origin - unscrolled), scale, direction);
    }
    if let Some(interval) = modifiers.stagger {
        book.stagger(node, interval);
    }
}

/// Where the widget of `node`, which is at `outer`, lays out and draws:
/// inside its padding, before its quarter turns, along `around`.
fn content_place(node: &Retained, outer: Rect, around: Direction) -> Rect {
    let padded = node.laid.padding.inside(outer, around);
    let area = if node.modifiers.turns() % 2 == 1 {
        let size = Size::new(padded.height(), padded.width());
        let center = padded.center();
        Rect::new(center - Vector::new(size.width / 2.0, size.height / 2.0), size)
    } else {
        padded
    };
    let content = node.laid.content;
    let align = node.modifiers.align_self.unwrap_or(Align::Start);
    let along = align.offset(area.width(), content.width);
    let x = match around {
        Direction::LeftToRight => area.left() + along,
        Direction::RightToLeft => area.right() - along - content.width,
    };
    let y = area.top() + align.offset(area.height(), content.height);
    Rect::new(Point::new(x, y), content)
}

/// Where `child` is, in a parent whose widget draws in `content` and has
/// its children mirrored if `mirrors`.
fn child_place(child: &Retained, content: Rect, mirrors: bool) -> Rect {
    let relative = child.laid.relative;
    let x = if mirrors {
        content.width() - relative.origin.x - relative.width()
    } else {
        relative.origin.x
    };
    Rect::new(content.origin + Vector::new(x, relative.origin.y), relative.size)
}

/// Where the first element within `node` that `wanted` names will be, with
/// `node` at `outer`, once [`settle`] places it: for a parent that lays one
/// child out by what is inside another it has placed.
pub(crate) fn place_within(
    node: &Retained,
    outer: Rect,
    around: Direction,
    wanted: &impl Fn(&Modifiers) -> bool,
) -> Option<Rect> {
    if wanted(&node.modifiers) {
        return Some(outer);
    }
    let content = content_place(node, outer, around);
    let mut children = node.children.iter().filter(|child| child.laid.placed);
    children.find_map(|child| {
        let place = child_place(child, content, node.laid.mirrors);
        place_within(child, place, node.laid.direction, wanted)
    })
}

/// A turn by `angle` radians about `center`.
fn about(center: Point, angle: f64) -> geometry::Transform {
    let to_center = Vector::new(center.x, center.y);
    geometry::Transform::translate(-to_center)
        .then(&geometry::Transform::rotate(angle))
        .then(&geometry::Transform::translate(to_center))
}

/// The size `node` wanted, when it does not fit its place: it wanted
/// more than its room allowed, or its parent placed it smaller than it
/// chose.
pub(crate) fn overflow(node: &Retained) -> Option<Size> {
    let (_, measure) = node.laid.arranged?;
    let wanted = Size::new(
        measure.wanted.width.max(measure.size.width),
        measure.wanted.height.max(measure.size.height),
    );
    let has = node.laid.relative.size;
    (wanted.width > has.width + SLACK || wanted.height > has.height + SLACK).then_some(wanted)
}

/// Logs, once in a debug build, each of `node` and the nodes below it that
/// does not fit its place, so an overflow found at 200 percent text is found
/// in development.
pub(crate) fn note_overflows(node: &mut Retained) {
    if !cfg!(debug_assertions) {
        return;
    }
    note_overflow(node);
    for child in node.children.iter_mut().filter(|child| child.laid.placed) {
        note_overflows(child);
    }
}

fn note_overflow(node: &mut Retained) {
    let Some(wanted) = overflow(node) else { return };
    if node.laid.overflow_logged {
        return;
    }
    node.laid.overflow_logged = true;
    let has = node.laid.relative.size;
    let made = node.made.place().map_or_default(|made| format!(", made at {made},"));
    log::debug(format_args!(
        "{}{made} needs {:.1} by {:.1} px and has {:.1} by {:.1}; it is clipped",
        node.name, wanted.width, wanted.height, has.width, has.height
    ));
}
