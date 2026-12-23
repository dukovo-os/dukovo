// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How fast a client may call: 50 calls a second to each app, and 100 at
//! once after a rest. The service's own tools are one app of their own,
//! and so is a call that names an app the client may not use, so that
//! trying names is no faster than anything else. A client that keeps on
//! past that for ten seconds is paused for a minute.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::told::Told;
use crate::who::{AppKey, Identity};

/// The time one call takes of the pace.
const ONE_CALL: Duration = Duration::from_millis(20);

/// How far ahead of the pace a client may be, for 100 calls at once.
const AHEAD_MOST: Duration = ONE_CALL.saturating_mul(99);

/// How long a client may keep on past the pace.
const KEEPS_ON_FOR: Duration = Duration::from_secs(10);

/// A rest from being refused, after which it does not keep on.
const REST: Duration = Duration::from_secs(1);

/// How long the pause is.
const PAUSE: Duration = Duration::from_mins(1);

/// How many clients are paced at once: far more than connect at once. One
/// that rests needs no pace.
const CLIENTS_MOST: usize = 1000;

/// The pace of every client.
#[derive(Debug, Default)]
pub struct Pace {
    clients: BTreeMap<Identity, Paced>,
}

#[derive(Debug, Default)]
struct Paced {
    /// When the calls to each app would be done at the pace, by the app;
    /// the service's own tools have none. Only apps there are come here.
    apps: BTreeMap<Option<AppKey>, Duration>,
    /// Since when it is refused, and when it was last.
    refused: Option<(Duration, Duration)>,
    /// When its pause ends.
    until: Duration,
}

impl Pace {
    /// `who` calls an action of `app`, or without one a tool of the
    /// service's own, at `tick`.
    ///
    /// # Errors
    ///
    /// What the client is told instead of an answer.
    pub fn call(
        &mut self,
        who: &Identity,
        app: Option<&AppKey>,
        tick: Duration,
    ) -> Result<(), Told> {
        if self.clients.len() >= CLIENTS_MOST && !self.clients.contains_key(who) {
            self.clients.retain(|_, paced| !paced.rests(tick));
            // Nobody has so many that are all busy; one goes that begins
            // anew.
            if self.clients.len() >= CLIENTS_MOST {
                self.clients.pop_first();
            }
        }
        self.clients.entry(who.clone()).or_default().call(app, tick)
    }

    /// The process `process` ended.
    pub fn ended(&mut self, process: u64) {
        self.clients.retain(|client, _| client.ends_with() != Some(process));
    }

    /// `app` was removed.
    pub fn removed(&mut self, app: &AppKey) {
        for paced in self.clients.values_mut() {
            paced.apps.retain(|of, _| of.as_ref() != Some(app));
        }
    }
}

impl Paced {
    fn call(&mut self, app: Option<&AppKey>, tick: Duration) -> Result<(), Told> {
        if self.until > tick {
            return Err(Told::Paused(self.until.saturating_sub(tick)));
        }
        let done = self.apps.entry(app.cloned()).or_default();
        *done = (*done).max(tick);
        if done.saturating_sub(tick) <= AHEAD_MOST {
            *done += ONE_CALL;
            return Ok(());
        }
        let (since, last) = self.refused.unwrap_or((tick, tick));
        let since = if tick.saturating_sub(last) > REST { tick } else { since };
        self.refused = Some((since, tick));
        if tick.saturating_sub(since) < KEEPS_ON_FOR {
            return Err(Told::TooManyCalls);
        }
        self.refused = None;
        self.until = tick + PAUSE;
        Err(Told::Paused(PAUSE))
    }

    /// Whether it is as if it had never called.
    fn rests(&self, tick: Duration) -> bool {
        self.until <= tick
            && self.refused.is_none_or(|(_, last)| last + REST < tick)
            && self.apps.values().all(|done| *done <= tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{key, program};

    const START: Duration = Duration::from_hours(5);

    fn at(milliseconds: u64) -> Duration {
        START + Duration::from_millis(milliseconds)
    }

    /// How many of `calls` at once at `tick` go.
    fn go(
        pace: &mut Pace,
        client: u64,
        app: Option<&AppKey>,
        calls: usize,
        tick: Duration,
    ) -> usize {
        let who = program(client).identity;
        (0..calls).filter(|_| pace.call(&who, app, tick).is_ok()).count()
    }

    #[test]
    fn a_hundred_calls_go_at_once_and_then_fifty_a_second() {
        let (mut pace, notes) = (Pace::default(), key("notes"));
        assert_eq!(go(&mut pace, 1, Some(&notes), 150, at(0)), 100);
        assert_eq!(go(&mut pace, 1, Some(&notes), 10, at(19)), 0);
        assert_eq!(go(&mut pace, 1, Some(&notes), 10, at(20)), 1);
        assert_eq!(go(&mut pace, 1, Some(&notes), 100, at(1020)), 50);
        assert_eq!(go(&mut pace, 1, Some(&notes), 500, at(60_000)), 100, "it saves up no more");
    }

    #[test]
    fn each_app_and_each_client_has_its_own_pace_and_the_own_tools_one_too() {
        let (mut pace, notes, mail) = (Pace::default(), key("notes"), key("mail"));
        for (client, app) in [(1, Some(&notes)), (1, Some(&mail)), (1, None), (2, Some(&notes))] {
            assert_eq!(go(&mut pace, client, app, 150, at(0)), 100);
        }
    }

    #[test]
    fn a_client_that_keeps_on_for_ten_seconds_is_paused_for_a_minute() {
        let (mut pace, notes, mail) = (Pace::default(), key("notes"), key("mail"));
        let who = program(1).identity;
        for tenth in 0..100 {
            go(&mut pace, 1, Some(&notes), 200, at(tenth * 100));
        }
        assert_eq!(pace.call(&who, Some(&mail), at(9_950)), Ok(()));
        go(&mut pace, 1, Some(&notes), 200, at(10_000));
        let told = pace.call(&who, Some(&mail), at(10_000));
        assert_eq!(told, Err(Told::Paused(PAUSE)), "the other apps too");
        let told = pace.call(&who, None, at(40_000));
        assert_eq!(told, Err(Told::Paused(Duration::from_secs(30))));
        assert_eq!(pace.call(&who, Some(&notes), at(70_000)), Ok(()));
        assert_eq!(go(&mut pace, 2, Some(&notes), 1, at(10_000)), 1, "and no other client");
    }

    #[test]
    fn a_client_that_stops_when_it_is_told_to_is_not_paused() {
        let (mut pace, notes) = (Pace::default(), key("notes"));
        let who = program(1).identity;
        for second in (0..60).step_by(4) {
            go(&mut pace, 1, Some(&notes), 300, at(second * 1000));
            let told = pace.call(&who, Some(&notes), at(second * 1000));
            assert_eq!(told, Err(Told::TooManyCalls), "{second}");
        }
    }

    #[test]
    fn many_clients_are_not_kept_in_mind_after_they_rest() {
        let mut pace = Pace::default();
        for client in 0..5000 {
            assert_eq!(go(&mut pace, client, None, 200, at(0)), 100);
        }
        assert_eq!(pace.clients.len(), CLIENTS_MOST);
        go(&mut pace, 9000, None, 1, at(5000));
        assert_eq!(pace.clients.len(), 1);
        pace.ended(9000);
        assert!(pace.clients.is_empty());
    }
}
