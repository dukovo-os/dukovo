// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places of a draft, and the way from one to the next.

use super::{Answer, Kind, MergeDraft, Rule, Side, State, Warning};

/// What a place wants of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Standing {
    /// An answer.
    Open,
    /// A look at what a rule filled in.
    LookOver,
    /// Nothing: it was answered, typed in, accepted, or settled by a rule that
    /// cannot change a meaning.
    Settled,
}

/// A place of a draft: lines that both sides changed, or that the person made
/// a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MergePlace<'a> {
    /// The region it is, by which an edit names it.
    pub region: usize,
    /// Its number among the places, counted from 1 from the top of the text.
    pub number: usize,
    /// What it was settled with last. Where the person typed after that, the
    /// text is another.
    pub state: &'a State,
    /// Whether the person typed in it after it was last answered.
    pub typed: bool,
    /// Its number among the merge's places.
    pub(super) index: usize,
}

impl MergePlace<'_> {
    /// What the place wants of the person.
    #[must_use]
    pub fn standing(&self) -> Standing {
        match self.state {
            _ if self.typed => Standing::Settled,
            State::Open => Standing::Open,
            State::Filled { look_over: true, .. } => Standing::LookOver,
            State::Filled { .. } | State::Answered(_) => Standing::Settled,
        }
    }

    /// The rule that filled the place in.
    #[must_use]
    pub fn rule(&self) -> Option<Rule> {
        match self.state {
            State::Filled { by, .. } => Some(*by),
            _ => None,
        }
    }

    /// The person's answer.
    #[must_use]
    pub fn answer(&self) -> Option<&Answer> {
        match self.state {
            State::Answered(answer) => Some(answer),
            _ => None,
        }
    }
}

