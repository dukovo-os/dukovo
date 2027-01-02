// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How many requests bundled answers at once (ADR 1453).
//!
//! A build runs as many compilers at once as it likes, and each asks bundled
//! for the bundle that has it. So few are answered at once that bundled stays
//! small, and the others wait for their turn, each for the moment that those
//! before it take. None is turned away unless one account, or all of them
//! together, have more here than any build starts.
//!
//! authd's requests, one for each run of an app and each desktop, are not
//! among those that people's programs may fill: root's are not counted.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The most requests answered at once.
const ANSWERED_MAX: usize = 16;

/// The most requests of one account at once, those that wait among them:
/// more than a build starts on a large machine, and few enough that a program
/// that makes them without end costs bundled little.
const ACCOUNT_MAX: usize = 256;

/// The most of all accounts together, each with a thread of its own.
const ALL_MAX: usize = 512;

/// How long a request waits for its turn: one that is answered takes a
/// moment, but for an install, and sixteen of those take longer than anybody
/// waits without a word.
const TURN_WITHIN: Duration = Duration::from_mins(1);

/// The requests there are.
#[derive(Default)]
pub(super) struct Serving {
    counts: Mutex<Counts>,
    /// Signaled when one that was answered made room for another.
    room: Condvar,
}

#[derive(Default)]
struct Counts {
    /// How many are answered now.
    answered: usize,
    /// How many each account has here, answered or not.
    of: HashMap<u32, usize>,
}

/// A request that was let in.
pub(super) struct Admitted {
    serving: Arc<Serving>,
    /// Who asks: none for root, whose requests are not counted.
    account: Option<u32>,
    /// Whether it is among those that are answered.
    answered: bool,
}

/// A request that waits for a person, and not for bundled: it is not among
/// those that are answered for as long as this is there.
pub(super) struct Aside<'a> {
    serving: &'a Serving,
    account: Option<u32>,
}

/// The account of `uid`, if its requests are counted.
fn account(uid: u32) -> Option<u32> {
    (uid != 0).then_some(uid)
}

impl Serving {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets in a request of `uid`'s; none if there are too many.
    pub(super) fn admit(self: &Arc<Self>, uid: u32) -> Option<Admitted> {
        let account = account(uid);
        if let Some(uid) = account {
            let mut counts = self.counts();
            let all = counts.of.values().sum::<usize>();
            let theirs = counts.of.get(&uid).copied().unwrap_or(0);
            if theirs >= ACCOUNT_MAX || all >= ALL_MAX {
                return None;
            }
            counts.of.insert(uid, theirs + 1);
        }
        Some(Admitted { serving: Arc::clone(self), account, answered: false })
    }

    /// Puts a request of `uid`'s that is answered aside, for as long as it
    /// waits for the person.
    pub(super) fn aside(&self, uid: u32) -> Aside<'_> {
        let account = account(uid);
        if account.is_some() {
            self.counts().answered -= 1;
            self.room.notify_one();
        }
        Aside { serving: self, account }
    }
}

impl Admitted {
    /// Waits for its turn to be answered; false if it did not come in time.
    pub(super) fn turn(&mut self) -> bool {
        self.turn_within(TURN_WITHIN)
    }

    fn turn_within(&mut self, time: Duration) -> bool {
        if self.account.is_none() {
            return true;
        }
        let until = Instant::now() + time;
        let mut counts = self.serving.counts();
        while counts.answered >= ANSWERED_MAX {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let waited = self.serving.room.wait_timeout(counts, left);
            counts = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        counts.answered += 1;
        self.answered = true;
        true
    }
}

impl Drop for Admitted {
    fn drop(&mut self) {
        let Some(uid) = self.account else { return };
        let mut counts = self.serving.counts();
        if let Some(theirs) = counts.of.get_mut(&uid) {
            *theirs -= 1;
            if *theirs == 0 {
                counts.of.remove(&uid);
            }
        }
        if self.answered {
            counts.answered -= 1;
            self.serving.room.notify_one();
        }
    }
}

impl Drop for Aside<'_> {
    /// It goes on at once, past the most if it has to: it waited enough.
    fn drop(&mut self) {
        if self.account.is_some() {
            self.serving.counts().answered += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// How long a test waits for what must not come.
    const MOMENT: Duration = Duration::from_millis(20);

    /// `count` requests of `uid`'s, each answered.
    fn answered(serving: &Arc<Serving>, uid: u32, count: usize) -> Vec<Admitted> {
        let answered = |_| {
            let mut request = serving.admit(uid).unwrap();
            assert!(request.turn_within(MOMENT));
            request
        };
        (0..count).map(answered).collect()
    }

    #[test]
    fn a_request_past_those_that_are_answered_waits_for_its_turn() {
        let serving = Arc::new(Serving::default());
        let mut before = answered(&serving, 1000, ANSWERED_MAX);
        let mut late = serving.admit(1000).unwrap();
        assert!(!late.turn_within(MOMENT), "one more than the most is answered");
        let mut next = serving.admit(1001).unwrap();
        let (says, came) = mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                says.send(next.turn()).unwrap();
            });
            assert!(came.recv_timeout(MOMENT).is_err());
            before.pop();
            assert!(came.recv().unwrap());
        });
        drop((before, late));
        let counts = serving.counts();
        assert_eq!((counts.answered, counts.of.len()), (0, 0));
    }

    #[test]
    fn many_requests_at_once_are_all_answered_and_never_more_than_the_most() {
        let serving = Arc::new(Serving::default());
        std::thread::scope(|scope| {
            for _ in 0..ACCOUNT_MAX {
                let mut request = serving.admit(1000).unwrap();
                let serving = &serving;
                scope.spawn(move || {
                    assert!(request.turn());
                    assert!(serving.counts().answered <= ANSWERED_MAX);
                });
            }
        });
        assert_eq!(serving.counts().answered, 0);
    }

    #[test]
    fn past_its_most_an_account_is_turned_away_and_another_is_not() {
        let serving = Arc::new(Serving::default());
        let theirs: Vec<Admitted> =
            (0..ACCOUNT_MAX).map(|_| serving.admit(1000).unwrap()).collect();
        assert!(serving.admit(1000).is_none());
        let others: Vec<Admitted> =
            (ACCOUNT_MAX..ALL_MAX).map(|_| serving.admit(1001).unwrap()).collect();
        assert!(serving.admit(1002).is_none(), "one more than all may have");
        drop(theirs);
        assert!(serving.admit(1000).is_some());
        drop(others);
    }

    #[test]
    fn roots_requests_wait_for_nobodys() {
        let serving = Arc::new(Serving::default());
        let theirs = answered(&serving, 1000, ANSWERED_MAX);
        let roots = answered(&serving, 0, 2 * ALL_MAX);
        assert_eq!(serving.counts().answered, theirs.len());
        // One that waits for a person has nothing to give back either.
        let aside = serving.aside(0);
        assert_eq!(serving.counts().answered, theirs.len());
        drop((aside, roots));
        assert_eq!(serving.counts().answered, theirs.len());
    }

    #[test]
    fn a_request_that_waits_for_a_person_makes_room_for_another() {
        let serving = Arc::new(Serving::default());
        let before = answered(&serving, 1000, ANSWERED_MAX);
        let aside = serving.aside(1000);
        let mut next = serving.admit(1000).unwrap();
        assert!(next.turn_within(MOMENT));
        // The person answered: it goes on, and the next one waits for both.
        drop(aside);
        let mut later = serving.admit(1000).unwrap();
        drop(next);
        assert!(!later.turn_within(MOMENT));
        drop(before);
        assert!(later.turn_within(MOMENT));
    }
}
