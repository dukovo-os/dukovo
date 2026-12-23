// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signing out while work on files is running (ADR 1222).
//!
//! authd says what docd(8) still does for a session's person, when that
//! session is their last: what ends then, once it is signed out. So a
//! sign-out asks first, on the secure screen, whether to stop the work, to
//! stay, or to sign out by itself when the work is done; shutting down and
//! restarting from the session ask the same. The windows of the session stay
//! as they are until then: its window server hears of the sign-out only
//! after the answer.
//!
//! A sign-out that waits for the work holds nothing else. The person goes on
//! working, or locks the screens and leaves. What the work has left is only
//! known while authd is there: when it starts again, no sign-out waits any
//! more, and the person stays signed in.

use std::collections::HashMap;

use file_work::allow::{Doing, Running};
use session_screens::view::Leaving;

use crate::sessions::Number;

/// What the person said of work that is not finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// It is stopped, and they leave now.
    Stop,
    /// They stay.
    Stay,
    /// They leave when it is done.
    WhenDone,
}

/// The work of each session, and who waits for it.
#[derive(Debug, Default)]
pub struct Unfinished {
    running: HashMap<Number, Running>,
    /// The sessions whose person is asked.
    asked: HashMap<Number, Leaving>,
    /// Those that end when their work is done.
    waiting: HashMap<Number, Leaving>,
}

impl Unfinished {
    /// authd said what runs for session `number`. How the session is left
    /// now, if it waited for the work to end, or its person was being asked
    /// about it.
    pub fn heard(&mut self, number: Number, running: Option<Running>) -> Option<Leaving> {
        if let Some(running) = running {
            self.running.insert(number, running);
            return None;
        }
        self.running.remove(&number);
        let asked = self.asked.remove(&number);
        self.waiting.remove(&number).or(asked)
    }

    /// The person of session `number` wants to leave it, as `leaving` says:
    /// the work to ask them about first, if some runs.
    pub fn leave(&mut self, number: Number, leaving: Leaving) -> Option<Running> {
        let running = self.running.get(&number).copied()?;
        self.asked.insert(number, leaving);
        Some(running)
    }

    /// The person of session `number` answered `then`. How the session is
    /// left now, if it is.
    pub fn answered(&mut self, number: Number, then: Then) -> Option<Leaving> {
        self.waiting.remove(&number);
        let leaving = self.asked.remove(&number)?;
        match then {
            Then::Stop => return Some(leaving),
            Then::Stay => {}
            Then::WhenDone => {
                self.waiting.insert(number, leaving);
            }
        }
        None
    }

    /// Session `number` ended.
    pub fn ended(&mut self, number: Number) {
        self.running.remove(&number);
        self.asked.remove(&number);
        self.waiting.remove(&number);
    }

    /// Nothing is known of any work: authd started again. The sessions whose
    /// person was asked, or that waited, and do not any more.
    pub fn forget(&mut self) -> Vec<Number> {
        self.running.clear();
        self.asked.drain().chain(self.waiting.drain()).map(|(number, _)| number).collect()
    }
}

/// What is not finished: `Copying 214 files is not finished`.
pub fn heading(running: &Running) -> String {
    let files = match running.count {
        0 => "files".to_owned(),
        1 => "1 file".to_owned(),
        count => format!("{count} files"),
    };
    let what = match running.doing {
        Doing::Copying => format!("Copying {files}"),
        Doing::Moving => format!("Moving {files}"),
        Doing::Deleting => format!("Deleting {files}"),
        Doing::Emptying => "Emptying the Trash".to_owned(),
        Doing::PuttingBack => format!("Putting {files} back"),
        Doing::Undoing => "Undoing the last work".to_owned(),
        Doing::Other => format!("Work on {files}"),
    };
    format!("{what} is not finished")
}

