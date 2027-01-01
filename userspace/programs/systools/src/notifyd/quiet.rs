// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Do not disturb: when it is on, why, and when that changes next (ADR
//! 1205). The person turns it on and off by hand, a schedule does by the
//! computer's clock, and a window that fills a screen does while it is
//! there.

use std::collections::BTreeSet;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use notifications::{Asker, DoNotDisturb, Quiet, Schedule, Switch, Turned, Why};
use serde::{Deserialize, Serialize};

use crate::timerd::next::moment;

/// The hour that [`Switch::Tomorrow`] ends at.
const MORNING: i8 = 7;

/// The longest that a choice by hand which ends by itself holds, in seconds:
/// a day in which the clocks repeat an hour. One that ends later was made
/// while the clock was ahead, and is over.
const LONGEST: i64 = 25 * 3600;

/// What the person chose by hand, which goes before the schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Hand {
    /// On, until this moment if there is one.
    On(Option<i64>),
    /// Off in hours that the schedule has it on in, until they end.
    Off(i64),
}

/// A turn by hand, with what there was before it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    /// The choice by hand before it.
    from: Option<Hand>,
    /// What is told of it.
    said: Turned,
}

/// What turns an account's do not disturb on, besides its settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quieting {
    /// The person's choice.
    pub hand: Option<Hand>,
    /// The last turn of it by hand, until it is over.
    pub turn: Option<Turn>,
    /// The sessions with a window that fills a screen.
    pub full: BTreeSet<u64>,
}

impl Hand {
    /// Whether it holds at `at`.
    fn holds(self, at: i64) -> bool {
        match self {
            Hand::On(None) => true,
            Hand::On(Some(until)) | Hand::Off(until) => at < until && until - at <= LONGEST,
        }
    }
}

impl Quieting {
    /// Whether it is on at `at` by the settings `chosen`, and why.
    pub fn now(&self, chosen: &DoNotDisturb, at: i64, zone: &TimeZone) -> Option<Quiet> {
        let hand = self.hand.filter(|hand| hand.holds(at));
        if let Some(Hand::On(until)) = hand {
            return Some(Quiet { why: Why::Person, until });
        }
        let off = hand.is_some();
        let schedule = chosen.schedule.as_ref().filter(|_| !off);
        if let Some(until) = schedule.and_then(|schedule| ends(schedule, at, zone)) {
            return Some(Quiet { why: Why::Schedule, until: Some(until) });
        }
        let full = chosen.full_screen && !self.full.is_empty();
        full.then_some(Quiet { why: Why::FullScreen, until: None })
    }

    /// Forgets the person's choice once it is over at `at`.
    pub fn forget_over(&mut self, at: i64) {
        if self.hand.is_some_and(|hand| !hand.holds(at)) {
            (self.hand, self.turn) = (None, None);
        }
    }

    /// The last turn by hand, while it holds at `at`: its hours did not end,
    /// and nothing else turned it again. `is_on` says whether it is on.
    pub fn turned(&self, is_on: bool, at: i64) -> Option<Turned> {
        let holds = self.hand.is_none_or(|hand| hand.holds(at));
        let turn = self.turn.as_ref().filter(|turn| holds && turn.said.was_on != is_on);
        turn.map(|turn| turn.said.clone())
    }

    /// Takes the word at `at` of the person, or of the AI client `client` of
    /// theirs, and notes it if that turns it on or off, or has it stay on by
    /// hand where something else had it on, which ends by itself. What a
    /// client turns more than once goes back to what was before the first:
    /// its own choices were never the person's.
    pub fn turns(
        &mut self,
        to: Switch,
        client: Option<Asker>,
        chosen: &DoNotDisturb,
        (at, zone): (i64, &TimeZone),
    ) {
        let is_on = |quieting: &Quieting| quieting.now(chosen, at, zone).is_some();
        let (before, was_on) = (self.hand, is_on(self));
        let again = self.turned(was_on, at).is_some_and(|last| last.client == client);
        let first = self.turn.as_ref().filter(|_| again && client.is_some());
        let from = first.map_or(before, |first| first.from);
        self.switch(to, chosen, at, zone);
        let is_on = is_on(self);
        if is_on != was_on || (is_on && self.hand != before) {
            self.turn = Some(Turn { from, said: Turned { at, was_on: !is_on, client } });
        }
    }

