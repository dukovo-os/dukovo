// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's book of element motion (section 19 of the design): what
//! each element with `.animate(..)` or `.transition(..)` last showed, and
//! the motions that take it to what the next view shows.
//!
//! A node's size is followed in `pass::lay_out`, where its widget answers
//! a natural size: while a size motion runs the node is laid out again at
//! the sampled size, so what comes after it is pushed at each frame. Its
//! place among its parent's content, opacity, offset, scale and rotation
//! are followed in `pass::settle`, where they are final; the place is
//! compared within the parent, so a child of a moving parent does not move
//! twice. Each change starts from what is shown at the book's time, at the
//! speed it moves there, so a change part-way through never jumps.
//!
//! A node that leaves the view with a transition is out of the tree at
//! once (no hit, no reader node, no focus); the book keeps it with its
//! parent's serial, and the paint walk draws it over its parent's content
//! until its motion ends. The window's first view, a hidden window and
//! `Motion::None` change at once, and so does every change while the
//! person reduces motion, but for a transition's fade, which takes
//! `Motion::Short`. When an element does not move as expected, compare
//! `Found::motion` in a test with the node's `.animate(..)` and the
//! window's reduce-motion setting.
//!
//! A node that moves at the window's top level, but for its size, is
//! lifted into a layer of its own while it moves (`paint.rs`,
//! [`layer_values`]):
//! the render thread moves the layer, and the window is not painted again
//! for it. It stays lifted until the render thread tells that every
//! motion of its layer arrived (`WindowTree::element_arrived`), when its
//! motions here end too and it is painted flat again. Inside a scroll's
//! content, a surface, or a `TestApp`, which samples motion on a clock of
//! its own, a node is painted flat at the book's time.
//!
//! A node with `.lifted(..)` in a window whose pan runs goes with the hand
//! ([`MotionBook::hand`]); once it is let go it flies to its place from
//! where the hand had it, at the hand's speed. A node that came from
//! another parent by its `.transition_id(..)` glides from where it was in
//! the window. Both are drawn above all else until they have arrived
//! (`hand.rs`).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use dukui_render::geometry::{self, Point, Rect, Size};
use dukui_render::motion::{Motion as RenderMotion, Moving};

use super::{WindowTree, mark_path, node_at_mut};
use crate::element::Act;
use crate::render::{ElementLayer, Lift};
use crate::widget::Dirty;

use crate::layout::{Constraints, Edge, Transform, Vector};
use crate::modifiers::Modifiers;
use crate::motion::{Effects, Motion};
use crate::reconcile::{Left, Retained};

use super::env::Direction;

/// The longest that the last of the motions of a `.stagger(..)` waits, so
/// that a long list keeps nobody waiting.
const STAGGER_MOST: Duration = Duration::from_millis(300);

/// The rooms whose natural sizes a node keeps, the most recent last: a
/// parent asks a child under two rooms at most in a pass, and places it
/// under a third.
const ROOMS: usize = 4;

/// How an element without an `.animate(..)` of its own flies home once the
/// hand lets it go: soon there, with a little give.
/// The response in seconds and the damping of its spring.
const HOME: (f64, f64) = (0.28, 0.82);

/// The most samples [`NodeMotion::arrival`] takes: with steps that double
/// from a refresh, they reach past a day.
#[cfg(feature = "testing")]
const ARRIVAL_STEPS: usize = 24;

/// A property of a node that the book moves, in the order
/// `Found::motion` reports them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Channel {
    /// Its place's left edge within its parent's content.
    X,
    /// Its place's top edge within its parent's content.
    Y,
    Width,
    Height,
    Opacity,
    OffsetX,
    OffsetY,
    Scale,
    /// Degrees clockwise.
    Rotation,
}

impl Channel {
    pub(crate) const ALL: [Channel; 9] = [
        Channel::X,
        Channel::Y,
        Channel::Width,
        Channel::Height,
        Channel::Opacity,
        Channel::OffsetX,
        Channel::OffsetY,
        Channel::Scale,
        Channel::Rotation,
    ];

    /// Whether it is laid out on the UI thread.
    fn is_size(self) -> bool {
        matches!(self, Channel::Width | Channel::Height)
    }

    /// Whether the node's layer carries it, which the render thread moves.
    fn layer_carries(self) -> bool {
        !self.is_size()
    }

    /// The distance within which it counts as arrived, for a node of
    /// `size` logical pixels in a window of `scale` device pixels a
    /// logical pixel, as the render thread's `Property::settle` counts: half
    /// a logical pixel of a length, 1/512 of an opacity, and of a scale or
    /// a turn what moves the node's far edge half a logical pixel.
    fn settle(self, size: Size, scale: f64) -> f64 {
        let half_device = 0.5 * scale.max(1.0);
        let half = half_device / scale.max(f64::MIN_POSITIVE);
        let far = (size.width.max(size.height) * scale).max(1.0);
        match self {
            Channel::Opacity => 1.0 / 512.0,
            Channel::Scale => half_device / far,
            Channel::Rotation => (half_device / far).to_degrees(),
            _ => half,
        }
    }
}

/// What one node last showed, and the motions running on it.
#[derive(Clone, Debug)]
pub(crate) struct NodeMotion {
    /// The value each channel last went to.
    shown: [f64; 9],
    moving: [Option<Moving>; 9],
    /// The motion that runs on each channel, which the node's layer is
    /// sent.
    by: [RenderMotion; 9],
    /// Whether `settle` has not seen the node yet: its place and its
    /// look are still to be read.
    fresh: bool,
    /// The natural size the node's widget last answered under each room,
    /// at most [`ROOMS`]: a parent may lay a child out under two rooms in
    /// one pass, so only an answer under the same room tells that the
    /// natural size changed.
    naturals: Vec<(Constraints, Size)>,
    /// Whether it goes with the hand.
    pub(super) in_hand: bool,
    /// Whether it is drawn above all else until its motions have arrived.
    pub(super) above: bool,
    /// Where it was in the window, until it is settled in the parent it came
    /// to by its `.transition_id(..)`.
    pub(crate) came_from: Option<Point>,
    /// Whether its last settle began a motion of it.
    begun: bool,
    /// Whether its `.on_settled(..)` is owed: it changed since the last one.
    owes: bool,
}

