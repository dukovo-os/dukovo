// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The proof of every rule that joins two sides: that the result still reads
//! as well as with one side in each such place.

use std::collections::BTreeSet;

use super::{Answer, Merge, Rule, Side, State, TextSoFar};

/// How often a text is read to find the places that broke the result. What is
/// not proven by then does not count.
const READ_MAX: usize = 64;

/// What a [`Proof`] has read next.
#[derive(Clone, Debug, Default)]
enum Read {
    /// The text with this side in every place in doubt: the result may have as
    /// many errors as the better of the two.
    Side(Side),
    /// The text with what rules filled these places in with, in order.
    Places(Vec<usize>),
    #[default]
    Nothing,
}

/// A merge with places that rules filled in, and the texts to be read by a
/// grammar before they count: what brings an error into the result is open
/// again in the end.
///
/// ```
/// use text_compare::{Merge, Rules, Structures};
///
/// let (base, one, other) = (b"a b\n", b"a (b\n", b"a b)\n");
/// let merge = Merge::new(base, one, other, &Rules::ALL);
/// let mut proof = merge.into_proof(&Structures::default(), &Rules::ALL);
/// while let Some(read) = proof.text() {
///     let count = |sign| read.text.iter().filter(|byte| **byte == sign).count();
///     proof.tell(Some(count(b'(').abs_diff(count(b')'))));
/// }
/// assert_eq!(proof.finish().result().unwrap(), b"a (b)\n");
/// ```
#[derive(Clone, Debug)]
pub struct Proof {
    merge: Merge,
    /// The places that rules joined from two sides.
    doubted: BTreeSet<usize>,
    proven: BTreeSet<usize>,
    next: Read,
    /// What is read after that, the last one first.
    left: Vec<Vec<usize>>,
    /// The errors that the result may have, which are those of the text with
    /// `better` in every place in doubt.
    allowed: usize,
    better: Side,
    reads: usize,
    /// Whether a reading found more.
    broke: bool,
}

impl Proof {
    pub(super) fn of(merge: Merge) -> Self {
        let doubted: BTreeSet<usize> = (0..merge.places.len())
            .filter(|place| {
                let state = &merge.places[*place].state;
                matches!(state, State::Filled { by, look_over: true } if *by != Rule::OnlySpaces)
            })
            .collect();
        let next = if doubted.is_empty() { Read::Nothing } else { Read::Side(Side::One) };
        Self {
            merge,
            doubted,
            proven: BTreeSet::new(),
            next,
            left: Vec::new(),
            allowed: 0,
            better: Side::One,
            reads: 0,
            broke: false,
        }
    }

    /// The text whose errors are to be counted next, with where each region of
    /// the merge is in it, so that one text can be made of the other by small
    /// edits. Nothing, once the proof is at its end.
    #[must_use]
    pub fn text(&self) -> Option<TextSoFar> {
        let (filled, side) = match &self.next {
            Read::Side(side) => (&[][..], *side),
            Read::Places(places) => (&places[..], self.better),
            Read::Nothing => return None,
        };
        let mut merge = self.merge.clone();
        for place in 0..merge.places.len() {
            if merge.places[place].state == State::Open {
                merge.answer(place, Answer::One);
            }
        }
        for place in self.doubted.difference(&self.proven) {
            if filled.binary_search(place).is_err() {
                let answer = if side == Side::Other { Answer::Other } else { Answer::One };
                merge.answer(*place, answer);
            }
        }
        Some(merge.text_so_far())
    }

    /// Takes in how many errors [`Proof::text`] has, or that nobody could
    /// read it: then nothing more is asked, and only what needs no grammar
    /// stays filled in, as long as no reading had too many errors.
    pub fn tell(&mut self, errors: Option<usize>) {
        self.reads += 1;
        let next = std::mem::take(&mut self.next);
        let Some(errors) = errors else {
            if !self.broke {
                let needs_none = |place: &&usize| !self.needs_grammar(**place);
                self.proven = self.doubted.iter().filter(needs_none).copied().collect();
            }
            return;
        };
        match next {
            Read::Side(side) => {
                if side == Side::One || errors < self.allowed {
                    (self.allowed, self.better) = (errors, side);
                }
                if side == Side::One && errors > 0 {
                    self.next = Read::Side(Side::Other);
                    return;
                }
                self.left = vec![self.doubted.iter().copied().collect()];
            }
            Read::Places(places) if errors <= self.allowed => self.proven.extend(places),
            Read::Places(mut places) => {
                self.broke = true;
                if places.len() > 1 {
                    self.left.push(places.split_off(places.len() / 2));
                    self.left.push(places);
                }
            }
            Read::Nothing => {}
        }
        if self.reads < READ_MAX {
            self.next = self.left.pop().map_or(Read::Nothing, Read::Places);
        }
    }

    fn needs_grammar(&self, place: usize) -> bool {
        let filling = self.merge.places[place].filling.as_ref();
        filling.is_some_and(|filling| matches!(filling.by, Rule::List | Rule::Moved))
    }

    /// The merge. What was not proven is open.
    #[must_use]
    pub fn finish(mut self) -> Merge {
        for place in self.doubted.difference(&self.proven) {
            self.merge.clear(*place);
        }
        self.merge
    }
}