    /// Goes back to what was chosen before the last turn, if there is one.
    pub fn turns_back(&mut self) -> bool {
        let turn = self.turn.take();
        if let Some(turn) = &turn {
            self.hand = turn.from;
        }
        turn.is_some()
    }

    /// The next moment after `at` at which it may turn on or off by itself.
    pub fn next_change(&self, chosen: &DoNotDisturb, at: i64, zone: &TimeZone) -> Option<i64> {
        let hand = match self.hand {
            Some(Hand::On(until)) => until,
            Some(Hand::Off(until)) => Some(until),
            None => None,
        };
        let schedule = chosen.schedule.iter().flat_map(|schedule| stretches(schedule, at, zone));
        let edges = schedule.flat_map(|(begins, ends)| [begins, ends]);
        hand.into_iter().chain(edges).filter(|&moment| moment > at).min()
    }

    /// Takes the person's word at `at`.
    pub fn switch(&mut self, to: Switch, chosen: &DoNotDisturb, at: i64, zone: &TimeZone) {
        self.hand = match to {
            Switch::On => Some(Hand::On(None)),
            Switch::Hour => Some(Hand::On(Some(at.saturating_add(3600)))),
            Switch::Tomorrow => Some(Hand::On(next_morning(at, zone))),
            Switch::Off => {
                // A window that fills a screen turns it on again when the
                // desktop next says that one does.
                self.full.clear();
                let schedule = chosen.schedule.as_ref();
                schedule.and_then(|schedule| ends(schedule, at, zone)).map(Hand::Off)
            }
        };
    }

    /// Takes the word of session `session`'s desktop: whether a window
    /// fills a screen of it.
    pub fn full_screen(&mut self, session: u64, on: bool) {
        if on {
            self.full.insert(session);
        } else {
            self.full.remove(&session);
        }
    }
}

/// The date at `at` in `zone`.
fn date(at: i64, zone: &TimeZone) -> Option<Date> {
    Some(zone.to_datetime(Timestamp::from_second(at).ok()?).date())
}

/// The first seven in the morning after `at`.
fn next_morning(at: i64, zone: &TimeZone) -> Option<i64> {
    let today = date(at, zone)?;
    let mornings = [Some(today), today.tomorrow().ok()];
    let mornings = mornings.into_iter().flatten();
    mornings.filter_map(|day| moment(day.at(MORNING, 0, 0, 0), zone)).find(|&time| time > at)
}

/// When the stretch of `schedule` that `at` is in ends, if it is in one.
fn ends(schedule: &Schedule, at: i64, zone: &TimeZone) -> Option<i64> {
    let around = stretches(schedule, at, zone);
    around.into_iter().filter(|(begins, ends)| (*begins..*ends).contains(&at)).map(|(_, e)| e).max()
}

/// The stretches of `schedule` from the day before `at` to the week after
/// it, as moments. One whose hours the clocks skip whole is none.
fn stretches(schedule: &Schedule, at: i64, zone: &TimeZone) -> Vec<(i64, i64)> {
    let yesterday = date(at, zone).and_then(|day| day.yesterday().ok());
    let time = |day: Date, minute: notifications::Minute| {
        // A day has 1440 minutes, so both parts fit.
        let (hour, minute) = ((minute.of_day() / 60) as i8, (minute.of_day() % 60) as i8);
        moment(day.at(hour, minute, 0, 0), zone)
    };
    let on =
        |day: &Date| schedule.days.contains(&day.weekday().to_monday_one_offset().unsigned_abs());
    std::iter::successors(yesterday, |day| day.tomorrow().ok())
        .take(10)
        .filter(on)
        .filter_map(|day| {
            let last = if schedule.to > schedule.from { day } else { day.tomorrow().ok()? };
            Some((time(day, schedule.from)?, time(last, schedule.to)?))
        })
        .filter(|(begins, ends)| begins < ends)
        .collect()
}

