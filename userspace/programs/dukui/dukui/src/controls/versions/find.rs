// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the find bar finds in two versions. The bar itself is
//! `field/find_bar.rs`.
//!
//! Matches are counted in the order that a person reads them in one column,
//! and side by side too, so the width of the window changes no number: what is
//! the same in both versions once, as it is in the new one, and of a change
//! the old lines before the new ones ([`Place`]). A match that is in both and
//! touches no change is thus one match, and it is marked where it counts.
//!
//! Each side is searched whole, and what is the same in the old one is left
//! out after that, as a match may begin in lines that are the same and end in
//! ones that are not. The search begins on the window's thread, and what takes
//! longer goes on on the pool, which hands over all of it at the end
//! ([`VersionsWidget::find_tick`]). When a count is wrong, look at
//! [`InOrder::new`]; when a fold stays shut over a match, at
//! `VersionsWidget::choose_find`.

use std::ops::Range;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::edit::{Selection, Source};

use super::rows::{Opened, RowKind};
use super::widget::{Goal, VersionsWidget};
use crate::controls::field::find_bar::{
    self, FindBar, LeftOut, Looking, Part, Pattern, Search, Searchable, Searched, Tally, Want,
    for_a_moment,
};
use crate::versions::{Side, VersionChange, Versions};
use crate::widget::{EventCx, InSight};

/// The text of a side, for a search.
struct SideOf(Versions, Side);

impl Searched for SideOf {
    fn floor(&self, at: usize) -> usize {
        self.0.text(self.1).floor_char(at)
    }

    fn copy(&self, range: Range<usize>, into: &mut Vec<u8>) {
        into.clear();
        into.extend_from_slice(self.0.text(self.1).slice(range).as_bytes());
    }
}

/// What comes before what, beside one change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Beside {
    /// The lines above it that are the same, in the new version.
    Above,
    /// What it took away.
    Old,
    /// What it put there.
    New,
}

/// A place in the order that the versions are read in: the change it is in or
/// above, and the byte there.
type Place = (usize, Beside, usize);

/// The bytes of the lines that `change` has on `side`. The end of the text is
/// in them where its last line is.
fn bytes(versions: &Versions, change: &VersionChange, side: Side) -> Range<usize> {
    let text = versions.text(side);
    let lines = match side {
        Side::Old => &change.old,
        Side::New => &change.new,
    };
    let is_last = !lines.is_empty() && lines.end == text.lines();
    text.start(lines.start)..if is_last { usize::MAX } else { text.start(lines.end) }
}

/// The first change that ends after the byte `at` of `side`, or the number of
/// changes below the last.
fn change_from(versions: &Versions, side: Side, at: usize) -> usize {
    versions.changes().partition_point(|change| bytes(versions, change, side).end <= at)
}

/// Where the byte `at` of `side` is read.
fn place(versions: &Versions, side: Side, at: usize) -> Place {
    let index = change_from(versions, side, at);
    let change = versions.changes().get(index);
    let is_in = change.is_some_and(|change| bytes(versions, change, side).start <= at);
    match side {
        Side::Old if is_in => (index, Beside::Old, at),
        Side::New => (index, if is_in { Beside::New } else { Beside::Above }, at),
        // The same letter, as it is in the new version.
        Side::Old => {
            let (old, new) = (versions.text(Side::Old), versions.text(Side::New));
            let line = old.line_at(at);
            let ends = change
                .map_or((old.lines(), new.lines()), |change| (change.old.start, change.new.start));
            let there = (ends.1 + line).saturating_sub(ends.0);
            let there = new.range(there.min(new.lines().saturating_sub(1)));
            (index, Beside::Above, (there.start + at - old.start(line)).min(there.end))
        }
    }
}

/// Whether the match `find` of `side` is in lines that changed, if only in
/// part.
fn is_in_change(versions: &Versions, side: Side, find: &Range<usize>) -> bool {
    let end = find.end.max(find.start + 1);
    let changes = &versions.changes()[change_from(versions, side, find.start)..];
    let lines = changes.iter().map(|change| bytes(versions, change, side));
    // Some of them may have no line on this side.
    lines.take_while(|lines| lines.start < end).any(|lines| !lines.is_empty())
}

