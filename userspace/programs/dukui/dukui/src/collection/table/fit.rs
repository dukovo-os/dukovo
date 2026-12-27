// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a table's columns share the room it has (section 13.2 of the
//! design): which of them show, how many logical pixels wide each is, and
//! between which of them one that is dragged by its header lands.
//!
//! The header and every row ask [`fit`] with the same columns and the same
//! room, so their edges meet. A column that is missing though the layout
//! shows it left because the table is too narrow: `fit` says in which
//! order.

use crate::widget::Length;

/// What [`fit`] reads of a column that shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wish {
    /// How wide the column is, as the layout or its declaration says.
    pub(super) length: Length,
    /// The least it is wide while it gives room to the others: its own
    /// width, for a column declared so many pixels wide.
    pub(super) least: f64,
    /// Its turn to leave a table that is too narrow, if it leaves.
    pub(super) leaves: Option<u32>,
}

impl Wish {
    /// The column's width when the person or the app gave it one.
    fn fixed(&self) -> Option<f64> {
        match self.length {
            Length::Fixed(width) => Some(width),
            _ => None,
        }
    }
}

/// How wide a row is where every column of `wishes` has the width it asks for,
/// and those that share the room have their shares and at least the least that
/// each needs.
pub(super) fn all_of(wishes: &[Wish]) -> f64 {
    let fixed: f64 = wishes.iter().filter_map(Wish::fixed).sum();
    let sharing = || wishes.iter().filter(|wish| wish.fixed().is_none());
    let shares: f64 = sharing().map(|wish| f64::from(share_of(&wish.length))).sum();
    let share = sharing().map(|wish| wish.least / f64::from(share_of(&wish.length)).max(1.0));
    // With no share given the last of them takes what is left.
    fixed + share.fold(0.0, f64::max) * shares.max(1.0)
}

/// How many shares of the room a column takes. One that shrinks has no
/// content to shrink to here and takes one share.
fn share_of(length: &Length) -> u32 {
    match length {
        Length::Fixed(_) => 0,
        other => other.shares().unwrap_or(1),
    }
}

/// How wide each of `wishes` is in a table with `room` for them; none for
/// a column that leaves.
///
/// Columns leave by their turns, the last in order first among those of
/// one turn, while the least widths of all do not fit. What is still over
/// comes off the columns that can be narrower than they are, the last
/// first, and what is left goes to the columns that share it.
pub(super) fn fit(wishes: &[Wish], room: f64) -> Vec<Option<f64>> {
    let mut stay: Vec<usize> = (0..wishes.len()).collect();
    while stay.len() > 1 && total(stay.iter().map(|at| wishes[*at].least)) > room {
        let next = stay
            .iter()
            .enumerate()
            .filter_map(|(place, at)| Some((wishes[*at].leaves?, place)))
            .min_by_key(|(turn, place)| (*turn, std::cmp::Reverse(*place)));
        let Some((_, place)) = next else { break };
        stay.remove(place);
    }
    let mut lengths: Vec<Length> = stay.iter().map(|at| wishes[*at].length).collect();
    let taken = stay.iter().map(|at| wishes[*at].fixed().unwrap_or(wishes[*at].least));
    let mut over = total(taken) - room;
    for (length, at) in lengths.iter_mut().zip(&stay).rev() {
        if over <= 0.0 {
            break;
        }
        if let Length::Fixed(width) = length {
            let less = over.min((*width - wishes[*at].least).max(0.0));
            *width -= less;
            over -= less;
        }
    }
    let mut widths = vec![None; wishes.len()];
    for (at, width) in stay.into_iter().zip(pixel_widths(&lengths, room)) {
        widths[at] = Some(width);
    }
    widths
}

fn total(widths: impl Iterator<Item = f64>) -> f64 {
    widths.sum()
}

/// The widths in logical pixels of columns of `lengths` in a row `room`
/// wide: a fixed column takes its width, and the columns that share take
/// what is left in proportion to their shares.
fn pixel_widths(lengths: &[Length], room: f64) -> Vec<f64> {
    let fixed: f64 = lengths
        .iter()
        .map(|length| match length {
            Length::Fixed(width) => *width,
            _ => 0.0,
        })
        .sum();
    // Summed as floats, as shares of u32::MAX would overflow integers.
    let shares: f64 = lengths.iter().map(|length| f64::from(share_of(length))).sum();
    let left = (room - fixed).max(0.0);
    // Where no column holds a share, the last column that is not fixed
    // takes what is left.
    let last = lengths.iter().rposition(|length| !matches!(length, Length::Fixed(_)));
    lengths
        .iter()
        .enumerate()
        .map(|(at, length)| match length {
            Length::Fixed(width) => *width,
            other if shares > 0.0 => left * f64::from(share_of(other)) / shares,
            _ if Some(at) == last => left,
            _ => 0.0,
        })
        .collect()
}

