// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Mouse keys: the number pad moves the pointer and presses its
//! buttons, for a person who uses no mouse (ADR 0893).
//!
//! While mouse keys are on, the pad's keys are the desktop's and reach
//! no program. This module is what they mean: it is told each key
//! ([`MouseKeys::key`]) and the time ([`MouseKeys::moved`]), and says
//! what the pointer does. It knows of no screen and no window; what it
//! says goes the way a mouse's motion and buttons go.
//!
//! A direction key moves the pointer one point when it is pressed.
//! Held past the delay a held key waits before it repeats, the pointer
//! moves on by itself, slowly at first and faster the longer the key
//! is held, up to the speed the person set. With Shift it stays slow,
//! for fine work.

use input::abi::{
    KEY_KP0, KEY_KP1, KEY_KP2, KEY_KP3, KEY_KP4, KEY_KP5, KEY_KP6, KEY_KP7, KEY_KP8, KEY_KP9,
    KEY_KPASTERISK, KEY_KPDOT, KEY_KPMINUS, KEY_KPPLUS, KEY_KPSLASH,
};

/// The speed the pointer starts at, and keeps with Shift, in logical
/// pixels a second.
const SLOW: f64 = 20.0;

/// The least and the most of `keyboard.mouse_keys_speed`, and what it is unless
/// set, in points a second.
pub const SPEED_LEAST: u32 = 100;
pub const SPEED_MOST: u32 = 4000;
pub const SPEED_BUILT: u32 = 600;

/// The most of `keyboard.mouse_keys_ramp_ms`, and what it is unless set.
pub const RAMP_MOST_MS: u32 = 5000;
pub const RAMP_BUILT_MS: u32 = 1500;

/// How long after one step of a pointer that moves by itself the next
/// is due: as often as a mouse says where it went.
const STEP_NS: u64 = 8 * NS_IN_MS;

const NS_IN_MS: u64 = 1_000_000;
const NS_IN_S: f64 = 1e9;

/// A button of the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Button {
    #[default]
    Left,
    Middle,
    Right,
}

impl Button {
    /// What is said when the button is chosen.
    pub fn said(self) -> &'static str {
        match self {
            Button::Left => "left button",
            Button::Middle => "middle button",
            Button::Right => "right button",
        }
    }
}

/// What the pointer does for a key of the pad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Does {
    /// Moves by this much, in points.
    Move(f64, f64),
    /// A button goes down.
    Down(Button),
    /// A button comes up.
    Up(Button),
    /// The screen reader says this.
    Say(&'static str),
}

/// What a key of the pad is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pad {
    /// Moves the pointer: one of the eight directions, by its place
    /// among [`DIRECTIONS`].
    Direction(usize),
    /// Presses the chosen button and lets it go.
    Click,
    /// Does that twice.
    Twice,
    /// Presses the chosen button and holds it.
    Hold,
    /// Lets the held button go.
    LetGo,
    /// Chooses a button.
    Choose(Button),
}

/// The direction keys, each with where it moves the pointer: right and
/// down are positive.
const DIRECTIONS: [(u16, (i8, i8)); 8] = [
    (KEY_KP1, (-1, 1)),
    (KEY_KP2, (0, 1)),
    (KEY_KP3, (1, 1)),
    (KEY_KP4, (-1, 0)),
    (KEY_KP6, (1, 0)),
    (KEY_KP7, (-1, -1)),
    (KEY_KP8, (0, -1)),
    (KEY_KP9, (1, -1)),
];

/// What the key of `code` is for, if it is one of the pad's that mouse
/// keys take.
fn pad(code: u16) -> Option<Pad> {
    if let Some(place) = DIRECTIONS.iter().position(|(key, _)| *key == code) {
        return Some(Pad::Direction(place));
    }
    match code {
        KEY_KP5 => Some(Pad::Click),
        KEY_KPPLUS => Some(Pad::Twice),
        KEY_KP0 => Some(Pad::Hold),
        KEY_KPDOT => Some(Pad::LetGo),
        KEY_KPSLASH => Some(Pad::Choose(Button::Left)),
        KEY_KPASTERISK => Some(Pad::Choose(Button::Middle)),
        KEY_KPMINUS => Some(Pad::Choose(Button::Right)),
        _ => None,
    }
}

