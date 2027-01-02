// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the find bar finds in a code editor: find, and in `replace` what
//! changes the text, and the line to go to. The bar itself is
//! `field/find_bar.rs`.
//!
//! A search begins on the UI thread, and is through before the next frame in
//! most documents. What takes longer goes on on the pool, and the editor asks
//! for its news at each tick. An edit moves what was found with the text and
//! the search begins anew, in a large document after a [`PAUSE`] in the
//! typing. When the count is wrong after an edit, look at
//! `EditorWidget::finds_moved`; when it stays "so far", at
//! `EditorWidget::find_tick`.

mod replace;

use std::ops::Range;
use std::time::Duration;

use dukui_text::edit::Change;

use super::super::find_bar::{
    self, FindBar, LeftOut, Looking, Part, Search, Searchable, Tally, Want, for_a_moment,
};
use super::marks::Moves;
use super::widget::EditorWidget;
use crate::widget::EventCx;

/// The size of a document, in bytes, that is not searched again with each
/// key, and how long the typing pauses before it is.
const LARGE: usize = 4 << 20;
const PAUSE: Duration = Duration::from_millis(300);

/// What was found.
#[derive(Default)]
pub(super) struct Found {
    /// The part of the document that is searched, when it is not all.
    within: Option<Range<usize>>,
    /// What was found, in order and apart, in the text as it is now.
    all: Vec<Range<usize>>,
    /// What a search found since an edit, until it is through.
    fresh: Option<Vec<Range<usize>>>,
    /// The search on the pool.
    looking: Option<Looking<Range<usize>>>,
    /// When to search again, after a pause in the typing.
    again: Option<Duration>,
    /// Whether `all` is not of the text and the query as they are.
    stale: bool,
    /// The matches that are not in `all`.
    left_out: LeftOut,
    want: Option<Want<usize>>,
}

impl Found {
    /// Whether more may be found yet.
    fn is_looking(&self) -> bool {
        self.stale || self.looking.is_some() || self.again.is_some()
    }

    /// The first match that starts at `at` or after it.
    fn first_from(&self, at: usize) -> usize {
        self.all.partition_point(|find| find.start < at)
    }
}

impl Searchable for EditorWidget {
    fn find_bar(&self) -> &FindBar {
        &self.find
    }

    fn find_bar_mut(&mut self) -> &mut FindBar {
        &mut self.find
    }

    fn bar_room(&self) -> (f64, f64) {
        (self.size.width, self.edge())
    }

    fn has_keyboard(&self) -> bool {
        self.focused
    }

    fn tally(&self) -> Tally {
        let is_looking = self.found.is_looking();
        Tally {
            count: self.found.all.len(),
            place: self.current_find(),
            is_looking,
            is_partial: is_looking && self.found.fresh.is_none(),
            left_out: self.found.left_out,
        }
    }

    fn only_in(&self) -> (Part, bool) {
        (Part::Within, self.found.within.is_some())
    }

    fn why_not(&self, part: Part) -> Option<&'static str> {
        match part {
            Part::Replace | Part::ReplaceAll if self.kind.read_only => {
                Some("dukui-field-read-only")
            }
            Part::ReplaceAll if self.found.is_looking() => Some("dukui-find-looking"),
            Part::Replace | Part::ReplaceAll => self.tally().none(),
            Part::Within => {
                let selected = !self.input.editing.selections()[0].is_empty();
                let is_on = self.found.within.is_some();
                (!selected && !is_on).then_some("dukui-field-nothing-selected")
            }
            Part::Go => self.place_said().is_none().then_some("dukui-find-no-line"),
            _ => None,
        }
    }

    fn press_own(&mut self, cx: &mut EventCx<'_>, part: Part) {
        match part {
            Part::Within => {
                self.found.within = match self.found.within {
                    Some(_) => None,
                    None => Some(self.input.editing.selections()[0].range()),
                };
            }
            Part::Replace => self.replace_one(cx),
            Part::ReplaceAll => self.replace_all(cx),
            Part::Go => self.go_to_place(cx),
            _ => {}
        }
    }

    fn selected_text(&self, most: usize) -> Option<String> {
        let selection = self.input.editing.selections()[0].range();
        (selection.len() <= most).then(|| self.work.slice(selection).into_owned())
    }

    fn look_anew(&mut self) {
        self.found.want = Some(Want::From(self.input.editing.selections()[0].range().start));
        self.look(false);
    }

    fn go_to_find(&mut self, down: bool) {
        let selection = self.input.editing.selections()[0].range();
        self.found.want = Some(match (down, self.current_find()) {
            // Past the match the person is at, one with nothing in it too.
            (true, Some(_)) => Want::From(selection.end.max(selection.start + 1)),
            (true, None) => Want::From(selection.start),
            (false, _) => Want::Before(selection.start),
        });
        if self.found.stale {
            self.look(false);
        } else {
            self.settle_want();
        }
    }

    fn stay(&mut self) {
        self.found.want = None;
    }

    fn drags_text(&self) -> bool {
        self.input.dragging()
    }

    fn leave_text(&mut self) {
        self.leave();
    }
}

