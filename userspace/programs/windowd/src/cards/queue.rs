// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which card shows next (ADR 1048).
//!
//! The owners of the cards that wait take turns, each with the oldest of
//! its own, so none can hold another's back by asking more. A card waits
//! for [`WAIT_MOST_NS`] at the most, unless its owner has more patience.

use std::collections::VecDeque;

/// How long a card waits to show at the most, in nanoseconds.
pub const WAIT_MOST_NS: u64 = 300_000_000_000;

/// Whose turn a card takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    /// An AI client's, by the number actionsd(8) gave it.
    Client(u32),
    /// An app's own, by its bundle's ID.
    App(String),
}

/// A card that waits.
#[derive(Debug)]
pub struct Waiting<T> {
    /// Whose it is.
    pub owner: Owner,
    /// Since when it waits, or `None` if it waits for as long as it takes.
    pub since: Option<u64>,
    /// The card.
    pub card: T,
}

/// The cards that wait.
#[derive(Debug)]
pub struct Queue<T> {
    /// Each owner that has a card here, once, the next one first.
    turns: VecDeque<Owner>,
    /// The cards, each owner's in the order they show in.
    waiting: Vec<Waiting<T>>,
}

impl<T> Queue<T> {
    /// No card.
    pub fn new() -> Queue<T> {
        Queue { turns: VecDeque::new(), waiting: Vec::new() }
    }

    /// How many cards wait.
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// The cards that wait, in no order.
    pub fn iter(&self) -> impl Iterator<Item = &Waiting<T>> {
        self.waiting.iter()
    }

    /// As [`Queue::iter`], to change.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Waiting<T>> {
        self.waiting.iter_mut()
    }

    /// `waiting` waits its turn, behind the cards of its owner and, where
    /// it has none, behind the other owners.
    pub fn push(&mut self, waiting: Waiting<T>) {
        if !self.turns.contains(&waiting.owner) {
            self.turns.push_back(waiting.owner.clone());
        }
        self.waiting.push(waiting);
    }

    /// `waiting` shows before every other.
    pub fn push_first(&mut self, waiting: Waiting<T>) {
        self.turns.retain(|owner| *owner != waiting.owner);
        self.turns.push_front(waiting.owner.clone());
        self.waiting.insert(0, waiting);
    }

    /// Takes the card that shows next. Its owner's turn is over.
    pub fn next(&mut self) -> Option<Waiting<T>> {
        let owner = self.turns.pop_front()?;
        let at = self.waiting.iter().position(|waiting| waiting.owner == owner)?;
        let next = self.waiting.remove(at);
        if self.waiting.iter().any(|waiting| waiting.owner == owner) {
            self.turns.push_back(owner);
        }
        Some(next)
    }

    /// Takes the first card that `is` finds, in the order they came.
    pub fn take(&mut self, is: impl Fn(&Waiting<T>) -> bool) -> Option<Waiting<T>> {
        let at = self.waiting.iter().position(is)?;
        let taken = self.waiting.remove(at);
        if !self.waiting.iter().any(|waiting| waiting.owner == taken.owner) {
            self.turns.retain(|owner| *owner != taken.owner);
        }
        Some(taken)
    }

    /// Takes a card that has waited too long at `now_ns`, if one has.
    pub fn take_late(&mut self, now_ns: u64) -> Option<Waiting<T>> {
        self.take(|waiting| {
            waiting.since.is_some_and(|since| now_ns >= since.saturating_add(WAIT_MOST_NS))
        })
    }

    /// When the next card has waited too long.
    pub fn due(&self) -> Option<u64> {
        let since = self.waiting.iter().filter_map(|waiting| waiting.since).min()?;
        Some(since.saturating_add(WAIT_MOST_NS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waits(client: u32, since: u64, card: &'static str) -> Waiting<&'static str> {
        Waiting { owner: Owner::Client(client), since: Some(since), card }
    }

    /// Every card, in the order they would show.
    fn order(queue: &mut Queue<&'static str>) -> Vec<&'static str> {
        std::iter::from_fn(|| queue.next().map(|next| next.card)).collect()
    }

    #[test]
    fn owners_take_turns_each_with_its_oldest_first() {
        let mut queue = Queue::new();
        for (client, card) in [(1, "a1"), (1, "a2"), (1, "a3"), (2, "b1"), (3, "c1"), (2, "b2")] {
            queue.push(waits(client, 0, card));
        }
        queue.push(Waiting {
            owner: Owner::App("org.example.notes".into()),
            since: None,
            card: "n",
        });
        assert_eq!(queue.len(), 7);
        assert_eq!(order(&mut queue), ["a1", "b1", "c1", "n", "a2", "b2", "a3"]);
        assert_eq!(queue.len(), 0);
    }

    #[test]
    fn one_that_asks_again_and_again_waits_behind_the_others() {
        let mut queue = Queue::new();
        queue.push(waits(1, 0, "a1"));
        queue.push(waits(2, 0, "b1"));
        assert_eq!(queue.next().unwrap().card, "a1");
        queue.push(waits(1, 0, "a2"));
        queue.push(waits(3, 0, "c1"));
        assert_eq!(order(&mut queue), ["b1", "a2", "c1"]);
    }

    #[test]
    fn a_card_put_first_shows_next_and_takes_its_owners_turn() {
        let mut queue = Queue::new();
        queue.push(waits(1, 0, "a1"));
        queue.push(waits(2, 0, "b1"));
        queue.push(waits(2, 0, "b2"));
        queue.push_first(waits(2, 0, "b0"));
        assert_eq!(order(&mut queue), ["b0", "a1", "b1", "b2"]);
    }

    #[test]
    fn a_card_taken_out_leaves_no_turn_behind() {
        let mut queue = Queue::new();
        queue.push(waits(1, 0, "a1"));
        queue.push(waits(2, 0, "b1"));
        assert_eq!(queue.take(|waiting| waiting.card == "a1").unwrap().card, "a1");
        assert!(queue.take(|waiting| waiting.card == "a1").is_none());
        assert_eq!(order(&mut queue), ["b1"]);
    }

    #[test]
    fn a_card_waits_five_minutes_at_the_most_unless_it_has_the_patience() {
        let mut queue = Queue::new();
        queue.push(Waiting { owner: Owner::App("a".into()), since: None, card: "patient" });
        assert_eq!(queue.due(), None);
        queue.push(waits(1, 20, "second"));
        queue.push(waits(2, 10, "first"));
        assert_eq!(queue.due(), Some(WAIT_MOST_NS + 10));
        assert!(queue.take_late(WAIT_MOST_NS + 9).is_none());
        assert_eq!(queue.take_late(WAIT_MOST_NS + 10).unwrap().card, "first");
        assert_eq!(queue.take_late(WAIT_MOST_NS + 20).unwrap().card, "second");
        assert!(queue.take_late(u64::MAX).is_none());
        assert_eq!(queue.len(), 1);
    }
}
