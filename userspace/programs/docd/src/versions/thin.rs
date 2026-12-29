// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which versions stay. All of this is reckoned from lists alone: nothing
//! here looks at a file or a clock.
//!
//! All versions of the last day stay, one an hour of the last week, one a
//! day of the last month, and one a week of what is older. Of each such span
//! the newest stays. Then there is the room: the versions of one document
//! and those of one app have a most, and the oldest go first.
//!
//! **Clocks.** Which version is newer goes by their numbers alone. How old
//! one is counts from a moment by a clock that was set, and one that no such
//! clock saw does not age. So a clock that is wrong, or jumps back, never
//! makes a version go.

use std::collections::{BTreeSet, HashSet};

use file_work::versions::Keeper;

use super::index::Row;

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
const MONTH: i64 = 30 * DAY;

/// How many times its own size the versions of a document may take.
pub(super) const TIMES: u64 = 10;

/// The size that the smallest document counts as: ten versions of a short
/// note would be few.
pub(super) const LEAST: u64 = 1 << 20;

/// The most versions of a document, however small they are. Their list is
/// written anew with each one.
pub const ROWS: usize = 10_000;

/// The numbers of those of `rows`, the versions of a document in their
/// order, that go for their age. `now` is the time in seconds from 1970, by
/// a clock that is set.
#[must_use]
pub fn by_age(rows: &[Row], now: i64) -> BTreeSet<u64> {
    let mut runs = Vec::with_capacity(rows.len());
    let (mut run, mut last) = (0, i64::MIN);
    for row in rows {
        // The clock was set back: the hours after it are not those before.
        if row.moment.0 < last.saturating_sub(HOUR) {
            run += 1;
        }
        last = row.moment.0;
        runs.push(run);
    }
    let mut spans = HashSet::new();
    let mut goes = BTreeSet::new();
    for (at, row) in rows.iter().enumerate().rev() {
        let Some(span) = span(row, now) else { continue };
        let is_newest = at + 1 == rows.len();
        if !spans.insert((runs[at], span)) && !is_newest {
            goes.insert(row.number);
        }
    }
    goes
}

/// The span of time of which one version stays, by its length and its number
/// since 1970; none while every one does.
fn span(row: &Row, now: i64) -> Option<(i64, i64)> {
    let length = match now.saturating_sub(row.since?) {
        ..DAY => return None,
        DAY..WEEK => HOUR,
        WEEK..MONTH => DAY,
        _ => WEEK,
    };
    Some((length, row.moment.0.div_euclid(length)))
}

/// The most bytes that the versions `rows` of a document of `size` bytes may
/// take. One that was emptied keeps what it had room for when it was full.
#[must_use]
pub fn most(rows: &[Row], size: u64) -> u64 {
    let largest = rows.iter().map(|row| row.size).fold(size.max(LEAST), u64::max);
    largest.saturating_mul(TIMES)
}

/// The numbers of those of `rows` that go so that the rest take no more than
/// `most` bytes and are no more than [`ROWS`]: the oldest, and never the
/// newest. Those of `by`, who keeps one more, go before all others: no app
/// has what another one kept go by keeping much.
#[must_use]
pub fn by_room(rows: &[Row], most: u64, by: &Keeper) -> BTreeSet<u64> {
    let mut bytes = all_of(rows.iter().map(|row| row.size));
    let older = rows.split_last().map_or(&[][..], |(_, older)| older);
    let (own, others): (Vec<&Row>, Vec<&Row>) = older.iter().partition(|row| row.by == *by);
    let mut goes = BTreeSet::new();
    for row in own.into_iter().chain(others) {
        if bytes <= u128::from(most) && rows.len() - goes.len() <= ROWS {
            break;
        }
        bytes -= u128::from(row.size);
        goes.insert(row.number);
    }
    goes
}

/// The sum of `sizes`, each of which a list may say as it likes.
fn all_of(sizes: impl Iterator<Item = u64>) -> u128 {
    sizes.map(u128::from).sum()
}

/// Whether a document whose versions are `rows` has room for `row`, an older
/// one.
#[must_use]
pub fn has_room(rows: &[Row], row: &Row) -> bool {
    let sizes = rows.iter().map(|row| row.size).chain([row.size]);
    rows.len() < ROWS && all_of(sizes) <= u128::from(most(rows, row.size))
}

/// A version among all those of an app on a drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OfApp<D> {
    /// The document.
    pub document: D,
    /// Its number there.
    pub number: u64,
    /// See [`Row::since`].
    pub since: Option<i64>,
    /// Its size.
    pub size: u64,
    /// Whether it is the document's newest.
    pub newest: bool,
    /// Whether it stays whatever happens: it was kept a moment ago.
    pub stays: bool,
}

