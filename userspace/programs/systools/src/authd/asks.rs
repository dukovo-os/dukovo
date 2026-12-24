// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A managed person's asks (ADR 1111): to install an app, or for more
//! time, which their managers answer yes or no.
//!
//! [`ASKS`] keeps them, only authd's: a first line `next N`, the number
//! the next ask gets, then an ask a line, in JSON. A waiting ask lapses
//! after [`LAPSE`], and an answered or lapsed one is forgotten [`KEEP`]
//! after its answer, so that the file stays small and a number stays one
//! ask's for as long as anyone would type it. A person has at most
//! [`WAITING_MAX`] asks waiting, and asking again for what waits answers
//! with the ask that waits.

use serde::{Deserialize, Serialize};

use super::{read_text, replace};

/// The asks, and the number of the next.
pub(super) const ASKS: &str = "/system/state/authd/asks";

/// The most asks a person has waiting.
pub(super) const WAITING_MAX: usize = 20;

/// How long an ask waits for an answer, in seconds: a week.
pub(super) const LAPSE: i64 = 7 * 24 * 60 * 60;

/// How long an answered or lapsed ask is kept, in seconds: 30 days.
pub(super) const KEEP: i64 = 30 * 24 * 60 * 60;

/// How long the managers hear nothing more of an ask that waits, however
/// often it is asked, in seconds: an hour.
const QUIET: i64 = 60 * 60;

/// An ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Ask {
    /// Its number.
    pub id: u64,
    /// The number of the account that asked.
    pub account: u32,
    /// What it asks for.
    #[serde(flatten)]
    pub what: What,
    /// When, in seconds since 1970.
    pub asked: i64,
    /// When its managers were last told of it, if again since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_again: Option<i64>,
    /// Where it stands.
    pub state: State,
    /// When it was answered, or lapsed.
    pub answered: Option<i64>,
    /// The number of the account that answered it.
    pub by: Option<u32>,
}

/// What an ask asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum What {
    /// To install a bundle, or an update that asks for more.
    Install {
        /// The bundle, as bundled said it.
        install: Install,
    },
    /// A manager's yes to an AI client acting for the person. A yes only
    /// marks the ask.
    #[serde(rename = "ai-actions")]
    AiActions {
        /// The client's name, as the system account that asked said it.
        client: String,
    },
    /// More minutes past the person's hours.
    Time {
        /// How many.
        minutes: u32,
    },
}

/// A bundle asked for, as bundled(8) said it (ADR 1113).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Install {
    /// Its ID.
    pub id: String,
    /// Its publisher's key.
    pub key: String,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its publisher's name.
    pub publisher: String,
    /// What it asks for: everything for a first install, what is more for
    /// an update.
    pub asks_for: Vec<String>,
    /// Whether it updates a version the person has.
    pub update: bool,
}

/// Where an ask stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum State {
    /// No one answered it yet.
    Waiting,
    /// A manager said yes.
    Yes,
    /// A manager said no.
    No,
    /// No one answered it in [`LAPSE`], or its person is no longer
    /// managed.
    Lapsed,
}

/// The asks, as the file keeps them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Asks {
    next: u64,
    asks: Vec<Ask>,
}

impl Default for Asks {
    fn default() -> Asks {
        Asks { next: 1, asks: Vec::new() }
    }
}

impl Asks {
    /// The file, or no asks when it is not there.
    ///
    /// # Errors
    ///
    /// If it is there and cannot be read.
    pub(super) fn read() -> Result<Asks, String> {
        let text = read_text(ASKS).map_err(|err| format!("cannot read {ASKS}: {err}"))?;
        Ok(Asks::parse(&text))
    }