impl MergeDraft {
    /// The places, from top to bottom, whatever they want.
    pub fn places(&self) -> impl DoubleEndedIterator<Item = MergePlace<'_>> {
        (0..self.merge.places()).map(|index| self.place(index))
    }

    /// The place that a region is, if it is one.
    #[must_use]
    pub fn place_at(&self, region: usize) -> Option<MergePlace<'_>> {
        match self.regions().get(region)?.kind {
            Kind::Place(index) => Some(self.place(index)),
            _ => None,
        }
    }

    /// The place that the person is at.
    #[must_use]
    pub fn here(&self) -> Option<MergePlace<'_>> {
        self.place_at(self.at?)
    }

    /// How many places need an answer.
    #[must_use]
    pub fn open(&self) -> usize {
        self.count(Standing::Open)
    }

    /// How many places a rule filled in wait to be looked over.
    #[must_use]
    pub fn to_look_over(&self) -> usize {
        self.count(Standing::LookOver)
    }

    /// The region of the place to go to from where the person is, `forward` or
    /// back: the open ones from top to bottom, and after the last those to look
    /// over. None past the end, where a person goes on to the next text.
    #[must_use]
    pub fn next_place(&self, forward: bool) -> Option<usize> {
        let all = |standing| {
            let found = self.places().filter(move |place| place.standing() == standing);
            found.map(|place| place.region)
        };
        let (mut open, mut look_over) = (all(Standing::Open), all(Standing::LookOver));
        let Some(at) = self.at else {
            return if forward { open.next().or(look_over.next()) } else { None };
        };
        let below = |region: &usize| *region > at;
        // A place that a rule filled in is in the second half of the way also
        // once it is accepted.
        let in_second_half = self.here().is_some_and(|here| here.rule().is_some());
        match (in_second_half, forward) {
            (false, true) => open.find(below).or(look_over.next()),
            (false, false) => open.rfind(|region| *region < at),
            (true, true) => look_over.find(below),
            (true, false) => look_over.rfind(|region| *region < at).or(open.next_back()),
        }
    }

    /// What the person should know of a place: of an open one before they take
    /// both sides, and of one that took both until they type in it.
    #[must_use]
    pub fn warning(&self, region: usize) -> Option<Warning> {
        let place = self.place_at(region).filter(|place| !place.typed)?;
        self.merge.warning(place.index)
    }

    /// The lines of the sides that stand in the result at a place, in their
    /// order there, each with its number in its side's lines of the place. None
    /// where a rule or the person put other text there.
    #[must_use]
    pub fn ticked(&self, region: usize) -> Vec<(Side, u32)> {
        let Some(place) = self.place_at(region) else { return Vec::new() };
        let lines = &self.regions()[region].lines;
        let all = |side: Side| (0..lines.of(side).len() as u32).map(move |line| (side, line));
        match place.answer() {
            Some(Answer::One) => all(Side::One).collect(),
            Some(Answer::Other) => all(Side::Other).collect(),
            Some(Answer::Both { one_first: true }) => {
                all(Side::One).chain(all(Side::Other)).collect()
            }
            Some(Answer::Both { one_first: false }) => {
                all(Side::Other).chain(all(Side::One)).collect()
            }
            Some(Answer::Lines(lines)) => lines.clone(),
            Some(Answer::Neither | Answer::Typed(_)) | None => Vec::new(),
        }
    }

    /// Where a line of a side stands in the result of a place, as
    /// [`MergeDraft::ticked`] has it: none for one that does not, and no number
    /// where the order is that of the sides. It is asked for each line in view,
    /// so it goes through no line of a place that took a side as a whole.
    pub(crate) fn tick_of(&self, region: usize, tick: (Side, u32)) -> Option<Option<usize>> {
        let lines = &self.regions()[region].lines;
        let (side, line) = tick;
        match self.place_at(region)?.answer()? {
            Answer::One => (side == Side::One).then_some(None),
            Answer::Other => (side == Side::Other).then_some(None),
            Answer::Both { one_first } => {
                let in_order = *one_first || lines.one.is_empty() || lines.other.is_empty();
                let above = if side == Side::One { lines.other.len() } else { 0 };
                Some((!in_order).then_some(above + line as usize + 1))
            }
            Answer::Lines(ticked) => {
                let at = ticked.iter().position(|ticked| *ticked == tick)?;
                let in_order =
                    ticked.is_sorted_by_key(|(side, line)| (*side == Side::Other, *line));
                Some((!in_order).then_some(at + 1))
            }
            Answer::Neither | Answer::Typed(_) => None,
        }
    }

    /// The answer that a place has with these lines of a side ticked as well,
    /// or no longer. Lines that are ticked come after those that were.
    #[must_use]
    pub fn answer_with(&self, region: usize, ticks: &[(Side, u32)], on: bool) -> Answer {
        let mut ticked = self.ticked(region);
        ticked.retain(|line| on || !ticks.contains(line));
        if on {
            let fresh: Vec<_> = ticks.iter().filter(|line| !ticked.contains(line)).collect();
            ticked.extend(fresh);
        }
        let lines = &self.regions()[region].lines;
        let is_all = |side: Side| {
            ticked.iter().copied().eq((0..lines.of(side).len() as u32).map(|line| (side, line)))
        };
        // All lines of a side and no other are that side, and it is said so.
        match () {
            () if ticked.is_empty() => Answer::Neither,
            () if is_all(Side::One) => Answer::One,
            () if is_all(Side::Other) => Answer::Other,
            () => Answer::Lines(ticked),
        }
    }

    /// The region that the person is at: a place, or lines that were settled
    /// without them, which they can make a place.
    pub(crate) fn at(&self) -> Option<usize> {
        self.at
    }

    pub(super) fn go_to(&mut self, region: usize) {
        let has_something =
            self.regions().get(region).is_some_and(|region| region.kind != Kind::Same);
        if has_something && self.at != Some(region) {
            self.at = Some(region);
            self.shows_before = false;
        }
    }

    fn place(&self, index: usize) -> MergePlace<'_> {
        let region = self.merge.region_of(index);
        let typed = self.part(region).typed;
        MergePlace { region, number: index + 1, state: self.merge.state(index), typed, index }
    }

    fn count(&self, standing: Standing) -> usize {
        self.places().filter(|place| place.standing() == standing).count()
    }
}
