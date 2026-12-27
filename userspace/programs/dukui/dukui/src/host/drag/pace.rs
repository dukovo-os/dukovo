// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a drag does as time goes by while the pointer rests (section 16.4
//! of the design): opening what it is held over, with a ring at the
//! pointer that fills until then, and scrolling the list it is held near
//! an edge of.
//!
//! What a rest opened closes again when the drag leaves it without a drop:
//! the element that opened it is remembered with the drag, and told once
//! the pointer is no longer over it. A rest that does not open anything:
//! the pointer has to stay on one item, and what comes under a pointer
//! that does not move is not rested on.

use std::rc::Rc;
use std::time::Duration;

use dukui_platform::Platform;

use crate::drag::DataKind;
use crate::element::{Act, Node};
use crate::key::ElementKey;
use crate::layout::Point;
use crate::window_tree::NodeRef;

use super::super::keys::owner_at;
use super::super::{Common, WindowHost};
use super::place::Over;
use super::{Session, State, dragging_at};

/// How long a drag rests over an element with `.spring_loaded`, or over a
/// place that opens, before it springs.
const SPRING_REST: Duration = Duration::from_millis(600);

/// How long a rest lasts before its ring shows, so that a drag on its way
/// past many folders does not draw one at each.
const RING_AFTER: Duration = Duration::from_millis(120);

/// How long from one frame of the ring or of a scroll to the next.
const STEP: Duration = Duration::from_millis(16);

/// In how many steps the ring fills where the person reduces motion.
const STILL_STEPS: u32 = 4;

/// How long a drag is near an edge before the list scrolls, so that one
/// that begins there, or passes, does not move it.
const EDGE_AFTER: Duration = Duration::from_millis(250);

/// The element a drag rests on, and the item in it that opens, if it is an
/// item that does.
pub(super) type RestOn = (NodeRef, Option<ElementKey>);

/// What springs, and the command that opens it, if a command does.
pub(super) type Springs = (RestOn, Option<Act>);

/// What a drag rests on that springs open, and since when.
pub(super) struct Rest {
    on: RestOn,
    /// The command that opens it, or none for an item that its widget
    /// opens.
    act: Option<Act>,
    since: u64,
    /// When the ring was drawn last.
    drawn: u64,
    sprung: bool,
}

impl Rest {
    pub(super) fn begin((on, act): Springs, since: u64) -> Rest {
        Rest { on, act, since, drawn: since, sprung: false }
    }

    pub(super) fn on(&self) -> &RestOn {
        &self.on
    }

    /// How full the ring is at `now`, once it shows, for a rest that
    /// springs after `whole` nanoseconds.
    fn full(&self, now: u64, whole: u64) -> Option<f64> {
        let after = nanos(RING_AFTER).min(whole);
        let waited = now.saturating_sub(self.since);
        if self.sprung || waited < after || waited >= whole {
            return None;
        }
        Some((waited - after) as f64 / (whole - after) as f64)
    }
}

/// A drag near an edge of something that scrolls.
pub(super) struct Edging {
    /// What scrolls.
    of: NodeRef,
    since: u64,
    /// When it was scrolled last.
    scrolled: Option<u64>,
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

/// How long a rest lasts before it springs, in nanoseconds, as long as the
/// person's accessibility settings make it.
fn spring_nanos() -> u64 {
    nanos(crate::system::accessibility().timeout(SPRING_REST))
}

impl Session {
    /// The drag is near an edge of what is at `edge`, or of nothing, at
    /// `now`.
    pub(super) fn edging(&mut self, edge: Option<NodeRef>, now: u64) {
        if self.edge.as_ref().map(|edge| &edge.of) != edge.as_ref() {
            self.edge = edge.map(|of| Edging { of, since: now, scrolled: None });
        }
    }
}

impl WindowHost {
    /// What the pointer with data of `kinds` rests on that springs, of the
    /// elements of `chain`: the item that opens under it, at `over`, else the deepest
    /// element with `.spring_loaded`, where its command can run now.
    pub(super) fn rest_on<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        (chain, kinds): (&[Vec<usize>], &[DataKind]),
        over: Option<&Over>,
    ) -> Option<Springs> {
        if let Some(over) = over
            && let Some(item) = &over.spring
            && let Some(list) = self.tree.list_mut(&over.path)
        {
            let owner = owner_at(view, self.root, &over.path);
            let act = app.runtime.with_component(owner, |owner| list.spring_act(owner, item));
            let act = act.flatten();
            if act.is_some() || list.opens_itself(item) {
                return Some(((self.tree.node_ref(&over.path)?, Some(item.clone())), act));
            }
        }
        let (path, spring) = chain.iter().find_map(|path| {
            let dragging = dragging_at(view, path)?;
            let its = &dragging.springs_for;
            let is_for = its.is_empty() || its.iter().any(|kind| kinds.contains(kind));
            Some((path, dragging.spring.as_ref().filter(|_| is_for)?.act()))
        })?;
        let state = app.runtime.act_state(self.root, view, path, &spring);
        state.is_available().then_some(((self.tree.node_ref(path)?, None), Some(spring)))
    }

    /// The deepest element of `chain` that a drag at `at` scrolls, being
    /// near an edge of it with more past that edge.
    pub(super) fn edge_under(&self, chain: &[Vec<usize>], at: Point) -> Option<NodeRef> {
        chain.iter().find_map(|path| {
            self.tree.drag_scrolls(path, self.tree.local_point(path, at)?)?;
            self.tree.node_ref(path)
        })
    }