impl NodeMotion {
    /// A node first laid out at `size`.
    fn fresh(size: Size) -> NodeMotion {
        let mut shown = [0.0; 9];
        shown[Channel::Width as usize] = size.width;
        shown[Channel::Height as usize] = size.height;
        NodeMotion {
            shown,
            moving: [None; 9],
            by: [RenderMotion::None; 9],
            fresh: true,
            naturals: Vec::new(),
            in_hand: false,
            above: false,
            came_from: None,
            begun: false,
            owes: false,
        }
    }

    /// Keeps `size` as the natural size under `room`, and returns the one
    /// it had under that room before, if it was laid out under it.
    fn natural(&mut self, room: Constraints, size: Size) -> Option<Size> {
        let at = self.naturals.iter().position(|(asked, _)| *asked == room);
        let before = at.map(|at| self.naturals.remove(at).1);
        if self.naturals.len() == ROOMS {
            self.naturals.remove(0);
        }
        self.naturals.push((room, size));
        before
    }

    /// Starts each of its motions that has no start yet at `now`, the
    /// time of the first frame that draws it.
    pub(crate) fn start(&mut self, now: u64) {
        for moving in self.moving.iter_mut().flatten() {
            moving.start_at(now);
        }
    }

    /// The channel's value at `now`.
    pub(crate) fn sample(&self, channel: Channel, now: u64) -> f64 {
        let index = channel as usize;
        self.moving[index].map_or(self.shown[index], |moving| moving.sample(now).value)
    }

    /// The motion of `channel` that has not arrived by `now`, if one runs.
    pub(crate) fn running(&self, channel: Channel, now: u64) -> Option<&Moving> {
        self.moving[channel as usize].as_ref().filter(|moving| !moving.sample(now).settled)
    }

    /// Whether any motion of it has not arrived by `now`.
    pub(crate) fn runs(&self, now: u64) -> bool {
        Channel::ALL.iter().any(|channel| self.running(*channel, now).is_some())
    }

    /// A time by which every motion of it has arrived, from `now` on, in
    /// steps of `step` nanoseconds that double: none when none runs. A
    /// spring has no fixed end, so its arrival is found by sampling, at
    /// most `ARRIVAL_STEPS` times.
    #[cfg(feature = "testing")]
    pub(crate) fn arrival(&self, now: u64, step: u64) -> Option<u64> {
        // A motion not drawn yet starts with the next frame.
        let mut started = self.clone();
        started.start(now);
        let mut time = now;
        let mut step = step.max(1);
        for _ in 0..ARRIVAL_STEPS {
            if !started.runs(time) {
                return (time != now).then_some(time);
            }
            time = time.saturating_add(step);
            step = step.saturating_mul(2);
        }
        Some(time)
    }

    /// Whether a size motion of it has not arrived by `now`.
    fn sizing(&self, now: u64) -> bool {
        self.running(Channel::Width, now).is_some() || self.running(Channel::Height, now).is_some()
    }

    /// Whether it has a size motion, arrived or not: one that arrived since
    /// the last layout still needs the layout at its end size.
    pub(crate) fn has_size_motion(&self) -> bool {
        Channel::ALL
            .iter()
            .any(|channel| channel.is_size() && self.moving[*channel as usize].is_some())
    }

    /// Whether the render thread can move it at `now`: a motion of a
    /// channel its layer carries runs, and none of its size.
    pub(crate) fn liftable(&self, now: u64) -> bool {
        !self.sizing(now)
            && Channel::ALL
                .iter()
                .any(|channel| channel.layer_carries() && self.running(*channel, now).is_some())
    }

    /// Ends the motions its layer carried, which the render thread brought
    /// to their ends: it shows where they went.
    pub(crate) fn land(&mut self) {
        for channel in Channel::ALL.iter().filter(|channel| channel.layer_carries()) {
            self.moving[*channel as usize] = None;
        }
    }

    /// The value and the velocity of `channel` at `now`, and the motion
    /// that moves it, while one runs.
    fn sampled(&self, channel: Channel, now: u64) -> Option<(RenderMotion, f64, f64)> {
        let sample = self.running(channel, now)?.sample(now);
        Some((self.by[channel as usize], sample.value, sample.velocity))
    }

    /// Whether it was settled at least once, so that what it shows is known.
    pub(crate) fn is_known(&self) -> bool {
        !self.fresh
    }

    /// Whether its `.on_settled(..)` is due at `now`: it changed, and
    /// nothing of it moves any more. It is owed no longer.
    fn take_due(&mut self, now: u64) -> bool {
        let due = self.owes && !self.in_hand && !self.runs(now);
        self.owes &= !due;
        due
    }

    /// Its place moves on by `by` with the motion it is in: its parent is
    /// another, and what it shows stays where it is in the window.
    fn count_from(&mut self, by: Vector) {
        for (channel, by) in [(Channel::X, by.x), (Channel::Y, by.y)] {
            let index = channel as usize;
            self.shown[index] += by;
            self.moving[index] = self.moving[index].map(|moving| moving.shifted(by));
        }
    }

