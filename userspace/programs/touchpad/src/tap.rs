// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tapping: fingers that touch the pad briefly and lift are a click,
//! and a tap followed at once by a touch is a drag.
//!
//! A tap is one or more fingers down and up within [`TAP_NS`], none of
//! them moving more than [`MOVE_MM`]: one finger the left button, two
//! the right, three the middle; four are no button, and an act of their
//! own. The button goes down as the fingers
//! lift and up once [`TAP_NS`] pass with no new touch, so that a finger
//! that lands within that time continues the same press: it drags,
//! holding the button while it moves, and lifting lets go of it. A
//! finger that lands and lifts again without moving is a second click:
//! the first press goes up and a second goes down and up. So a program
//! never sees a double click before a drag. With the drag lock on, a
//! drag's button stays down after its finger lifts until the next tap.
//!
//! The machine counts fingers, not touches: the engine says how many
//! count in each frame, and whether every one of them landed since the
//! frame before. A thumb, a palm or a hand that typed never counts.

use radix_abi::input::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};

use crate::{Act, MS, Settings, ThreeFingerTap};

/// How long a tap lasts at most, and how long after one a finger may
/// land to drag or to click again.
pub const TAP_NS: u64 = 180 * MS;

/// How far a finger may move in a tap, in millimeters: Chrome OS's
/// distance. libinput's 1.3 mm missed taps recorded on a Dell Inspiron
/// 15 5570, whose fingers roll more than that as they lift.
pub const MOVE_MM: f64 = 2.0;

/// Where a run of taps is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// No finger counts.
    #[default]
    Idle,
    /// Fingers are down that may be a tap: since `began_ns`, and at
    /// most `most` at once.
    Touching {
        /// When the first landed.
        began_ns: u64,
        /// The most that were down at once.
        most: usize,
    },
    /// A tap's button went down as its fingers lifted at `lifted_ns`.
    Tapped {
        /// The button.
        code: u16,
        /// When they lifted.
        lifted_ns: u64,
    },
    /// A finger landed at `began_ns`, soon after a tap: a drag or a
    /// second click.
    Again {
        /// The tap's button, still down.
        code: u16,
        /// When the finger landed.
        began_ns: u64,
    },
    /// The button is held while the fingers move.
    Dragging {
        /// The button.
        code: u16,
    },
    /// The drag's fingers lifted with the drag lock on: the button is
    /// held until the next tap.
    Locked {
        /// The button.
        code: u16,
    },
    /// A finger landed at `began_ns` on a locked drag: lifted at once it
    /// ends the drag, and otherwise the drag goes on.
    Unlocking {
        /// The button.
        code: u16,
        /// When the finger landed.
        began_ns: u64,
    },
    /// What is down is no tap: nothing happens until every finger
    /// lifts, or new fingers land in place of all of them.
    Dead,
}

/// The taps of one touchpad.
#[derive(Debug, Default)]
pub struct Taps {
    state: State,
}

impl Taps {
    /// When a tap's button is to go up, if one is down and no finger
    /// has landed since.
    pub fn due(&self) -> Option<u64> {
        match self.state {
            State::Tapped { lifted_ns, .. } => Some(lifted_ns.saturating_add(TAP_NS)),
            _ => None,
        }
    }

    /// It is `now_ns`: a tap's button goes up if its time is over.
    pub fn tick(&mut self, now_ns: u64, acts: &mut Vec<Act>) {
        if let State::Tapped { code, lifted_ns } = self.state
            && now_ns.saturating_sub(lifted_ns) >= TAP_NS
        {
            acts.push(Act::Button { code, pressed: false });
            self.state = State::Idle;
        }
    }

    /// The touchpad was pressed: a tap under way is none, and a tap's
    /// button that is down goes up first.
    pub fn clicked(&mut self, acts: &mut Vec<Act>) {
        if let Some(code) = self.held() {
            acts.push(Act::Button { code, pressed: false });
        }
        self.state = State::Dead;
    }

    /// Fingers are down that were not seen to land, as after events
    /// were lost: they are no tap.
    pub fn down_unseen(&mut self) {
        if self.held().is_none() {
            self.state = State::Dead;
        }
    }

    /// The button a tap holds down, if one does.
    fn held(&self) -> Option<u16> {
        match self.state {
            State::Tapped { code, .. }
            | State::Again { code, .. }
            | State::Dragging { code }
            | State::Locked { code }
            | State::Unlocking { code, .. } => Some(code),
            State::Idle | State::Touching { .. } | State::Dead => None,
        }
    }

