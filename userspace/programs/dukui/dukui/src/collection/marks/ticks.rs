// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where marks fall along the scroll bar's track, and which fall too close
//! together to draw apart.

use super::mark::Mark;

/// One tick drawn on the track, for the marks that share its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tick {
    /// The content's row of the first of its marks.
    pub(crate) row: f64,
    /// The first of its marks, in the content's order, as an index into
    /// the marks.
    pub(crate) first: usize,
    /// The one of its marks that matters most, which sets how it looks;
    /// the first of them where several matter alike.
    pub(crate) strongest: usize,
    /// How many marks it stands for.
    pub(crate) count: usize,
}

/// The ticks for `rows`, each a mark's index and its content row, over a
/// content `total` rows long drawn on a track of `slots` places: marks in
/// one place share a tick, so a thousand matches draw at most as many
/// ticks as the track holds, however many there are.
pub(crate) fn ticks(rows: &[(usize, f64)], marks: &[Mark], total: f64, slots: f64) -> Vec<Tick> {
    let mut ordered = rows.to_vec();
    ordered.sort_by(|(_, one), (_, other)| one.total_cmp(other));
    let slot_of = |row: f64| if total > 0.0 { (row / total * slots).floor() } else { 0.0 };
    let mut ticks: Vec<Tick> = Vec::new();
    let mut last_slot = f64::NAN;
    for (index, row) in ordered {
        let slot = slot_of(row);
        match ticks.last_mut().filter(|_| slot == last_slot) {
            Some(tick) => {
                tick.count += 1;
                if marks[index].kind.rank() > marks[tick.strongest].kind.rank() {
                    tick.strongest = index;
                }
            }
            None => ticks.push(Tick { row, first: index, strongest: index, count: 1 }),
        }
        last_slot = slot;
    }
    ticks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::marks::mark::{MarkKind, MarkPlace};

    fn marks(kinds: &[MarkKind]) -> Vec<Mark> {
        kinds
            .iter()
            .map(|kind| Mark { place: MarkPlace::Fraction(0.0), kind: kind.clone(), act: None })
            .collect()
    }

    #[test]
    fn marks_in_different_places_are_ticks_of_their_own_in_the_content_s_order() {
        let given = marks(&[MarkKind::Match, MarkKind::Error, MarkKind::Match]);
        let rows = [(0, 900.0), (1, 100.0), (2, 500.0)];
        let found = ticks(&rows, &given, 1_000.0, 100.0);
        let firsts: Vec<usize> = found.iter().map(|tick| tick.first).collect();
        assert_eq!(firsts, [1, 2, 0]);
        assert!(found.iter().all(|tick| tick.count == 1));
    }

    #[test]
    fn marks_in_one_place_share_a_tick_that_looks_like_the_one_that_matters_most() {
        let given = marks(&[MarkKind::Match, MarkKind::Warning, MarkKind::Error, MarkKind::Error]);
        // The track holds ten places of a hundred rows; the first three
        // marks fall in the second, the last in the ninth.
        let rows = [(0, 110.0), (1, 150.0), (2, 190.0), (3, 850.0)];
        let found = ticks(&rows, &given, 1_000.0, 10.0);
        assert_eq!(
            found,
            [
                Tick { row: 110.0, first: 0, strongest: 2, count: 3 },
                Tick { row: 850.0, first: 3, strongest: 3, count: 1 },
            ]
        );
    }

    #[test]
    fn marks_that_matter_alike_show_as_the_first_of_them() {
        let given = marks(&[MarkKind::Error, MarkKind::Error]);
        let found = ticks(&[(1, 30.0), (0, 20.0)], &given, 1_000.0, 10.0);
        assert_eq!(found, [Tick { row: 20.0, first: 0, strongest: 0, count: 2 }]);
    }

    #[test]
    fn a_thousand_matches_draw_no_more_ticks_than_the_track_has_places() {
        let given = marks(&vec![MarkKind::Match; 1_000]);
        let rows: Vec<(usize, f64)> = (0..1_000).map(|at| (at, at as f64 * 25.0)).collect();
        let found = ticks(&rows, &given, 25_000.0, 150.0);
        assert_eq!(found.len(), 150);
        assert_eq!(found.iter().map(|tick| tick.count).sum::<usize>(), 1_000);
    }

    #[test]
    fn content_with_no_length_puts_every_mark_in_one_place() {
        let given = marks(&[MarkKind::Match, MarkKind::Match]);
        let found = ticks(&[(0, 0.0), (1, 0.0)], &given, 0.0, 10.0);
        assert_eq!(found.len(), 1);
    }
}
