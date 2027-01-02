// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an edit does to a draft. An answer is worked out on a copy of the
//! merge, which shares the texts, and becomes a [`Swap`] like typed letters do;
//! [`MergeDraft::swap`] is the one place where a draft changes.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use super::edit::{Asks, Held, Swap};
use super::{Kind, Merge, MergeDraft, MergeEdit, MergePlace, Standing, State};
use crate::document::Edit;

impl MergeDraft {
    /// Makes a change, and gives the one that takes it back, which the app
    /// records with [`Cx::undo`](crate::Cx::undo). Nothing comes back where
    /// nothing is to be undone: for a step to another place, for an answer that
    /// was there already, and for an edit that does not fit, as one that was made
    /// for a draft that has changed since, or an answer that is no UTF-8. The
    /// draft stays as it is then.
    ///
    /// The person is then at the place that the change was about.
    pub fn apply(&mut self, edit: MergeEdit) -> Option<MergeEdit> {
        let swap = match edit.0 {
            Asks::GoTo(region) => {
                self.go_to(region);
                return None;
            }
            Asks::ShowBefore(shown) => {
                self.shows_before = shown;
                return None;
            }
            Asks::Type(edit) => self.typing(edit)?,
            Asks::Answer(region, answer) => {
                self.settling(region, |merge, place| merge.answer(place, answer))?
            }
            Asks::Reopen(region) => self.settling(region, Merge::clear)?,
            Asks::Accept(region) => self.accepting(|place| place.region == region),
            Asks::AcceptAll(rule) => self.accepting(|place| place.rule() == Some(rule)),
            Asks::MakePlace(region) => self.making_place(region)?,
            Asks::Swap(swap) => *swap,
        };
        let back = self.swap(swap)?;
        if let Some(about) = back.about {
            self.go_to(about);
        }
        Some(MergeEdit(Asks::Swap(Box::new(back))))
    }

    /// Makes `swap` and gives the one back that undoes it, or changes nothing
    /// where it does not fit or is what is there already.
    fn swap(&mut self, swap: Swap) -> Option<Swap> {
        let Swap { about, text, regions } = swap;
        if regions.iter().any(|(region, _)| *region >= self.parts.len()) {
            return None;
        }
        let before: Vec<(usize, Held)> =
            regions.iter().map(|(region, _)| (*region, self.held(*region))).collect();
        if text.is_none() && before == regions {
            return None;
        }
        let mut next = self.clone();
        let text = match text {
            Some(edit) => Some(next.result.apply(edit).ok()?),
            None => None,
        };
        let parts = Arc::make_mut(&mut next.parts);
        let mut longer = 0;
        let mut changed = regions.iter().peekable();
        let first = regions.first().map_or(0, |(first, _)| *first);
        for (region, part) in parts.iter_mut().enumerate().skip(first) {
            if let Some((_, held)) = changed.next_if(|(at, _)| *at == region) {
                let len = self.bytes(region).len();
                longer += signed(held.len) - signed(len);
                (part.typed, part.lent, part.made) = (held.typed, held.lent, Arc::default());
            }
            part.end = part.end.checked_add_signed(longer)?;
        }
        if parts.last().is_some_and(|last| last.end != next.result.len()) {
            return None;
        }
        let merge = Arc::make_mut(&mut next.merge);
        for (region, held) in regions {
            hold(merge, region, held.place);
        }
        *self = next;
        Some(Swap { about, text, regions: before })
    }

    /// What a region is now.
    pub(super) fn held(&self, region: usize) -> Held {
        let part = self.part(region);
        Held {
            place: self.place_at(region).map(|place| place.state.clone()),
            typed: part.typed,
            lent: part.lent,
            len: self.bytes(region).len(),
        }
    }

    /// What `settle` does to a place, and to the region that a rule carried
    /// its lines to. What was typed there stays.
    fn settling(&self, region: usize, settle: impl FnOnce(&mut Merge, usize)) -> Option<Swap> {
        let place = self.place_at(region)?.index;
        let mut merge = (*self.merge).clone();
        let carried = merge.moved_to(place).filter(|to| !self.part(*to).typed);
        settle(&mut merge, place);
        let changed = [Some(region), carried].into_iter().flatten();
        let text = |region| String::from_utf8(merge.text_of_region(region).into_owned()).ok();
        let texts: Option<_> = changed.map(|region| Some((region, text(region)?))).collect();
        let mut swap = Swap { about: Some(region), ..self.putting(&texts?) };
        for (at, held) in &mut swap.regions {
            if *at == region {
                held.place = Some(merge.state(place).clone());
                held.typed = false;
            }
        }
        Some(swap)
    }