/// How long it still takes, what runs beside it, and what can be done:
/// `About 2 minutes left. Dukovo can sign you out when it is done.`
pub fn words(running: &Running, leaving: Leaving) -> String {
    let left = running.left_s.map(|seconds| match seconds {
        0..=5 => "A few seconds left.".to_owned(),
        // To the second it would jump about.
        6..=54 => format!("About {} seconds left.", seconds.next_multiple_of(5)),
        55..=60 => "About 1 minute left.".to_owned(),
        61..=3_540 => format!("About {} minutes left.", seconds.div_ceil(60)),
        3_541..=5_399 => "About 1 hour left.".to_owned(),
        _ => format!("About {} hours left.", seconds.saturating_add(1_800) / 3_600),
    });
    let more = match running.more {
        0 => None,
        1 => Some("1 more job runs.".to_owned()),
        more => Some(format!("{more} more jobs run.")),
    };
    let done = if running.more == 0 { "it is done" } else { "all of it is done" };
    let then = match leaving {
        Leaving::SignOut => format!("Dukovo can sign you out when {done}."),
        Leaving::ShutDown => format!("Dukovo can shut down when {done}."),
        Leaving::Restart => format!("Dukovo can restart when {done}."),
    };
    [left, more, Some(then)].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copying(count: u64) -> Running {
        Running { doing: Doing::Copying, count, left_s: Some(110), percent: Some(64), more: 0 }
    }

    #[test]
    fn a_session_with_nothing_running_is_left_at_once() {
        let mut unfinished = Unfinished::default();
        assert_eq!(unfinished.leave(40, Leaving::SignOut), None);
        assert_eq!(unfinished.heard(40, Some(copying(3))), None);
        assert_eq!(unfinished.leave(41, Leaving::SignOut), None);
        assert_eq!(unfinished.leave(40, Leaving::SignOut), Some(copying(3)));
        // Nothing waits for work of another session.
        assert_eq!(unfinished.heard(41, None), None);
    }

    #[test]
    fn the_answer_says_when_the_session_is_left() {
        let mut unfinished = Unfinished::default();
        for (then, now, later) in [
            (Then::Stop, Some(Leaving::Restart), None),
            (Then::Stay, None, None),
            (Then::WhenDone, None, Some(Leaving::Restart)),
        ] {
            unfinished.heard(40, Some(copying(3)));
            unfinished.leave(40, Leaving::Restart).unwrap();
            assert_eq!(unfinished.answered(40, then), now, "{then:?}");
            // Answered once.
            assert_eq!(unfinished.answered(41, then), None);
            assert_eq!(unfinished.heard(40, Some(copying(2))), None);
            assert_eq!(unfinished.heard(40, None), later, "{then:?}");
            assert_eq!(unfinished.heard(40, None), None);
        }
    }

    #[test]
    fn staying_after_all_ends_a_wait() {
        let mut unfinished = Unfinished::default();
        unfinished.heard(40, Some(copying(3)));
        unfinished.leave(40, Leaving::SignOut);
        unfinished.answered(40, Then::WhenDone);
        unfinished.leave(40, Leaving::ShutDown);
        assert_eq!(unfinished.answered(40, Then::Stay), None);
        assert_eq!(unfinished.heard(40, None), None);
    }

    #[test]
    fn work_that_ends_while_the_person_is_asked_answers_for_them() {
        let mut unfinished = Unfinished::default();
        unfinished.heard(40, Some(copying(3)));
        unfinished.leave(40, Leaving::SignOut);
        assert_eq!(unfinished.heard(40, None), Some(Leaving::SignOut));
        assert_eq!(unfinished.answered(40, Then::Stop), None);
    }

    #[test]
    fn nobody_is_signed_out_for_work_that_nothing_is_known_of() {
        let mut unfinished = Unfinished::default();
        for number in [40, 41, 42] {
            unfinished.heard(number, Some(copying(3)));
        }
        unfinished.leave(40, Leaving::SignOut);
        unfinished.leave(41, Leaving::SignOut);
        unfinished.answered(41, Then::WhenDone);
        let mut forgotten = unfinished.forget();
        forgotten.sort_unstable();
        assert_eq!(forgotten, [40, 41]);
        assert_eq!(unfinished.heard(41, None), None);
        assert_eq!(unfinished.leave(42, Leaving::SignOut), None);
        unfinished.heard(43, Some(copying(3)));
        unfinished.leave(43, Leaving::SignOut);
        unfinished.answered(43, Then::WhenDone);
        unfinished.ended(43);
        assert_eq!(unfinished.heard(43, None), None);
    }

    #[test]
    fn the_words_say_what_runs_and_how_long() {
        assert_eq!(heading(&copying(214)), "Copying 214 files is not finished");
        assert_eq!(heading(&copying(1)), "Copying 1 file is not finished");
        assert_eq!(heading(&copying(0)), "Copying files is not finished");
        let doing = |doing| heading(&Running { doing, ..copying(3) });
        assert_eq!(doing(Doing::Emptying), "Emptying the Trash is not finished");
        assert_eq!(doing(Doing::PuttingBack), "Putting 3 files back is not finished");
        assert_eq!(doing(Doing::Other), "Work on 3 files is not finished");
        assert_eq!(
            words(&copying(214), Leaving::SignOut),
            "About 2 minutes left. Dukovo can sign you out when it is done."
        );
        let left = |left_s| {
            let words = words(&Running { left_s, ..copying(3) }, Leaving::ShutDown);
            words.strip_suffix("Dukovo can shut down when it is done.").unwrap().to_owned()
        };
        for (seconds, said) in [
            (0, "A few seconds left. "),
            (6, "About 10 seconds left. "),
            (54, "About 55 seconds left. "),
            (55, "About 1 minute left. "),
            (61, "About 2 minutes left. "),
            (3_540, "About 59 minutes left. "),
            (3_541, "About 1 hour left. "),
            (5_400, "About 2 hours left. "),
            (u64::MAX, "About 5124095576030431 hours left. "),
        ] {
            assert_eq!(left(Some(seconds)), said, "{seconds}");
        }
        assert_eq!(left(None), "");
        assert_eq!(
            words(&Running { left_s: None, more: 2, ..copying(3) }, Leaving::Restart),
            "2 more jobs run. Dukovo can restart when all of it is done."
        );
    }
}
