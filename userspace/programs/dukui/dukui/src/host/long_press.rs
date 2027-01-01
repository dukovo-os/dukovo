// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A long press of an element (`gesture.rs`): a finger that rests on one with
//! `.gesture(long_press(..))` for as long as opens a context menu.
//!
//! The nearest element to the finger that has a long press or a menu answers;
//! of both on one, the long press. Until then a ring round the finger says how
//! far it is (`window_tree/pressed.rs`). It counts once: the widgets that had
//! the touch are told that it was canceled, and its lift goes to none.
//! `input.rs` notes the touch and its time.
//!
//! When a finger does nothing, look whether a client's command had just
//! changed the element (`guard.rs`), which the log says.

use std::time::Duration;

use dukui_platform::Platform;

use super::guard::By;
use super::keys::node_at;
use super::{Common, WindowHost};
use crate::gesture::LongPressed;
use crate::layout::Point;
use crate::window_tree::NodeRef;

/// How long a finger rests before the ring shows: a tap is over by then.
const SHOWS_AFTER: u64 = Duration::from_millis(150).as_nanos() as u64;

/// The time from one step of the ring to the next, a refresh of most displays.
const STEP: u64 = Duration::from_millis(16).as_nanos() as u64;

/// A finger that rests on an element with a long press, on the clock the tips
/// go by.
#[derive(Debug)]
pub(super) struct Resting {
    source: NodeRef,
    at: Point,
    began: u64,
    /// When the ring takes its next step.
    steps: u64,
}

impl Resting {
    /// When there is something to do for it.
    pub(super) fn due(&self, long: u64) -> u64 {
        self.steps.min(long)
    }
}

impl WindowHost {
    /// What a finger that touched `chain` at `at` now, the deepest widget
    /// first, may become a long press of.
    pub(super) fn rests_on(&self, chain: &[Vec<usize>], at: Point, now: u64) -> Option<Resting> {
        let view = self.view.as_ref()?;
        let answers = |path: &&Vec<usize>| {
            let node = node_at(view, path);
            let presses = node.is_some_and(|node| node.modifiers.long_press.is_some());
            presses || self.tree.opens_menu(std::slice::from_ref(*path))
        };
        let nearest = chain.iter().find(answers)?;
        node_at(view, nearest)?.modifiers.long_press.as_ref()?;
        let source = self.tree.node_ref(nearest)?;
        Some(Resting { source, at, began: now, steps: now.saturating_add(SHOWS_AFTER) })
    }

    /// Shows how far `rests` is at `now`, which counts at `long`.
    pub(super) fn step_ring(&mut self, rests: &mut Resting, (now, long): (u64, u64)) {
        if now < rests.steps {
            return;
        }
        rests.steps = now.saturating_add(STEP);
        let share = (now - rests.began) as f64 / (long - rests.began).max(1) as f64;
        self.tree.set_long_press(Some((rests.at, share)));
    }

    /// Sends the command of the long press that `rests` came to, made at
    /// `time` by the input's clock. Returns whether there was one: the view may
    /// have none by now.
    pub(super) fn long_pressed<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        rests: &Resting,
        time: Duration,
    ) -> bool {
        let Some(path) = self.tree.find(&rests.source) else { return false };
        let node = self.view.as_ref().and_then(|view| node_at(view, &path));
        let pressed = node.and_then(|node| node.modifiers.long_press.clone());
        let Some(LongPressed { make, .. }) = pressed.map(|pressed| *pressed) else { return false };
        let Some(at) = self.tree.local_point(&path, rests.at) else { return false };
        let mut sent = self.give_up_touch(time);
        sent.push((path, make(at)));
        self.guard.arrives(Some(By::Press(rests.at)));
        self.send(app, &sent);
        self.guard.arrives(None);
        self.lay_out(app);
        true
    }
}