    /// The asks in `text`. A line that cannot be read is said in the log
    /// and left out.
    fn parse(text: &str) -> Asks {
        let mut asks = Asks::default();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            if let Some(next) = line.strip_prefix("next ") {
                asks.next = next.parse().unwrap_or(asks.next);
                continue;
            }
            match serde_json::from_str::<Ask>(line) {
                Ok(ask) => asks.asks.push(ask),
                Err(err) => {
                    eprintln!("authd: {ASKS}: an ask that cannot be read is left out: {err}");
                }
            }
        }
        // A number is never one a kept ask has.
        let highest = asks.asks.iter().map(|ask| ask.id).max().unwrap_or(0);
        asks.next = asks.next.max(highest + 1);
        asks
    }

    fn text(&self) -> String {
        let mut text = format!("next {}\n", self.next);
        for ask in &self.asks {
            // An ask is plain strings and numbers, which serialize.
            if let Ok(line) = serde_json::to_string(ask) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        text
    }

    /// Writes them whole, into a new file renamed over the old one.
    ///
    /// # Errors
    ///
    /// If the file cannot be written.
    pub(super) fn write(&self) -> Result<(), String> {
        replace(ASKS, &self.text(), 0o600)
    }

    /// Lapses the asks that waited [`LAPSE`] and forgets those answered
    /// [`KEEP`] ago, at `now`; whether any changed.
    pub(super) fn tidy(&mut self, now: i64) -> bool {
        let before = self.asks.clone();
        for ask in &mut self.asks {
            if ask.state == State::Waiting && now - ask.asked >= LAPSE {
                ask.state = State::Lapsed;
                ask.answered = Some(now);
            }
        }
        self.asks.retain(|ask| ask.answered.is_none_or(|answered| now - answered < KEEP));
        self.asks != before
    }

    /// The number of the ask of `account` for `what` that waits, if one
    /// does.
    pub(super) fn waiting_for(&self, account: u32, what: &What) -> Option<u64> {
        self.asks
            .iter()
            .find(|ask| {
                ask.account == account
                    && ask.state == State::Waiting
                    && same_subject(&ask.what, what)
            })
            .map(|ask| ask.id)
    }

    /// Where the newest ask of `account` for `what` stands, if there is
    /// one.
    pub(super) fn last_for(&self, account: u32, what: &What) -> Option<State> {
        let same = |ask: &&Ask| ask.account == account && same_subject(&ask.what, what);
        self.asks.iter().filter(same).max_by_key(|ask| ask.id).map(|ask| ask.state)
    }

    /// Files `what` for `account` at `now`, and gives its number: that of
    /// the same ask when one waits.
    ///
    /// An ask for more minutes than the one that waits takes its place
    /// under a number of its own, so that a yes to the few that a manager
    /// was told of gives no more. One for fewer is the one that waits.
    ///
    /// # Errors
    ///
    /// When the account has [`WAITING_MAX`] asks waiting.
    pub(super) fn file(&mut self, account: u32, what: What, now: i64) -> Result<u64, String> {
        if let Some(same) = self.waiting_for(account, &what).and_then(|id| self.get(id)) {
            let id = same.id;
            let more = match (&same.what, &what) {
                (What::Time { minutes: few }, What::Time { minutes }) => minutes > few,
                _ => false,
            };
            if !more {
                return Ok(id);
            }
            self.asks.retain(|ask| ask.id != id);
        }
        let count =
            self.asks.iter().filter(|a| a.account == account && a.state == State::Waiting).count();
        if count >= WAITING_MAX {
            return Err(format!(
                "{count} asks wait for an answer already; ask again once a manager answers some"
            ));
        }
        let id = self.next;
        self.next += 1;
        self.asks.push(Ask {
            id,
            account,
            what,
            asked: now,
            told_again: None,
            state: State::Waiting,
            answered: None,
            by: None,
        });
        Ok(id)
    }

    /// Whether the managers are told once more at `now` of the ask `id`,
    /// which waits and is asked again: not within [`QUIET`] of the last time.
    pub(super) fn tells_again(&mut self, id: u64, now: i64) -> bool {
        let Some(ask) = self.asks.iter_mut().find(|ask| ask.id == id) else { return false };
        let last = ask.told_again.unwrap_or(ask.asked);
        // A clock that was set back is no reason to stay quiet.
        let tells = !(last..last.saturating_add(QUIET)).contains(&now);
        if tells {
            ask.told_again = Some(now);
        }
        tells
    }

    /// The ask `id`.
    pub(super) fn get(&self, id: u64) -> Option<&Ask> {
        self.asks.iter().find(|ask| ask.id == id)
    }

    /// Answers the ask `id`, which waits, for `by` at `now`; the ask as
    /// answered.
    ///
    /// # Errors
    ///
    /// When there is no such ask, or it does not wait.
    pub(super) fn answer(&mut self, id: u64, yes: bool, by: u32, now: i64) -> Result<Ask, String> {
        let ask = self.asks.iter_mut().find(|ask| ask.id == id).ok_or_else(|| no_ask(id))?;
        if ask.state != State::Waiting {
            return Err(format!("ask {id} waits no more: it was answered or it lapsed"));
        }
        ask.state = if yes { State::Yes } else { State::No };
        ask.answered = Some(now);
        ask.by = Some(by);
        Ok(ask.clone())
    }

    /// The asks that wait for an answer, oldest first.
    pub(super) fn waiting(&self) -> impl Iterator<Item = &Ask> {
        self.asks.iter().filter(|ask| ask.state == State::Waiting)
    }

    /// In how many seconds from `now` the next ask that waits lapses;
    /// none when none waits.
    pub(super) fn next_lapse(&self, now: i64) -> Option<u64> {
        let first = self.waiting().map(|ask| ask.asked.saturating_add(LAPSE)).min()?;
        Some(u64::try_from(first.saturating_sub(now)).unwrap_or(0).max(1))
    }

    /// The asks of the accounts `shown` picks, oldest first.
    pub(super) fn of(&self, shown: impl Fn(u32) -> bool) -> Vec<&Ask> {
        self.asks.iter().filter(|ask| shown(ask.account)).collect()
    }

    /// Lapses the waiting asks of `account` at `now`: it is no longer
    /// managed. Whether one waited.
    pub(super) fn lapse(&mut self, account: u32, now: i64) -> bool {
        let mut lapsed = false;
        for ask in
            self.asks.iter_mut().filter(|a| a.account == account && a.state == State::Waiting)
        {
            ask.state = State::Lapsed;
            ask.answered = Some(now);
            lapsed = true;
        }
        lapsed
    }

    /// Forgets every ask of `account`: it was removed. Whether it had one.
    pub(super) fn forget(&mut self, account: u32) -> bool {
        let before = self.asks.len();
        self.asks.retain(|ask| ask.account != account);
        self.asks.len() != before
    }
}