    /// Accepts the places that wait to be looked over and that `picks` picks.
    fn accepting(&self, picks: impl Fn(&MergePlace<'_>) -> bool) -> Swap {
        let waits = |place: &MergePlace<'_>| place.standing() == Standing::LookOver;
        let waiting = self.places().filter(|place| waits(place) && picks(place));
        let accepted = waiting.map(|place| {
            let mut held = self.held(place.region);
            if let Some(State::Filled { look_over, .. }) = &mut held.place {
                *look_over = false;
            }
            (place.region, held)
        });
        let regions: Vec<(usize, Held)> = accepted.collect();
        Swap { about: regions.first().map(|(first, _)| *first), text: None, regions }
    }

    /// Makes a place of a region that was settled without the person, and of
    /// the one that a rule carried its lines to.
    fn making_place(&self, region: usize) -> Option<Swap> {
        self.regions().get(region)?;
        let carried = self.place_at(region).and_then(|place| self.merge.moved_to(place.index));
        let mut merge = (*self.merge).clone();
        merge.make_place(region);
        let changed: BTreeSet<usize> = [Some(region), carried].into_iter().flatten().collect();
        let regions = changed.into_iter().map(|region| {
            let place = state_in(&merge, region).cloned();
            (region, Held { place, ..self.held(region) })
        });
        Some(Swap { about: Some(region), text: None, regions: regions.collect() })
    }

    /// Puts `texts` into their regions. A last line that has no end gets one
    /// while something comes below it, in a region of `texts` and in the one
    /// with text above it.
    fn putting(&self, texts: &BTreeMap<usize, String>) -> Swap {
        // Whether the last line of a region ends by itself; none without text.
        let ends = |region: usize| match texts.get(&region) {
            Some(text) => (!text.is_empty()).then(|| text.ends_with('\n')),
            None => {
                let last = self.bytes(region).last()?;
                Some(!self.part(region).lent && self.result.rope().byte(last) == b'\n')
            }
        };
        let above = |region: usize| (0..region).rev().find(|above| ends(*above).is_some());
        let has_below =
            |region: usize| (region + 1..self.parts.len()).any(|below| ends(below).is_some());
        let line_end = String::from_utf8_lossy(self.merge.line_end());
        let touched: BTreeSet<usize> =
            texts.keys().flat_map(|region| [Some(*region), above(*region)]).flatten().collect();
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut regions = Vec::new();
        for region in touched {
            let (mut held, bytes) = (self.held(region), self.bytes(region));
            let lent = ends(region) == Some(false) && has_below(region);
            let end = if lent { &*line_end } else { "" };
            if let Some(text) = texts.get(&region) {
                let text = text.clone() + end;
                #[cfg(test)]
                super::WORKED.set(super::WORKED.get() + text.len());
                held.len = text.len();
                if self.result.slice(bytes.clone()) != text {
                    push(&mut edits, bytes, text);
                }
            } else if lent && !held.lent {
                held.len += end.len();
                push(&mut edits, bytes.end..bytes.end, end.to_owned());
            } else if held.lent && !lent {
                held.len -= line_end.len();
                push(&mut edits, bytes.end - line_end.len()..bytes.end, String::new());
            }
            held.lent = lent;
            regions.push((region, held));
        }
        let text =
            (!edits.is_empty()).then(|| Edit::new(edits, crate::document::EditKind::Replace, true));
        Swap { about: None, text, regions }
    }

    pub(super) fn is_place(&self, region: usize) -> bool {
        matches!(self.regions()[region].kind, Kind::Place(_))
    }
}

/// Adds the replacement of `range` by `text`, to the last one where the two
/// touch.
fn push(edits: &mut Vec<(Range<usize>, String)>, range: Range<usize>, text: String) {
    match edits.last_mut() {
        Some((last, with)) if last.end == range.start => {
            last.end = range.end;
            with.push_str(&text);
        }
        _ => edits.push((range, text)),
    }
}

/// Makes a region what `place` says: a place in this state, or none.
fn hold(merge: &mut Merge, region: usize, place: Option<State>) {
    let kind = merge.regions()[region].kind;
    match (kind, place) {
        (Kind::Place(number), None) => merge.unmake_place(number),
        (_, None) => {}
        (Kind::Place(number), Some(state)) => merge.put_back(number, state),
        (_, Some(state)) => {
            let number = merge.make_place(region);
            merge.put_back(number, state);
        }
    }
}

/// Where the place of a region stands, if it is one.
fn state_in(merge: &Merge, region: usize) -> Option<&State> {
    match merge.regions()[region].kind {
        Kind::Place(place) => Some(merge.state(place)),
        _ => None,
    }
}

/// A length of a text, which is never near the largest number.
fn signed(len: usize) -> isize {
    len.cast_signed()
}
