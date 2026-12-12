// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Idle: when the session in front locks and the screens turn off
//! (section 4.5 of the design, ADR 1124).
//!
//! The kernel keeps the time of the last key, button, motion or touch
//! (INPUT_LAST), whoever read it. sessiond asks it, works out the next
//! step from it, and sets one timer for that step; when the timer fires
//! it asks again, since input that came since moves every step on.
//! Nothing polls. While a text console is in front, a session's clock
//! runs from the moment the graphical console left the front, and input
//! there renews nothing: working at a console never keeps a desktop
//! unlocked. The dimming before the screens turn off comes with the
//! backlights (L2b).

use crate::sessions::Number;

/// A second, in nanoseconds.
const SECOND: u64 = 1_000_000_000;

/// What the machine sets (session.toml(5)), in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Machine {
    /// The longest any session stays unlocked without input, whatever
    /// the person set and whatever holds idle off; none by default.
    pub lock_after_most: Option<u32>,
    /// Screens off without input while a session is in front; 0 never.
    pub screen_off: u32,
    /// Screens off without input at the sign-in and lock screens; 0
    /// never.
    pub sign_in_screen_off: u32,
}

impl Default for Machine {
    fn default() -> Machine {
        Machine { lock_after_most: None, screen_off: 600, sign_in_screen_off: 60 }
    }
}

/// What shows, as idle sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    /// sessiond's own screens: the sign-in, a lock, a note.
    Own,
    /// Session `number`, unlocked, in front.
    Session {
        /// The session.
        number: Number,
        /// The person's lock time in seconds; 0 for never.
        lock_after: u32,
        /// Whether a window of the session holds idle off.
        inhibited: bool,
    },
    /// A text console, in front since `since`, left from session
    /// `number`, unlocked, whose lock clock runs from then.
    Console {
        /// The session.
        number: Number,
        /// The person's lock time in seconds; 0 for never.
        lock_after: u32,
        /// When the graphical console left the front.
        since: u64,
    },
    /// A text console, with no unlocked session behind it: nothing of
    /// sessiond's to step.
    Nothing,
}

/// A step idle takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The session locks.
    Lock(Number),
    /// The screens turn off.
    ScreensOff,
}

/// The next step for what shows, given the last input at `last`, and
/// when it is due, on the monotonic clock. With the screens off, only a
/// lock is left to come.
pub fn next(
    machine: &Machine,
    showing: Showing,
    last: u64,
    screens_off: bool,
) -> Option<(u64, Step)> {
    let after = |base: u64, seconds: u32| base.saturating_add(u64::from(seconds) * SECOND);
    let mut steps: Vec<(u64, Step)> = Vec::new();
    match showing {
        Showing::Own if !screens_off && machine.sign_in_screen_off > 0 => {
            steps.push((after(last, machine.sign_in_screen_off), Step::ScreensOff));
        }
        Showing::Own | Showing::Nothing => {}
        Showing::Session { number, lock_after, inhibited } => {
            // An inhibit holds the person's own time and the screens,
            // but not the machine's most.
            if !inhibited && lock_after > 0 {
                steps.push((after(last, lock_after), Step::Lock(number)));
            }
            if let Some(most) = machine.lock_after_most {
                steps.push((after(last, most), Step::Lock(number)));
            }
            if !inhibited && !screens_off && machine.screen_off > 0 {
                steps.push((after(last, machine.screen_off), Step::ScreensOff));
            }
        }
        Showing::Console { number, lock_after, since } => {
            let own = (lock_after > 0).then_some(lock_after);
            let most = match (own, machine.lock_after_most) {
                (Some(own), Some(most)) => Some(own.min(most)),
                (own, most) => own.or(most),
            };
            if let Some(seconds) = most {
                steps.push((after(since, seconds), Step::Lock(number)));
            }
        }
    }
    // A lock before the screens off at the same moment: the screens then
    // turn on to the lock screen.
    steps.into_iter().min_by_key(|&(at, step)| (at, step == Step::ScreensOff))
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = SECOND;

    fn front(lock_after: u32, inhibited: bool) -> Showing {
        Showing::Session { number: 40, lock_after, inhibited }
    }

    #[test]
    fn the_session_in_front_locks_after_its_time_and_the_screens_go_off_after_theirs() {
        let machine = Machine::default();
        assert_eq!(
            next(&machine, front(300, false), 10 * S, false),
            Some((310 * S, Step::Lock(40)))
        );
        // With the lock later than the screens, the screens go first.
        assert_eq!(
            next(&machine, front(900, false), 10 * S, false),
            Some((610 * S, Step::ScreensOff))
        );
        // Screens off already: the lock is still to come.
        assert_eq!(
            next(&machine, front(900, false), 10 * S, true),
            Some((910 * S, Step::Lock(40)))
        );
        // Never locking: only the screens.
        assert_eq!(next(&machine, front(0, false), 0, false), Some((600 * S, Step::ScreensOff)));
        assert_eq!(next(&machine, front(0, false), 0, true), None);
    }

    #[test]
    fn an_inhibit_holds_idle_but_not_the_machine_s_most() {
        let mut machine = Machine::default();
        assert_eq!(next(&machine, front(300, true), 0, false), None);
        machine.lock_after_most = Some(1800);
        assert_eq!(next(&machine, front(300, true), 0, false), Some((1800 * S, Step::Lock(40))));
        // The most is below the person's time.
        assert_eq!(next(&machine, front(3600, false), 0, true), Some((1800 * S, Step::Lock(40))));
    }

    #[test]
    fn the_sign_in_screen_turns_off_after_a_minute() {
        let machine = Machine::default();
        assert_eq!(next(&machine, Showing::Own, 5 * S, false), Some((65 * S, Step::ScreensOff)));
        assert_eq!(next(&machine, Showing::Own, 5 * S, true), None);
        assert_eq!(next(&machine, Showing::Nothing, 5 * S, false), None);
    }

    #[test]
    fn screens_set_to_0_never_turn_off() {
        let machine = Machine { screen_off: 0, sign_in_screen_off: 0, ..Machine::default() };
        assert_eq!(next(&machine, Showing::Own, 5 * S, false), None);
        assert_eq!(next(&machine, front(0, false), 0, false), None);
        // The lock still comes on the person's time.
        assert_eq!(next(&machine, front(300, false), 0, false), Some((300 * S, Step::Lock(40))));
    }

    #[test]
    fn at_a_text_console_the_clock_runs_from_when_the_desktop_left() {
        let mut machine = Machine::default();
        let away = |lock_after| Showing::Console { number: 40, lock_after, since: 100 * S };
        // Input at the console, at 1000 s, renews nothing.
        assert_eq!(next(&machine, away(300), 1000 * S, false), Some((400 * S, Step::Lock(40))));
        assert_eq!(next(&machine, away(0), 1000 * S, false), None);
        machine.lock_after_most = Some(120);
        assert_eq!(next(&machine, away(300), 1000 * S, false), Some((220 * S, Step::Lock(40))));
        assert_eq!(next(&machine, away(0), 1000 * S, false), Some((220 * S, Step::Lock(40))));
    }

    #[test]
    fn a_lock_and_the_screens_off_at_once_lock_first() {
        let machine = Machine { screen_off: 300, ..Machine::default() };
        assert_eq!(next(&machine, front(300, false), 0, false), Some((300 * S, Step::Lock(40))));
    }
}
