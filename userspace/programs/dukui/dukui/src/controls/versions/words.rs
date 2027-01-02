// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words that changed in the lines in view: found when a line first comes
//! into view, and kept while the same versions show.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use text_compare::{ChangedWords, changed_words};

use super::texts::is_long;
use crate::versions::{Side, Versions};

/// How many lines keep their words, and how many changes their pairs: those of
/// many screens. All are let go when there are more, and those in view are
/// found again.
const KEPT: usize = 4096;

/// The places of changed words in a line, in bytes from its start.
type Places = Rc<[Range<usize>]>;

/// The words found so far.
#[derive(Default)]
pub(in crate::controls) struct Words {
    /// The lines of a change that became one another.
    pairs: HashMap<usize, Rc<[(usize, usize)]>>,
    found: HashMap<(Side, usize), Places>,
}

impl Words {
    pub(in crate::controls) fn forget(&mut self) {
        self.pairs.clear();
        self.found.clear();
    }

    /// The line of the other version that line `line` of change `change`
    /// became or came from, if there is one.
    pub(super) fn pair(
        &mut self,
        versions: &Versions,
        change: usize,
        (side, line): (Side, usize),
    ) -> Option<usize> {
        if self.pairs.len() >= KEPT && !self.pairs.contains_key(&change) {
            self.pairs.clear();
        }
        let pairs = self.pairs.entry(change).or_insert_with(|| versions.pairs(change).into());
        let at = match side {
            Side::Old => pairs.binary_search_by_key(&line, |(old, _)| *old),
            Side::New => pairs.binary_search_by_key(&line, |(_, new)| *new),
        };
        let (old, new) = pairs[at.ok()?];
        Some(if side == Side::Old { new } else { old })
    }

    /// The words of line `line` of change `change` that are not in the line
    /// that it became. None for a line that became none, for one of which
    /// most changed, and for a very long one.
    pub(in crate::controls) fn of(
        &mut self,
        versions: &Versions,
        change: usize,
        (side, line): (Side, usize),
    ) -> Places {
        if let Some(found) = self.found.get(&(side, line)) {
            return Rc::clone(found);
        }
        if self.found.len() >= KEPT {
            self.found.clear();
        }
        let pair = self.pair(versions, change, (side, line)).map(|other| match side {
            Side::Old => (line, other),
            Side::New => (other, line),
        });
        let pair = pair.filter(|(old, new)| {
            !is_long(versions, Side::Old, *old) && !is_long(versions, Side::New, *new)
        });
        let Some((old, new)) = pair else {
            let none: Places = Rc::new([]);
            self.found.insert((side, line), Rc::clone(&none));
            return none;
        };
        let (of_old, of_new) = match changed_words(
            versions.text(Side::Old).line(old),
            versions.text(Side::New).line(new),
        ) {
            ChangedWords::Some { old, new } => (old.into(), new.into()),
            ChangedWords::All => (Places::default(), Places::default()),
        };
        self.found.insert((Side::Old, old), Rc::clone(&of_old));
        self.found.insert((Side::New, new), Rc::clone(&of_new));
        if side == Side::Old { of_old } else { of_new }
    }

    /// How many lines the words were looked for in.
    #[cfg(test)]
    pub(super) fn looked_in(&self) -> usize {
        self.found.len()
    }
}