/// How fast the pointer may go, as the person set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// The speed it reaches, in points a second.
    pub speed: u32,
    /// How long it takes to reach it, in milliseconds.
    pub ramp_ms: u32,
    /// How long a held key waits before the pointer moves on by
    /// itself, in milliseconds: the keyboard's delay before a repeat.
    pub delay_ms: u32,
}

impl Pace {
    /// How far the pointer has gone by itself when a direction key
    /// has been held for `held_ns`, in points: nothing through
    /// the delay, then from slow to the full speed over the ramp, and
    /// at the full speed from there; slow throughout if `fine`.
    fn gone(&self, held_ns: u64, fine: bool) -> f64 {
        let delay_ns = u64::from(self.delay_ms) * NS_IN_MS;
        let moving = held_ns.saturating_sub(delay_ns) as f64 / NS_IN_S;
        let full = f64::from(self.speed.clamp(SPEED_LEAST, SPEED_MOST)).max(SLOW);
        if fine {
            return SLOW * moving;
        }
        let ramp = f64::from(self.ramp_ms.min(RAMP_MOST_MS)) / 1000.0;
        if moving >= ramp {
            // The ramp's own distance is that of its mean speed.
            return (SLOW + full) / 2.0 * ramp + full * (moving - ramp);
        }
        // Speed grows evenly, so distance grows with the square.
        SLOW * moving + (full - SLOW) * moving * moving / (2.0 * ramp)
    }
}

/// Mouse keys, while they are on.
#[derive(Clone, Debug, PartialEq)]
pub struct MouseKeys {
    pace: Pace,
    /// Which of [`DIRECTIONS`]' keys are held.
    held: [bool; 8],
    /// When the direction keys that are held began to move the
    /// pointer, and how far it had gone by itself when it was last
    /// asked ([`MouseKeys::moved`]).
    since: Option<(u64, f64)>,
    /// When the pointer was last asked how far it went.
    asked_ns: u64,
    /// The button the pad's keys press.
    button: Button,
    /// Whether that button is held down.
    holding: bool,
}

impl MouseKeys {
    /// Mouse keys at `pace`, with the left button chosen and no key
    /// held.
    pub fn new(pace: Pace) -> MouseKeys {
        MouseKeys {
            pace,
            held: [false; 8],
            since: None,
            asked_ns: 0,
            button: Button::Left,
            holding: false,
        }
    }

    /// The pace is `pace` from now on.
    pub fn set_pace(&mut self, pace: Pace) {
        self.pace = pace;
    }

    /// Where the held direction keys move the pointer: for each axis
    /// -1, 0 or 1, so that keys that pull against each other move
    /// nothing along it.
    fn heading(&self) -> (f64, f64) {
        let held = DIRECTIONS.iter().zip(self.held).filter(|(_, held)| *held);
        let (x, y) = held.fold((0, 0), |(x, y), ((_, (dx, dy)), _)| (x + dx, y + dy));
        (f64::from(x.signum()), f64::from(y.signum()))
    }

