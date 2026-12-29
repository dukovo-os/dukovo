// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From keys, the mouse and a finger to what the rules take in a step.

use dukui::gpu::PointerLock;
use dukui::layout::Point;
use dukui::widget::{KeyCode, KeySet, PointerButton, PointerEvent, PointerKind, PointerPhase};

use crate::draw::{Field, length};
use crate::rules::Input;
use crate::rules::field::{UNIT, WIDTH};

/// How far a finger may slip, in pixels, for its touch to send the ball.
const TAP: f64 = 12.0;

/// Which keys do what, by their places, and how the mouse steers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Controls {
    pub(crate) left: Vec<KeyCode>,
    pub(crate) right: Vec<KeyCode>,
    pub(crate) send: Vec<KeyCode>,
    pub(crate) small_steps: Vec<KeyCode>,
    /// How far the paddle goes for the mouse's own motion.
    pub(crate) mouse_speed: f64,
}

impl Controls {
    /// All keys that do something.
    pub(crate) fn keys(&self) -> impl Iterator<Item = KeyCode> {
        [&self.left, &self.right, &self.send, &self.small_steps].into_iter().flatten().copied()
    }

    /// Whether a key that moves the paddle is held.
    pub(super) fn steers(&self, held: &KeySet) -> bool {
        self.left.iter().chain(&self.right).any(|&key| held.contains(key))
    }
}

/// What the hand did since the last step.
#[derive(Clone, Debug, Default)]
pub(super) struct Hand {
    /// Where the mouse wants the paddle, on the field, with the parts of a
    /// unit that its last motion left.
    place: Option<f64>,
    /// Whether that is news for the next step.
    moved: bool,
    sends: bool,
    /// Where a finger came down, while it may still be a tap.
    finger: Option<Point>,
}

impl Hand {
    /// A key that is `down` and sends the ball.
    pub(super) fn send(&mut self) {
        self.sends = true;
    }

    /// Takes `pointer`: a held one by how far it went, any other by where it
    /// is, with the paddle's middle `at` now.
    pub(super) fn point(
        &mut self,
        pointer: &PointerEvent,
        lock: PointerLock,
        field: &Field,
        speed: f64,
        at: i32,
    ) {
        let finger = pointer.kind() == PointerKind::Touch;
        match pointer.phase() {
            PointerPhase::Move if lock == PointerLock::Held && !finger => {
                if field.unit() > 0.0 {
                    let from = self.place.unwrap_or(length(at));
                    let by = pointer.movement().x * speed / field.unit();
                    self.place = Some((from + by).clamp(0.0, WIDTH.into()));
                    self.moved = true;
                }
            }
            PointerPhase::Move => {
                let slipped = |from: Point| {
                    let by = pointer.position() - from;
                    by.x.hypot(by.y) > TAP
                };
                if self.finger.is_some_and(slipped) {
                    self.finger = None;
                }
                self.put_under(pointer, field);
            }
            PointerPhase::Down if finger => {
                self.finger = Some(pointer.position());
                self.put_under(pointer, field);
            }
            PointerPhase::Down => {
                // The other buttons are for menus. A pen has none.
                self.sends |= pointer.button().is_none_or(|one| one == PointerButton::Primary);
            }
            PointerPhase::Up if finger => self.sends |= self.finger.take().is_some(),
            _ => {}
        }
    }

    fn put_under(&mut self, pointer: &PointerEvent, field: &Field) {
        self.place = Some(length(field.across(pointer.position())));
        self.moved = true;
    }

    /// What the next step gets, with the keys that are `held`.
    pub(super) fn input(&mut self, controls: &Controls, held: &KeySet) -> Input {
        let any = |keys: &[KeyCode]| keys.iter().any(|&key| held.contains(key));
        let (left, right) = (any(&controls.left), any(&controls.right));
        if left || right {
            // The mouse goes on from where the keys leave the paddle.
            self.place = None;
        }
        let moved = std::mem::take(&mut self.moved);
        let place = self.place.filter(|_| moved).map(|at| (at * f64::from(UNIT)) as i32);
        let send = std::mem::take(&mut self.sends);
        Input { place, left, right, slow: any(&controls.small_steps), send }
    }

    /// Forgets what the hand did, as after a pause.
    pub(super) fn rest(&mut self) {
        *self = Hand::default();
    }
}