/// Those of `rows`, all versions of one app on a drive, that go so that the
/// rest take no more than `most` bytes: the oldest first, and the newest one
/// of a document only when nothing else is left.
pub fn of_app<D: Clone>(mut rows: Vec<OfApp<D>>, most: u64) -> Vec<OfApp<D>> {
    let mut bytes = all_of(rows.iter().map(|row| row.size));
    // One that no clock saw is as good as new.
    rows.sort_by_key(|row| (row.newest, row.since.unwrap_or(i64::MAX), row.number));
    let mut goes = Vec::new();
    for row in rows {
        if bytes <= u128::from(most) {
            break;
        }
        if !row.stays {
            bytes -= u128::from(row.size);
            goes.push(row);
        }
    }
    goes
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use file_work::plan::Moment;
    use file_work::versions::Keeper;

    use super::{DAY, HOUR, LEAST, MONTH, OfApp, Row, TIMES, WEEK, by_age, by_room, most, of_app};
    use crate::versions::index::tests::row;

    /// Some Monday, in seconds from 1970.
    const START: i64 = 2_900 * WEEK + 4 * DAY;

    fn without(rows: &mut Vec<Row>, goes: &BTreeSet<u64>) {
        rows.retain(|row| !goes.contains(&row.number));
    }

    /// Numbers that look like chance and are the same each time.
    struct Chance(u64);

    impl Chance {
        fn below(&mut self, most: u64) -> i64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888);
            i64::try_from((self.0 >> 33) % most).unwrap()
        }
    }

    /// The moments at which somebody kept versions for `days`: at work on
    /// most days, a few minutes to hours apart.
    fn years_of_work(days: i64, chance: &mut Chance) -> Vec<i64> {
        let mut moments = Vec::new();
        for day in 0..days {
            if chance.below(7) < 2 {
                continue;
            }
            let mut at = START + day * DAY + 8 * HOUR + chance.below(3_600);
            while at < START + day * DAY + 19 * HOUR {
                moments.push(at);
                at += 60 + chance.below(9_000);
            }
        }
        moments
    }

    /// Whether for each of `all` that was kept, the newest of its span is
    /// still in `left` at `now`, and no more than are to be.
    fn check(all: &[i64], left: &[Row], now: i64) {
        let left: Vec<i64> = left.iter().map(|row| row.moment.0).collect();
        let mut spans: BTreeMap<(i64, i64), i64> = BTreeMap::new();
        for at in all.iter().copied().filter(|at| *at <= now) {
            let length = match now - at {
                ..DAY => 1,
                DAY..WEEK => HOUR,
                WEEK..MONTH => DAY,
                _ => WEEK,
            };
            spans.insert((length, at / length), at);
        }
        for ((length, _), newest) in &spans {
            // At the edge of two ages the newest of the span is still of the
            // younger one, and stays by that.
            let is_there = left.iter().any(|at| at / length == newest / length && at >= newest);
            assert!(is_there, "{} days ago", (now - newest) / DAY);
        }
        let mut counts: BTreeMap<(i64, i64), u32> = BTreeMap::new();
        for at in left.iter().filter(|at| now - **at >= MONTH) {
            *counts.entry((WEEK, at / WEEK)).or_default() += 1;
        }
        assert!(counts.values().all(|count| *count == 1), "{counts:?}");
        assert!(left.len() <= spans.len(), "{} of {}", left.len(), spans.len());
    }

    #[test]
    fn years_of_work_thin_out_day_by_day() {
        for seed in 1..4 {
            let all = years_of_work(800, &mut Chance(seed));
            assert!(all.len() > 3_000);
            let mut rows: Vec<Row> = Vec::new();
            let mut number = 0;
            for day in 0..=800 {
                let now = START + (day + 1) * DAY;
                let new = all.iter().filter(|at| (now - DAY..now).contains(at));
                for at in new {
                    number += 1;
                    rows.push(row(number, *at, 10));
                    // As docd does: each time that one is kept.
                    let goes = by_age(&rows, *at);
                    without(&mut rows, &goes);
                }
                let goes = by_age(&rows, now);
                without(&mut rows, &goes);
                check(&all, &rows, now);
            }
            assert!(rows.len() < 300, "{}", rows.len());
        }
    }

    #[test]
    fn it_does_not_matter_how_often_it_is_done() {
        let all = years_of_work(100, &mut Chance(9));
        let rows: Vec<Row> = all.iter().zip(1..).map(|(at, number)| row(number, *at, 1)).collect();
        let now = START + 100 * DAY;
        let mut once = rows.clone();
        without(&mut once, &by_age(&rows, now));
        check(&all, &once, now);
        assert_eq!(by_age(&once, now), BTreeSet::new());
    }

    #[test]
    fn the_newest_of_a_span_stays_and_the_first_version_ever_goes_like_any() {
        let noon = START + 12 * HOUR;
        let rows = [row(1, noon, 1), row(2, noon + 60, 1), row(3, noon + 120, 1)];
        assert_eq!(by_age(&rows, noon + DAY - 1), BTreeSet::new());
        assert_eq!(by_age(&rows, noon + 2 * DAY), BTreeSet::from([1, 2]));
        // The last one that there is stays however old it is, beside that
        // of its own week alone.
        assert_eq!(by_age(&rows, noon + 1_000 * DAY), BTreeSet::from([1, 2]));
        assert_eq!(by_age(&rows[..1], noon + 1_000 * DAY), BTreeSet::new());
        assert_eq!(by_age(&[], noon), BTreeSet::new());
    }

    #[test]
    fn a_clock_that_is_wrong_makes_nothing_go() {
        let at = START + 9 * HOUR;
        let rows: Vec<Row> = (1..20).map(|n| row(n, at + 60 * n as i64, 1)).collect();
        // It jumped back a year, or a hundred.
        for back in [DAY, 365 * DAY, 36_500 * DAY] {
            assert_eq!(by_age(&rows, at - back), BTreeSet::new());
        }
        // Versions that were kept while no clock was set do not age.
        let unseen: Vec<Row> = rows.iter().map(|row| Row { since: None, ..row.clone() }).collect();
        assert_eq!(by_age(&unseen, at + 9_999 * DAY), BTreeSet::new());
    }

    #[test]
    fn days_that_begin_at_one_moment_stay_apart() {
        // A computer without a battery begins each day at the same moment,
        // until its clock is set on the last one.
        let set = START + 40 * DAY;
        let mut rows = Vec::new();
        for day in 0..5 {
            for minute in 0..4 {
                let number = day * 4 + minute + 1;
                let moment = Moment(60 * 60 * i64::try_from(minute).unwrap(), 0);
                rows.push(Row { moment, since: Some(set), ..row(number, 0, 1) });
            }
        }
        let goes = by_age(&rows, set + 60 * DAY);
        without(&mut rows, &goes);
        let left: Vec<u64> = rows.iter().map(|row| row.number).collect();
        assert_eq!(left, [4, 8, 12, 16, 20], "the last one of each day");
    }

    #[test]
    fn a_document_has_ten_times_its_size_and_the_newest_whatever_that_is() {
        let rows: Vec<Row> = (1..=20).map(|number| row(number, START, 3 * LEAST)).collect();
        let room = most(&rows, 2 * LEAST);
        assert_eq!(room, TIMES * 3 * LEAST);
        let one = Keeper::App("org.one".into());
        assert_eq!(by_room(&rows, room, &one), (1..=10).collect());
        assert_eq!(by_room(&rows, 0, &one), (1..=19).collect());
        assert_eq!(by_room(&rows, u64::MAX, &one), BTreeSet::new());
        // A note of a few bytes is not held to a hundred.
        assert_eq!(most(&[row(1, START, 5)], 3), TIMES * LEAST);
        assert_eq!(most(&[], u64::MAX), u64::MAX);
    }

    #[test]
    fn those_of_the_app_that_keeps_one_go_before_those_of_others() {
        let (one, two) = (Keeper::App("org.one".into()), Keeper::App("org.two".into()));
        let mut rows: Vec<Row> = (1..=6).map(|number| row(number, START, 10)).collect();
        rows.extend((7..=12).map(|number| Row { by: two.clone(), ..row(number, START, 10) }));
        assert_eq!(by_room(&rows, 100, &two), BTreeSet::from([7, 8]));
        assert_eq!(by_room(&rows, 100, &one), BTreeSet::from([1, 2]));
        // It has no more to give than its own.
        assert_eq!(by_room(&rows, 60, &two), BTreeSet::from([1, 7, 8, 9, 10, 11]));
    }

    #[test]
    fn a_list_says_any_size_and_the_oldest_go_all_the_same() {
        let one = Keeper::App("org.one".into());
        let rows: Vec<Row> = (1..=4).map(|number| row(number, START, u64::MAX)).collect();
        assert_eq!(by_room(&rows, u64::MAX, &one), BTreeSet::from([1, 2, 3]));
        let of = rows.iter().map(|row| OfApp {
            document: 'a',
            number: row.number,
            since: row.since,
            size: row.size,
            newest: row.number == 4,
            stays: false,
        });
        let gone = of_app(of.collect(), u64::MAX).into_iter().map(|row| row.number);
        assert_eq!(gone.collect::<Vec<_>>(), [1, 2, 3]);
    }

    #[test]
    fn the_oldest_of_an_app_go_first_and_last_ones_last() {
        let one = |document, number, since, size, newest| OfApp {
            document,
            number,
            since,
            size,
            newest,
            stays: false,
        };
        let rows = vec![
            one('a', 1, Some(10), 5, false),
            one('a', 2, Some(40), 5, true),
            one('b', 1, Some(20), 5, false),
            one('b', 2, None, 5, false),
            one('b', 3, Some(30), 5, true),
            OfApp { stays: true, ..one('c', 1, Some(5), 5, true) },
        ];
        let gone = |most| {
            let gone = of_app(rows.clone(), most).into_iter();
            gone.map(|row| (row.document, row.number)).collect::<Vec<_>>()
        };
        assert_eq!(gone(30), []);
        assert_eq!(gone(29), [('a', 1)]);
        assert_eq!(gone(15), [('a', 1), ('b', 1), ('b', 2)]);
        assert_eq!(gone(0), [('a', 1), ('b', 1), ('b', 2), ('b', 3), ('a', 2)]);
    }
}
