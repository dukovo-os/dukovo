// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is said of a traced run, as `dkv::trace` has it, on its way out:
//! texts and stacks are said once and get their numbers here.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use dkv::trace::{Part, Writer};

/// The most texts, and the most stacks, whose numbers are known: more than
/// the paths a large app opens and the places it calls from. Past it, all
/// are forgotten, and what comes again is said again under a new number.
const KNOWN_MOST: usize = 1 << 16;

/// The parts of a trace that were not sent yet, and the numbers of what was
/// said.
pub(super) struct Telling {
    writer: Writer,
    /// When the trace began, on the kernel's clock.
    began_ns: u64,
    texts: Known<Arc<str>>,
    /// The texts by their numbers, for those that are known.
    by_number: HashMap<u32, Arc<str>>,
    stacks: Known<Vec<u64>>,
}

/// Things and the numbers they have.
struct Known<K> {
    numbers: HashMap<K, u32>,
    last: u32,
}

impl<K> Default for Known<K> {
    fn default() -> Known<K> {
        Known { numbers: HashMap::new(), last: 0 }
    }
}

impl<K: Eq + Hash> Known<K> {
    /// The next number, which `thing` has from now on.
    fn add(&mut self, thing: K) -> u32 {
        if self.numbers.len() >= KNOWN_MOST {
            self.numbers.clear();
        }
        self.last = self.last.saturating_add(1);
        self.numbers.insert(thing, self.last);
        self.last
    }
}

impl Telling {
    /// Of a trace that began at `began_ns`.
    pub(super) fn new(began_ns: u64) -> Telling {
        Telling {
            writer: Writer::default(),
            began_ns,
            texts: Known::default(),
            by_number: HashMap::new(),
            stacks: Known::default(),
        }
    }

    /// When the trace began, on the kernel's clock.
    pub(super) fn began_ns(&self) -> u64 {
        self.began_ns
    }

    /// The time `ns` of the kernel's clock, as the trace has it.
    pub(super) fn at(&self, ns: u64) -> u64 {
        ns.saturating_sub(self.began_ns)
    }

    /// Says `part`.
    pub(super) fn put(&mut self, part: &Part<'_>) {
        self.writer.put(part);
    }

    /// The number of `text`, which is said if it was not yet; 0 for an
    /// empty one.
    pub(super) fn text(&mut self, text: &str) -> u32 {
        if text.is_empty() {
            return 0;
        }
        if let Some(&number) = self.texts.numbers.get(text) {
            return number;
        }
        self.writer.put(&Part::Text(text));
        let text: Arc<str> = text.into();
        let number = self.texts.add(Arc::clone(&text));
        if self.by_number.len() >= KNOWN_MOST {
            self.by_number.clear();
        }
        self.by_number.insert(number, text);
        number
    }

    /// The text of the number `number`; an empty one if it is not known any
    /// more, and for 0.
    pub(super) fn text_of(&self, number: u32) -> Arc<str> {
        self.by_number.get(&number).cloned().unwrap_or_default()
    }

    /// The number of the stack `frames`, as [`Telling::text`] has one's.
    pub(super) fn stack(&mut self, frames: Vec<u64>) -> u32 {
        if frames.is_empty() {
            return 0;
        }
        if let Some(&number) = self.stacks.numbers.get(&frames) {
            return number;
        }
        self.writer.put(&Part::Stack(frames.clone()));
        self.stacks.add(frames)
    }

    /// How many bytes were said and not taken.
    pub(super) fn len(&self) -> usize {
        self.writer.len()
    }

    /// What was said and not taken.
    pub(super) fn take(&mut self) -> Vec<u8> {
        self.writer.take()
    }
}

#[cfg(test)]
mod tests {
    use dkv::trace::Reader;

    use super::*;

    #[test]
    fn a_text_and_a_stack_are_said_once_and_nothing_has_the_number_0() {
        let mut telling = Telling::new(1_000);
        assert_eq!(["", "a", "b", "a"].map(|text| telling.text(text)), [0, 1, 2, 1]);
        assert_eq!([vec![], vec![7], vec![8], vec![7]].map(|s| telling.stack(s)), [0, 1, 2, 1]);
        assert_eq!((&*telling.text_of(2), &*telling.text_of(0)), ("b", ""));
        assert_eq!((telling.at(1_500), telling.at(900)), (500, 0));
        let bytes = telling.take();
        let (mut reader, mut rest, mut parts) = (Reader::default(), &bytes[..], 0);
        while let Some((_, length)) = reader.next(rest).unwrap() {
            (rest, parts) = (&rest[length..], parts + 1);
        }
        assert_eq!((parts, telling.len()), (4, 0));
    }

    #[test]
    fn what_is_forgotten_is_said_again_under_a_new_number() {
        let mut telling = Telling::new(0);
        let first = telling.text("first");
        for number in 0..KNOWN_MOST {
            telling.text(&number.to_string());
        }
        assert!(telling.texts.numbers.len() <= KNOWN_MOST);
        assert!(telling.by_number.len() <= KNOWN_MOST);
        assert!(telling.text("first") > first);
    }
}