    /// Takes a frame of `time_ns`, in which `fingers` count. `all_new`
    /// says that every one of them landed since the frame before, and
    /// `moved` that one has moved more than [`MOVE_MM`] since it
    /// landed. Taps start only where `may_tap`. Buttons that go down
    /// or up are added to `acts`.
    pub fn take(
        &mut self,
        time_ns: u64,
        fingers: Fingers,
        may_tap: bool,
        settings: &Settings,
        acts: &mut Vec<Act>,
    ) {
        let Fingers { count, all_new, moved, dropped } = fingers;
        let lifted = count == 0;
        // A tap's time runs out while nothing moves too: a finger that
        // lands after a still thumb's long quiet may start the next.
        if let State::Touching { began_ns, .. } = self.state
            && time_ns.saturating_sub(began_ns) > TAP_NS
        {
            self.state = State::Dead;
        }
        self.state = match self.state {
            State::Idle | State::Dead if all_new => {
                if may_tap {
                    State::Touching { began_ns: time_ns, most: count }
                } else {
                    State::Dead
                }
            }
            // A finger that stops counting without lifting, as one the
            // device calls a palm only after it landed, is no tap.
            State::Touching { .. } if moved || dropped => State::Dead,
            State::Touching { .. } if lifted => self.tapped(time_ns, settings, acts),
            State::Touching { began_ns, most } => {
                State::Touching { began_ns, most: most.max(count) }
            }
            State::Tapped { code, .. } if all_new && count == 1 => {
                State::Again { code, began_ns: time_ns }
            }
            State::Tapped { code, .. } | State::Again { code, .. } if count > 1 => {
                // More fingers than a drag: the tap is over, and the
                // fingers may be a tap of their own.
                acts.push(Act::Button { code, pressed: false });
                State::Touching { began_ns: time_ns, most: count }
            }
            State::Again { code, .. } if dropped => {
                acts.push(Act::Button { code, pressed: false });
                State::Dead
            }
            State::Again { code, began_ns } => {
                again(code, began_ns, time_ns, fingers, settings, acts)
            }
            State::Dragging { code } if lifted => drag_lifted(code, settings, acts),
            State::Locked { code } if all_new => State::Unlocking { code, began_ns: time_ns },
            State::Unlocking { code, .. } if dropped => State::Locked { code },
            State::Unlocking { code, began_ns } => {
                if moved || time_ns.saturating_sub(began_ns) > TAP_NS {
                    State::Dragging { code }
                } else if lifted {
                    acts.push(Act::Button { code, pressed: false });
                    State::Idle
                } else {
                    State::Unlocking { code, began_ns }
                }
            }
            State::Dead if lifted => State::Idle,
            state => state,
        };
    }

    /// The fingers of a tap lifted at `time_ns`: its button goes down, if
    /// it is one.
    fn tapped(&self, time_ns: u64, settings: &Settings, acts: &mut Vec<Act>) -> State {
        let State::Touching { most, .. } = self.state else { return State::Idle };
        let code = match (most, settings.three_finger_tap) {
            (1, _) => BTN_LEFT,
            (2, _) => BTN_RIGHT,
            (3, ThreeFingerTap::Middle) => BTN_MIDDLE,
            (4, _) => {
                acts.push(Act::FourTap);
                return State::Idle;
            }
            // Three fingers with the middle click off, and a hand.
            _ => return State::Idle,
        };
        acts.push(Act::Button { code, pressed: true });
        State::Tapped { code, lifted_ns: time_ns }
    }
}

/// The fingers that count in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingers {
    /// How many count.
    pub count: usize,
    /// Whether every one of them landed since the frame before.
    pub all_new: bool,
    /// Whether one has moved more than [`MOVE_MM`] since it landed.
    pub moved: bool,
    /// Whether a touch that counted at the frame before counts no
    /// more, though it did not lift.
    pub dropped: bool,
}

/// A frame of `time_ns` with a finger down that landed at `began_ns`,
/// soon after a tap of `code`: it moved or rested, and drags, or lifted
/// in time, and is a second click.
fn again(
    code: u16,
    began_ns: u64,
    time_ns: u64,
    fingers: Fingers,
    settings: &Settings,
    acts: &mut Vec<Act>,
) -> State {
    let in_time = time_ns.saturating_sub(began_ns) <= TAP_NS;
    if fingers.count == 0 && in_time && !fingers.moved {
        acts.push(Act::Button { code, pressed: false });
        acts.push(Act::Button { code, pressed: true });
        acts.push(Act::Button { code, pressed: false });
        return State::Idle;
    }
    if fingers.count == 0 {
        // It moved, or rested too long to be a click: a drag, however
        // short.
        return drag_lifted(code, settings, acts);
    }
    if fingers.moved || !in_time {
        State::Dragging { code }
    } else {
        State::Again { code, began_ns }
    }
}

/// A drag's fingers lifted: its button goes up, or stays down until the
/// next tap with the drag lock on.
fn drag_lifted(code: u16, settings: &Settings, acts: &mut Vec<Act>) -> State {
    if settings.tap_drag_lock {
        return State::Locked { code };
    }
    acts.push(Act::Button { code, pressed: false });
    State::Idle
}
