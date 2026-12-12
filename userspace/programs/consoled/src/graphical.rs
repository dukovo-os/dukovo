// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The graphical console (`--graphical N`, ADR 1120): one console, 7 to
//! 12, that consoled draws nothing on and lends to sessiond(8), which
//! draws the sign-in, lock and secure screens there.
//!
//! This module holds the choices as small functions and the state of the
//! wait for sessiond, so that the host tests cover them: who may borrow
//! the console, what the secure key does in each state, and when
//! consoled lends. `main` acts on the answers, and `lend` makes the loan.
//! The log lines start with "consoled: sessiond" or "consoled: the
//! graphical"; the boot test of the sign-in covers the whole.

use std::time::{Duration, Instant};

use accounts::{FIRST_SERVICE, LAST_SERVICE, SESSION};

/// The first console number the graphical console may have: the text
/// consoles are 1 to 6.
pub const FIRST: usize = 7;

/// The last console number the graphical console may have: Alt+F12.
pub const LAST: usize = 12;

/// How long consoled draws nothing at start while it waits for sessiond
/// to ask for the graphical console.
pub const WAIT: Duration = Duration::from_secs(10);

/// What the bottom line says when sessiond did not ask for the console
/// in time, or is not there to be shown.
pub const NOT_STARTED: &str =
    "The graphical sign-in did not start: service status sessiond tells why.";

/// The index of the console for `--graphical`'s argument `text`, if it
/// names a console from [`FIRST`] to [`LAST`].
pub fn index_of(text: &str) -> Option<usize> {
    let number: usize = text.parse().ok()?;
    (FIRST..=LAST).contains(&number).then(|| number - 1)
}

/// Whether the account numbered `user` is sessiond's: named
/// [`SESSION`] in the passwd file, which `name_of` reads, and numbered
/// as a service's account. A program that only has the name, or only the
/// number, does not borrow the graphical console.
pub fn is_sessiond(user: u32, name_of: impl FnOnce(u32) -> Option<String>) -> bool {
    (FIRST_SERVICE..=LAST_SERVICE).contains(&user)
        && name_of(user).is_some_and(|name| name == SESSION)
}

/// What the secure key does when consoled is raised by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyStep {
    /// Pass the raise to the graphical console's borrower.
    Pass,
    /// Take the front back from the graphical console's borrower, then
    /// show consoled's own menu.
    RecallThenMenu,
    /// Show consoled's own menu, or clear the password prompt.
    Menu,
}

/// What a press of the secure key does. `taken_back` says the press took
/// back a raise consoled had passed, which is so when the borrower it was
/// passed to did not end it; `borrower_in_front` says the graphical
/// console's borrower is the one the key raised consoled over.
pub fn key_step(taken_back: bool, borrower_in_front: bool) -> KeyStep {
    if taken_back {
        KeyStep::RecallThenMenu
    } else if borrower_in_front {
        KeyStep::Pass
    } else {
        KeyStep::Menu
    }
}

/// The graphical console and what consoled waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Graphical {
    /// The console's index.
    pub index: usize,
    /// Until when nothing is drawn, while consoled waits for sessiond
    /// to ask for the console at start.
    waiting_until: Option<Instant>,
    /// Whether the console is lent as soon as sessiond has asked for
    /// it: at start, after the person chose it, and after sessiond
    /// ended while it was the console the person was at.
    wanted: bool,
    /// Whether it is the console the person is at: from the start and
    /// from when they choose it, until they choose a text console.
    shown: bool,
}

impl Graphical {
    /// The console of index `index`, with consoled waiting for sessiond
    /// from `now` for [`WAIT`].
    pub fn new(index: usize, now: Instant) -> Graphical {
        Graphical { index, waiting_until: Some(now + WAIT), wanted: true, shown: true }
    }

    /// Whether consoled draws nothing yet, for sessiond to take the
    /// screens from the boot picture.
    pub fn waiting(&self) -> bool {
        self.waiting_until.is_some()
    }

    /// When [`Graphical::expire`] is next needed.
    pub fn deadline(&self) -> Option<Instant> {
        self.waiting_until
    }

    /// Whether the console is to be lent when sessiond has asked.
    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// Ends the wait if `now` is past it. Returns whether it ended with
    /// no sessiond: the console is then lent only when the person
    /// chooses it.
    pub fn expire(&mut self, now: Instant) -> bool {
        if self.waiting_until.is_none_or(|until| now < until) {
            return false;
        }
        (self.waiting_until, self.wanted, self.shown) = (None, false, false);
        true
    }

