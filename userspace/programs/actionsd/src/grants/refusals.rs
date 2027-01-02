// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How often the person is asked. People press Allow to make cards stop,
//! so cards stop by themselves: after three refusals in a row there is a
//! pause, each longer than the last, and one owner's clients get three
//! first cards an hour.
//!
//! Refusals count for the client, and those of a process or a plug-in for
//! who answers for it too, so that a program which starts a new process
//! for each request gains nothing. An app that is a client itself, and what
//! the person types, count for themselves alone: what the person says to
//! them neither stops their owner's scripts nor lets these ask again.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use crate::told::Told;
use crate::who::{Identity, Named, Owner};

/// How many refusals in a row make a pause.
const IN_A_ROW: u8 = 3;

/// How long the pauses are, one after the other. The one after these ends
/// with the service, which ends with the session.
const PAUSES: [Duration; 3] =
    [Duration::from_mins(1), Duration::from_mins(10), Duration::from_hours(1)];

/// How many first cards one owner's clients get in [`FIRST_CARDS_IN`].
const FIRST_CARDS: usize = 3;
const FIRST_CARDS_IN: Duration = Duration::from_hours(1);

/// How many clients' refusals are known. A client comes in with a refusal,
/// which takes the person a press or a minute; past that one goes that is a
/// process or a plug-in, whose owner's count holds for it too.
const CLIENTS_MOST: usize = 1000;

/// The refusals of the clients and their owners, and the first cards. An
/// owner is an app, the terminal or whoever is remote, so there are few.
#[derive(Debug, Default)]
pub(super) struct Refusals {
    clients: BTreeMap<Identity, Row>,
    owners: BTreeMap<Owner, Row>,
    first_cards: BTreeMap<Owner, VecDeque<Duration>>,
}

/// The refusals of one of them since its last yes.
#[derive(Clone, Copy, Debug, Default)]
struct Row {
    /// How many since the last pause began.
    refused: u8,
    /// How many pauses there were.
    pauses: usize,
    /// When the last pause ends.
    until: Option<Until>,
}

/// When a pause ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Until {
    Tick(Duration),
    TheEnd,
}

impl Row {
    fn refused(&mut self, tick: Duration) {
        self.refused += 1;
        if self.refused == IN_A_ROW {
            let pause = PAUSES.get(self.pauses);
            self.until = Some(pause.map_or(Until::TheEnd, |pause| Until::Tick(tick + *pause)));
            self.pauses += 1;
            self.refused = 0;
        }
    }

    fn paused(&self, tick: Duration) -> Option<Until> {
        self.until.filter(|until| *until > Until::Tick(tick))
    }
}

impl Refusals {
    /// What a client is told that would show a card while it or its owner
    /// is paused.
    ///
    /// The owner's pause does not hold for an app that is a client itself,
    /// nor for what the person types: a script they refuse must not stop
    /// them.
    pub fn paused(&self, who: &Named, tick: Duration) -> Option<Told> {
        let client = self.clients.get(&who.identity);
        let owner = counted_owner(who).and_then(|owner| self.owners.get(owner));
        let until = [client, owner].into_iter().flatten().filter_map(|row| row.paused(tick)).max();
        until.map(|until| match until {
            Until::Tick(until) => Told::Paused(until.saturating_sub(tick)),
            Until::TheEnd => Told::PausedForGood,
        })
    }

    /// The person refused a card of `who`'s, or did not answer it.
    pub fn refused(&mut self, who: &Named, tick: Duration) {
        if self.clients.len() >= CLIENTS_MOST && !self.clients.contains_key(&who.identity) {
            // In their order apps come first, then shells.
            self.clients.pop_last();
        }
        self.clients.entry(who.identity.clone()).or_default().refused(tick);
        if let Some(owner) = counted_owner(who) {
            self.owners.entry(owner.clone()).or_default().refused(tick);
        }
    }

    /// The person said yes to a card of `who`'s.
    pub fn allowed(&mut self, who: &Named) {
        self.clients.remove(&who.identity);
        if let Some(owner) = counted_owner(who) {
            self.owners.remove(owner);
        }
    }

    /// Whether the clients of `who`'s owner had all the first cards they get
    /// for now.
    ///
    /// The person typing gets as many as they ask for: no script can make
    /// their line, and one that used up its owner's cards must not stop
    /// them.
    pub fn had_first_cards(&self, who: &Named, tick: Duration) -> bool {
        let shown = self.first_cards.get(&who.owner).filter(|_| !is_typed(who));
        shown.is_some_and(|shown| shown.len() >= FIRST_CARDS && shown[0] + FIRST_CARDS_IN > tick)
    }

    /// A first card of `who`'s goes to the person. One they asked for
    /// themself takes none of their owner's clients'.
    pub fn first_card(&mut self, who: &Named, tick: Duration) {
        if is_typed(who) {
            return;
        }
        let shown = self.first_cards.entry(who.owner.clone()).or_default();
        shown.push_back(tick);
        if shown.len() > FIRST_CARDS {
            shown.pop_front();
        }
    }

    /// The process `process` ended. Its owner's refusals stay.
    pub fn ended(&mut self, process: u64) {
        self.clients.retain(|client, _| client.ends_with() != Some(process));
    }
}

/// The owner that what the person says to `who` counts for too, if one is.
fn counted_owner(who: &Named) -> Option<&Owner> {
    match who.identity {
        Identity::Process { .. } | Identity::Plugin { .. } | Identity::Page { .. } => {
            Some(&who.owner)
        }
        // One in a box gains nothing by a new process, which is the same
        // client, and the person's other programs answer for none in it.
        Identity::App(_) | Identity::Boxed(_) | Identity::Typed { .. } => None,
    }
}

/// Whether `who` is the person, typing.
fn is_typed(who: &Named) -> bool {
    matches!(who.identity, Identity::Typed { .. })
}