/// The matches of both sides in the order that they are read in.
#[derive(Default)]
struct InOrder {
    /// Those of each side, in order and apart.
    sides: [Vec<Range<usize>>; 2],
    /// Each of them, by its side and its number there.
    order: Vec<(Side, usize)>,
}

impl InOrder {
    /// Puts in order what was found in `sides`, each searched whole: what is
    /// in both is there once, and with `in_changes` not at all.
    fn new(versions: &Versions, mut sides: [Vec<Range<usize>>; 2], in_changes: bool) -> InOrder {
        sides[0].retain(|find| is_in_change(versions, Side::Old, find));
        // A text with no line has nowhere to go to.
        if in_changes || versions.line_count(Side::New) == 0 {
            sides[1].retain(|find| is_in_change(versions, Side::New, find));
        }
        let [old, new] = &sides;
        let mut order = Vec::with_capacity(old.len() + new.len());
        let mut old = old.iter().map(|find| place_of(versions, Side::Old, find)).enumerate();
        let mut before = old.next();
        for (at, find) in new.iter().enumerate() {
            let place = place_of(versions, Side::New, find);
            while let Some((number, _)) = before.filter(|(_, old)| *old < place) {
                order.push((Side::Old, number));
                before = old.next();
            }
            order.push((Side::New, at));
        }
        order.extend(before.into_iter().chain(old).map(|(number, _)| (Side::Old, number)));
        InOrder { sides, order }
    }
}

/// Where the match `find` of `side` is read. One of the old version counts
/// with the change it goes into, if it begins above that.
fn place_of(versions: &Versions, side: Side, find: &Range<usize>) -> Place {
    match side {
        Side::Old => (change_from(versions, side, find.start), Beside::Old, find.start),
        Side::New => place(versions, side, find.start),
    }
}

/// What was found, and the search for it.
#[derive(Default)]
pub(super) struct Found {
    found: InOrder,
    /// The search on the pool.
    looking: Option<Looking<InOrder>>,
    /// Whether what was found is not of the versions as they are.
    stale: bool,
    /// The matches that are not in `found`.
    left_out: LeftOut,
    want: Option<Want<Place>>,
    /// Whether only what changed is searched.
    in_changes: bool,
    /// The rows that the person went to, where the view does not scroll.
    went_to: Option<Range<usize>>,
}

impl Found {
    fn is_looking(&self) -> bool {
        self.stale || self.looking.is_some()
    }
}

impl Searchable for VersionsWidget {
    fn find_bar(&self) -> &FindBar {
        &self.find
    }

    fn find_bar_mut(&mut self) -> &mut FindBar {
        &mut self.find
    }

    fn bar_room(&self) -> (f64, f64) {
        (self.size.width, 0.0)
    }

    fn has_keyboard(&self) -> bool {
        self.focused
    }

    fn tally(&self) -> Tally {
        Tally {
            count: self.found.found.order.len(),
            place: self.current_find(),
            is_looking: self.found.is_looking(),
            is_partial: false,
            left_out: self.found.left_out,
        }
    }

    fn only_in(&self) -> (Part, bool) {
        (Part::Changes, self.found.in_changes)
    }

    fn why_not(&self, part: Part) -> Option<&'static str> {
        let nothing = self.kind.versions.changes().is_empty() && !self.found.in_changes;
        (part == Part::Changes && nothing).then_some("dukui-diff-no-changes")
    }

    fn press_own(&mut self, _: &mut EventCx<'_>, part: Part) {
        self.found.in_changes ^= part == Part::Changes;
    }

    fn selected_text(&self, most: usize) -> Option<String> {
        let chosen = self.cursor.selected();
        let text = self.kind.versions.text(self.cursor.side);
        (chosen.len() <= most).then(|| text.slice(chosen).into_owned())
    }

    fn look_anew(&mut self) {
        self.found.want = Some(Want::From(self.place_of_cursor()));
        self.look();
    }

    fn go_to_find(&mut self, down: bool) {
        if self.found.stale {
            self.look();
        }
        let here = self.place_of_cursor();
        let count = self.found.found.order.len();
        match self.current_find() {
            Some(at) => self.go_to_match((at + if down { 1 } else { count - 1 }) % count),
            None => {
                self.found.want = Some(if down { Want::From(here) } else { Want::Before(here) });
                self.settle_want();
            }
        }
    }

    fn stay(&mut self) {
        self.found.want = None;
    }

    fn drags_text(&self) -> bool {
        self.drag.is_some()
    }

    fn leave_text(&mut self) {
        self.pointed = None;
    }
}

