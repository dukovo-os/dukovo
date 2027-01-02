// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Places that the person makes: of a region that Git or a rule settled, and
//! that they want otherwise.

use std::sync::Arc;

use super::{Answer, Kind, Merge, Place, State};

impl Merge {
    /// Makes a region the person's to answer, with what it has as the answer,
    /// so that nothing changes until they give another: a region that one
    /// side alone changed, that both changed alike, or that is the same in all
    /// three texts becomes a place. The places after it count one more. A
    /// place that a rule filled in counts as answered with the same text, and
    /// any other place stays as it is.
    ///
    /// Gives the place.
    ///
    /// # Panics
    ///
    /// If the merge has no such region.
    pub fn make_place(&mut self, region: usize) -> usize {
        let answer = match self.regions[region].kind {
            Kind::Place(place) if matches!(self.state(place), State::Filled { .. }) => {
                return self.take_over(region, place);
            }
            Kind::Place(place) => return place,
            // What was carried there is no side's text.
            _ if self.carried().contains_key(&region) => {
                Answer::Typed(self.text_of_region(region).into_owned())
            }
            Kind::Other => Answer::Other,
            Kind::Same | Kind::One | Kind::Alike => Answer::One,
        };
        let kind = self.regions[region].kind;
        let place = self.places.partition_point(|place| place.region < region);
        let made =
            Place { region, state: State::Answered(answer), filling: None, made_of: Some(kind) };
        self.places.insert(place, made);
        self.number_regions(place);
        place
    }

    /// Takes back [`Merge::make_place`] for a region that was no place: it
    /// has what it had before. The places after it count one less. Any other
    /// place stays as it is.
    pub fn unmake_place(&mut self, place: usize) {
        let Some(kind) = self.places[place].made_of else { return };
        let Place { region, .. } = self.places.remove(place);
        Arc::make_mut(&mut self.regions)[region].kind = kind;
        self.number_regions(place);
    }

    /// What happened in the region of a place that the person made.
    #[must_use]
    pub fn made_of(&self, place: usize) -> Option<Kind> {
        self.places[place].made_of
    }

    /// Makes what a rule filled in the person's answer. Lines that the rule
    /// carried to another region are theirs as well, as they would be gone
    /// from there otherwise.
    fn take_over(&mut self, region: usize, place: usize) -> usize {
        if let Some(to) = self.moved_to(place) {
            self.make_place(to);
        }
        let Kind::Place(place) = self.regions[region].kind else { return place };
        let (text, lines) = (self.text_of(place), self.lines_of(place));
        let answer = [Answer::One, Answer::Other, Answer::Both { one_first: true }]
            .into_iter()
            .find(|answer| self.text_by(lines, answer) == text)
            .unwrap_or_else(|| Answer::Typed(text.into_owned()));
        self.answer(place, answer);
        place
    }

    /// Tells the regions of the places from `first` on their numbers.
    fn number_regions(&mut self, first: usize) {
        let regions = Arc::make_mut(&mut self.regions);
        for (number, place) in self.places.iter().enumerate().skip(first) {
            regions[place.region].kind = Kind::Place(number);
        }
    }
}
