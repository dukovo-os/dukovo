// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Idle: when the session in front locks, the screens turn off and the
//! machine sleeps (section 4.5 of the design, ADRs 1124 and 1183).
//!
//! The kernel keeps the time of the last key, button, motion or touch
//! (INPUT_LAST), whoever read it. sessiond asks it, works out the next
//! step from it, and sets one timer for that step; when the timer fires
//! it asks again, since input that came since moves every step on.
//! Nothing polls. While a text console is in front, a session's clock
//! runs from the moment the graphical console left the front, and input
//! there renews nothing: working at a console never keeps a desktop
//! unlocked. A panel with a backlight dims [`DIM_BEFORE`] before the
//! screens turn off, and on battery they turn off sooner. The lid, a
//! switch, is no input.
//!
//! The machine sleeps later than the screens turn off, by default on
//! battery alone. At a text console too, where the last input counts, and
//! a window that holds idle off holds the sleep up with it. With the lid
//! closed the machine is only awake for a moment, for what woke it: it
//! sleeps again [`SLEEP_AGAIN`] after.

use crate::sessions::Number;

/// A second, in nanoseconds.
const SECOND: u64 = 1_000_000_000;

/// How long before the screens turn off the backlight dims, in seconds.
pub const DIM_BEFORE: u32 = 15;

/// How often sessiond reads the time of the last input while a session's
/// screens are dimmed, in nanoseconds: it hears none of the session's
/// input, and the person who is back must not wait for the dim to go.
pub const DIMMED_WATCH: u64 = 500_000_000;

/// How long a machine that sleeps when its lid closes stays awake with the
/// lid closed, without input, in seconds: something other than the person
/// woke it.
pub const SLEEP_AGAIN: u32 = 60;

/// What the machine sets (session.toml(5)), in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Machine {
    /// The longest any session stays unlocked without input, whatever
    /// the person set and whatever holds idle off; none by default.
    pub lock_after_most: Option<u32>,
    /// Screens off without input while a session is in front; 0 never.
    pub screen_off: u32,
    /// The same on battery.
    pub screen_off_on_battery: u32,
    /// Screens off without input at the sign-in and lock screens; 0
    /// never.
    pub sign_in_screen_off: u32,
    /// The machine sleeps without input; 0 never.
    pub sleep: u32,
    /// The same on battery.
    pub sleep_on_battery: u32,
}

impl Default for Machine {
    fn default() -> Machine {
        Machine {
            lock_after_most: None,
            screen_off: 600,
            screen_off_on_battery: 300,
            sign_in_screen_off: 60,
            sleep: 0,
            sleep_on_battery: 900,
        }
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

/// The screens and the power, as idle sees them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Screens {
    /// The screens are off.
    pub off: bool,
    /// There is a backlight to dim.
    pub backlight: bool,
    /// Idle dimmed it, when the last input was the one at this time.
    pub dimmed: Option<u64>,
    /// The machine runs on its battery.
    pub on_battery: bool,
    /// The lid is closed, on a machine that sleeps for that.
    pub closed: bool,
    /// Something kept the machine awake when it was last to sleep: it is
    /// not asked again before this time.
    pub awake_until: u64,
}

/// A step idle takes. At one moment a lock comes before a dim, a dim
/// before the screens off, and those before the sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    /// The session locks.
    Lock(Number),
    /// The backlight dims: the screens turn off soon.
    Dim,
    /// The dim is undone: the screens no longer turn off soon, as a
    /// window now holds idle off.
    Undim,
    /// The screens turn off.
    ScreensOff,
    /// The machine sleeps.
    Sleep,
}