    /// It goes with the hand from here, and is where its view has it but for
    /// that: what moved it to its place moves it no longer.
    fn take_in_hand(&mut self) {
        for channel in [Channel::X, Channel::Y, Channel::OffsetX, Channel::OffsetY] {
            self.moving[channel as usize] = None;
        }
        (self.in_hand, self.owes) = (true, true);
    }

    /// The hand, which had it `by` from its place, let it go at `velocity`:
    /// it goes to its place with `motion`.
    fn let_go(&mut self, (by, velocity): (Vector, Vector), motion: RenderMotion, settle: f64) {
        self.in_hand = false;
        if motion == RenderMotion::None {
            return;
        }
        for (channel, by, velocity) in
            [(Channel::OffsetX, by.x, velocity.x), (Channel::OffsetY, by.y, velocity.y)]
        {
            let index = channel as usize;
            let rest = self.shown[index];
            if by != 0.0 || velocity != 0.0 {
                self.moving[index] = Some(Moving::new(motion, rest + by, velocity, rest, settle));
                self.by[index] = motion;
            }
        }
        self.begun = true;
    }

    /// Whether one of its motions began at a speed, as one does that was on
    /// its way elsewhere or was thrown: a wait would stop it in the air.
    fn flew(&self) -> bool {
        self.moving.iter().flatten().any(|moving| moving.not_started().sample(0).velocity != 0.0)
    }

    /// Has the motions that its last settle, at `now`, began wait `delay`
    /// nanoseconds more.
    fn wait(&mut self, now: u64, delay: u64) {
        for moving in self.moving.iter_mut().flatten() {
            if moving.start() == Some(now) {
                let mut later = moving.not_started().with_delay(delay);
                later.start_at(now);
                *moving = later;
            }
        }
    }

    /// How long after `now` its motions start: those that wait do so alike.
    pub(crate) fn waits(&self, now: u64) -> u64 {
        let starts = self.moving.iter().flatten().filter_map(Moving::start);
        starts.map(|start| start.saturating_sub(now)).max().unwrap_or(0)
    }

    /// Drops the motions that arrived by `now`.
    pub(crate) fn retire(&mut self, now: u64) {
        for moving in &mut self.moving {
            if moving.is_some_and(|moving| moving.sample(now).settled) {
                *moving = None;
            }
        }
    }

    /// Sends `channel` to `target` with `motion`, from what shows at `now`
    /// and as fast as it moves there, a motion that starts with the next
    /// frame. A change to what it already goes to does nothing; an instant
    /// one ends its motion, and so does a target where the channel already
    /// shows, at no speed. A value that is not a number, which an app's
    /// data may give, changes at once: no motion could arrive at it.
    fn change(
        &mut self,
        channel: Channel,
        target: f64,
        motion: RenderMotion,
        now: u64,
        settle: f64,
    ) {
        let index = channel as usize;
        if self.shown[index] == target {
            return;
        }
        let running = self.moving[index];
        let still_there = running.is_some_and(|running| {
            let sample = running.sample(now);
            (sample.value - target).abs() <= settle && sample.velocity.abs() <= settle
        });
        let instant = motion == RenderMotion::None || !target.is_finite() || still_there;
        self.moving[index] = match running {
            _ if instant => None,
            Some(running) => Some(running.retarget(now, motion, target)),
            None => Some(Moving::new(motion, self.shown[index], 0.0, target, settle)),
        };
        if !instant {
            self.by[index] = motion;
        }
        self.shown[index] = target;
    }

    /// Starts `channel` from `from` toward what it shows, with `motion`,
    /// a motion that starts with the next frame.
    fn arrive(&mut self, channel: Channel, from: f64, motion: RenderMotion, settle: f64) {
        let index = channel as usize;
        let target = self.shown[index];
        if from == target || motion == RenderMotion::None || !from.is_finite() {
            return;
        }
        self.moving[index] = Some(Moving::new(motion, from, 0.0, target, settle));
        self.by[index] = motion;
        (self.begun, self.owes) = (true, true);
    }

    /// The transform it is drawn with at `now`, about `anchor` in the
    /// window, with its place moved from `place` (where layout put it) to
    /// where the place motion has it, and by as much as the `hand` has it
    /// from there.
    pub(crate) fn transform(
        &self,
        now: u64,
        anchor: Point,
        hand: Vector,
    ) -> Option<geometry::Transform> {
        let value = |channel| self.sample(channel, now);
        let shown = |channel: Channel| self.shown[channel as usize];
        let offset = hand
            + Vector::new(
                value(Channel::OffsetX) + value(Channel::X) - shown(Channel::X),
                value(Channel::OffsetY) + value(Channel::Y) - shown(Channel::Y),
            );
        let transform =
            Transform { offset, scale: value(Channel::Scale), rotation: value(Channel::Rotation) };
        (!transform.is_identity()).then(|| transform.about(anchor))
    }
}

/// A node that left the view, drawn over its parent's content until its
/// motion ends.
pub(crate) struct Leaving {
    /// The serial of the node it was a child of.
    pub(crate) parent: u64,
    pub(crate) node: Retained,
}