impl VersionsWidget {
    /// The matches of `side` that are in its bytes `range`.
    pub(super) fn finds_in(&self, side: Side, range: &Range<usize>) -> &[Range<usize>] {
        if !self.find.finds() {
            return &[];
        }
        find_bar::within(&self.found.found.sides[side as usize], range)
    }

    /// Which match is selected.
    pub(super) fn current_find(&self) -> Option<usize> {
        let ((side, _), chosen) = (self.here()?, self.cursor.selected());
        let InOrder { sides, order } = &self.found.found;
        let finds = &sides[side as usize];
        let number = finds.partition_point(|find| find.start < chosen.start);
        if finds.get(number) != Some(&chosen) {
            return None;
        }
        let at = self.first_from(place_of(&self.kind.versions, side, &chosen));
        (order.get(at) == Some(&(side, number))).then_some(at)
    }

    /// Whether the match that the person is at is marked, and its ground is
    /// that of what is selected.
    pub(super) fn is_at_find(&self) -> bool {
        self.find.finds() && self.current_find().is_some()
    }

    /// The first match that is read at `from` or after it.
    fn first_from(&self, from: Place) -> usize {
        let InOrder { sides, order } = &self.found.found;
        order.partition_point(|(side, number)| {
            place_of(&self.kind.versions, *side, &sides[*side as usize][*number]) < from
        })
    }

    /// Where the person is: at what is selected, or on a heading or a fold at
    /// the first line that it hides or has below it.
    fn place_of_cursor(&self) -> Place {
        let versions = &self.kind.versions;
        if let Some((side, _)) = self.here() {
            return place(versions, side, self.cursor.selected().start);
        }
        let mut rows = (self.cursor.row..self.rows.len()).map(|at| self.rows.row(at));
        let line = rows.find_map(|row| {
            let of = |side: Side| row.line(side).map(|line| (side, line));
            of(Side::Old).or_else(|| of(Side::New))
        });
        let end = (versions.changes().len(), Beside::New, 0);
        line.map_or(end, |(side, line)| place(versions, side, versions.text(side).start(line)))
    }

    /// Forgets what was found: the versions are others.
    pub(super) fn finds_forgotten(&mut self) {
        let (in_changes, stale) = (self.found.in_changes, !self.find.query.words.is_empty());
        self.found = Found { in_changes, stale, ..Found::default() };
    }

    /// Searches again where the versions are others than those that were
    /// searched.
    pub(super) fn refresh_finds(&mut self) {
        if self.found.stale && self.find.finds() {
            self.look();
        }
    }

    /// When the search wants the clock.
    pub(super) fn find_due(&self) -> Option<Duration> {
        self.found.looking.as_ref().map(|_| self.find.next_news())
    }

    /// Searches for what the bar says.
    fn look(&mut self) {
        let (in_changes, want) = (self.found.in_changes, self.found.want.take());
        self.found = Found { in_changes, ..Found::default() };
        let Some(pattern) = self.find.pattern() else { return };
        self.found.want = want;
        let versions = self.kind.versions.clone();
        let mut search = Both::new(&versions, &pattern);
        let length = [Side::Old, Side::New].map(|side| versions.text(side).len());
        if search.run(&mut for_a_moment(length[0] + length[1])) {
            self.found.left_out = search.left_out();
            self.found.found = InOrder::new(&versions, search.found, in_changes);
        } else {
            self.found.looking = Some(Looking::on_pool(move |told| {
                if search.run(&mut |_| told.is_wanted()) {
                    let left_out = search.left_out();
                    let found = InOrder::new(&versions, search.found, in_changes);
                    told.hand_over(&mut vec![found], Some(left_out));
                }
            }));
        }
        self.settle_want();
    }

    /// Takes what the pool found. Returns whether it is through.
    pub(super) fn find_tick(&mut self, now: Duration) -> bool {
        self.find.now = now;
        let Some(looking) = &self.found.looking else { return false };
        let mut news = looking.news();
        let (Some(found), Some(left_out)) = (news.found.pop(), news.through) else { return false };
        self.found.looking = None;
        (self.found.found, self.found.left_out) = (found, left_out);
        self.settle_want();
        true
    }

