// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whose words the person's screen reader and braille display get from
//! sessiond (ADR 1188): those of whoever has the screens, and nobody
//! else's.
//!
//! While sessiond's own screens show, it reads them itself. While a
//! session is in front, what the session's reader has said and shown is
//! passed on, and what another session's has is dropped, so a person who
//! switches users hears only the session they came to, and one who locks
//! the screen hears nothing more of what is behind the lock.
//!
//! The reader is on for sessiond's own screens when the person turned it
//! on, there or in a session, and when it runs for the whole computer,
//! by reader.toml(5) or the kernel flag *speech*: a computer that was
//! installed with speech speaks from its first sign-in.

use display::loan::reader::Readers;

use crate::SECOND;
use crate::sessions::{Number, Sessions};

/// How long readerd has to start or to end once the person asked for it.
/// consoled looks for it every 2 seconds.
const SETTLES: u64 = 10 * SECOND;

/// Who has the screens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    /// Neither sessiond nor a session: a text console shows, or the front
    /// passes from one to the other.
    #[default]
    Nobody,
    /// sessiond's own screens show.
    Own,
    /// This session is in front.
    Session(Number),
}

impl Whose {
    /// Who has them as `sessions` stand.
    pub fn of(sessions: &Sessions) -> Whose {
        match sessions.heard() {
            Some(number) => Whose::Session(number),
            None if sessions.shows_own() => Whose::Own,
            None => Whose::Nobody,
        }
    }
}

/// What is read out, and whose.
#[derive(Debug, Default)]
pub struct ReadOut {
    /// Whether the screen reader reads sessiond's own screens.
    on: bool,
    /// What the person asked for last, and until when consoled may still
    /// tell of what they asked for before.
    asked: Option<(bool, u64)>,
    /// Who read when consoled last said so.
    readers: Readers,
    /// Whose words are read.
    whose: Whose,
    /// Whether sessiond's own page is still to be read whole.
    page: bool,
}

impl ReadOut {
    /// Whether the screen reader is on, as its switch shows it.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The person turned the reader on or off, at `now`. It reads once
    /// consoled tells that readerd listens.
    pub fn turn(&mut self, on: bool, now: u64) {
        self.on = on;
        self.asked = Some((on, now + SETTLES));
    }

    /// consoled told, at `now`, that `readers` read. A reader that began to
    /// listen is on, whoever started it, and one that went away is off; but
    /// where the person has just asked for the other, it is what they asked
    /// for before that began or ended. To whatever began to read,
    /// sessiond's own page is new. A braille display that joins the voice
    /// shows the row the voice is at, which the loan keeps, and nothing is
    /// said again for it.
    pub fn told(&mut self, readers: Readers, now: u64) {
        let before = std::mem::replace(&mut self.readers, readers);
        if readers.speech != before.speech {
            let asked = self.asked.filter(|&(_, until)| now < until);
            if asked.is_none_or(|(on, _)| on == readers.speech) {
                (self.on, self.asked) = (readers.speech, None);
            }
        }
        if (readers.speech && !before.speech) || (readers.any() && !before.any()) {
            self.page = self.whose == Whose::Own;
        }
    }

    /// The screens are `whose` now. Returns whether they are newly so: what
    /// was being read of another's is then over.
    pub fn is_for(&mut self, whose: Whose) -> bool {
        if self.whose == whose {
            return false;
        }
        (self.whose, self.page) = (whose, whose == Whose::Own);
        true
    }

    /// Whether what session `number` has said is passed on.
    pub fn hears(&self, number: Number) -> bool {
        self.whose == Whose::Session(number)
    }

    /// Whether what changed on sessiond's own screens is read.
    pub fn reads_own(&self) -> bool {
        self.whose == Whose::Own
    }

