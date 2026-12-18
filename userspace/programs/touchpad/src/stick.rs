// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A pointing stick's buttons and motion: the middle button scrolls
//! while the stick is pushed, as Linux's libinput has it.
//!
//! windowd(1) gives a [`Stick`] the motion of the stick and the presses
//! of its buttons, and those of the top strip of a touchpad that has the
//! stick's buttons there ([`crate::Act::StickButton`]); it does what the
//! [`StickAct`]s say. The middle button is held back when it goes down,
//! because whether it is a click or the start of a scroll is known only
//! later: a push that adds up to [`PUSH_COUNTS`] scrolls, and letting go
//! quickly without one is a middle click. Every other button passes
//! through at once.

use radix_abi::input::BTN_MIDDLE;

use crate::MS;

/// How much the stick must be pushed while the middle button is held
/// before it scrolls, in counts of |dx| + |dy| added up. A resting
/// finger's drift is smaller, so that a click that wobbles is still a
/// click.
const PUSH_COUNTS: i32 = 3;

/// How long after the middle button went down it may be let go without
/// a push and still be a click: a button held longer than that and not
/// pushed was not meant as one.
const CLICK_NS: u64 = 200 * MS;

/// What the person has set of how the stick feels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How much faster or slower than as built the pointer moves, from
    /// -1 to 1 (`trackpoint.speed`): the mouse's curve, which windowd
    /// runs the stick's [`StickAct::Move`] through, times 2 to this
    /// power.
    pub speed: f64,
    /// Whether the middle button scrolls while the stick is pushed.
    pub middle_scroll: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { speed: 0.0, middle_scroll: true }
    }
}

/// What the stick's motion or a button comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickAct {
    /// The pointer moves `dx` counts right and `dy` down.
    Move {
        /// Rightwards.
        dx: i32,
        /// Downwards.
        dy: i32,
    },
    /// A button of Linux code `code` goes down, or up.
    Button {
        /// BTN_LEFT, BTN_RIGHT or BTN_MIDDLE.
        code: u16,
        /// Whether down.
        pressed: bool,
    },
    /// The view scrolls, in the stick's counts: pushing the stick down
    /// scrolls down (`dy` above 0).
    Scroll {
        /// Along the horizontal axis.
        dx: i32,
        /// Along the vertical axis.
        dy: i32,
    },
    /// The middle button that scrolled was let go.
    ScrollStop,
}

/// The middle button while it is held.
#[derive(Clone, Copy, Debug)]
struct Held {
    /// When it went down.
    since_ns: u64,
    /// How much the stick was pushed since, as |dx| + |dy| added up,
    /// while it did not scroll yet.
    pushed: i32,
    /// Whether the push was enough, so that the motion scrolls.
    scrolling: bool,
}

/// A pointing stick's rules, and whether its middle button is held.
#[derive(Debug)]
pub struct Stick {
    settings: Settings,
    held: Option<Held>,
}

impl Stick {
    /// The rules for a stick, as `settings` has them.
    #[must_use]
    pub fn new(settings: Settings) -> Stick {
        Stick { settings, held: None }
    }

