// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which region typed letters belong to.
//!
//! Each byte of the result is a region's, so what an edit takes out comes from
//! the regions it was in. What it puts in goes to the region where the edit
//! begins. Between two regions that is a choice:
//!
//! - lines that are put in between belong to the place without text that is
//!   there, if one is: the person fills it in, whether they began at the end
//!   of the line above or at the start of the one below;
//! - anything goes to the place without text that the person is at;
//! - else it belongs to the region whose line it stands in.

use std::collections::BTreeMap;
use std::ops::Range;

use super::edit::{Held, Swap};
use super::{MergeDraft, Standing};
use crate::document::Edit;

impl MergeDraft {
    /// What a change of the result's text does, or nothing for one that is
    /// outside of it or changes nothing.
    pub(super) fn typing(&self, edit: Edit) -> Option<Swap> {
        let edit = edit.sorted();
        if edit.ranges().iter().all(|(range, text)| range.is_empty() && text.is_empty()) {
            return None;
        }
        let len = self.result.len();
        let mut regions: BTreeMap<usize, Held> = BTreeMap::new();
        for (range, text) in edit.ranges() {
            if range.start > range.end || range.end > len {
                return None;
            }
            let mut touch = |region: usize, taken: usize, put: usize| {
                let held = regions.entry(region).or_insert_with(|| self.held(region));
                (held.typed, held.lent) = (true, false);
                held.len = (held.len + put).saturating_sub(taken);
            };
            if !text.is_empty() {
                touch(self.home_of(range, text), 0, text.len());
            }
            if range.is_empty() {
                continue;
            }
            for region in self.region_at(range.start)..=self.region_at(range.end - 1) {
                let bytes = self.bytes(region);
                let taken = range.start.max(bytes.start)..range.end.min(bytes.end);
                if !taken.is_empty() {
                    touch(region, taken.len(), 0);
                }
            }
        }
        let about = regions.keys().copied().find(|region| self.is_place(*region));
        Some(Swap { about, text: Some(edit), regions: regions.into_iter().collect() })
    }

    /// The region that gets `text`, which is put in for `range`.
    fn home_of(&self, range: &Range<usize>, text: &str) -> usize {
        if !range.is_empty() {
            return self.region_at(range.start);
        }
        let (at, whole_lines) = self.between_lines(range.start, text);
        if let Some(empty) = self.empty_place_at(at, whole_lines) {
            return empty;
        }
        let at = range.start;
        let region = self.region_at(at);
        let starts_line = at == 0 || self.result.rope().byte(at - 1) == b'\n';
        // In the middle of a line that two regions share, and at the end of
        // the text, the letters go on with what is above.
        let goes_on_above = if at == self.result.len() {
            0..region + 1
        } else if self.bytes(region).start == at && !starts_line {
            0..region
        } else {
            return region;
        };
        let above = goes_on_above.rev().find(|above| !self.bytes(*above).is_empty());
        above.or(self.at).unwrap_or(region)
    }

    /// Where `text` put in at `at` stands between two lines, and whether it is
    /// whole lines there: a break with more behind it, put in before the break
    /// of a line, is the same as that and a break put in after it.
    fn between_lines(&self, at: usize, text: &str) -> (usize, bool) {
        for line_end in ["\r\n", "\n"] {
            let end = at + line_end.len();
            let breaks_here = end <= self.result.len()
                && self.result.is_char_boundary(end)
                && self.result.slice(at..end) == line_end;
            if breaks_here && text.starts_with(line_end) {
                return (end, true);
            }
        }
        (at, text.ends_with('\n'))
    }

    /// The place without text at `at` that text put in there fills in: the one
    /// that the person is at, or for whole lines also one that is open.
    fn empty_place_at(&self, at: usize, whole_lines: bool) -> Option<usize> {
        let first = self.parts.partition_point(|part| part.end < at);
        let empty = (first..self.parts.len())
            .take_while(|region| self.bytes(*region).start <= at)
            .filter(|region| self.bytes(*region) == (at..at) && self.is_place(*region));
        let empty: Vec<usize> = empty.collect();
        let here = empty.iter().find(|region| self.at == Some(**region));
        let open = |region: &&usize| {
            self.place_at(**region).is_some_and(|place| place.standing() == Standing::Open)
        };
        here.or_else(|| empty.iter().find(open).filter(|_| whole_lines)).copied()
    }
}