    /// The person chose a text console, or raised consoled with the
    /// secure key: consoled draws, and does not lend the console to a
    /// sessiond that asks next, unless `keeps` the wish for it.
    pub fn stop_waiting(&mut self, keeps: bool) {
        self.waiting_until = None;
        self.wanted &= keeps;
        self.shown &= keeps;
    }

    /// The person chose the graphical console.
    pub fn chosen(&mut self) {
        (self.waiting_until, self.wanted, self.shown) = (None, true, true);
    }

    /// sessiond ended: a new one that asks has the console at once if
    /// it was the console the person was at, and a person at a text
    /// console stays there. Returns whether it was.
    pub fn lost(&mut self) -> bool {
        self.wanted = self.shown;
        self.shown
    }

    /// The console is lent, or the screens are another's already.
    pub fn lent(&mut self) {
        (self.waiting_until, self.wanted) = (None, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_numbers_7_to_12_name_the_graphical_console() {
        assert_eq!(index_of("7"), Some(6));
        assert_eq!(index_of("12"), Some(11));
        for refused in ["0", "1", "6", "13", "-7", "", "seven", "7 ", "+"] {
            assert_eq!(index_of(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn sessiond_is_the_account_named_session_numbered_as_a_service() {
        let named = |name: &'static str| move |_| Some(name.to_string());
        assert!(is_sessiond(120, named("session")));
        assert!(is_sessiond(FIRST_SERVICE, named("session")));
        assert!(is_sessiond(LAST_SERVICE, named("session")));
        // Another service, root, a person who took the name, and a
        // number that is no account.
        assert!(!is_sessiond(120, named("windowd")));
        assert!(!is_sessiond(0, named("session")));
        assert!(!is_sessiond(1000, named("session")));
        assert!(!is_sessiond(99, named("session")));
        assert!(!is_sessiond(120, |_| None));
    }

    #[test]
    fn the_name_is_not_read_for_a_number_no_service_has() {
        let never = |_| -> Option<String> { panic!("the passwd file is not read") };
        assert!(!is_sessiond(0, never));
        assert!(!is_sessiond(1000, never));
    }

    #[test]
    fn the_secure_key_is_passed_while_sessiond_is_in_front_and_taken_back_shows_the_menu() {
        assert_eq!(key_step(false, true), KeyStep::Pass);
        assert_eq!(key_step(false, false), KeyStep::Menu);
        assert_eq!(key_step(true, true), KeyStep::RecallThenMenu);
        // A raise that stood passed is taken back whatever consoled
        // thinks of the front.
        assert_eq!(key_step(true, false), KeyStep::RecallThenMenu);
    }

    #[test]
    fn consoled_waits_ten_seconds_for_sessiond_and_then_lends_only_when_chosen() {
        let start = Instant::now();
        let mut graphical = Graphical::new(6, start);
        assert!(graphical.waiting() && graphical.wanted());
        assert_eq!(graphical.deadline(), Some(start + WAIT));
        assert!(!graphical.expire(start + WAIT - Duration::from_millis(1)));
        assert!(graphical.waiting());
        assert!(graphical.expire(start + WAIT));
        assert!(!graphical.waiting() && !graphical.wanted());
        // Said once.
        assert!(!graphical.expire(start + WAIT * 2));
        // The person chooses it (Ctrl+Alt+F7, the menu).
        graphical.chosen();
        assert!(graphical.wanted() && !graphical.waiting());
        graphical.lent();
        assert!(!graphical.wanted());
    }

    #[test]
    fn a_lent_console_ends_the_wait_and_a_lost_sessiond_is_replaced_at_once() {
        let mut graphical = Graphical::new(6, Instant::now());
        graphical.lent();
        assert!(!graphical.waiting() && !graphical.wanted());
        assert!(graphical.lost());
        assert!(graphical.wanted() && !graphical.waiting());
    }

    #[test]
    fn a_person_at_a_text_console_stays_there_when_sessiond_ends() {
        let mut graphical = Graphical::new(6, Instant::now());
        graphical.lent();
        graphical.stop_waiting(false);
        assert!(!graphical.lost());
        assert!(!graphical.wanted());
        // The secure key's menu over the graphical console keeps it.
        graphical.chosen();
        graphical.lent();
        graphical.stop_waiting(true);
        assert!(graphical.lost() && graphical.wanted());
    }

    #[test]
    fn a_text_console_ends_the_wait_and_the_wish_for_the_graphical_one() {
        let mut graphical = Graphical::new(6, Instant::now());
        graphical.stop_waiting(false);
        assert!(!graphical.waiting() && !graphical.wanted());
        // The secure key ends the wait and keeps the wish.
        let mut graphical = Graphical::new(6, Instant::now());
        graphical.stop_waiting(true);
        assert!(!graphical.waiting() && graphical.wanted());
    }
}