    /// The key of `code` was pressed or let go at `now_ns`. Returns
    /// what the pointer does for it, or nothing if the key is not one
    /// that mouse keys take: it is then a key like any other.
    pub fn key(&mut self, code: u16, pressed: bool, now_ns: u64) -> Option<Vec<Does>> {
        let pad = pad(code)?;
        let mut does = Vec::new();
        match pad {
            Pad::Direction(place) => {
                if pressed == self.held[place] {
                    return Some(does);
                }
                self.held[place] = pressed;
                if pressed {
                    let (_, (x, y)) = DIRECTIONS[place];
                    does.push(Does::Move(f64::from(x), f64::from(y)));
                }
                // The keys held changed: the pointer starts over,
                // slowly, in the direction they give now.
                let any = self.held.contains(&true);
                self.since = any.then_some((now_ns, 0.0));
                self.asked_ns = now_ns;
            }
            _ if !pressed => {}
            Pad::Click | Pad::Twice => {
                if core::mem::take(&mut self.holding) {
                    // A press ends a drag: the button comes up.
                    does.push(Does::Up(self.button));
                } else {
                    let times = if pad == Pad::Twice { 2 } else { 1 };
                    for _ in 0..times {
                        does.extend([Does::Down(self.button), Does::Up(self.button)]);
                    }
                }
            }
            Pad::Hold => {
                if !core::mem::replace(&mut self.holding, true) {
                    does.extend([Does::Down(self.button), Does::Say("held")]);
                }
            }
            Pad::LetGo => does.extend(self.let_go()),
            Pad::Choose(button) => {
                does.extend(self.let_go());
                self.button = button;
                does.push(Does::Say(button.said()));
            }
        }
        Some(does)
    }

    /// Lets the held button go, if one is held.
    fn let_go(&mut self) -> Vec<Does> {
        if core::mem::take(&mut self.holding) {
            vec![Does::Up(self.button), Does::Say("let go")]
        } else {
            Vec::new()
        }
    }

    /// Whether a direction key is held.
    #[cfg(test)]
    fn moving(&self) -> bool {
        self.since.is_some()
    }

    /// When the pointer is next to be asked how far it went
    /// ([`MouseKeys::moved`]), on the clock of the keys' times, while a
    /// direction key is held: once the delay is over, and a step after
    /// it was last asked.
    pub fn due(&self) -> Option<u64> {
        let (began, _) = self.since?;
        let delay_ns = u64::from(self.pace.delay_ms) * NS_IN_MS;
        Some((began + delay_ns).max(self.asked_ns + STEP_NS))
    }