/// What the window's motion reads: its clock, the person's setting and
/// whether it can be seen, and the nodes whose motions run.
#[derive(Default)]
pub(crate) struct MotionBook {
    /// The time the window is drawn for, in nanoseconds on the clock its
    /// motions start and are sampled on.
    pub(crate) now: u64,
    /// Whether the person reduces motion.
    pub(crate) reduce: bool,
    /// Whether the window cannot be seen: its changes show at once.
    pub(crate) hidden: bool,
    /// Whether the window has not been laid out yet: its first view
    /// shows at once.
    pub(crate) first_view: bool,
    /// Whether the next layout's changes show at once, as after another
    /// text size or direction, which moves everything.
    pub(crate) instant: bool,
    /// Whether a node that moves at the window's top level is lifted into
    /// a layer of its own, which the render thread moves.
    pub(crate) lifting: bool,
    /// The window's size at its last layout.
    pub(crate) window: Size,
    /// The serials of the nodes the last paint lifted into layers of
    /// their own, in the tree or leaving it.
    pub(crate) lifted: HashSet<u64>,
    /// The serials of the nodes in the tree whose motions run.
    pub(crate) running: Vec<u64>,
    /// The layers the last paint lifted nodes into, by serial: a node
    /// painted again with nothing in it changed keeps its layer's pixels.
    pub(crate) layer_scenes: HashMap<u64, ElementLayer>,
    /// The serials of the moving nodes that content painted after them
    /// covers where they move, which are painted flat until their motions
    /// end rather than lifted over that content.
    pub(crate) held_flat: HashSet<u64>,
    pub(crate) leaving: Vec<Leaving>,
    /// How far the pan that runs has moved, by which the elements in the
    /// hand are from their places.
    pub(crate) hand: Option<Vector>,
    /// How far the hand had moved and how fast it moved as it let go, until
    /// the next layout has sent what it held on its way.
    pub(crate) thrown: Option<(Vector, Vector)>,
    /// The serials of the nodes that arrived, whose `.on_settled(..)` is due.
    pub(crate) arrived: Vec<u64>,
}

impl MotionBook {
    /// A book for a window not yet laid out.
    pub(crate) fn new(reduce: bool) -> MotionBook {
        MotionBook { reduce, first_view: true, ..MotionBook::default() }
    }

    /// Whether nothing moves.
    pub(crate) fn idle(&self) -> bool {
        self.running.is_empty() && self.leaving.is_empty()
    }

    /// Whether changes show at once.
    fn at_once(&self) -> bool {
        self.hidden || self.first_view || self.instant
    }

    /// The motion a change of a node with `modifiers` takes.
    fn change_motion(&self, modifiers: &Modifiers) -> RenderMotion {
        match modifiers.motion {
            Some(motion) if !self.at_once() && !self.reduce => motion.render(),
            Some(_) | None => RenderMotion::None,
        }
    }

    /// The motion a transition of a node with `modifiers` takes: its
    /// `.animate(..)` motion, or `Motion::Medium`.
    fn transition_motion(&self, modifiers: &Modifiers) -> RenderMotion {
        if self.at_once() {
            return RenderMotion::None;
        }
        modifiers.motion.unwrap_or(Motion::Medium).render()
    }

    /// The motion that takes a node with `modifiers` from the hand to its
    /// place.
    fn home_motion(&self, modifiers: &Modifiers) -> RenderMotion {
        match modifiers.motion {
            _ if self.at_once() || self.reduce => RenderMotion::None,
            Some(motion) => motion.render(),
            None => RenderMotion::spring(HOME.0, HOME.1),
        }
    }

    /// How far from its place the hand has `node`.
    pub(crate) fn in_hand(&self, node: &Retained) -> Option<Vector> {
        self.hand.filter(|_| node.motion.as_deref().is_some_and(|motion| motion.in_hand))
    }

    /// Whether `node` is drawn above all else: it is `.lifted(..)`, or it was
    /// or came from another parent and is still on its way. One of more than
    /// twice the window's pixels is not, as [`MotionBook::lifts_node`] says.
    pub(crate) fn raises(&self, node: &Retained) -> bool {
        let above = node.modifiers.lifted || node.motion.as_deref().is_some_and(|it| it.above);
        above && !self.is_huge(node)
    }

    /// Whether `node` has more than twice the window's pixels.
    fn is_huge(&self, node: &Retained) -> bool {
        let area = |size: Size| size.width * size.height;
        area(node.place.size) > 2.0 * area(self.window)
    }

    /// The motion a transition takes for `channel`: with reduce motion,
    /// only a fade moves, over `Motion::Short`.
    fn effect_motion(&self, motion: RenderMotion, channel: Channel) -> RenderMotion {
        match (self.reduce, channel) {
            (_, _) if motion == RenderMotion::None => RenderMotion::None,
            (true, Channel::Opacity) => RenderMotion::Short,
            (true, _) => RenderMotion::None,
            (false, _) => motion,
        }
    }

    /// The size `node`, laid out under `room` at its natural `size`,
    /// answers: the sampled size while a size motion runs, after starting
    /// one when the natural size under the same room changed, or the
    /// arrival of a `Transition::Grow`. A room the node was not laid out
    /// under before, as after a resize or while a parent follows the
    /// sampled size, starts nothing, so two rooms in one pass never chase
    /// each other.
    pub(crate) fn sized(
        &self,
        node: &mut Retained,
        (room, size): (Constraints, Size),
        first: bool,
        scale: f64,
    ) -> Size {
        let modifiers = &node.modifiers;
        let grows = modifiers.transition.as_ref().is_some_and(|t| t.arriving().grow);
        if modifiers.motion.is_none() && !grows {
            return size;
        }
        let change = self.change_motion(modifiers);
        let arrival = self.effect_motion(self.transition_motion(modifiers), Channel::Height);
        let now = self.now;
        let motion = node.motion.get_or_insert_with(|| Box::new(NodeMotion::fresh(size)));
        let before = motion.natural(room, size);
        if first {
            if grows {
                let settle = Channel::Height.settle(size, scale);
                motion.arrive(Channel::Height, 0.0, arrival, settle);
            }
        } else if let Some(before) = before.filter(|before| *before != size) {
            for (channel, from, to) in [
                (Channel::Width, before.width, size.width),
                (Channel::Height, before.height, size.height),
            ] {
                // At rest, it showed what the room gave it last.
                if motion.moving[channel as usize].is_none() {
                    motion.shown[channel as usize] = from;
                }
                motion.change(channel, to, change, now, channel.settle(size, scale));
            }
        }
        motion.start(now);
        if !motion.sizing(now) {
            return size;
        }
        Size::new(motion.sample(Channel::Width, now), motion.sample(Channel::Height, now))
    }

