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

use crate::sessions::{Number, Sessions};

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
        if sessions.shows_own() {
            return Whose::Own;
        }
        sessions.front().map_or(Whose::Nobody, Whose::Session)
    }
}

/// What is read out, and whose.
#[derive(Debug, Default)]
pub struct ReadOut {
    /// Whether the screen reader reads sessiond's own screens.
    on: bool,
    /// Who read when consoled last said so.
    readers: Readers,
    /// Whose words were last read.
    whose: Whose,
}

impl ReadOut {
    /// Whether the screen reader is on, as its switch shows it.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The person turned the reader on or off. It reads once consoled
    /// tells that readerd listens.
    pub fn turn(&mut self, on: bool) {
        self.on = on;
    }

    /// consoled told that `readers` read. A reader that began to listen is
    /// on, whoever started it, and one that went away is off. Of whatever
    /// began to read, sessiond's own screens are new to it.
    pub fn told(&mut self, readers: Readers) {
        let before = std::mem::replace(&mut self.readers, readers);
        if readers.speech != before.speech {
            self.on = readers.speech;
        }
        let began = (readers.speech && !before.speech) || (readers.braille && !before.braille);
        if began && self.whose == Whose::Own {
            self.whose = Whose::Nobody;
        }
    }

    /// The screens are `whose` now. Returns whether they are newly so: what
    /// was being read of another's is then over.
    pub fn is_for(&mut self, whose: Whose) -> bool {
        std::mem::replace(&mut self.whose, whose) != whose
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Readers = Readers { speech: false, braille: false };
    const SPEECH: Readers = Readers { speech: true, braille: false };
    const BOTH: Readers = Readers { speech: true, braille: true };

    #[test]
    fn a_reader_that_runs_for_the_whole_computer_is_on_at_the_sign_in() {
        let mut out = ReadOut::default();
        assert!(!out.is_on());
        out.told(SPEECH);
        assert!(out.is_on());
        // Turned off here, it is off, though readerd listens a moment more
        // and a display is plugged in meanwhile.
        out.turn(false);
        out.told(BOTH);
        assert!(!out.is_on());
        out.told(NONE);
        assert!(!out.is_on());
    }

    #[test]
    fn a_reader_turned_on_is_on_before_it_listens_and_off_when_it_went() {
        let mut out = ReadOut::default();
        out.turn(true);
        out.told(NONE);
        assert!(out.is_on());
        out.told(SPEECH);
        out.told(NONE);
        assert!(!out.is_on());
        // It came back, as when consoled was started again.
        out.told(SPEECH);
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
    fn what_begins_to_read_reads_these_screens_anew_and_leaves_a_session_s_alone() {
        let mut out = ReadOut::default();
        out.is_for(Whose::Own);
        out.told(SPEECH);
        assert!(out.is_for(Whose::Own));
        out.told(BOTH);
        assert!(out.is_for(Whose::Own));
        // One that goes begins nothing.
        out.told(SPEECH);
        assert!(!out.is_for(Whose::Own));
        // A session's own reader reads it whole when it starts.
        out.is_for(Whose::Session(40));
        out.told(BOTH);
        assert!(!out.is_for(Whose::Session(40)));
    }
}
