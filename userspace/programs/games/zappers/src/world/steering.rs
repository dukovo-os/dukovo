// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From keys, the mouse and fingers to what the person does in a step.
//!
//! The ship goes where the mouse went, or under a pointer that can't be
//! held, or a finger's width over a finger. As soon as a key steers, it goes
//! by keys until the pointer moves again.

use dukui::gpu::{InputEvent, PointerLock};
use dukui::layout::Vector;
use dukui::prelude::GameKeys;
use dukui::widget::{
    KeyCode, KeyPhase, KeySet, PointerButton, PointerEvent, PointerId, PointerKind, PointerPhase,
};

use crate::draw::Field;
use crate::preferences::Action;
use crate::rules::{Input, Place, Ship, Steer};

/// How far above a finger the ship flies, in logical pixels, so that the
/// person sees it.
const FINGER: f64 = 64.0;

/// How the person steers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Steering {
    pub(crate) keys: GameKeys<Action>,
    /// How far the ship goes with the mouse; 1 is as far as the mouse.
    pub(crate) mouse: f64,
    /// Whether the ship fires while a key or a button is held; else one
    /// press starts it and the next stops it.
    pub(crate) holds: bool,
}

impl Steering {
    /// The keys the game takes.
    pub(crate) fn keys(&self) -> impl Iterator<Item = KeyCode> {
        let own = Action::ALL.into_iter().flat_map(|action| self.keys.places(action));
        own.flatten().chain([KeyCode::Enter, KeyCode::NumpadEnter])
    }

    /// Whether `event` is a press of the key that pauses.
    pub(super) fn is_pause(&self, event: &InputEvent) -> bool {
        let InputEvent::Key(key) = event else { return false };
        key.phase() == KeyPhase::Down && self.keys.action(key.code()) == Some(Action::Pause)
    }

    /// Which way the keys that are down steer, from -1 to 1 to each side.
    fn way(&self, down: &KeySet) -> (i8, i8) {
        let pressed = |action| i8::from(self.keys.is_down(action, down));
        (
            pressed(Action::Right) - pressed(Action::Left),
            pressed(Action::Down) - pressed(Action::Up),
        )
    }
}

/// What the person holds, and where the pointer wants the ship.
#[derive(Debug, Default)]
pub(super) struct Helm {
    target: Option<Place>,
    /// Whether the first button is down.
    button: bool,
    /// The finger the ship follows.
    finger: Option<PointerId>,
    /// Whether the ship fires from one press to the next.
    fires: bool,
    /// What was asked for since the last step.
    zap: bool,
    go_on: bool,
}

impl Helm {
    /// Takes `event`. The pointer is held or not as `lock` says, and the
    /// ship was last seen at `ship`.
    pub(super) fn hear(
        &mut self,
        event: &InputEvent,
        steering: &Steering,
        (field, lock): (&Field, PointerLock),
        ship: Option<Place>,
    ) {
        match event {
            InputEvent::Key(key) if key.phase() == KeyPhase::Down => {
                match steering.keys.action(key.code()) {
                    Some(Action::Fire) => self.press(),
                    Some(Action::Zap) => self.zap = true,
                    _ => {}
                }
                if matches!(key.code(), KeyCode::Enter | KeyCode::NumpadEnter) {
                    self.go_on = true;
                }
            }
            InputEvent::Pointer(pointer) if pointer.kind() == PointerKind::Touch => {
                self.touch(pointer, field);
            }
            InputEvent::Pointer(pointer) => {
                match (pointer.phase(), pointer.button()) {
                    (PointerPhase::Down, Some(PointerButton::Secondary)) => self.zap = true,
                    (PointerPhase::Down, Some(PointerButton::Primary) | None) => self.press(),
                    _ => {}
                }
                self.button = pointer.phase() != PointerPhase::Cancel
                    && pointer.buttons().contains(PointerButton::Primary);
                if lock == PointerLock::Held {
                    let by = pointer.movement();
                    self.pushed(by, steering.mouse, field, ship);
                } else if pointer.phase() == PointerPhase::Move {
                    self.target = Some(Ship::nearest(field.place_at(pointer.position())));
                }
            }
            _ => {}
        }
    }

    /// The button on the strip was pressed.
    pub(super) fn zap(&mut self) {
        self.zap = true;
    }

    /// The fire key, the first button or a finger came down.
    fn press(&mut self) {
        self.fires = !self.fires;
        self.go_on = true;
    }

    /// The mouse went `by` so many pixels.
    fn pushed(&mut self, by: Vector, mouse: f64, field: &Field, ship: Option<Place>) {
        let Some(from) = self.target.or(ship) else { return };
        if (by.x, by.y) == (0.0, 0.0) {
            return;
        }
        let of = f64::from(Place::UNIT) * mouse / field.unit().max(0.01);
        // Held to a few fields, so that no jump of a device overflows.
        let moved = |by: f64| (by * of).clamp(-1.0e6, 1.0e6) as i32;
        let to = Place { x: from.x + moved(by.x), y: from.y + moved(by.y) };
        self.target = Some(Ship::nearest(to));
    }

    fn touch(&mut self, pointer: &PointerEvent, field: &Field) {
        if pointer.phase() == PointerPhase::Down {
            if self.finger.is_some() {
                self.zap = true;
                return;
            }
            self.go_on = true;
            self.finger = Some(pointer.pointer());
        }
        let own = self.finger == Some(pointer.pointer());
        match pointer.phase() {
            PointerPhase::Down | PointerPhase::Move if own => {
                let above = pointer.position() + Vector::new(0.0, -FINGER);
                self.target = Some(Ship::nearest(field.place_at(above)));
            }
            PointerPhase::Up | PointerPhase::Cancel | PointerPhase::Leave if own => {
                self.finger = None;
            }
            _ => {}
        }
    }

    /// What the person does in a step in which the keys of `down` are down.
    /// What was asked for once is asked for once.
    pub(super) fn input(&mut self, steering: &Steering, down: &KeySet) -> Input {
        let (x, y) = steering.way(down);
        let slow = steering.keys.is_down(Action::Slowly, down);
        if (x, y) != (0, 0) {
            self.target = None;
        }
        let holds = self.button || steering.keys.is_down(Action::Fire, down);
        Input {
            steer: match self.target {
                Some(place) => Steer::To(place),
                None if (x, y) == (0, 0) => Steer::Still,
                None => Steer::Keys { x, y, slow },
            },
            fire: self.finger.is_some() || if steering.holds { holds } else { self.fires },
            zap: std::mem::take(&mut self.zap),
            go_on: std::mem::take(&mut self.go_on),
        }
    }

    /// The ship is gone or the game stands: the next one starts from its own
    /// place, and nothing that was held counts until it is pressed again.
    pub(super) fn let_go(&mut self) {
        *self = Helm { fires: self.fires, ..Helm::default() };
    }

    /// The game goes on after the ring. Nobody saw where the mouse took the
    /// ship until then, so it begins from where the ship is. A finger and a
    /// pointer that can't be held still are where they point.
    pub(super) fn goes_on(&mut self, lock: PointerLock) {
        if self.finger.is_none() && lock != PointerLock::Refused {
            self.target = None;
        }
    }

    /// The ship is another one, which starts from its own place.
    pub(super) fn another_ship(&mut self) {
        self.target = None;
    }
}