    /// Follows `node`, settled `relative` to its parent's content, in a
    /// window of `scale`: starts the motions its changes take, or its
    /// arrival when it is settled for the `first` time, and counts it
    /// among the running.
    pub(crate) fn settled(
        &mut self,
        node: &mut Retained,
        relative: Point,
        scale: f64,
        first: bool,
    ) {
        let modifiers = std::rc::Rc::clone(&node.modifiers);
        let still_moves = |motion: &NodeMotion| motion.above || motion.came_from.is_some();
        if !modifiers.is_followed() && !node.motion.as_deref().is_some_and(still_moves) {
            node.motion = None;
            return;
        }
        let size = node.place.size;
        let values = look(&modifiers, relative);
        let motion = node.motion.get_or_insert_with(|| Box::new(NodeMotion::fresh(size)));
        let now = self.now;
        let in_hand = modifiers.lifted && self.hand.is_some();
        motion.begun = false;
        if motion.fresh {
            motion.fresh = false;
            for (channel, value) in &values {
                motion.shown[*channel as usize] = *value;
            }
            if let Some(transition) = modifiers.transition.as_ref().filter(|_| first) {
                let arrival = self.transition_motion(&modifiers);
                let direction = node.laid.direction;
                for (channel, from) in
                    effect_values(transition.arriving(), &values, size, direction)
                {
                    let motion_of = self.effect_motion(arrival, channel);
                    motion.arrive(channel, from, motion_of, channel.settle(size, scale));
                }
            }
        } else {
            let mut change = self.change_motion(&modifiers);
            let scales = (motion.shown[Channel::Scale as usize], modifiers.combined().scale);
            if modifiers.leaps && !is_leap(scales) {
                change = RenderMotion::None;
            }
            if let Some(from) = motion.came_from.take() {
                let shown = |channel: Channel| motion.shown[channel as usize];
                let was = Point::new(shown(Channel::X), shown(Channel::Y));
                motion.count_from((relative - was) + (from - node.place.origin));
                motion.above = true;
                change = self.effect_motion(self.transition_motion(&modifiers), Channel::X);
            }
            if motion.in_hand && !in_hand {
                change = self.home_motion(&modifiers);
            }
            for (channel, value) in values {
                // A window that takes another size moves what is in it, which
                // is no motion of the app's.
                let changes = motion.shown[channel as usize] != value;
                motion.owes |= changes && !self.instant;
                motion.begun |= changes;
                motion.change(channel, value, change, now, channel.settle(size, scale));
            }
        }
        if in_hand {
            motion.take_in_hand();
        } else if motion.in_hand {
            let settle = Channel::OffsetX.settle(size, scale);
            let thrown = self.thrown.or(self.hand.map(|by| (by, Vector::default())));
            motion.let_go(thrown.unwrap_or_default(), self.home_motion(&modifiers), settle);
        }
        motion.start(now);
        let runs = motion.runs(now);
        // Its layer may be on its way still when its motions here are over.
        let flies = runs || self.lifted.contains(&node.serial);
        motion.above = modifiers.lifted || (motion.above && flies);
        if runs {
            self.running.push(node.serial);
        }
        if !flies && motion.take_due(now) {
            self.arrived.push(node.serial);
        }
    }

