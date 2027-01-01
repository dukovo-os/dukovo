// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A pan under way (`gesture.rs`): the pointer took an element and moves
//! it.
//!
//! A press of the primary button on an element with `.gesture(pan())`, which
//! no widget inside it took for itself, becomes a pan once the pointer moves
//! as far as begins a drag. The widgets the press went to are told that it was
//! canceled, so a card that a click plays is not clicked. The pan's start is
//! sent first, and the view it leaves says what is in the hand
//! (`window_tree/hand.rs`); then each move puts it where the pointer is, and
//! finds the landing it covers. The end is sent once: the button came up, or
//! Escape, a second button, a window that lost the keyboard or shows no more,
//! a dialog, or the element's leaving the view canceled it.
//!
//! When a press starts no pan, look what took it: a control in the element,
//! or an element with `.drag(..)` nearer to the pointer.

use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Button, CursorShape, Platform, PointerEvent, PointerKind};

use super::drag::START;
use super::guard::By;
use super::{Common, WindowHost};
use crate::element::{Act, Node};
use crate::gesture::{Panned, Panning};
use crate::key::ModelKey;
use crate::layout::{Point, Rect, Size, Vector};
use crate::widget::Event;
use crate::window_tree::NodeRef;
use crate::window_tree::env::Direction;

/// The moves before the pointer let go that its speed is taken from: a hand
/// that slows down before it lets go drops what it has.
const SPEED_FROM: Duration = Duration::from_millis(60);

/// The least time its speed is taken over: two moves of a pointer that tells
/// a thousand a second are no throw.
const SPEED_OVER: Duration = Duration::from_millis(16);

/// What the window's pan is doing.
#[derive(Default)]
pub(super) enum Pan {
    #[default]
    Idle,
    /// A press at this place and time on an element that pans, which a long
    /// enough move makes a pan.
    Pressed((Point, Duration), NodeRef),
    Panning(Box<Session>),
}

/// A pan under way.
pub(super) struct Session {
    /// The element with the pan.
    source: NodeRef,
    /// Where that is in `view`, the last one that had it, by which its end
    /// is sent when it is gone.
    path: Vec<usize>,
    view: Rc<Node>,
    /// Where the press was, in the window.
    from: Point,
    by: Vector,
    /// The pointer's places since the last before [`SPEED_FROM`], and when it
    /// was there, the newest last.
    moves: Vec<(Duration, Point)>,
    /// The landing it is over.
    over: Option<ModelKey>,
    /// The element's size and which way its text runs, as last laid out.
    element: (Size, Direction),
}

impl Session {
    /// Notes that the pointer was `at` this place at `time`.
    fn moved(&mut self, at: Point, time: Duration) {
        self.by = at - self.from;
        self.moves.push((time, at));
        let since = time.saturating_sub(SPEED_FROM);
        let before = self.moves.iter().rposition(|(then, _)| *then <= since);
        self.moves.drain(..before.unwrap_or(0));
    }

    /// What the app is told of it, for a pointer that moves at `velocity`.
    fn panned(&self, velocity: Vector) -> Panned {
        let (over, (size, direction)) = (self.over.clone(), self.element);
        Panned { by: self.by, velocity, over, canceled: false, size, direction }
    }
}

/// How fast a pointer moved in the last [`SPEED_FROM`] until `time` that was at
/// `moves`, the newest last, in logical pixels a second.
fn speed(moves: &[(Duration, Point)], time: Duration) -> Vector {
    let since = time.saturating_sub(SPEED_FROM);
    let first = moves.iter().rposition(|(then, _)| *then <= since).unwrap_or(0);
    let [(then, from), rest @ ..] = &moves[first..] else { return Vector::default() };
    // Where it was on its way when the time began: a hand that rested and then
    // twitched did not move all the while.
    let (began, from) = match rest.first() {
        Some((next, to)) if *then < since => {
            let share = (since - *then).div_duration_f64(*next - *then);
            (since, *from + (*to - *from) * share)
        }
        Some(_) => (*then, *from),
        None => return Vector::default(),
    };
    let to = rest.last().map_or(from, |(_, to)| *to);
    let took = time.saturating_sub(began).max(SPEED_OVER).as_secs_f64();
    (to - from) * took.recip()
}

