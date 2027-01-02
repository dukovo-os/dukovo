// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The hand-over: what the UI thread gives the render thread (section
//! 38.2).
//!
//! The UI thread builds a frame while the render thread draws the one
//! before, so at most one frame of each window waits. A newer frame that
//! finds one waiting joins it: a layer's newer display list wins and the
//! damage of both is drawn, the motions of both run, and the newer
//! configure is the one answered. So the UI thread never waits for the
//! render thread, and the render thread never draws a frame that is
//! already out of date. What the window server told the UI thread about a
//! window's drawing (its timing, its state, a show foretold) goes over
//! with the frames, in its order.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use dukui_platform::event_loop::Waker;
use dukui_platform::terminal_pane::Placed;
use dukui_platform::{FrameTiming, WindowId, WindowState};
use dukui_render::damage::Damage;
use dukui_render::layer::Change;
use dukui_render::motion::Motion;
use dukui_render::scene::Scene;

use crate::TrimLevel;

/// One window's frame, as the UI thread built it.
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    /// Its size in pixels.
    pub(crate) size: (u16, u16),
    /// Pixels to a point.
    pub(crate) scale: f64,
    /// The window's base, if it changed, and where, or all of it.
    pub(crate) base: Option<(Arc<Scene>, Option<Damage>)>,
    /// What changed of its layers, in turn.
    pub(crate) changes: Vec<Change>,
    /// The configure it answers, if any.
    pub(crate) configure: Option<u32>,
    /// The panes that are at another place from it on.
    pub(crate) panes: Vec<Placed>,
    /// When the earliest input it answers came, on the monotonic clock in
    /// nanoseconds.
    pub(crate) input: Option<u64>,
    /// When the earliest configure that gave the window another size, and
    /// that it answers, came.
    pub(crate) configured: Option<u64>,
    /// When the UI thread started and finished building it.
    pub(crate) built: (u64, u64),
    /// Its number among the window's frames, which the UI thread counts
    /// from one, so that a report says which frames it follows.
    pub(crate) serial: u64,
    /// Whether the UI thread is told once it was committed, as the answer
    /// to a client's call waits for that ([`Report::Drawn`]).
    ///
    /// [`Report::Drawn`]: super::Report::Drawn
    pub(crate) tells: bool,
    /// Whether it shows nothing new but the inspector's own marks.
    pub(crate) marks: bool,
}

impl Frame {
    /// A frame of `size` pixels at `scale` that changes nothing, built
    /// from `start` to `end`.
    pub(crate) fn new(size: (u16, u16), scale: f64, (start, end): (u64, u64)) -> Self {
        Self {
            size,
            scale,
            base: None,
            changes: Vec::new(),
            configure: None,
            panes: Vec::new(),
            input: None,
            configured: None,
            built: (start, end),
            serial: 0,
            tells: false,
            marks: false,
        }
    }

    /// Takes `newer` in: its size, base, configure and number win, damage
    /// is joined, and its changes follow these.
    pub(crate) fn join(&mut self, newer: Frame) {
        self.size = newer.size;
        self.scale = newer.scale;
        self.base = match (self.base.take(), newer.base) {
            (base, None) => base,
            (None, Some(base)) => Some(base),
            (Some((_, older)), Some((scene, damage))) => Some((scene, joined(older, damage))),
        };
        for change in newer.changes {
            push(&mut self.changes, change);
        }
        self.configure = newer.configure.or(self.configure);
        // The last place that a commit names is the one that counts.
        self.panes.retain(|placed| newer.panes.iter().all(|newer| newer.pane != placed.pane));
        self.panes.extend(newer.panes);
        self.input = match (self.input, newer.input) {
            (Some(older), Some(newer)) => Some(older.min(newer)),
            (older, newer) => older.or(newer),
        };
        self.configured = self.configured.or(newer.configured);
        self.built = newer.built;
        self.serial = newer.serial;
        self.tells |= newer.tells;
        self.marks &= newer.marks;
    }
}

/// Damage of two frames: all where either is all.
fn joined(older: Option<Damage>, newer: Option<Damage>) -> Option<Damage> {
    let (mut older, newer) = (older?, newer?);
    older.join(&newer);
    Some(older)
}

/// The layer a change is to, if one.
fn layer_of(change: &Change) -> Option<dukui_render::layer::LayerId> {
    match change {
        Change::Set { layer, .. }
        | Change::Animate { layer, .. }
        | Change::Jump { layer, .. }
        | Change::Shift { layer, .. }
        | Change::Remove(layer) => Some(*layer),
        Change::Order(_) => None,
    }
}