/// The words of a refusal for an ask that is not there.
pub(super) fn no_ask(id: u64) -> String {
    format!("there is no ask {id}: user asks lists them")
}

/// Whether two asks ask for the same thing: the same version of a bundle,
/// or more time, whatever the minutes.
fn same_subject(a: &What, b: &What) -> bool {
    match (a, b) {
        (What::Install { install: a }, What::Install { install: b }) => {
            a.id == b.id && a.key == b.key && a.version == b.version
        }
        (What::Time { .. }, What::Time { .. }) => true,
        (What::AiActions { client: a }, What::AiActions { client: b }) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meander(version: &str) -> What {
        What::Install {
            install: Install {
                id: "org.example.meander".into(),
                key: "RWQf6".into(),
                name: "Meander".into(),
                version: version.into(),
                publisher: "Example Games".into(),
                asks_for: vec!["network".into()],
                update: false,
            },
        }
    }

    #[test]
    fn asks_read_back_as_written() {
        let mut asks = Asks::default();
        asks.file(1002, meander("1.0"), 100).unwrap();
        asks.file(1002, What::Time { minutes: 30 }, 200).unwrap();
        let text = asks.text();
        assert!(text.starts_with("next 3\n"));
        assert!(text.contains(r#""kind":"install","install":{"id":"org.example.meander""#));
        assert!(text.contains(r#""kind":"time","minutes":30"#));
        assert_eq!(Asks::parse(&text), asks);
    }

    #[test]
    fn an_ask_for_a_client_is_one_for_each_name_and_reads_back() {
        let client = |name: &str| What::AiActions { client: name.into() };
        let mut asks = Asks::default();
        let first = asks.file(1002, client("claw"), 100).unwrap();
        assert_eq!(asks.file(1002, client("claw"), 110).unwrap(), first);
        assert_ne!(asks.file(1002, client("other"), 120).unwrap(), first);
        let text = asks.text();
        assert!(text.contains(r#""kind":"ai-actions","client":"claw""#), "{text}");
        assert_eq!(Asks::parse(&text), asks);
    }

    #[test]
    fn a_line_that_cannot_be_read_is_left_out_and_its_number_not_given_again() {
        let text = "next 2\n{\"id\":9,\"account\":1002,\"kind\":\"time\",\"minutes\":5,\"asked\":1,\
                    \"state\":\"waiting\",\"answered\":null,\"by\":null}\n{not json\n";
        let mut asks = Asks::parse(text);
        assert_eq!(asks.of(|_| true).len(), 1);
        assert_eq!(asks.file(1003, What::Time { minutes: 5 }, 2).unwrap(), 10);
    }

    #[test]
    fn a_yes_to_the_minutes_a_manager_saw_gives_no_more_of_them() {
        let mut asks = Asks::default();
        let first = asks.file(1002, What::Time { minutes: 15 }, 100).unwrap();
        let more = asks.file(1002, What::Time { minutes: 45 }, 110).unwrap();
        assert_ne!(more, first);
        assert!(asks.answer(first, true, 1000, 120).is_err());
        assert_eq!(asks.waiting().count(), 1);
        // Fewer are the ask that waits, so that nobody is told again for
        // each of them.
        assert_eq!(asks.file(1002, What::Time { minutes: 5 }, 130).unwrap(), more);
        assert_eq!(asks.answer(more, true, 1000, 140).unwrap().what, What::Time { minutes: 45 });
    }

    #[test]
    fn asking_again_for_what_waits_gives_the_ask_that_waits() {
        let mut asks = Asks::default();
        let first = asks.file(1002, What::Time { minutes: 15 }, 100).unwrap();
        let install = asks.file(1002, meander("1.0"), 120).unwrap();
        assert_eq!(asks.file(1002, meander("1.0"), 130).unwrap(), install);
        assert_ne!(asks.file(1002, meander("1.1"), 140).unwrap(), install);
        // Another person's ask is theirs.
        assert_ne!(asks.file(1003, What::Time { minutes: 15 }, 150).unwrap(), first);
    }

    #[test]
    fn the_managers_hear_again_of_what_waits_once_an_hour_at_most() {
        let mut asks = Asks::default();
        let id = asks.file(1002, meander("1.0"), 100).unwrap();
        let hour = 60 * 60;
        let tells = [101, 99 + hour, 100 + hour, 101 + hour, 100 + 2 * hour];
        assert_eq!(tells.map(|now| asks.tells_again(id, now)), [false, false, true, false, true]);
        assert_eq!(Asks::parse(&asks.text()), asks);
        assert!(asks.tells_again(id, 50), "the clock was set back");
        assert!(!asks.tells_again(id + 1, 50));
    }

    #[test]
    fn a_person_has_at_most_twenty_asks_waiting() {
        let mut asks = Asks::default();
        for n in 0..WAITING_MAX {
            asks.file(1002, meander(&n.to_string()), 100).unwrap();
        }
        let refused = asks.file(1002, meander("more"), 100).unwrap_err();
        assert!(refused.contains("20 asks wait"));
        asks.answer(1, false, 1000, 200).unwrap();
        asks.file(1002, meander("more"), 300).unwrap();
    }

    #[test]
    fn an_answer_is_given_once() {
        let mut asks = Asks::default();
        assert_eq!(asks.waiting_for(1002, &What::Time { minutes: 5 }), None);
        let id = asks.file(1002, What::Time { minutes: 30 }, 100).unwrap();
        assert_eq!(asks.waiting_for(1002, &What::Time { minutes: 5 }), Some(id));
        let answered = asks.answer(id, true, 1000, 200).unwrap();
        assert_eq!(
            (answered.state, answered.answered, answered.by),
            (State::Yes, Some(200), Some(1000))
        );
        assert!(asks.answer(id, false, 1000, 300).unwrap_err().contains("waits no more"));
        assert!(asks.answer(99, true, 1000, 300).unwrap_err().contains("there is no ask 99"));
    }

    #[test]
    fn asks_lapse_after_a_week_and_go_thirty_days_after() {
        let mut asks = Asks::default();
        let id = asks.file(1002, What::Time { minutes: 30 }, 0).unwrap();
        assert!(!asks.tidy(LAPSE - 1));
        assert!(asks.tidy(LAPSE));
        assert_eq!(asks.get(id).unwrap().state, State::Lapsed);
        assert!(!asks.tidy(LAPSE + KEEP - 1));
        assert!(asks.tidy(LAPSE + KEEP));
        assert_eq!(asks.get(id), None);
    }

    #[test]
    fn an_account_no_longer_managed_has_no_ask_waiting() {
        let mut asks = Asks::default();
        let id = asks.file(1002, What::Time { minutes: 30 }, 0).unwrap();
        assert!(asks.lapse(1002, 10));
        assert_eq!(asks.get(id).unwrap().state, State::Lapsed);
        // Nothing more lapses, and the file need not be written.
        assert!(!asks.lapse(1002, 20));
        assert!(asks.forget(1002));
        assert!(asks.of(|_| true).is_empty());
        assert!(!asks.forget(1002));
    }
}