#[cfg(test)]
mod tests {
    use notifications::Minute;

    use super::super::times::tests::{berlin, utc};
    use super::*;

    fn schedule(days: &[u8], from: (u16, u16), to: (u16, u16)) -> DoNotDisturb {
        let minute = |(hour, minute)| Minute::new(hour, minute).unwrap();
        let schedule = Schedule { days: days.to_vec(), from: minute(from), to: minute(to) };
        DoNotDisturb { schedule: Some(schedule), ..DoNotDisturb::default() }
    }

    const EACH: &[u8] = &[1, 2, 3, 4, 5, 6, 7];

    /// Why it is on at `at`, given in UTC, and until when.
    fn now(quieting: &Quieting, chosen: &DoNotDisturb, at: &str) -> Option<(Why, Option<i64>)> {
        quieting.now(chosen, utc(at), &berlin()).map(|quiet| (quiet.why, quiet.until))
    }

    #[test]
    fn a_schedule_goes_past_midnight_on_the_days_it_begins_on() {
        // Friday, December 25, 2026, from 22:00 to 7:00 in Berlin.
        let chosen = schedule(&[5], (22, 0), (7, 0));
        let none = Quieting::default();
        let on = Some((Why::Schedule, Some(utc("2026-12-26T06:00"))));
        assert_eq!(now(&none, &chosen, "2026-12-25T20:59"), None);
        assert_eq!(now(&none, &chosen, "2026-12-25T21:00"), on);
        assert_eq!(now(&none, &chosen, "2026-12-26T05:59"), on);
        assert_eq!(now(&none, &chosen, "2026-12-26T06:00"), None);
        // Saturday evening begins none.
        assert_eq!(now(&none, &chosen, "2026-12-26T21:30"), None);
        let next = |at| none.next_change(&chosen, utc(at), &berlin());
        assert_eq!(next("2026-12-24T12:00"), Some(utc("2026-12-25T21:00")));
        assert_eq!(next("2026-12-25T21:00"), Some(utc("2026-12-26T06:00")));
        assert_eq!(next("2026-12-26T06:00"), Some(utc("2027-01-01T21:00")));
    }

    #[test]
    fn a_schedule_ends_by_the_clock_when_the_clocks_change() {
        let chosen = schedule(EACH, (22, 0), (7, 0));
        let none = Quieting::default();
        // The night the clocks skip an hour has eight, and the one they
        // repeat one in has ten.
        let spring = Some((Why::Schedule, Some(utc("2027-03-28T05:00"))));
        assert_eq!(now(&none, &chosen, "2027-03-27T21:00"), spring);
        let autumn = Some((Why::Schedule, Some(utc("2027-10-31T06:00"))));
        assert_eq!(now(&none, &chosen, "2027-10-30T20:00"), autumn);
        // Hours that are skipped whole are no stretch.
        let chosen = schedule(EACH, (2, 10), (2, 50));
        assert_eq!(now(&none, &chosen, "2027-03-28T01:00"), None);
        assert_eq!(now(&none, &chosen, "2027-03-29T00:10").map(|on| on.0), Some(Why::Schedule));
    }

