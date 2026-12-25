// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which file that was found stands before which.
//!
//! First comes why it was found ([`Why`]): a name that is just what was
//! typed before one that only begins so, and names before what is inside.
//! Among those that are alike in this, the files stand first that the
//! person opened lately and often ([`Opened`]), then those that were
//! changed last. Where only a size was asked for, from so much up, the
//! largest file stands first whatever else is so.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use crate::names::{Begins, Names, Place, plain};
use crate::question::Question;

/// Why a file was found, the best reason first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// Its name is what was typed, with or without an ending.
    Same,
    /// Its name begins with it.
    Begins,
    /// Words in its name begin with the words of it.
    Word,
    /// Its name holds it.
    Holds,
    /// It is in the file, or some of it is in the name and the rest in the
    /// file.
    Inside,
    /// Its name would hold it, were one letter another.
    Near,
}

/// How often and when a file was opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Opened {
    /// How many times.
    pub times: u32,
    /// When it was last, in seconds from 1970.
    pub last: i64,
}

impl Opened {
    /// What that is worth at the moment `now`: more for what is opened
    /// often, and less the longer ago it was.
    #[must_use]
    pub fn worth(&self, now: i64) -> u32 {
        let days = now.saturating_sub(self.last) / 86_400;
        let lately = match days {
            ..1 => 100,
            1..7 => 70,
            7..30 => 50,
            30..90 => 30,
            _ => 10,
        };
        lately * self.times.min(50)
    }
}

/// The words of a question as names are looked through for them.
#[derive(Clone, Debug)]
pub struct Typed {
    /// Those that have to be there, folded; true for those in quotes, which
    /// have to be there as they are.
    wanted: Vec<(String, bool)>,
    /// Those that must not be.
    unwanted: Vec<(String, bool)>,
    /// All that have to be, as one text.
    whole: String,
}

/// Which words of a question each name holds.
#[derive(Clone, Debug)]
pub struct Held {
    /// For each name a bit for each word that is wanted, the first the
    /// lowest.
    words: Vec<u16>,
    /// The worst place that a word has in the name, of those that are in
    /// it.
    worst: Vec<Place>,
    /// All bits.
    all: u16,
}

impl Typed {
    /// The words of `question`.
    #[must_use]
    pub fn new(question: &Question) -> Typed {
        let folded = |word: &crate::question::Word| (plain(&word.text), word.exact);
        let wanted: Vec<(String, bool)> = question.wanted().map(folded).collect();
        let whole = wanted.iter().map(|(word, _)| word.as_str()).collect::<Vec<_>>().join(" ");
        Typed { wanted, unwanted: question.unwanted().map(folded).collect(), whole }
    }

    /// Whether there are no words that have to be there.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }

    fn places(names: &Names, (word, exact): &(String, bool)) -> Vec<Place> {
        if *exact { names.places(word) } else { names.places_of_typed(word) }
    }

    /// Which of the words each of `names` holds.
    #[must_use]
    pub fn held(&self, names: &Names) -> Held {
        let mut words = vec![0; names.len()];
        let mut worst = vec![Place::Word; names.len()];
        for (at, word) in self.wanted.iter().enumerate() {
            for (number, place) in Typed::places(names, word).into_iter().enumerate() {
                if place != Place::None {
                    words[number] |= 1 << at;
                    worst[number] = worst[number].min(place);
                }
            }
        }
        // At most 16 words count.
        let all = ((1_u32 << self.wanted.len()) - 1) as u16;
        Held { words, worst, all }
    }

    /// The names among `names` that hold a word which must not be there, as
    /// a flag for each; none where every word may be.
    #[must_use]
    pub fn left_out(&self, names: &Names) -> Option<Vec<bool>> {
        let mut out: Option<Vec<bool>> = None;
        for word in &self.unwanted {
            let out = out.get_or_insert_with(|| vec![false; names.len()]);
            for (out, place) in out.iter_mut().zip(Typed::places(names, word)) {
                *out |= place != Place::None;
            }
        }
        out
    }

    /// The names that hold each word, or one like it that has one other
    /// letter.
    #[must_use]
    pub fn near(&self, names: &Names) -> Vec<usize> {
        if self.wanted.iter().any(|(_, exact)| *exact) {
            return Vec::new();
        }
        let mut near = vec![true; names.len()];
        for word in &self.wanted {
            let places = Typed::places(names, word);
            let like = names.near(&word.0);
            for (number, near) in near.iter_mut().enumerate() {
                *near &= places[number] != Place::None || like.contains(&number);
            }
        }
        near.iter().enumerate().filter_map(|(number, near)| near.then_some(number)).collect()
    }

    /// Why name `number` of `names` is found, if it holds every word.
    #[must_use]
    pub fn why(&self, names: &Names, held: &Held, number: usize) -> Option<Why> {
        if held.words[number] != held.all {
            return None;
        }
        if self.wanted.is_empty() {
            return Some(Why::Begins);
        }
        if held.worst[number] != Place::Word {
            return Some(Why::Holds);
        }
        Some(match names.begins(number, &self.whole) {
            Begins::Whole => Why::Same,
            Begins::More => Why::Begins,
            Begins::Not => Why::Word,
        })
    }
}

impl Held {
    /// The words that name `number` does not hold, by a bit for each.
    #[must_use]
    pub fn missing(&self, number: usize) -> u16 {
        self.all & !self.words[number]
    }
}

/// The words of `question` that `name` does not hold, by a bit for each,
/// the first the lowest.
#[must_use]
pub fn missing_in(name: &str, question: &Question) -> u16 {
    let mut names = Names::default();
    names.add(name);
    Typed::new(question).held(&names).missing(0)
}

/// Whether `name` holds each word of `question` that has to be there, and
/// none that must not be.
#[must_use]
pub fn is_in_name(name: &str, question: &Question) -> bool {
    let mut names = Names::default();
    names.add(name);
    let typed = Typed::new(question);
    typed.held(&names).missing(0) == 0
        && typed.left_out(&names).is_none_or(|left_out| left_out == [false])
}

/// Where a file stands among those that were found: the least comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank {
    /// Its size, the largest first, where it was asked for by that; else 0.
    size: Reverse<u64>,
    /// Whether it is not in the very folder that is looked in, but below.
    below: bool,
    why: Why,
    /// [`Opened::worth`], the most first.
    opened: Reverse<u32>,
    /// When it was changed, the last first.
    changed: Reverse<i64>,
}

impl Rank {
    /// The rank of a file that is `here`, in the very folder that is looked
    /// in, was found for this reason, was opened so and changed then.
    #[must_use]
    pub fn new(here: bool, why: Why, opened: u32, changed: i64) -> Rank {
        let (opened, changed) = (Reverse(opened), Reverse(changed));
        Rank { size: Reverse(0), below: !here, why, opened, changed }
    }

    /// The rank of the same file in the answer to `question`, if it has
    /// `size` bytes.
    #[must_use]
    pub fn for_size(self, question: &Question, size: u64) -> Rank {
        if question.is_for_large() { Rank { size: Reverse(size), ..self } } else { self }
    }

    /// Why the file was found.
    #[must_use]
    pub fn why(&self) -> Why {
        self.why
    }
}

#[cfg(test)]
mod tests;