    /// Has the motions that this layout began within `node` start one after
    /// another, in the order of the view, `interval` apart, or closer where
    /// they are so many that the last would wait longer than
    /// [`STAGGER_MOST`]. What was in the air goes on at once.
    pub(crate) fn stagger(&self, node: &mut Retained, interval: Duration) {
        fn begun<'n>(node: &'n mut Retained, now: u64, into: &mut Vec<&'n mut NodeMotion>) {
            if let Some(motion) = node.motion.as_deref_mut()
                && motion.begun
                && motion.runs(now)
                && !motion.flew()
            {
                into.push(motion);
            }
            node.children.iter_mut().for_each(|child| begun(child, now, into));
        }
        let mut moved = Vec::new();
        node.children.iter_mut().for_each(|child| begun(child, self.now, &mut moved));
        let after_first = u32::try_from(moved.len()).unwrap_or(u32::MAX).saturating_sub(1).max(1);
        let apart = interval.min(STAGGER_MOST / after_first);
        let apart = u64::try_from(apart.as_nanos()).unwrap_or(u64::MAX);
        for (motion, delay) in moved.into_iter().zip((0..).map(|nth: u64| nth * apart)) {
            motion.wait(self.now, delay);
        }
    }

    /// Takes `left`, the nodes a view no longer has, to leave with their
    /// transitions; those that would not move are dropped at once, and so
    /// are those whose leaving changes nothing, such as a menu that closes
    /// at once part-way through its fade in. A leaving motion starts with
    /// the first paint that draws it ([`MotionBook::start_leaving`]): a
    /// view is made at a time of its own, which may be long after the
    /// book's.
    pub(crate) fn leave(&mut self, left: Vec<Left>, scale: f64) {
        for Left { parent, mut node } in left {
            let Some(transition) = node.modifiers.transition else { continue };
            let Some(motion) = node.motion.as_deref_mut() else { continue };
            if motion.fresh {
                continue;
            }
            let arrival = self.transition_motion(&node.modifiers);
            let now = self.now;
            let size = node.place.size;
            let values: Vec<(Channel, f64)> = Channel::ALL
                .iter()
                .map(|channel| (*channel, motion.shown[*channel as usize]))
                .collect();
            let direction = node.laid.direction;
            let ends = effect_values(transition.leaving_effects(), &values, size, direction);
            if ends.is_empty() {
                continue;
            }
            for (channel, target) in ends {
                let motion_of = self.effect_motion(arrival, channel);
                motion.change(channel, target, motion_of, now, channel.settle(size, scale));
            }
            if motion.runs(now) {
                self.leaving.push(Leaving { parent, node });
            }
        }
    }

    /// Starts the leaving nodes' motions that have no start yet at `now`,
    /// the time of the first frame that draws them.
    pub(crate) fn start_leaving(&mut self, now: u64) {
        for left in &mut self.leaving {
            if let Some(motion) = left.node.motion.as_deref_mut() {
                motion.start(now);
            }
        }
    }

    /// The nodes leaving from the node `parent`.
    pub(crate) fn leaving_from(&self, parent: u64) -> impl Iterator<Item = &Retained> {
        self.leaving.iter().filter(move |leaving| leaving.parent == parent).map(|left| &left.node)
    }

    /// Whether `node`, or a node leaving from it, still moves: a node
    /// lifted into a layer of its own moves until the render thread
    /// tells its layer arrived.
    pub(crate) fn moving(&self, node: &Retained) -> bool {
        node.motion.as_ref().is_some_and(|motion| motion.runs(self.now))
            || self.lifted.contains(&node.serial)
            || self.leaving_from(node.serial).next().is_some()
    }

    /// Whether a motion runs that the window paints at each frame: one of
    /// a node not lifted into a layer of its own.
    pub(crate) fn paints_each_frame(&self) -> bool {
        let flat = |serial: &u64| !self.lifted.contains(serial);
        self.running.iter().any(flat) || self.leaving.iter().map(|left| &left.node.serial).any(flat)
    }

    /// Keeps held flat only the nodes that still move.
    pub(crate) fn keep_held_flat(&mut self) {
        if self.held_flat.is_empty() {
            return;
        }
        let moving: HashSet<u64> = self
            .running
            .iter()
            .copied()
            .chain(self.leaving.iter().map(|left| left.node.serial))
            .collect();
        self.held_flat.retain(|serial| moving.contains(serial));
    }

    /// Whether the paint lifts `node` into a layer of its own: it moves,
    /// but for its size, or it was lifted and its layer has not arrived,
    /// and no content painted after it covers where it moves. An element
    /// of more than twice the window's pixels stays flat: its layer would
    /// hold them all, most never seen, and an app's data can make it any
    /// size.
    pub(crate) fn lifts_node(&self, node: &Retained) -> bool {
        let Some(motion) = node.motion.as_deref().filter(|_| self.lifting) else { return false };
        if self.held_flat.contains(&node.serial) || self.is_huge(node) {
            return false;
        }
        !motion.sizing(self.now)
            && (motion.liftable(self.now) || self.lifted.contains(&node.serial))
    }
}

impl WindowTree {
    /// Drops the leaving nodes whose parent is gone too, as nothing draws
    /// them any more.
    pub(super) fn drop_orphans(&mut self) {
        let parents: HashSet<u64> = self.motion.leaving.iter().map(|left| left.parent).collect();
        let found = self.paths_of(&parents);
        self.motion.leaving.retain(|left| found.contains_key(&left.parent));
    }

    /// Has the window's motions show the time `now`, in nanoseconds on the
    /// clock they started on: the nodes whose motions ran until then are
    /// painted again where they are now, those that size are laid out
    /// again, and the motions that arrived are let go. The time never goes
    /// back: a frame's is the time it shows, which may be after the next
    /// turn's clock.
    pub(crate) fn set_motion_time(&mut self, now: u64) {
        if now <= self.motion.now {
            return;
        }
        self.motion.now = now;
        let running = std::mem::take(&mut self.motion.running);
        let mut serials: HashSet<u64> = running.iter().copied().collect();
        serials.extend(self.motion.leaving.iter().map(|left| left.parent));
        let paths = self.paths_of(&serials);
        let mut kept = Vec::with_capacity(running.len());
        for serial in running {
            let Some(path) = paths.get(&serial) else { continue };
            let Some(root) = &mut self.root else { return };
            let Some(node) = node_at_mut(root, path) else { continue };
            let Some(motion) = node.motion.as_deref_mut() else { continue };
            let sizing = motion.has_size_motion();
            if motion.runs(now) {
                kept.push(serial);
            } else {
                motion.retire(now);
            }
            if !sizing && self.motion.lifted.contains(&serial) {
                // The render thread moves its layer: the window shows it as
                // it is.
                continue;
            }
            motion.above = node.modifiers.lifted || (motion.above && motion.runs(now));
            if motion.take_due(now) {
                self.motion.arrived.push(serial);
            }
            mark_path(root, path, Dirty { layout: sizing, paint: true, access: false });
            self.damaged.mark(path);
        }
        self.motion.running = kept;
        let leaving = std::mem::take(&mut self.motion.leaving);
        let mut staying = Vec::with_capacity(leaving.len());
        for left in leaving {
            let lifted = self.motion.lifted.contains(&left.node.serial);
            if !lifted && let Some(path) = paths.get(&left.parent) {
                if let Some(root) = &mut self.root {
                    mark_path(root, path, Dirty { layout: false, paint: true, access: false });
                }
                self.damaged.mark(path);
            }
            if lifted || left.node.motion.as_ref().is_some_and(|motion| motion.runs(now)) {
                staying.push(left);
            }
        }
        self.motion.leaving = staying;
    }