/// Where a header lands that is dragged `by` pixels toward the end, of a
/// row of cells `widths` wide: the number of the cells that show, itself
/// not counted, that end up before it. It passes a cell once it covers the
/// middle of it.
pub(super) fn landing(widths: &[Option<f64>], dragged: usize, by: f64) -> usize {
    let start_of = |cell: usize| -> f64 { widths[..cell].iter().flatten().sum() };
    let Some(Some(width)) = widths.get(dragged) else { return 0 };
    let (start, end) = (start_of(dragged) + by, start_of(dragged) + by + width);
    (0..widths.len())
        .filter(|cell| *cell != dragged)
        .filter_map(|cell| widths[cell].map(|width| (cell, start_of(cell) + width / 2.0)))
        .filter(|(cell, middle)| if *cell < dragged { start > *middle } else { end > *middle })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(width: f64) -> Wish {
        Wish { length: Length::Fixed(width), least: width, leaves: None }
    }

    fn leaving(width: f64, turn: u32) -> Wish {
        Wish { leaves: Some(turn), ..fixed(width) }
    }

    fn sharing(least: f64) -> Wish {
        Wish { length: Length::Fill, least, leaves: None }
    }

    #[test]
    fn columns_leave_by_turn_as_the_table_narrows_and_come_back() {
        let files = [sharing(160.0), leaving(128.0, 2), leaving(116.0, 1), leaving(62.0, 3)];
        let widths = |room| fit(&files, room);
        assert_eq!(widths(600.0), [Some(294.0), Some(128.0), Some(116.0), Some(62.0)]);
        assert_eq!(widths(466.0), [Some(160.0), Some(128.0), Some(116.0), Some(62.0)]);
        assert_eq!(widths(465.0), [Some(275.0), Some(128.0), None, Some(62.0)]);
        assert_eq!(widths(349.0), [Some(287.0), None, None, Some(62.0)]);
        assert_eq!(widths(100.0), [Some(100.0), None, None, None]);
    }

    #[test]
    fn the_last_of_columns_of_one_turn_leaves_first() {
        let columns = [leaving(50.0, 1), leaving(50.0, 1), leaving(50.0, 1)];
        assert_eq!(fit(&columns, 120.0), [Some(50.0), Some(50.0), None]);
        assert_eq!(fit(&columns, 10.0), [Some(50.0), None, None], "one always stays");
    }

    #[test]
    fn a_column_made_wider_than_the_room_gives_it_back_down_to_its_least() {
        let name = Wish { length: Length::Fixed(500.0), least: 160.0, leaves: None };
        assert_eq!(fit(&[name, leaving(100.0, 1)], 700.0), [Some(500.0), Some(100.0)]);
        assert_eq!(fit(&[name, leaving(100.0, 1)], 300.0), [Some(200.0), Some(100.0)]);
        assert_eq!(fit(&[name, leaving(100.0, 1)], 259.0), [Some(259.0), None]);
    }

    #[test]
    fn a_row_with_all_of_its_columns_gives_each_that_shares_at_least_its_least() {
        let share = |shares, least| Wish { length: Length::Share(shares), least, leaves: None };
        assert_eq!(all_of(&[fixed(100.0), fixed(50.0)]), 150.0);
        // The one that needs most of its share says how much a share is.
        assert_eq!(all_of(&[share(2, 160.0), share(1, 120.0), leaving(60.0, 1)]), 420.0);
        assert_eq!(
            fit(&[share(2, 160.0), share(1, 120.0), leaving(60.0, 1)], 420.0),
            [Some(240.0), Some(120.0), Some(60.0)]
        );
        assert_eq!(all_of(&[share(0, 160.0), fixed(40.0)]), 200.0);
        assert_eq!(all_of(&[]), 0.0);
    }

    #[test]
    fn a_header_lands_past_the_cells_whose_middle_it_covers() {
        let widths = [Some(100.0), Some(50.0), None, Some(50.0)];
        assert_eq!(landing(&widths, 0, 0.0), 0);
        assert_eq!(landing(&widths, 0, 24.0), 0);
        assert_eq!(landing(&widths, 0, 26.0), 1);
        assert_eq!(landing(&widths, 0, 500.0), 2);
        assert_eq!(landing(&widths, 3, -20.0), 2);
        assert_eq!(landing(&widths, 3, -26.0), 1);
        assert_eq!(landing(&widths, 3, -500.0), 0);
        assert_eq!(landing(&widths, 2, 10.0), 0, "a column that does not show is not dragged");
    }

    #[test]
    fn shares_split_what_fixed_columns_leave() {
        let lengths = [Length::Share(3), Length::Fixed(60.0), Length::Fill];
        assert_eq!(pixel_widths(&lengths, 380.0), [240.0, 60.0, 80.0]);
    }

    #[test]
    fn fixed_columns_wider_than_the_room_leave_nothing_to_the_shares() {
        let lengths = [Length::Fixed(300.0), Length::Fill];
        assert_eq!(pixel_widths(&lengths, 200.0), [300.0, 0.0]);
    }

    #[test]
    fn shares_as_large_as_a_number_goes_do_not_overflow() {
        let lengths = [Length::Share(u32::MAX), Length::Share(u32::MAX)];
        assert_eq!(pixel_widths(&lengths, 100.0), [50.0, 50.0]);
    }

    #[test]
    fn columns_of_no_share_leave_what_is_left_to_the_last_of_them() {
        let lengths = [Length::Share(0), Length::Fixed(40.0), Length::Share(0)];
        assert_eq!(pixel_widths(&lengths, 100.0), [0.0, 40.0, 60.0]);
    }

    #[test]
    fn a_column_that_shrinks_takes_one_share() {
        assert_eq!(pixel_widths(&[Length::Shrink, Length::Share(3)], 100.0), [25.0, 75.0]);
    }
}