impl EditorWidget {
    /// The matches marked in the text, in order.
    pub(super) fn finds(&self) -> &[Range<usize>] {
        if self.find.finds() { &self.found.all } else { &[] }
    }

    /// The matches that show in the bytes `range`.
    pub(super) fn finds_in(&self, range: &Range<usize>) -> &[Range<usize>] {
        find_bar::within(self.finds(), range)
    }

    /// Which match is selected.
    pub(super) fn current_find(&self) -> Option<usize> {
        let selection = self.input.editing.selections()[0].range();
        let at = self.found.first_from(selection.start);
        (self.found.all.get(at) == Some(&selection)).then_some(at)
    }

    /// Moves what was found with the text through `changes`.
    pub(super) fn finds_moved(&mut self, changes: &[Change]) {
        let moves = Moves::new(changes);
        let found = &mut self.found;
        if let Some(within) = &mut found.within {
            *within = moves.map(within.start, false)..moves.map(within.end, true);
        }
        if self.find.finds() {
            found.all.retain_mut(|find| {
                *find = moves.range(find);
                find.start < find.end
            });
        } else {
            found.all.clear();
        }
        (found.fresh, found.looking, found.again) = (None, None, None);
        found.stale = !self.find.query.words.is_empty();
    }

    /// Forgets what was found: the text is another one.
    pub(super) fn finds_forgotten(&mut self) {
        self.found.within = None;
        self.finds_moved(&[]);
        self.found.all.clear();
        self.found.want = None;
    }

    /// Searches again where an edit made what was found out of date: at
    /// once, or in a large document once the typing pauses.
    pub(super) fn refresh_finds(&mut self) {
        if !self.found.stale || !self.find.finds() {
            return;
        }
        if self.work.len() > LARGE {
            self.found.stale = false;
            self.found.again = Some(self.find.now + PAUSE);
        } else {
            self.look(true);
        }
    }

    /// When the search wants the clock.
    pub(super) fn find_due(&self) -> Option<Duration> {
        let news = self.found.looking.as_ref().map(|_| self.find.next_news());
        [news, self.found.again].into_iter().flatten().min()
    }

    /// Searches for what the bar says, from the start. What was found stays
    /// marked until the search is through when only the text is another
    /// (`edited`), as it moved with it.
    fn look(&mut self, edited: bool) {
        let found = &mut self.found;
        (found.looking, found.again, found.fresh) = (None, None, None);
        (found.stale, found.left_out) = (false, LeftOut::default());
        let Some(pattern) = self.find.pattern() else {
            found.all.clear();
            found.want = None;
            return;
        };
        let within = found.within.clone().unwrap_or(0..self.work.len());
        let mut goes_on = for_a_moment(within.len());
        let mut search = Search::new(self.work.rope().clone(), pattern, within);
        let mut first = Vec::new();
        let through = search.run(&mut first, &mut goes_on);
        found.left_out = search.left_out();
        if through {
            found.all = first;
        } else {
            found.looking = Some(Looking::start(search));
            if edited { found.fresh = Some(first) } else { found.all = first }
        }
        self.settle_want();
    }

    /// Takes what the pool found, and searches again when it is time.
    /// Returns whether anything is another.
    pub(super) fn find_tick(&mut self, now: Duration) -> bool {
        self.find.now = now;
        let found = &mut self.found;
        if found.again.is_some_and(|again| again <= now) {
            self.look(true);
            return true;
        }
        let Some(looking) = &found.looking else { return false };
        let news = looking.news();
        if news.found.is_empty() && news.through.is_none() {
            return false;
        }
        found.fresh.as_mut().unwrap_or(&mut found.all).extend(news.found);
        if let Some(left_out) = news.through {
            found.looking = None;
            found.left_out = left_out;
            if let Some(fresh) = found.fresh.take() {
                found.all = fresh;
            }
        }
        self.settle_want();
        true
    }

    /// Goes to the match the person wants, once it is known which it is.
    fn settle_want(&mut self) {
        let (found, through) = (&self.found, !self.found.is_looking());
        let to = found
            .want
            .and_then(|want| want.among(found.all.len(), through, |at| found.first_from(at)));
        if let Some(to) = to {
            self.choose_find(to);
        }
        if through || to.is_some() {
            self.found.want = None;
            let tally = self.tally();
            self.find.say_count(&tally);
        }
    }

    /// Selects the match `at` and brings it into sight.
    fn choose_find(&mut self, at: usize) {
        let find = self.found.all[at].clone();
        let before = self.input.scroll().y;
        self.input.choose(&find, &self.work);
        self.open_at_cursor();
        self.in_the_middle(before);
        self.leave();
    }

    /// Brings the cursor to the middle of what shows, where the text had to
    /// move from `before` for it to show.
    fn in_the_middle(&mut self, before: f64) {
        let mut scroll = self.input.scroll();
        if scroll.y == before {
            return;
        }
        let (view, caret) = (self.input.view(), self.input.caret_place());
        scroll.y += (caret.top() + caret.bottom() - view.top() - view.bottom()) / 2.0;
        self.input.scroll_to(&self.work, scroll);
    }
}