    /// How far the pointer went by itself since this was last asked,
    /// at `now_ns`, in points: `fine` while Shift is held.
    pub fn moved(&mut self, now_ns: u64, fine: bool) -> (f64, f64) {
        let Some((began, before)) = self.since else { return (0.0, 0.0) };
        let gone = self.pace.gone(now_ns.saturating_sub(began), fine).max(before);
        self.since = Some((began, gone));
        self.asked_ns = self.asked_ns.max(now_ns);
        let (x, y) = self.heading();
        // Two axes at once go no faster than one.
        let share = if x != 0.0 && y != 0.0 { core::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
        let step = (gone - before) * share;
        (x * step, y * step)
    }

    /// Mouse keys are turned off, or the desktop is no longer in
    /// front: no key is held any more. Returns the button to let go
    /// of, if one was held down.
    pub fn end(&mut self) -> Option<Button> {
        self.held = [false; 8];
        self.since = None;
        core::mem::take(&mut self.holding).then_some(self.button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACE: Pace = Pace { speed: 600, ramp_ms: 1500, delay_ms: 250 };
    const MS: u64 = NS_IN_MS;

    fn keys() -> MouseKeys {
        MouseKeys::new(PACE)
    }

    fn near(one: (f64, f64), other: (f64, f64)) -> bool {
        (one.0 - other.0).abs() < 1e-6 && (one.1 - other.1).abs() < 1e-6
    }

    #[test]
    fn a_key_that_is_not_the_pads_is_a_key_like_any_other() {
        let mut keys = keys();
        // Enter of the pad, and a letter.
        assert_eq!(keys.key(96, true, 0), None);
        assert_eq!(keys.key(30, true, 0), None);
        assert!(!keys.moving());
    }

    #[test]
    fn a_tap_moves_one_pixel_in_the_keys_direction() {
        let mut keys = keys();
        assert_eq!(keys.key(KEY_KP6, true, 0), Some(vec![Does::Move(1.0, 0.0)]));
        // Let go within the delay: nothing more.
        assert!(near(keys.moved(100 * MS, false), (0.0, 0.0)));
        assert_eq!(keys.key(KEY_KP6, false, 100 * MS), Some(vec![]));
        assert!(!keys.moving());
        assert!(near(keys.moved(900 * MS, false), (0.0, 0.0)));
        // Each of the eight goes its own way.
        let ways: Vec<Does> = [KEY_KP7, KEY_KP8, KEY_KP9, KEY_KP4, KEY_KP1, KEY_KP2, KEY_KP3]
            .into_iter()
            .flat_map(|key| {
                let does = keys.key(key, true, 0).unwrap();
                keys.key(key, false, 0);
                does
            })
            .collect();
        let moves = [(-1, -1), (0, -1), (1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1)];
        assert_eq!(ways, moves.map(|(x, y)| Does::Move(f64::from(x), f64::from(y))));
    }

    #[test]
    fn a_held_key_moves_the_pointer_faster_the_longer_it_is_held() {
        let mut keys = keys();
        keys.key(KEY_KP6, true, 0);
        assert!(keys.moving());
        // Through the delay nothing; then slowly: after 100 ms of
        // moving, 2 pixels at the start's speed and a little more.
        assert!(near(keys.moved(250 * MS, false), (0.0, 0.0)));
        let first = keys.moved(350 * MS, false);
        assert!(first.0 > 2.0 && first.0 < 4.5 && first.1 == 0.0, "{first:?}");
        // By the ramp's end it has gone the ramp's mean speed times
        // its length, and then goes at the full speed.
        let ramp = keys.moved(1750 * MS, false);
        assert!(near((first.0 + ramp.0, 0.0), (465.0, 0.0)), "{ramp:?}");
        assert!(near(keys.moved(2750 * MS, false), (600.0, 0.0)));
        // A clock that went back moves nothing, and nothing twice.
        assert!(near(keys.moved(2000 * MS, false), (0.0, 0.0)));
        assert!(near(keys.moved(2750 * MS, false), (0.0, 0.0)));
    }

    #[test]
    fn the_pointer_is_asked_after_the_delay_and_then_a_step_at_a_time() {
        let mut keys = keys();
        assert_eq!(keys.due(), None);
        keys.key(KEY_KP6, true, 1000 * MS);
        assert_eq!(keys.due(), Some(1250 * MS));
        keys.moved(1250 * MS, false);
        assert_eq!(keys.due(), Some(1258 * MS));
        keys.moved(1300 * MS, false);
        assert_eq!(keys.due(), Some(1308 * MS));
        // With no direction key held it is asked no more.
        keys.key(KEY_KP6, false, 1310 * MS);
        assert_eq!(keys.due(), None);
    }

    #[test]
    fn with_shift_the_pointer_stays_slow() {
        let mut keys = keys();
        keys.key(KEY_KP2, true, 0);
        assert!(near(keys.moved(1250 * MS, true), (0.0, 20.0)));
        assert!(near(keys.moved(2250 * MS, true), (0.0, 20.0)));
    }

    #[test]
    fn two_keys_move_along_both_and_no_faster() {
        let mut keys = keys();
        keys.key(KEY_KP6, true, 0);
        keys.key(KEY_KP2, true, 0);
        let (x, y) = keys.moved(1250 * MS, true);
        assert!(near((x, y), (20.0 / 2f64.sqrt(), 20.0 / 2f64.sqrt())));
        // A diagonal key is the same as its two.
        let mut diagonal = MouseKeys::new(PACE);
        diagonal.key(KEY_KP3, true, 0);
        assert!(near(diagonal.moved(1250 * MS, true), (x, y)));
        // Keys that pull against each other move nothing; when one is
        // let go the other starts over.
        let mut against = MouseKeys::new(PACE);
        against.key(KEY_KP4, true, 0);
        against.key(KEY_KP6, true, 0);
        assert!(near(against.moved(5000 * MS, false), (0.0, 0.0)));
        against.key(KEY_KP4, false, 5000 * MS);
        assert!(near(against.moved(5250 * MS, false), (0.0, 0.0)));
        assert!(against.moved(5350 * MS, false).0 > 2.0);
    }

    #[test]
    fn five_presses_the_chosen_button_and_plus_does_it_twice() {
        let mut keys = keys();
        let (down, up) = (Does::Down(Button::Left), Does::Up(Button::Left));
        assert_eq!(keys.key(KEY_KP5, true, 0), Some(vec![down, up]));
        assert_eq!(keys.key(KEY_KP5, false, 0), Some(vec![]));
        assert_eq!(keys.key(KEY_KPPLUS, true, 0), Some(vec![down, up, down, up]));
        // Another button is chosen, and said.
        assert_eq!(keys.key(KEY_KPMINUS, true, 0), Some(vec![Does::Say("right button")]));
        assert_eq!(
            keys.key(KEY_KP5, true, 0),
            Some(vec![Does::Down(Button::Right), Does::Up(Button::Right)])
        );
        assert_eq!(keys.key(KEY_KPASTERISK, true, 0), Some(vec![Does::Say("middle button")]));
        assert_eq!(keys.key(KEY_KPSLASH, true, 0), Some(vec![Does::Say("left button")]));
    }

    #[test]
    fn a_button_is_held_across_moves_until_it_is_let_go() {
        let mut keys = keys();
        let down = vec![Does::Down(Button::Left), Does::Say("held")];
        assert_eq!(keys.key(KEY_KP0, true, 0), Some(down));
        // Held already: nothing more.
        assert_eq!(keys.key(KEY_KP0, true, 0), Some(vec![]));
        assert_eq!(keys.key(KEY_KP6, true, 0), Some(vec![Does::Move(1.0, 0.0)]));
        let up = vec![Does::Up(Button::Left), Does::Say("let go")];
        assert_eq!(keys.key(KEY_KPDOT, true, 0), Some(up));
        assert_eq!(keys.key(KEY_KPDOT, true, 0), Some(vec![]));
        // Five ends a drag too, and choosing a button lets the held
        // one go first.
        keys.key(KEY_KP0, true, 0);
        assert_eq!(keys.key(KEY_KP5, true, 0), Some(vec![Does::Up(Button::Left)]));
        keys.key(KEY_KP0, true, 0);
        assert_eq!(
            keys.key(KEY_KPMINUS, true, 0),
            Some(vec![Does::Up(Button::Left), Does::Say("let go"), Does::Say("right button")])
        );
    }

    #[test]
    fn at_the_end_no_key_is_held_and_the_held_button_is_given_back() {
        let mut keys = keys();
        keys.key(KEY_KP0, true, 0);
        keys.key(KEY_KP8, true, 0);
        assert_eq!(keys.end(), Some(Button::Left));
        assert!(!keys.moving());
        assert_eq!(keys.end(), None);
        assert!(near(keys.moved(9000 * MS, false), (0.0, 0.0)));
    }

    #[test]
    fn the_pace_is_held_to_what_may_be_set() {
        // No ramp: the full speed from the delay's end. More than the
        // most is the most.
        let mut keys = MouseKeys::new(Pace { speed: 90_000, ramp_ms: 0, delay_ms: 0 });
        keys.key(KEY_KP6, true, 0);
        assert!(near(keys.moved(1000 * MS, false), (4000.0, 0.0)));
        let mut slow = MouseKeys::new(Pace { speed: 1, ramp_ms: 0, delay_ms: 0 });
        slow.key(KEY_KP6, true, 0);
        assert!(near(slow.moved(1000 * MS, false), (100.0, 0.0)));
    }
}
