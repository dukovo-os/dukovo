// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Knowing a place again: in the next commit of a rebase, or after a branch
//! moved on.

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest as _, Sha256};

use super::{Kind, Merge, Ranges, Side, State};
use crate::lines::is_space;

impl Merge {
    /// A name for what the sides disagree about: the same wherever the same
    /// lines stand against each other, in another commit or further down in
    /// the file. Spaces at the ends of lines do not count, nor how lines end.
    /// An answer given to a place fits every other one with its key.
    #[must_use]
    pub fn key(&self, place: usize) -> [u8; 32] {
        self.key_of(self.lines_of(place))
    }

    fn key_of(&self, lines: &Ranges) -> [u8; 32] {
        let mut hash = Sha256::new();
        for side in [Side::Base, Side::One, Side::Other] {
            let (text, range) = (self.texts.of(side), lines.of(side));
            hash.update((range.len() as u64).to_le_bytes());
            for line in text.iter(range) {
                let end = line.iter().rposition(|byte| !is_space(*byte)).map_or(0, |last| last + 1);
                hash.update((end as u64).to_le_bytes());
                hash.update(&line[..end]);
            }
        }
        hash.finalize().into()
    }
}

/// Carries what the person settled in one merge over to another of the same
/// file, after a side moved on for example. An answer goes to the place with
/// the same key, and a place looked over is looked over there too if the same
/// rule filled it in. Where the person made a place of their own, one is made
/// of the same lines there. Where the two merges have different numbers of places
/// with one key, and these had different answers, none goes along.
///
/// Gives the number of answers that did not go along.
pub fn carry(from: &Merge, to: &mut Merge) -> usize {
    make_same_places(from, to);
    let mut by_key = places_by_key(to);
    let mut lost = 0;
    for (key, places) in places_by_key(from) {
        let found = by_key.remove(&key).unwrap_or_default();
        // As many places with one key as before are the same ones in order.
        // If their number is another, the settled ones come first, so that
        // no answer is lost while an open place takes a match. If they were
        // settled in different ways, nobody can tell which way goes where.
        let in_order = places.len() == found.len();
        let mut ways = places.iter().map(|place| from.state(*place)).filter(|way| is_settled(way));
        let first = ways.next();
        if !in_order && ways.any(|way| Some(way) != first) {
            let answers = places.iter().map(|place| from.state(*place));
            lost += answers.filter(|state| matches!(state, State::Answered(_))).count();
            continue;
        }
        let mut found = found.into_iter();
        for place in places {
            let state = from.state(place);
            if !in_order && !is_settled(state) {
                continue;
            }
            match found.next() {
                Some(found) => settle_as(state, to, found),
                None if matches!(state, State::Answered(_)) => lost += 1,
                None => {}
            }
        }
    }
    lost
}

/// Makes the places in `to` that the person made in `from`, where the same
/// happened to the same lines.
fn make_same_places(from: &Merge, to: &mut Merge) {
    let made: BTreeSet<(Kind, [u8; 32])> = (0..from.places())
        .filter_map(|place| Some((from.made_of(place)?, from.key(place))))
        .collect();
    if made.is_empty() {
        return;
    }
    let same = |region: &usize| {
        let region = &to.regions[*region];
        !matches!(region.kind, Kind::Place(_))
            && made.contains(&(region.kind, to.key_of(&region.lines)))
    };
    let regions: Vec<usize> = (0..to.regions.len()).filter(same).collect();
    for region in regions {
        to.make_place(region);
    }
}

fn places_by_key(merge: &Merge) -> BTreeMap<[u8; 32], Vec<usize>> {
    let mut places = BTreeMap::<_, Vec<_>>::new();
    for place in 0..merge.places() {
        places.entry(merge.key(place)).or_default().push(place);
    }
    places
}

fn is_settled(state: &State) -> bool {
    !matches!(state, State::Open | State::Filled { look_over: true, .. })
}

fn settle_as(state: &State, to: &mut Merge, place: usize) {
    match state {
        State::Answered(answer) => to.answer(place, answer.clone()),
        State::Filled { by, look_over: false } => {
            if matches!(to.state(place), State::Filled { by: again, .. } if again == by) {
                to.accept(place);
            }
        }
        State::Open | State::Filled { .. } => {}
    }
}