    /// Takes whether sessiond's own page is to be read whole now, as it is
    /// once after it came to the front or something began to read.
    pub fn take_page(&mut self) -> bool {
        std::mem::take(&mut self.page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Readers = Readers { speech: false, braille: false };
    const SPEECH: Readers = Readers { speech: true, braille: false };
    const BRAILLE: Readers = Readers { speech: false, braille: true };
    const BOTH: Readers = Readers { speech: true, braille: true };

    #[test]
    fn a_reader_that_runs_for_the_whole_computer_is_on_at_the_sign_in() {
        let mut out = ReadOut::default();
        assert!(!out.is_on());
        out.told(SPEECH, 0);
        assert!(out.is_on());
        // Turned off here, it is off, though readerd listens a moment more
        // and a display is plugged in meanwhile.
        out.turn(false, SECOND);
        out.told(BOTH, SECOND);
        assert!(!out.is_on());
        out.told(NONE, 2 * SECOND);
        assert!(!out.is_on());
    }

    #[test]
    fn a_reader_turned_on_is_on_before_it_listens_and_off_when_it_went() {
        let mut out = ReadOut::default();
        out.turn(true, 0);
        out.told(NONE, 0);
        assert!(out.is_on());
        out.told(SPEECH, SECOND);
        out.told(NONE, 2 * SECOND);
        assert!(!out.is_on());
        // It came back, as when consoled was started again.
        out.told(SPEECH, 3 * SECOND);
        assert!(out.is_on());
    }

    #[test]
    fn of_two_quick_turns_the_last_one_counts() {
        let mut out = ReadOut::default();
        out.told(SPEECH, 0);
        // Off and on again, before readerd ended for the first.
        out.turn(false, SECOND);
        out.turn(true, SECOND);
        out.told(NONE, 2 * SECOND);
        assert!(out.is_on());
        out.told(SPEECH, 4 * SECOND);
        // On and off again, before it listened for the first.
        out.turn(false, 5 * SECOND);
        out.told(NONE, 6 * SECOND);
        out.turn(true, 7 * SECOND);
        out.turn(false, 7 * SECOND);
        out.told(SPEECH, 8 * SECOND);
        assert!(!out.is_on());
        out.told(NONE, 9 * SECOND);
        assert!(!out.is_on());
    }

    #[test]
    fn what_was_asked_long_ago_does_not_hide_a_reader_that_root_starts() {
        let mut out = ReadOut::default();
        out.turn(false, 0);
        out.told(SPEECH, SETTLES);
        assert!(out.is_on());
    }

    #[test]
    fn whoever_comes_to_the_screens_is_new_once() {
        let mut out = ReadOut::default();
        for whose in [Whose::Own, Whose::Session(40), Whose::Session(41), Whose::Own] {
            assert!(out.is_for(whose), "{whose:?}");
            assert!(!out.is_for(whose), "{whose:?}");
        }
    }

    #[test]
    fn only_the_session_in_front_is_heard_and_none_behind_these_screens() {
        let mut out = ReadOut::default();
        assert!(!out.hears(40) && !out.reads_own());
        out.is_for(Whose::Session(40));
        assert!(out.hears(40) && !out.hears(41) && !out.reads_own());
        out.is_for(Whose::Session(41));
        assert!(!out.hears(40) && out.hears(41));
        out.is_for(Whose::Own);
        assert!(!out.hears(40) && !out.hears(41) && out.reads_own());
        out.is_for(Whose::Nobody);
        assert!(!out.hears(40) && !out.reads_own());
    }

    #[test]
    fn the_page_that_came_to_the_front_waits_to_be_read_whoever_speaks_first() {
        let mut out = ReadOut::default();
        out.told(SPEECH, 0);
        out.is_for(Whose::Session(40));
        assert!(!out.take_page());
        out.is_for(Whose::Own);
        // A session behind is read off meanwhile.
        out.is_for(Whose::Own);
        assert!(!out.hears(40));
        assert!(out.take_page());
        assert!(!out.take_page());
        // One that left the front again is not read over the session.
        out.is_for(Whose::Nobody);
        out.is_for(Whose::Own);
        out.is_for(Whose::Session(40));
        assert!(!out.take_page());
    }

    #[test]
    fn what_begins_to_read_is_read_the_page_and_a_display_beside_the_voice_is_not() {
        let mut out = ReadOut::default();
        out.is_for(Whose::Own);
        assert!(out.take_page());
        out.told(BRAILLE, 0);
        assert!(out.take_page());
        out.told(BOTH, 0);
        assert!(out.take_page());
        out.told(SPEECH, 0);
        out.told(BOTH, 0);
        assert!(!out.take_page());
        // In a session its own reader begins to read.
        out.is_for(Whose::Session(40));
        out.told(NONE, 0);
        out.told(SPEECH, 0);
        assert!(!out.take_page());
    }
}