/// The next step for what shows, given the last input at `last` and the
/// `screens`, and when it is due, on the monotonic clock. With the
/// screens off, a lock and the sleep are left to come.
pub fn next(
    machine: &Machine,
    showing: Showing,
    last: u64,
    screens: Screens,
) -> Option<(u64, Step)> {
    let after = |base: u64, seconds: u32| base.saturating_add(u64::from(seconds) * SECOND);
    let mut steps: Vec<(u64, Step)> = Vec::new();
    let off = |seconds: u32, steps: &mut Vec<(u64, Step)>| {
        if screens.off || seconds == 0 {
            return;
        }
        steps.push((after(last, seconds), Step::ScreensOff));
        if screens.backlight && screens.dimmed.is_none() && seconds > DIM_BEFORE {
            steps.push((after(last, seconds - DIM_BEFORE), Step::Dim));
        }
    };
    let screen_off =
        if screens.on_battery { machine.screen_off_on_battery } else { machine.screen_off };
    match showing {
        Showing::Own => off(machine.sign_in_screen_off, &mut steps),
        Showing::Nothing => {}
        Showing::Session { number, lock_after, inhibited } => {
            // An inhibit holds the person's own time and the screens,
            // but not the machine's most.
            if !inhibited && lock_after > 0 {
                steps.push((after(last, lock_after), Step::Lock(number)));
            }
            if let Some(most) = machine.lock_after_most {
                steps.push((after(last, most), Step::Lock(number)));
            }
            if !inhibited {
                off(screen_off, &mut steps);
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
    // A dim is undone at once when the person came back since, or when
    // the screens off it warned of no longer comes.
    if let Some(dimmed) = screens.dimmed
        && !screens.off
        && (last > dimmed || !steps.iter().any(|&(_, step)| step == Step::ScreensOff))
    {
        steps.push((last, Step::Undim));
    }
    let inhibited = matches!(showing, Showing::Session { inhibited: true, .. });
    let sleep = if screens.on_battery { machine.sleep_on_battery } else { machine.sleep };
    let sleep = match (screens.closed, sleep) {
        (true, 0) => SLEEP_AGAIN,
        (true, sleep) => sleep.min(SLEEP_AGAIN),
        (false, sleep) => sleep,
    };
    if sleep > 0 && (screens.closed || !inhibited) {
        steps.push((after(last, sleep).max(screens.awake_until), Step::Sleep));
    }
    // A lock before the screens off at the same moment: the screens then
    // turn on to the lock screen.
    steps.into_iter().min_by_key(|&(at, step)| (at, step))
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = SECOND;

    /// Screens on and off, with no backlight, on mains.
    const ON: Screens = Screens {
        off: false,
        backlight: false,
        dimmed: None,
        on_battery: false,
        closed: false,
        awake_until: 0,
    };
    const OFF: Screens = Screens { off: true, ..ON };

    fn front(lock_after: u32, inhibited: bool) -> Showing {
        Showing::Session { number: 40, lock_after, inhibited }
    }

    #[test]
    fn the_session_in_front_locks_after_its_time_and_the_screens_go_off_after_theirs() {
        let machine = Machine::default();
        assert_eq!(next(&machine, front(300, false), 10 * S, ON), Some((310 * S, Step::Lock(40))));
        // With the lock later than the screens, the screens go first.
        assert_eq!(
            next(&machine, front(900, false), 10 * S, ON),
            Some((610 * S, Step::ScreensOff))
        );
        // Screens off already: the lock is still to come.
        assert_eq!(next(&machine, front(900, false), 10 * S, OFF), Some((910 * S, Step::Lock(40))));
        // Never locking: only the screens.
        assert_eq!(next(&machine, front(0, false), 0, ON), Some((600 * S, Step::ScreensOff)));
        assert_eq!(next(&machine, front(0, false), 0, OFF), None);
    }

    #[test]
    fn an_inhibit_holds_idle_but_not_the_machine_s_most() {
        let mut machine = Machine::default();
        assert_eq!(next(&machine, front(300, true), 0, ON), None);
        machine.lock_after_most = Some(1800);
        assert_eq!(next(&machine, front(300, true), 0, ON), Some((1800 * S, Step::Lock(40))));
        // The most is below the person's time.
        assert_eq!(next(&machine, front(3600, false), 0, OFF), Some((1800 * S, Step::Lock(40))));
    }

    #[test]
    fn the_sign_in_screen_turns_off_after_a_minute() {
        let machine = Machine::default();
        assert_eq!(next(&machine, Showing::Own, 5 * S, ON), Some((65 * S, Step::ScreensOff)));
        assert_eq!(next(&machine, Showing::Own, 5 * S, OFF), None);
        assert_eq!(next(&machine, Showing::Nothing, 5 * S, ON), None);
    }

    #[test]
    fn screens_set_to_0_never_turn_off() {
        let machine = Machine { screen_off: 0, sign_in_screen_off: 0, ..Machine::default() };
        assert_eq!(next(&machine, Showing::Own, 5 * S, ON), None);
        assert_eq!(next(&machine, front(0, false), 0, ON), None);
        // The lock still comes on the person's time.
        assert_eq!(next(&machine, front(300, false), 0, ON), Some((300 * S, Step::Lock(40))));
    }

    #[test]
    fn at_a_text_console_the_clock_runs_from_when_the_desktop_left() {
        let mut machine = Machine::default();
        let away = |lock_after| Showing::Console { number: 40, lock_after, since: 100 * S };
        // Input at the console, at 1000 s, renews nothing.
        assert_eq!(next(&machine, away(300), 1000 * S, ON), Some((400 * S, Step::Lock(40))));
        assert_eq!(next(&machine, away(0), 1000 * S, ON), None);
        machine.lock_after_most = Some(120);
        assert_eq!(next(&machine, away(300), 1000 * S, ON), Some((220 * S, Step::Lock(40))));
        assert_eq!(next(&machine, away(0), 1000 * S, ON), Some((220 * S, Step::Lock(40))));
    }

    #[test]
    fn a_backlight_dims_before_the_screens_go_off_and_battery_is_sooner() {
        let machine = Machine::default();
        let lit = Screens { backlight: true, ..ON };
        assert_eq!(next(&machine, front(0, false), 0, lit), Some((585 * S, Step::Dim)));
        let dimmed = Screens { dimmed: Some(0), ..lit };
        assert_eq!(next(&machine, front(0, false), 0, dimmed), Some((600 * S, Step::ScreensOff)));
        let battery = Screens { on_battery: true, ..lit };
        assert_eq!(next(&machine, front(0, false), 0, battery), Some((285 * S, Step::Dim)));
        assert_eq!(next(&machine, Showing::Own, 0, lit), Some((45 * S, Step::Dim)));
        // A lock at the dim's moment comes first.
        assert_eq!(next(&machine, front(585, false), 0, lit), Some((585 * S, Step::Lock(40))));
        // No time to dim in.
        let short = Machine { sign_in_screen_off: DIM_BEFORE, ..machine };
        assert_eq!(next(&short, Showing::Own, 0, lit), Some((15 * S, Step::ScreensOff)));
    }

    #[test]
    fn a_dim_whose_screens_off_no_longer_comes_is_undone() {
        let machine = Machine::default();
        let dimmed = Screens { backlight: true, dimmed: Some(7 * S), ..ON };
        assert_eq!(next(&machine, front(0, true), 7 * S, dimmed), Some((7 * S, Step::Undim)));
        // A lock still to come is no reason to keep it.
        assert_eq!(next(&machine, front(300, true), 7 * S, dimmed), Some((7 * S, Step::Undim)));
        assert_eq!(next(&machine, front(0, true), 7 * S, Screens { off: true, ..dimmed }), None);
    }

    #[test]
    fn a_dim_is_undone_by_input_that_came_after_it() {
        // Dimmed at 585 s for input at 0; the screens go off at 600 s.
        let machine = Machine::default();
        let dimmed = Screens { backlight: true, dimmed: Some(0), ..ON };
        assert_eq!(next(&machine, front(0, false), 0, dimmed), Some((600 * S, Step::ScreensOff)));
        // The person typed at 590 s, which sessiond reads when it next
        // wakes: the dim goes at once, before the new screens off.
        assert_eq!(next(&machine, front(0, false), 590 * S, dimmed), Some((590 * S, Step::Undim)));
        let undone = Screens { dimmed: None, ..dimmed };
        assert_eq!(next(&machine, front(0, false), 590 * S, undone), Some((1175 * S, Step::Dim)));
    }

    #[test]
    fn on_battery_the_machine_sleeps_after_the_screens_went_off() {
        let machine = Machine::default();
        let battery = Screens { on_battery: true, ..OFF };
        assert_eq!(next(&machine, front(0, false), 5 * S, battery), Some((905 * S, Step::Sleep)));
        assert_eq!(next(&machine, Showing::Own, 5 * S, battery), Some((905 * S, Step::Sleep)));
        assert_eq!(next(&machine, Showing::Nothing, 5 * S, battery), Some((905 * S, Step::Sleep)));
        // A film holds idle off, and the sleep with it.
        assert_eq!(next(&machine, front(0, true), 5 * S, battery), None);
        // Not on mains, unless the machine is set to.
        assert_eq!(next(&machine, front(0, false), 5 * S, OFF), None);
        let machine = Machine { sleep: 1800, ..machine };
        assert_eq!(next(&machine, front(0, false), 5 * S, OFF), Some((1805 * S, Step::Sleep)));
    }

    #[test]
    fn a_sleep_something_kept_off_is_asked_again_later() {
        let machine = Machine::default();
        let held = Screens { on_battery: true, awake_until: 960 * S, ..OFF };
        assert_eq!(next(&machine, front(0, false), 0, held), Some((960 * S, Step::Sleep)));
        assert_eq!(next(&machine, front(0, false), 500 * S, held), Some((1400 * S, Step::Sleep)));
    }

    #[test]
    fn a_machine_that_woke_with_its_lid_closed_sleeps_again_soon() {
        let machine = Machine::default();
        let closed = Screens { closed: true, ..OFF };
        assert_eq!(next(&machine, front(0, false), 7 * S, closed), Some((67 * S, Step::Sleep)));
        // A film that plays on under a closed lid keeps nothing awake.
        assert_eq!(next(&machine, front(0, true), 7 * S, closed), Some((67 * S, Step::Sleep)));
        let sooner = Machine { sleep: 20, ..machine };
        assert_eq!(next(&sooner, front(0, false), 7 * S, closed), Some((27 * S, Step::Sleep)));
    }

    #[test]
    fn a_lock_and_the_screens_off_at_once_lock_first() {
        let machine = Machine { screen_off: 300, ..Machine::default() };
        assert_eq!(next(&machine, front(300, false), 0, ON), Some((300 * S, Step::Lock(40))));
    }
}