    /// Goes to the match the person wants, once it is known which it is.
    fn settle_want(&mut self) {
        if self.found.is_looking() {
            return;
        }
        let count = self.found.found.order.len();
        let want = self.found.want.take();
        match want.and_then(|want| want.among(count, true, |place| self.first_from(place))) {
            Some(at) => self.go_to_match(at),
            None => self.find.say_count(&self.tally()),
        }
    }

    /// Selects the match `at`, opens the folds it is in, brings it into view
    /// and has the reader say which it is.
    fn go_to_match(&mut self, at: usize) {
        let (side, number) = self.found.found.order[at];
        let find = self.found.found.sides[side as usize][number].clone();
        let text = self.kind.versions.text(side);
        let (first, last) = (text.line_at(find.start), text.line_at(find.end));
        self.open_lines(side, first..last + 1);
        let row = |line: usize| self.rows.of_line(side, line).unwrap_or(0);
        let rows = row(first)..row(last) + 1;
        let cursor = &mut self.cursor;
        (cursor.side, cursor.from, cursor.row) = (side, rows.start, rows.end - 1);
        (cursor.control, cursor.across) = (0, None);
        let chosen = Selection::new(find.start, find.end);
        cursor.editing.select(vec![chosen], self.kind.versions.text(side));
        self.found.went_to = Some(rows.clone());
        self.goal = Some(Goal::Rows(rows));
        self.find.say_count(&self.tally());
    }

    /// Opens the folds that some of `lines` of `side` are in.
    fn open_lines(&mut self, side: Side, lines: Range<usize>) {
        let row = |line: usize| self.rows.of_line(side, line);
        let (Some(first), Some(last)) = (row(lines.start), row(lines.end - 1)) else { return };
        let shut: Vec<usize> = (self.rows.bars())
            .filter(|at| (first..=last).contains(at) && self.rows.hidden(*at) > 0)
            .collect();
        for at in &shut {
            if let RowKind::Heading(gap) | RowKind::Fold(gap) = self.rows.row(*at).kind {
                self.opened.insert(gap, Opened { top: usize::MAX, bottom: 0 });
            }
        }
        if !shut.is_empty() {
            self.make_rows(Side::New, self.cursor.side);
        }
    }

    /// The match that the person went to, for what is around a view that does
    /// not scroll to show.
    pub(super) fn went_to(&mut self) -> Option<InSight> {
        let rows = self.found.went_to.take().filter(|_| !self.scrolls)?;
        let line = self.texts.line_height();
        let (top, bottom) = (self.heights.top(rows.start), self.heights.top(rows.end));
        let area = Rect::new(
            Point::new(0.0, self.view.top() + top - line),
            Size::new(self.view.width(), bottom - top + 2.0 * line),
        );
        Some(InSight { area, to_top: false })
    }
}

/// A search through both versions, and what it found so far.
struct Both {
    searches: [Search<SideOf>; 2],
    found: [Vec<Range<usize>>; 2],
}

impl Both {
    fn new(versions: &Versions, pattern: &Pattern) -> Both {
        let searches = [Side::Old, Side::New].map(|side| {
            let all = 0..versions.text(side).len();
            Search::new(SideOf(versions.clone(), side), pattern.clone(), all)
        });
        Both { searches, found: Default::default() }
    }

    /// Looks on while `goes_on`. Returns whether it is through.
    fn run(&mut self, goes_on: &mut dyn FnMut(&mut Vec<Range<usize>>) -> bool) -> bool {
        let mut sides = self.searches.iter_mut().zip(&mut self.found);
        sides.all(|(search, found)| search.run(found, goes_on))
    }