    /// Carries the drag on to `now`: what is under the pointer is asked
    /// again if the view changed, a list near whose edge it is scrolls,
    /// and what it has rested on for long enough springs open.
    pub(in super::super) fn tick_drag<P: Platform>(&mut self, app: &mut Common<P>, now: u64) {
        let State::Dragging(session) = &self.drag.state else { return };
        let (at, modifiers) = (session.pointer, session.modifiers);
        if self.view.as_ref().is_some_and(|view| !Rc::ptr_eq(view, &session.asked_of)) {
            self.lay_out(app);
            self.ask_place(app, at, modifiers, false);
        }
        if self.scroll_at_edge(now) {
            self.lay_out(app);
            self.ask_place(app, at, modifiers, false);
        }
        self.spring_rested(app, now);
        self.show_ring(now);
    }

    /// Scrolls what the drag is near an edge of, as far as it goes by
    /// `now`. Returns whether it did.
    fn scroll_at_edge(&mut self, now: u64) -> bool {
        let State::Dragging(session) = &mut self.drag.state else { return false };
        let at = session.pointer;
        let Some(edge) = &mut session.edge else { return false };
        if now.saturating_sub(edge.since) < nanos(EDGE_AFTER) {
            return false;
        }
        let since =
            edge.scrolled.map_or(STEP, |last| Duration::from_nanos(now.saturating_sub(last)));
        if since < STEP {
            return false;
        }
        edge.scrolled = Some(now);
        let Some(path) = self.tree.find(&edge.of) else { return false };
        let Some(speed) =
            self.tree.local_point(&path, at).and_then(|point| self.tree.drag_scrolls(&path, point))
        else {
            return false;
        };
        // A step that comes late, as after a slow frame, does not leap.
        let seconds = since.min(4 * STEP).as_secs_f64();
        self.tree.drag_scroll(&path, speed * seconds);
        true
    }

    /// Springs what the drag has rested on for long enough, once for a
    /// rest.
    fn spring_rested<P: Platform>(&mut self, app: &mut Common<P>, now: u64) {
        let State::Dragging(session) = &mut self.drag.state else { return };
        let Some(rest) = &mut session.rest else { return };
        if rest.sprung || now.saturating_sub(rest.since) < spring_nanos() {
            return;
        }
        rest.sprung = true;
        let ((on, item), act) = (rest.on.clone(), rest.act.take());
        let (Some(view), Some(path)) = (self.view.clone(), self.tree.find(&on)) else { return };
        if let Some(item) = item
            && self.tree.spring_open(&path, &item, act.is_some())
        {
            if let State::Dragging(session) = &mut self.drag.state
                && !session.sprung.contains(&on)
            {
                session.sprung.push(on);
            }
            self.lay_out(app);
        }
        match act {
            Some(act) => self.send_in(app, &view, &[(path, act)]),
            None => self.run_batch(app),
        }
    }

    /// Fills the ring at the pointer for how long the drag has rested at
    /// `now`, or takes it away.
    pub(super) fn show_ring(&mut self, now: u64) {
        let still = self.tree.env().reduce_motion;
        let State::Dragging(session) = &mut self.drag.state else { return };
        let full = session.rest.as_mut().and_then(|rest| {
            rest.drawn = now;
            rest.full(now, spring_nanos())
        });
        let steps = f64::from(STILL_STEPS);
        let full = full.map(|full| if still { (full * steps).floor() / steps } else { full });
        self.tree.set_drag_ring(full);
    }

    /// Has each element that a rest opened something of, and that is not
    /// in `chain`, close it again: the drag has left it.
    pub(super) fn leave_sprung<P: Platform>(&mut self, app: &mut Common<P>, chain: &[Vec<usize>]) {
        let State::Dragging(session) = &mut self.drag.state else { return };
        if session.sprung.is_empty() {
            return;
        }
        let (kept, left): (Vec<_>, Vec<_>) = std::mem::take(&mut session.sprung)
            .into_iter()
            .partition(|on| self.tree.find(on).is_some_and(|path| chain.contains(&path)));
        session.sprung = kept;
        self.close_sprung(app, &left, false);
    }

    /// Tells the elements `sprung` that what a rest opened of them stays,
    /// where something was `dropped` there, or closes again.
    pub(super) fn close_sprung<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        sprung: &[NodeRef],
        dropped: bool,
    ) {
        let mut closed = false;
        for on in sprung {
            if let Some(path) = self.tree.find(on) {
                closed |= self.tree.spring_end(&path, dropped);
            }
        }
        if closed {
            self.lay_out(app);
            self.run_batch(app);
        }
    }

    /// When the drag next has something to do as time goes by, on the
    /// app's clock, as the tips go by.
    pub(in super::super) fn drag_due(&self) -> Option<u64> {
        let State::Dragging(session) = &self.drag.state else { return None };
        let rest = session.rest.as_ref().filter(|rest| !rest.sprung).map(|rest| {
            let whole = spring_nanos();
            let begins = rest.since.saturating_add(nanos(RING_AFTER));
            let still = self.tree.env().reduce_motion;
            let step = if still { whole / u64::from(STILL_STEPS) } else { nanos(STEP) };
            let next = rest.drawn.saturating_add(step).max(begins);
            next.min(rest.since.saturating_add(whole))
        });
        let edge = session.edge.as_ref().map(|edge| match edge.scrolled {
            Some(last) => last.saturating_add(nanos(STEP)),
            None => edge.since.saturating_add(nanos(EDGE_AFTER)),
        });
        [rest, edge].into_iter().flatten().min()
    }
}
