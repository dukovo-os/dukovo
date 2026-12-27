// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From keys, presses and swipes to turns.

use dukui::layout::{Point, Vector};
use dukui::widget::{KeyCode, PointerButton, PointerEvent, PointerKind, PointerPhase};

use crate::rules::{Direction, Player};

/// How far a finger goes for a turn, in cells and at least in pixels.
const SWIPE: f64 = 1.0;
const LEAST_SWIPE: f64 = 18.0;

/// Which key steers which snake where.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Steering(Vec<(KeyCode, Player, Direction)>);

impl Steering {
    pub(crate) fn new(keys: impl IntoIterator<Item = (KeyCode, Player, Direction)>) -> Steering {
        Steering(keys.into_iter().collect())
    }

    /// What the key at `code` steers.
    pub(super) fn of(&self, code: KeyCode) -> Option<(Player, Direction)> {
        self.0.iter().find(|(key, ..)| *key == code).map(|&(_, player, way)| (player, way))
    }

    /// The keys that steer.
    pub(crate) fn keys(&self) -> impl Iterator<Item = KeyCode> {
        self.0.iter().map(|(key, ..)| *key)
    }
}

/// Where a press or a swipe wants the snake to go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Aim {
    /// To this place.
    Place(Point),
    /// This way.
    Way(Vector),
}

/// The finger on the garden, and from where its next swipe is measured.
#[derive(Debug, Default)]
pub(super) struct Swipe {
    from: Option<Point>,
    /// Whether it swiped since it came down, so that lifting it is no press.
    swiped: bool,
}

impl Swipe {
    /// What `pointer` asks for: a button's press at once, a finger's swipe
    /// for every cell it goes, and a finger's tap when it lifts.
    pub(super) fn hear(&mut self, pointer: &PointerEvent, cell: f64) -> Option<Aim> {
        let at = pointer.position();
        let finger = pointer.kind() == PointerKind::Touch;
        match pointer.phase() {
            PointerPhase::Down if !finger => {
                // The other buttons are for menus. A pen has none.
                let first = pointer.button().is_none_or(|one| one == PointerButton::Primary);
                first.then_some(Aim::Place(at))
            }
            PointerPhase::Down => {
                *self = Swipe { from: Some(at), swiped: false };
                None
            }
            PointerPhase::Move if finger => {
                let from = self.from?;
                let by = Vector::new(at.x - from.x, at.y - from.y);
                if by.x.hypot(by.y) < (SWIPE * cell).max(LEAST_SWIPE) {
                    return None;
                }
                *self = Swipe { from: Some(at), swiped: true };
                Some(Aim::Way(by))
            }
            PointerPhase::Up if finger => {
                let tapped = self.from.take().is_some() && !self.swiped;
                tapped.then_some(Aim::Place(at))
            }
            PointerPhase::Cancel => {
                self.from = None;
                None
            }
            _ => None,
        }
    }
}

/// The way that leads from `head`, going `heading`, toward `aim`: along the
/// longer side of the way there, but never straight back, where the shorter
/// one is taken.
pub(super) fn toward(aim: Aim, head: Point, heading: Direction) -> Direction {
    let by = match aim {
        Aim::Place(at) => Vector::new(at.x - head.x, at.y - head.y),
        Aim::Way(by) => by,
    };
    let across = if by.x < 0.0 { Direction::Left } else { Direction::Right };
    let down = if by.y < 0.0 { Direction::Up } else { Direction::Down };
    let (first, second) = if by.x.abs() > by.y.abs() { (across, down) } else { (down, across) };
    if first == heading.back() { second } else { first }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_turns_toward_it_and_never_back() {
        let head = Point::new(100.0, 100.0);
        let way = |x, y, heading| toward(Aim::Place(Point::new(x, y)), head, heading);
        assert_eq!(way(300.0, 90.0, Direction::Up), Direction::Right);
        assert_eq!(way(110.0, 0.0, Direction::Right), Direction::Up);
        // Behind it: round by the side the press is on.
        assert_eq!(way(0.0, 90.0, Direction::Right), Direction::Up);
        assert_eq!(way(0.0, 110.0, Direction::Right), Direction::Down);
        let swipe = Aim::Way(Vector::new(-30.0, 4.0));
        assert_eq!(toward(swipe, head, Direction::Down), Direction::Left);
    }
}