    fn left_out(&self) -> LeftOut {
        let [old, new] = self.searches.each_ref().map(Search::left_out);
        LeftOut { many: old.many || new.many, long: old.long || new.long }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rows::{Form, Rows};
    use super::*;
    use crate::TextDocument;
    use crate::controls::field::find_bar::Query;
    use crate::versions::VersionOptions;

    fn compared(old: &str, new: &str) -> Versions {
        Versions::new(&TextDocument::from(old), &TextDocument::from(new), &VersionOptions::new())
    }

    /// What `pattern` finds, in order: its side, its line and its words.
    fn found(versions: &Versions, pattern: &str, in_changes: bool) -> Vec<String> {
        let query = Query { words: pattern.to_owned(), pattern: true, case: true, whole: false };
        let mut search = Both::new(versions, &query.compile().expect("the pattern is right"));
        assert!(search.run(&mut |_| true));
        let InOrder { sides, order } = InOrder::new(versions, search.found, in_changes);
        let told = order.into_iter().map(|(side, number)| {
            let (find, text) = (&sides[side as usize][number], versions.text(side));
            let words = text.slice(find.clone());
            format!("{side:?} {} {words:?}", text.line_at(find.start) + 1)
        });
        told.collect()
    }

    #[test]
    fn what_is_in_both_counts_once_and_what_went_comes_before_what_came() {
        let versions = compared("a 1\na 2\na 3\na 4\n", "a 1\na two\na 3\na 4\na 5\n");
        assert_eq!(
            found(&versions, "a", false),
            ["New 1", "Old 2", "New 2", "New 3", "New 4", "New 5"].map(|at| format!("{at} \"a\""))
        );
        assert_eq!(
            found(&versions, "a", true),
            ["Old 2", "New 2", "New 5"].map(|at| format!("{at} \"a\""))
        );
    }

    #[test]
    fn a_match_over_lines_counts_where_it_goes_into_what_changed() {
        let versions = compared("a\nb\nc\nd\n", "a\nB\nc\nd\n");
        assert_eq!(found(&versions, r"a\nb|c\nd", false), [r#"Old 1 "a\nb""#, r#"New 3 "c\nd""#]);
        assert_eq!(found(&versions, r"a\nB\nc", true), [r#"New 1 "a\nB\nc""#]);
        let came = compared("a\nb\n", "a\nmore\nb\n");
        assert!(found(&came, r"a\nb", false).is_empty(), "no one reads them one after the other");
        assert_eq!(found(&came, r"a\nmore\nb", true).len(), 1);
    }

    #[test]
    fn a_match_with_nothing_in_it_is_found_at_the_end_of_a_text() {
        let versions = compared("a\nb", "a\nc");
        assert_eq!(found(&versions, "$", false), ["New 1 \"\"", "Old 2 \"\"", "New 2 \"\""]);
        assert_eq!(found(&compared("", "a\n"), "^", false), ["New 1 \"\""]);
        assert_eq!(found(&compared("a\n", ""), "^", false), ["Old 1 \"\""]);
    }

    #[test]
    fn the_order_is_the_order_of_the_rows_in_one_column() {
        let text = |lines: &[usize]| {
            let lines: Vec<String> = lines.iter().map(|line| format!("x {line}\n")).collect();
            lines.concat()
        };
        let old: Vec<usize> = (0..40).collect();
        let new = (0..45).filter(|line| line % 7 != 3);
        let new: Vec<usize> =
            new.map(|line| if line % 5 == 0 { 100 + line } else { line }).collect();
        let (old, new) = (text(&old), text(&new));
        let versions = compared(&old, &new);
        let form = Form { beside: false, whole: true, headed: false };
        let rows = Rows::new(&versions, form, &std::collections::BTreeMap::new());
        let read = rows.iter().map(|row| match (row.new, row.old) {
            (Some(new), _) => format!("New {} \"x\"", new + 1),
            (None, old) => format!("Old {} \"x\"", old.unwrap_or(0) + 1),
        });
        assert_eq!(found(&versions, "x", false), read.collect::<Vec<_>>());
    }

    #[test]
    fn a_letter_of_a_line_that_is_the_same_is_read_at_its_place_in_the_new_version() {
        let versions = compared("same 1\nwent\nsame 2\n", "came\nmore\nsame 1\nsame 2\n");
        let old = versions.text(Side::Old);
        let new = versions.text(Side::New);
        for (line, there) in [(0, 2), (2, 3)] {
            let places = [(Side::Old, old.start(line) + 5), (Side::New, new.start(there) + 5)];
            let [one, other] = places.map(|(side, at)| place(&versions, side, at));
            assert_eq!(one, other, "line {line}");
        }
    }
}