    /// Feels as `settings` has it from here on.
    pub fn set(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// The stick was pushed by `dx` and `dy` counts: what it comes to
    /// is added to `acts`.
    pub fn moved(&mut self, dx: i32, dy: i32, acts: &mut Vec<StickAct>) {
        let Some(held) = &mut self.held else {
            acts.push(StickAct::Move { dx, dy });
            return;
        };
        if !held.scrolling {
            held.pushed =
                held.pushed.saturating_add(dx.saturating_abs().saturating_add(dy.saturating_abs()));
            held.scrolling = held.pushed >= PUSH_COUNTS;
        }
        if held.scrolling {
            acts.push(StickAct::Scroll { dx, dy });
        }
    }

    /// The button of Linux code `code` went down, or up, at `time_ns`:
    /// what it comes to is added to `acts`.
    pub fn button(&mut self, time_ns: u64, code: u16, pressed: bool, acts: &mut Vec<StickAct>) {
        if code == BTN_MIDDLE {
            if pressed && self.settings.middle_scroll {
                self.held = Some(Held { since_ns: time_ns, pushed: 0, scrolling: false });
                return;
            }
            // Held when the setting changed, it ends as it began.
            if !pressed && let Some(held) = self.held.take() {
                Stick::release_middle(held, time_ns, acts);
                return;
            }
        }
        acts.push(StickAct::Button { code, pressed });
    }

    /// Events were lost: a held middle button is forgotten, and nothing
    /// is said of it.
    pub fn let_go(&mut self) {
        self.held = None;
    }

    /// The held middle button went up at `time_ns`.
    fn release_middle(held: Held, time_ns: u64, acts: &mut Vec<StickAct>) {
        if held.scrolling {
            acts.push(StickAct::ScrollStop);
        } else if time_ns.saturating_sub(held.since_ns) <= CLICK_NS {
            acts.push(StickAct::Button { code: BTN_MIDDLE, pressed: true });
            acts.push(StickAct::Button { code: BTN_MIDDLE, pressed: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use radix_abi::input::{BTN_LEFT, BTN_RIGHT};

    use super::*;

    fn press(stick: &mut Stick, time_ns: u64, code: u16, pressed: bool) -> Vec<StickAct> {
        let mut acts = Vec::new();
        stick.button(time_ns, code, pressed, &mut acts);
        acts
    }

    fn push(stick: &mut Stick, dx: i32, dy: i32) -> Vec<StickAct> {
        let mut acts = Vec::new();
        stick.moved(dx, dy, &mut acts);
        acts
    }

    fn click() -> Vec<StickAct> {
        vec![
            StickAct::Button { code: BTN_MIDDLE, pressed: true },
            StickAct::Button { code: BTN_MIDDLE, pressed: false },
        ]
    }

    #[test]
    fn middle_click_within_200_ms() {
        let mut stick = Stick::new(Settings::default());
        assert_eq!(press(&mut stick, 0, BTN_MIDDLE, true), []);
        assert_eq!(press(&mut stick, 199 * MS, BTN_MIDDLE, false), click());
    }

    #[test]
    fn a_middle_held_as_its_scrolling_is_turned_off_ends_as_it_began() {
        let mut stick = Stick::new(Settings::default());
        press(&mut stick, 0, BTN_MIDDLE, true);
        stick.set(Settings { middle_scroll: false, ..Settings::default() });
        assert_eq!(press(&mut stick, 100 * MS, BTN_MIDDLE, false), click());
        assert_eq!(push(&mut stick, 5, 5), [StickAct::Move { dx: 5, dy: 5 }]);
        // From then on the middle is a plain button.
        assert_eq!(press(&mut stick, 200 * MS, BTN_MIDDLE, true), [click()[0]]);
        assert_eq!(push(&mut stick, 5, 5), [StickAct::Move { dx: 5, dy: 5 }]);
    }

    #[test]
    fn middle_held_longer_is_nothing() {
        let mut stick = Stick::new(Settings::default());
        assert_eq!(press(&mut stick, 0, BTN_MIDDLE, true), []);
        assert_eq!(press(&mut stick, 201 * MS, BTN_MIDDLE, false), []);
    }

    #[test]
    fn push_scrolls_down_and_up_then_stops_with_no_click() {
        let mut stick = Stick::new(Settings::default());
        press(&mut stick, 0, BTN_MIDDLE, true);
        assert_eq!(push(&mut stick, 0, 5), [StickAct::Scroll { dx: 0, dy: 5 }]);
        assert_eq!(push(&mut stick, 1, -2), [StickAct::Scroll { dx: 1, dy: -2 }]);
        assert_eq!(press(&mut stick, 50 * MS, BTN_MIDDLE, false), [StickAct::ScrollStop]);
        assert_eq!(push(&mut stick, 1, 1), [StickAct::Move { dx: 1, dy: 1 }]);
    }

    #[test]
    fn motion_adds_up_to_three_counts_before_scrolling() {
        let mut stick = Stick::new(Settings::default());
        press(&mut stick, 0, BTN_MIDDLE, true);
        assert_eq!(push(&mut stick, 1, 0), []);
        assert_eq!(push(&mut stick, 0, -1), []);
        assert_eq!(push(&mut stick, 0, 1), [StickAct::Scroll { dx: 0, dy: 1 }]);
    }

    #[test]
    fn drift_under_three_counts_is_still_a_click() {
        let mut stick = Stick::new(Settings::default());
        press(&mut stick, 0, BTN_MIDDLE, true);
        assert_eq!(push(&mut stick, 1, 1), []);
        assert_eq!(press(&mut stick, 100 * MS, BTN_MIDDLE, false), click());
    }

    #[test]
    fn middle_passes_through_with_middle_scroll_off() {
        let settings = Settings { middle_scroll: false, ..Settings::default() };
        let mut stick = Stick::new(settings);
        assert_eq!(
            press(&mut stick, 0, BTN_MIDDLE, true),
            [StickAct::Button { code: BTN_MIDDLE, pressed: true }]
        );
        assert_eq!(push(&mut stick, 4, 4), [StickAct::Move { dx: 4, dy: 4 }]);
        assert_eq!(
            press(&mut stick, 2 * MS, BTN_MIDDLE, false),
            [StickAct::Button { code: BTN_MIDDLE, pressed: false }]
        );
    }

    #[test]
    fn other_buttons_pass_through_even_while_middle_is_held() {
        let mut stick = Stick::new(Settings::default());
        press(&mut stick, 0, BTN_MIDDLE, true);
        assert_eq!(
            press(&mut stick, MS, BTN_LEFT, true),
            [StickAct::Button { code: BTN_LEFT, pressed: true }]
        );
        assert_eq!(
            press(&mut stick, 2 * MS, BTN_RIGHT, false),
            [StickAct::Button { code: BTN_RIGHT, pressed: false }]
        );
    }

    #[test]
    fn let_go_forgets_a_held_middle_button() {
        let mut stick = Stick::new(Settings::default());
        press(&mut stick, 0, BTN_MIDDLE, true);
        push(&mut stick, 0, 9);
        stick.let_go();
        assert_eq!(push(&mut stick, 2, 2), [StickAct::Move { dx: 2, dy: 2 }]);
    }
}