/// What the element at `path` of `view` does with a pan.
fn panning_at(view: &Node, path: &[usize]) -> Option<Rc<Panning>> {
    let mut node = view;
    for &index in path {
        node = node.children.get(index)?;
    }
    node.modifiers.pan.clone()
}

impl WindowHost {
    /// The press `pressed`, a place and a time, that `chain` was given, which
    /// the widget at `taken_by` handled, if one did, may become a pan of the
    /// deepest element in the chain that pans, unless a widget inside it took
    /// the press or one inside it drags. Returns whether it may.
    pub(super) fn pan_pressed(
        &mut self,
        chain: &[Vec<usize>],
        pressed: (Point, Duration),
        taken_by: Option<&[usize]>,
    ) -> bool {
        self.pan = Pan::Idle;
        let Some(view) = self.view.clone() else { return false };
        let nearest = chain
            .iter()
            .find(|path| panning_at(&view, path).is_some() || super::drag::drags_at(&view, path));
        let Some(source) = nearest.filter(|path| panning_at(&view, path).is_some()) else {
            return false;
        };
        if super::drag::is_taken_inside(&view, source, taken_by) {
            return false;
        }
        let Some(source) = self.tree.node_ref(source) else { return false };
        self.pan = Pan::Pressed(pressed, source);
        true
    }