    #[test]
    fn the_person_turns_it_on_for_good_for_an_hour_and_until_the_morning() {
        let chosen = DoNotDisturb::default();
        let mut quieting = Quieting::default();
        let at = utc("2026-12-24T22:30");
        let mut on = |to, at| {
            quieting.switch(to, &chosen, at, &berlin());
            quieting.now(&chosen, at, &berlin())
        };
        let by_hand = |until| Some(Quiet { why: Why::Person, until });
        assert_eq!(on(Switch::On, at), by_hand(None));
        assert_eq!(on(Switch::Hour, at), by_hand(Some(at + 3600)));
        assert_eq!(on(Switch::Tomorrow, at), by_hand(Some(utc("2026-12-25T06:00"))));
        // After midnight the morning is the same day's.
        let late = utc("2026-12-25T01:00");
        assert_eq!(on(Switch::Tomorrow, late), by_hand(Some(utc("2026-12-25T06:00"))));
        assert_eq!(on(Switch::Off, at), None);
        quieting.switch(Switch::Hour, &chosen, at, &berlin());
        assert_eq!(quieting.next_change(&chosen, at, &berlin()), Some(at + 3600));
        assert_eq!(quieting.now(&chosen, at + 3600, &berlin()), None);
        assert_eq!(quieting.next_change(&chosen, at + 3600, &berlin()), None);
    }

    #[test]
    fn a_turn_by_hand_says_who_made_it_while_it_holds_and_goes_back_to_what_was() {
        let chosen = schedule(EACH, (22, 0), (7, 0));
        let mut quieting = Quieting::default();
        let night = utc("2026-12-24T23:00");
        let helper = || Some(Asker::new("0f", "Helper"));
        let turned = |quieting: &Quieting, at| {
            quieting.turned(quieting.now(&chosen, at, &berlin()).is_some(), at)
        };
        quieting.turns(Switch::Off, helper(), &chosen, (night, &berlin()));
        let said = Turned { at: night, was_on: true, client: helper() };
        assert_eq!(turned(&quieting, night), Some(said.clone()));
        // The same again turns nothing, so the first who did stays.
        quieting.turns(Switch::Off, None, &chosen, (night + 60, &berlin()));
        assert_eq!(turned(&quieting, night + 60), Some(said));
        assert!(quieting.turns_back());
        assert_eq!(now(&quieting, &chosen, "2026-12-24T23:01").map(|on| on.0), Some(Why::Schedule));
        assert_eq!(turned(&quieting, night + 60), None);
        assert!(!quieting.turns_back(), "there is nothing before that");

        // One for an hour is over with the hour.
        let noon = utc("2026-12-24T12:00");
        quieting.turns(Switch::Hour, None, &chosen, (noon, &berlin()));
        assert_eq!(turned(&quieting, noon).map(|turned| turned.was_on), Some(false));
        assert_eq!(turned(&quieting, noon + 3600), None);
        quieting.forget_over(noon + 3600);
        assert_eq!((quieting.hand, quieting.turn), (None, None));
    }

    #[test]
    fn a_client_that_has_it_stay_on_after_the_schedule_is_told_and_put_back() {
        let chosen = schedule(EACH, (22, 0), (7, 0));
        let mut quieting = Quieting::default();
        let (night, noon) = (utc("2026-12-24T23:00"), utc("2026-12-25T12:00"));
        let helper = || Some(Asker::new("0f", "Helper"));
        quieting.turns(Switch::On, helper(), &chosen, (night, &berlin()));
        let said = Turned { at: night, was_on: false, client: helper() };
        for at in [night, noon] {
            assert!(quieting.now(&chosen, at, &berlin()).is_some());
            assert_eq!(quieting.turned(true, at), Some(said.clone()));
        }
        assert!(quieting.turns_back());
        assert_eq!(quieting.now(&chosen, noon, &berlin()), None);

        // Whoever chooses anew while it is on is the one who is told.
        quieting.turns(Switch::On, None, &chosen, (noon, &berlin()));
        quieting.turns(Switch::Hour, helper(), &chosen, (noon + 60, &berlin()));
        assert_eq!(quieting.turned(true, noon + 60).and_then(|turned| turned.client), helper());
    }