    /// The paths of the nodes among `serials` that are in the tree, found
    /// in one walk.
    fn paths_of(&self, serials: &HashSet<u64>) -> HashMap<u64, Vec<usize>> {
        fn walk(
            node: &Retained,
            serials: &HashSet<u64>,
            path: &mut Vec<usize>,
            found: &mut HashMap<u64, Vec<usize>>,
        ) {
            if serials.contains(&node.serial) {
                found.insert(node.serial, path.clone());
            }
            for (index, child) in node.children.iter().enumerate() {
                if found.len() == serials.len() {
                    return;
                }
                path.push(index);
                walk(child, serials, path, found);
                path.pop();
            }
        }
        let mut found = HashMap::new();
        if let Some(root) = &self.root
            && !serials.is_empty()
        {
            walk(root, serials, &mut Vec::new(), &mut found);
        }
        found
    }

    /// Whether an element's motion that the window paints has not arrived
    /// at the window's motion time, or an element leaving is still drawn
    /// in the window's scene: the render thread moves a lifted one alone.
    pub(crate) fn moving(&self) -> bool {
        self.motion.paints_each_frame()
    }

    /// The render thread brought every motion of the layer the node
    /// `serial` was lifted into to its end: the node's motions here end
    /// too, and it is painted flat again, at rest, in the frame that
    /// removes the layer. A leaving node goes.
    pub(crate) fn element_arrived(&mut self, serial: u64) {
        if !self.motion.lifted.contains(&serial) {
            return;
        }
        let now = self.motion.now;
        if let Some(path) = self.path_of_serial(serial) {
            let Some(root) = &mut self.root else { return };
            let Some(node) = node_at_mut(root, &path) else { return };
            if let Some(motion) = node.motion.as_deref_mut() {
                motion.land();
                motion.above = node.modifiers.lifted;
                if motion.take_due(now) {
                    self.motion.arrived.push(serial);
                }
            }
            if node.modifiers.lifted {
                // It stays above all else, in its layer.
                return;
            }
            self.motion.lifted.remove(&serial);
            mark_path(root, &path, Dirty { layout: false, paint: true, access: false });
            self.damaged.mark(&path);
            return;
        }
        self.motion.lifted.remove(&serial);
        let Some(at) = self.motion.leaving.iter().position(|left| left.node.serial == serial)
        else {
            return;
        };
        let left = self.motion.leaving.remove(at);
        let Some(path) = self.path_of_serial(left.parent) else { return };
        if let Some(root) = &mut self.root {
            mark_path(root, &path, Dirty { layout: false, paint: true, access: false });
        }
        // A leaving node that arrived draws nothing more: its layer goes,
        // and the window's scene never had it.
    }

    /// Notes which nodes the paint lifted into layers of their own.
    pub(super) fn relift(&mut self) {
        self.motion.lifted = self
            .element_layers
            .iter()
            .map(|layer| layer.serial)
            .filter(|serial| serial & super::paint::OVER == 0)
            .collect();
    }

    /// Has the window be one nobody can see, whose changes show at once,
    /// or one that can be seen again. A hidden window's leaving nodes go
    /// at once.
    pub(crate) fn set_hidden(&mut self, hidden: bool) {
        // The view made while the window could not be seen shows at once
        // when it is seen again.
        self.motion.instant |= self.motion.hidden && !hidden;
        self.motion.hidden = hidden;
        if hidden {
            self.motion.leaving.clear();
            // The render thread draws nothing for it: its lifted nodes are
            // where their motions go, and are painted flat when it shows.
            let lifted = std::mem::take(&mut self.motion.lifted);
            let paths = self.paths_of(&lifted);
            let Some(root) = &mut self.root else { return };
            for path in paths.values() {
                if let Some(motion) =
                    node_at_mut(root, path).and_then(|node| node.motion.as_deref_mut())
                {
                    motion.land();
                }
                mark_path(root, path, Dirty { layout: false, paint: true, access: false });
            }
            self.damaged.anew = true;
        }
    }

    /// The commands that elements which have arrived since are to send
    /// (`.on_settled(..)`), each with the path of its element.
    pub(crate) fn take_settled(&mut self) -> Vec<(Vec<usize>, Act)> {
        let arrived = std::mem::take(&mut self.motion.arrived);
        let told = |serial| {
            let path = self.path_of_serial(serial)?;
            let act = self.node(&path)?.modifiers.on_settled.as_ref()?.0.clone();
            Some((path, act))
        };
        arrived.into_iter().filter_map(told).collect()
    }

    /// The window's motion book, which a test reads.
    #[cfg(feature = "testing")]
    pub(crate) fn motion(&self) -> &MotionBook {
        &self.motion
    }

    /// A time by which every element motion that runs now has arrived,
    /// found in steps from `step` nanoseconds: none when none runs.
    #[cfg(feature = "testing")]
    pub(crate) fn motions_end(&self, step: u64) -> Option<u64> {
        let now = self.motion.now;
        let in_tree = self.motion.running.iter().filter_map(|serial| {
            let path = self.path_of_serial(*serial)?;
            self.node(&path)
        });
        let leaving = self.motion.leaving.iter().map(|left| &left.node);
        in_tree.chain(leaving).filter_map(|node| node.motion.as_deref()?.arrival(now, step)).max()
    }
}

/// The channels `settle` follows and their values for `modifiers`, with
/// the node `relative` to its parent's content.
fn look(modifiers: &Modifiers, relative: Point) -> Vec<(Channel, f64)> {
    let combined = modifiers.combined();
    vec![
        (Channel::X, relative.x),
        (Channel::Y, relative.y),
        (Channel::Opacity, modifiers.opacity.unwrap_or(1.0)),
        (Channel::OffsetX, combined.offset.x),
        (Channel::OffsetY, combined.offset.y),
        (Channel::Scale, combined.scale),
        (Channel::Rotation, combined.rotation),
    ]
}