    /// Gives the pointer's `event`, at `at` in the window's logical pixels
    /// and made the widgets' as `widget_event`, to the pan, if one is pressed
    /// or under way. Returns whether the pan took it, so no widget is sent
    /// it.
    pub(super) fn pan_pointer<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        event: &PointerEvent,
        at: Point,
        widget_event: &Event,
    ) -> bool {
        match (&self.pan, event.kind) {
            (Pan::Idle, _) | (Pan::Panning(_), PointerKind::Scroll { .. }) => false,
            (Pan::Pressed(from, source), PointerKind::Move) => {
                let (from, source) = (*from, source.clone());
                let by = at - from.0;
                let starts =
                    by.x.hypot(by.y) >= START && self.start_pan(app, (from, &source), widget_event);
                if starts {
                    self.pan_moved(app, at, event.time);
                }
                starts
            }
            (Pan::Pressed(..), PointerKind::Enter | PointerKind::Scroll { .. }) => false,
            (Pan::Pressed(..), _) => {
                self.pan = Pan::Idle;
                false
            }
            (Pan::Panning(_), PointerKind::Move | PointerKind::Enter) => {
                self.pan_moved(app, at, event.time);
                true
            }
            (Pan::Panning(_), PointerKind::Button { button: Button::Primary, pressed: false }) => {
                self.pan_moved(app, at, event.time);
                self.end_pan(app, Some(event.time));
                true
            }
            (Pan::Panning(_), PointerKind::Button { .. } | PointerKind::Leave) => {
                self.end_pan(app, None);
                true
            }
        }
    }

    /// Begins the pan of `source` that was pressed at `from`. Returns whether
    /// it did.
    fn start_pan<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        ((from, pressed), source): ((Point, Duration), &NodeRef),
        widget_event: &Event,
    ) -> bool {
        self.pan = Pan::Idle;
        let (Some(view), Some(path)) = (self.view.clone(), self.tree.find(source)) else {
            return false;
        };
        let Some(does) = panning_at(&view, &path) else { return false };
        if does.start.as_ref().is_some_and(|start| self.is_held_back(app, (&view, &path), start)) {
            return false;
        }
        // From here on the app is told of the pan whatever a client does.
        self.guard.arrives(None);
        if let Some((chain, cancel)) = self.pointer.give_up_press(widget_event) {
            let sent = self.tree.deliver(&self.tree.find_all(&chain), &cancel).sent;
            self.send(app, &sent);
        }
        self.pan = Pan::Panning(Box::new(Session {
            source: source.clone(),
            path: path.clone(),
            view: Rc::clone(&view),
            from,
            by: Vector::default(),
            moves: vec![(pressed, from)],
            over: None,
            element: self.tree.element_at(&path).unwrap_or_default(),
        }));
        self.tree.hold(Vector::default());
        self.set_cursor(app, CursorShape::Grabbing);
        if let Some(start) = &does.start {
            self.send_in(app, &view, &[(path, start.clone())]);
        }
        self.lay_out(app);
        true
    }

    /// The pointer that pans is at `at`: what it holds goes there, and the
    /// app hears of the landing that it covers now. A pan whose element has
    /// left the view is over.
    fn pan_moved<P: Platform>(&mut self, app: &mut Common<P>, at: Point, time: Duration) {
        let Pan::Panning(session) = &mut self.pan else { return };
        let (Some(view), Some(path)) = (self.view.clone(), self.tree.find(&session.source)) else {
            self.end_pan(app, None);
            return;
        };
        session.moved(at, time);
        (session.view, session.path) = (Rc::clone(&view), path.clone());
        session.element = self.tree.element_at(&path).unwrap_or(session.element);
        let by = session.by;
        let taken = self.tree.taken_place(&path, session.from);
        let held = taken.map(|place| Rect::new(place.origin + by, place.size));
        let over = held.and_then(|held| self.tree.landing_under(held));
        self.tree.hold(by);
        let Some(does) = panning_at(&view, &path) else { return };
        let Pan::Panning(session) = &mut self.pan else { return };
        let mut sent: Vec<(Vec<usize>, Act)> = Vec::new();
        self.guard.arrives(None);
        if session.over != over {
            if let Some(told) = &does.over {
                sent.push((path.clone(), told(over.as_ref())));
            }
            session.over = over;
        }
        if let Some(moved) = &does.moved {
            sent.push((path, moved(session.panned(speed(&session.moves, time)))));
        }
        self.send(app, &sent);
    }

    /// Ends the pan under way: the pointer let go at `released`, or it is
    /// canceled. What was in the hand is let go before the app hears of it,
    /// so the view its command leaves is where it flies to. The app hears of
    /// it always, as it keeps what it holds until then: where a client changed
    /// under the person's hand what the end would do, it hears of a canceled
    /// one.
    fn end_pan<P: Platform>(&mut self, app: &mut Common<P>, released: Option<Duration>) {
        let Pan::Panning(session) = std::mem::take(&mut self.pan) else { return };
        let velocity = released.map_or_default(|time| speed(&session.moves, time));
        self.tree.let_go(velocity);
        self.set_cursor(app, CursorShape::Default);
        let does = panning_at(&session.view, &session.path);
        let Some(end) = does.and_then(|does| does.end.clone()) else { return };
        let mut panned = session.panned(velocity);
        self.guard.arrives(Some(By::Press(session.from)));
        let element = (&session.view, &*session.path);
        if released.is_none() || self.is_held_back(app, element, &end(panned.clone())) {
            (panned.over, panned.canceled) = (None, true);
        }
        self.guard.arrives(None);
        self.send_in(app, &session.view, &[(session.path, end(panned))]);
    }

    /// Cancels the pan under way, or the press that may become one. Returns
    /// whether one was under way.
    pub(super) fn cancel_pan<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let pans = matches!(self.pan, Pan::Panning(_));
        if pans {
            self.end_pan(app, None);
        }
        self.pan = Pan::Idle;
        pans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn millis(time: u64) -> Duration {
        Duration::from_millis(time)
    }

    /// The pointer at `x` at `time`, for each of `moves`.
    fn along(moves: &[(u64, f64)]) -> Vec<(Duration, Point)> {
        moves.iter().map(|(time, x)| (millis(*time), Point::new(*x, 0.0))).collect()
    }

    #[test]
    fn a_hand_that_rests_before_it_lets_go_has_no_speed() {
        let moves: Vec<_> = (0..10).map(|step| (step * 8, step as f64 * 8.0)).collect();
        let thrown = speed(&along(&moves), millis(72));
        assert!((thrown.x - 1000.0).abs() < 1.0 && thrown.y == 0.0, "{thrown:?}");
        assert_eq!(speed(&along(&moves), millis(200)), Vector::default());
        assert_eq!(speed(&along(&[(0, 5.0)]), millis(0)), Vector::default(), "one place has none");
    }

    #[test]
    fn a_hand_that_twitches_as_it_lets_go_throws_nothing() {
        let rested = along(&[(0, 0.0), (400, 1.0), (401, 3.0)]);
        assert!(speed(&rested, millis(401)).x < 60.0, "{:?}", speed(&rested, millis(401)));
        let begun = along(&[(400, 0.0), (401, 4.0)]);
        assert!(speed(&begun, millis(401)).x <= 250.0, "{:?}", speed(&begun, millis(401)));
    }
}