    #[test]
    fn what_a_client_turns_twice_goes_back_to_what_the_person_had() {
        let (chosen, noon) = (DoNotDisturb::default(), utc("2026-12-24T12:00"));
        let helper = || Some(Asker::new("0f", "Helper"));
        for person in [None, Some(Hand::On(None))] {
            for words in [[Switch::On, Switch::Hour], [Switch::Off, Switch::On]] {
                let mut quieting = Quieting { hand: person, ..Quieting::default() };
                for word in words {
                    quieting.turns(word, helper(), &chosen, (noon, &berlin()));
                }
                assert!(quieting.turns_back());
                assert_eq!(quieting.hand, person, "{words:?}");
            }
        }
        // What the person chose between the two is theirs, and stays.
        let mut quieting = Quieting::default();
        quieting.turns(Switch::On, helper(), &chosen, (noon, &berlin()));
        quieting.turns(Switch::Hour, None, &chosen, (noon, &berlin()));
        let hour = quieting.hand;
        quieting.turns(Switch::On, helper(), &chosen, (noon, &berlin()));
        assert!(quieting.turns_back());
        assert_eq!(quieting.hand, hour);
    }

    #[test]
    fn a_choice_made_while_the_clock_was_ahead_is_over_once_it_is_set_back() {
        let chosen = schedule(EACH, (22, 0), (7, 0));
        let ahead = utc("2027-12-24T23:00");
        for (to, why) in [(Switch::Hour, None), (Switch::Off, Some(Why::Schedule))] {
            let mut quieting = Quieting::default();
            quieting.switch(to, &chosen, ahead, &berlin());
            let at = if why.is_some() { "2026-12-24T23:00" } else { "2026-12-24T12:00" };
            assert_eq!(now(&quieting, &chosen, at).map(|on| on.0), why, "{to:?}");
            quieting.forget_over(utc(at));
            assert_eq!(quieting.hand, None);
        }
    }

    #[test]
    fn off_by_hand_holds_until_that_stretch_of_the_schedule_ends() {
        let chosen = schedule(EACH, (22, 0), (7, 0));
        let mut quieting = Quieting::default();
        quieting.switch(Switch::Off, &chosen, utc("2026-12-24T23:00"), &berlin());
        assert_eq!(now(&quieting, &chosen, "2026-12-24T23:00"), None);
        assert_eq!(now(&quieting, &chosen, "2026-12-25T05:59"), None);
        assert_eq!(now(&quieting, &chosen, "2026-12-25T20:59"), None);
        let next = Some((Why::Schedule, Some(utc("2026-12-26T06:00"))));
        assert_eq!(now(&quieting, &chosen, "2026-12-25T21:00"), next);
        // Off outside of it holds off no later stretch.
        quieting.switch(Switch::Off, &chosen, utc("2026-12-24T12:00"), &berlin());
        assert_eq!(quieting.hand, None);
        // An hour by hand that ends within the schedule goes on as its.
        quieting.switch(Switch::Hour, &chosen, utc("2026-12-24T20:30"), &berlin());
        assert_eq!(now(&quieting, &chosen, "2026-12-24T21:15").map(|on| on.0), Some(Why::Person));
        assert_eq!(now(&quieting, &chosen, "2026-12-24T21:30").map(|on| on.0), Some(Why::Schedule));
    }

    #[test]
    fn a_window_that_fills_a_screen_turns_it_on_if_the_person_lets_it() {
        let mut chosen = DoNotDisturb::default();
        let mut quieting = Quieting::default();
        let at = "2026-12-24T12:00";
        quieting.full_screen(3, true);
        quieting.full_screen(4, true);
        quieting.full_screen(3, false);
        assert_eq!(now(&quieting, &chosen, at), Some((Why::FullScreen, None)));
        chosen.full_screen = false;
        assert_eq!(now(&quieting, &chosen, at), None);
        chosen.full_screen = true;
        // Off by hand holds until the next window does.
        quieting.switch(Switch::Off, &chosen, utc(at), &berlin());
        assert_eq!(now(&quieting, &chosen, at), None);
        quieting.full_screen(4, true);
        assert!(now(&quieting, &chosen, at).is_some());
    }
}