/// The values `effects` start an arriving node from, or take a leaving
/// one to, beside `values`, what it shows; for a node of `size` whose
/// content runs in `direction`.
fn effect_values(
    effects: Effects,
    values: &[(Channel, f64)],
    size: Size,
    direction: Direction,
) -> Vec<(Channel, f64)> {
    let value = |wanted: Channel| {
        values.iter().find(|(channel, _)| *channel == wanted).map_or(0.0, |(_, value)| *value)
    };
    let mut ends = Vec::new();
    if effects.fade {
        ends.push((Channel::Opacity, 0.0));
    }
    if let Some(edge) = effects.slide {
        let (channel, by) = slide(edge, size, direction);
        ends.push((channel, value(channel) + by));
    }
    if let Some(scale) = effects.scale {
        ends.push((Channel::Scale, value(Channel::Scale) * scale));
    }
    if effects.grow {
        ends.push((Channel::Height, 0.0));
    }
    ends
}

/// The offset channel a slide from `edge` moves, and by how much, for a
/// node of `size` in `direction`.
fn slide(edge: Edge, size: Size, direction: Direction) -> (Channel, f64) {
    let rtl = direction == Direction::RightToLeft;
    match edge {
        Edge::Top => (Channel::OffsetY, -size.height),
        Edge::Bottom => (Channel::OffsetY, size.height),
        Edge::Start if rtl => (Channel::OffsetX, size.width),
        Edge::Start => (Channel::OffsetX, -size.width),
        Edge::End if rtl => (Channel::OffsetX, -size.width),
        Edge::End => (Channel::OffsetX, size.width),
    }
}

/// The X and Y, opacity, scale and rotation of the layer `motion`'s node
/// is lifted into at `now`, in the order `render/layers.rs` gives them, in
/// a window of `scale` device pixels a logical pixel: X and Y are where
/// the layer's corner is in the window's device pixels, which rests at
/// `corner` before its offset; its rotation is in radians.
pub(crate) fn layer_values(
    motion: &NodeMotion,
    book: &MotionBook,
    corner: (f64, f64),
    scale: f64,
) -> [Lift; 5] {
    let now = book.now;
    let hand = book.hand.filter(|_| motion.in_hand).unwrap_or_default();
    let corner = (corner.0 + scale * hand.x, corner.1 + scale * hand.y);
    let shown = |channel: Channel| motion.shown[channel as usize];
    // Its place's motion and its offset's add up to one move of the layer,
    // which takes the offset's motion where both run.
    let along = |place: Channel, offset: Channel, corner: f64| {
        let rest = corner + scale * shown(offset);
        let moving = match (motion.sampled(offset, now), motion.sampled(place, now)) {
            (None, None) => None,
            (by_offset, by_place) => {
                let (offset_by, offset_value, offset_speed) =
                    by_offset.unwrap_or((RenderMotion::None, shown(offset), 0.0));
                let (place_by, place_value, place_speed) =
                    by_place.unwrap_or((RenderMotion::None, shown(place), 0.0));
                let by = if by_offset.is_some() { offset_by } else { place_by };
                let value = corner + scale * (offset_value + place_value - shown(place));
                Some((by, value, scale * (offset_speed + place_speed)))
            }
        };
        Lift { rest, moving }
    };
    let alone = |channel: Channel, unit: f64| Lift {
        rest: shown(channel) * unit,
        moving: motion
            .sampled(channel, now)
            .map(|(by, value, speed)| (by, value * unit, speed * unit)),
    };
    [
        along(Channel::X, Channel::OffsetX, corner.0),
        along(Channel::Y, Channel::OffsetY, corner.1),
        alone(Channel::Opacity, 1.0),
        alone(Channel::Scale, 1.0),
        alone(Channel::Rotation, std::f64::consts::PI / 180.0),
    ]
}

/// The opacity `node` is drawn at, at `now`: its motion's while one runs.
pub(crate) fn opacity(node: &Retained, now: u64) -> Option<f64> {
    match node.motion.as_deref().filter(|motion| motion.runs(now)) {
        Some(motion) => Some(motion.sample(Channel::Opacity, now)).filter(|opacity| *opacity < 1.0),
        None => node.modifiers.opacity,
    }
}

/// The least that a scale grows or shrinks by for a leap: more than a notch
/// of a wheel does it, and less than a step of Zoom In.
const LEAP: f64 = 1.25;

/// Whether an element goes from one scale to the other in a leap, which its
/// motion is for ([`Modifiers::leaps`]).
fn is_leap((from, to): (f64, f64)) -> bool {
    from.max(to) >= from.min(to) * LEAP
}

/// The transform `node` is drawn with, at the time of `book`: its motion's
/// while one runs or the hand has it, else the one layout gave it.
pub(crate) fn transform(node: &Retained, book: &MotionBook) -> Option<geometry::Transform> {
    let (now, hand) = (book.now, book.in_hand(node));
    match node.motion.as_deref().filter(|motion| hand.is_some() || motion.runs(now)) {
        Some(motion) => {
            let place = node.place;
            let anchor = node
                .modifiers
                .anchor_point
                .map_or(place.center(), |point| place.origin + Vector::new(point.x, point.y));
            motion.transform(now, anchor, hand.unwrap_or_default())
        }
        None => node.transform,
    }
}

/// The part of a leaving `node` its height motion leaves showing at `now`.
pub(crate) fn leaving_clip(node: &Retained, now: u64) -> Option<Rect> {
    let motion = node.motion.as_deref()?;
    motion.running(Channel::Height, now)?;
    let height = motion.sample(Channel::Height, now).max(0.0);
    Some(Rect::new(node.place.origin, Size::new(node.place.width(), height)))
}

#[cfg(test)]
mod tests;