/// Adds `change` after `changes`, dropping what it makes moot, so a list
/// that waits grows no longer than the layers it names: a newer display
/// list takes the older's place with both's damage, the older's moved to
/// the newer scene's rows; a removal drops what came for the layer
/// before; a motion drops an older motion of the same property, which
/// would start at the same frame and so show nothing, but keeps the
/// velocity it was given if the newer gives none, as a finger's lift
/// does, unless the newer is a coast, whose target says how fast it goes;
/// a shift is added to one that waits, and stays under a motion
/// that comes after it; a jump drops any older change of the property; a
/// newer order wins.
pub(crate) fn push(changes: &mut Vec<Change>, change: Change) {
    match change {
        Change::Set { layer, spec, changed } => {
            let waiting = changes.iter_mut().rev().find_map(|older| match older {
                Change::Set { layer: its, spec, changed } if *its == layer => Some((spec, changed)),
                _ => None,
            });
            match waiting {
                Some((older_spec, older_changed)) => {
                    let carried =
                        older_changed.take().map(|damage| older_spec.carried(&damage, &spec));
                    *older_spec = spec;
                    *older_changed = joined(carried, changed);
                }
                None => changes.push(Change::Set { layer, spec, changed }),
            }
        }
        Change::Remove(layer) => {
            changes.retain(|older| layer_of(older) != Some(layer));
            changes.push(Change::Remove(layer));
        }
        Change::Animate { layer, property, motion, target, velocity, delay } => {
            let (mut given, mut shifted) = (None, 0.0);
            changes.retain(|older| match older {
                Change::Animate { layer: its, property: of, velocity, .. }
                    if (*its, *of) == (layer, property) =>
                {
                    given = *velocity;
                    false
                }
                Change::Shift { layer: its, property: of, by }
                    if (*its, *of) == (layer, property) =>
                {
                    shifted += by;
                    false
                }
                _ => true,
            });
            if shifted != 0.0 {
                changes.push(Change::Shift { layer, property, by: shifted });
            }
            let coasts = matches!(motion, Motion::Coast(_));
            let velocity = velocity.or(given.filter(|_| !coasts));
            changes.push(Change::Animate { layer, property, motion, target, velocity, delay });
        }
        Change::Shift { layer, property, by } => {
            let last = changes.iter_mut().rev().find(|older| match older {
                Change::Animate { layer: its, property: of, .. }
                | Change::Jump { layer: its, property: of, .. }
                | Change::Shift { layer: its, property: of, .. } => {
                    (*its, *of) == (layer, property)
                }
                _ => false,
            });
            match last {
                Some(Change::Shift { by: waiting, .. }) => *waiting += by,
                _ => changes.push(change),
            }
        }
        Change::Jump { layer, property, .. } => {
            changes.retain(|older| match older {
                Change::Animate { layer: its, property: of, .. }
                | Change::Shift { layer: its, property: of, .. }
                | Change::Jump { layer: its, property: of, .. } => (*its, *of) != (layer, property),
                _ => true,
            });
            changes.push(change);
        }
        Change::Order(_) => {
            changes.retain(|older| !matches!(older, Change::Order(_)));
            changes.push(change);
        }
    }
}

/// What the window server told the UI thread about a window's drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Note {
    /// How its frames are timed.
    Timing(WindowId, FrameTiming),
    /// Its state, and the configure that said it, which is answered at
    /// once if the window is hidden, since no frame is drawn for it.
    State(WindowId, WindowState, Option<u32>),
    /// The frames a second its motions show at most, but for a scroll's;
    /// `None` for its display's rate.
    Rate(WindowId, Option<u32>),
    /// The app gives memory back.
    Trim(TrimLevel),
    /// The inspector wants what the thread holds in memory, which
    /// [`Report::Weighed`](super::Report::Weighed) says.
    Weigh,
    /// It will likely show soon (`about_to_show`).
    AboutToShow(WindowId),
    /// The show foretold will not come.
    ShowCanceled(WindowId),
    /// The UI thread closed it.
    Closed(WindowId),
}

/// What waits for the render thread.
#[derive(Debug, Default)]
pub(crate) struct Waiting {
    /// Each window's frame.
    pub(crate) frames: BTreeMap<WindowId, Frame>,
    /// The notes, in turn.
    pub(crate) notes: Vec<Note>,
    /// Whether the render thread is to end.
    pub(crate) ending: bool,
}

/// The hand-over: the UI thread puts, the render thread takes.
#[derive(Debug)]
pub(crate) struct Handover {
    waiting: Mutex<Waiting>,
    waker: Waker,
}

impl Handover {
    /// A hand-over that wakes the render thread through `waker`.
    pub(crate) fn new(waker: Waker) -> Self {
        Self { waiting: Mutex::new(Waiting::default()), waker }
    }

    /// Hands `frame` of `window` over, joined to the one that waits if
    /// one does. Returns whether one waited.
    pub(crate) fn put(&self, window: WindowId, frame: Frame) -> bool {
        let joined = {
            let mut waiting = self.lock();
            match waiting.frames.get_mut(&window) {
                Some(older) => {
                    older.join(frame);
                    true
                }
                None => {
                    waiting.frames.insert(window, frame);
                    false
                }
            }
        };
        self.waker.wake();
        joined
    }

    /// Hands `note` over. A window closed takes its waiting frame with
    /// it: the notes are taken before the frames, so the frame would
    /// otherwise open it again.
    pub(crate) fn note(&self, note: Note) {
        {
            let mut waiting = self.lock();
            if let Note::Closed(window) = note {
                waiting.frames.remove(&window);
            }
            waiting.notes.push(note);
        }
        self.waker.wake();
    }

    /// Asks the render thread to end.
    pub(crate) fn end(&self) {
        self.lock().ending = true;
        self.waker.wake();
    }

    /// Takes what waits.
    pub(crate) fn take(&self) -> Waiting {
        let mut waiting = self.lock();
        let taken = std::mem::take(&mut *waiting);
        waiting.ending = taken.ending;
        taken
    }

    /// What wakes the render thread.
    pub(crate) fn waker(&self) -> Waker {
        self.waker.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Waiting> {
        // What waits is whole after any panic: each change to it is one
        // call that cannot unwind part way.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
