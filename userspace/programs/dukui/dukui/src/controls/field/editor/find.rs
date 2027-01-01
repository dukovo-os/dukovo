// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The find bar of a code editor, which stands over the text and covers
//! none of it: find, replace, and go to a line.
//!
//! The editor draws the bar and takes its events itself, as parts of its
//! own, so an app has it with no work and its text stays the one control.
//! `query` makes a pattern of what is typed, `search` looks for it, `bar`
//! lays the bar out, draws it and tells the reader of it, and `keys` is what
//! the person does with it. What is found is here.
//!
//! A search begins on the UI thread, and is through before the next frame in
//! most documents. What takes longer goes on on the pool, and
//! the editor asks for its news each [`POLL`]. An edit moves what was found
//! with the text and the search begins anew, in a large document after a
//! [`PAUSE`] in the typing. When the count is wrong after an edit, look at
//! `EditorWidget::finds_moved`; when it stays "so far", at
//! `EditorWidget::find_tick`.

mod bar;
mod keys;
mod query;
mod search;

use std::ops::Range;
use std::time::{Duration, Instant};

use dukui_text::TextStyle;
use dukui_text::edit::{Change, Source};
use regex_automata::meta::Regex;

pub(super) use bar::Part;
use bar::Placed;
use query::{Pattern, Query, Wrong};
use search::{LeftOut, Looking, Search};

use super::super::input::Input;
use super::marks::Moves;
use super::widget::EditorWidget;
use crate::Text;
use crate::window_tree::env::Env;

/// How long the UI thread searches before the pool goes on.
const SOON: Duration = Duration::from_millis(4);

/// The size of a part, in bytes, that is searched to its first [`FEW`]
/// matches whatever the clock says: that much is quick with any pattern, so
/// a small document gives the same answer on a busy computer, and in a test.
const SMALL: usize = 64 << 10;
const FEW: usize = 100;

/// How often the editor asks for what the pool found.
const POLL: Duration = Duration::from_millis(20);

/// The size of a document, in bytes, that is not searched again with each
/// key, and how long the typing pauses before it is.
const LARGE: usize = 4 << 20;
const PAUSE: Duration = Duration::from_millis(300);

/// What stands over the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shows {
    Find,
    Replace,
    Line,
}

/// A field of the bar: its text and the input that edits it.
pub(super) struct Field {
    pub(super) text: String,
    pub(super) input: Input,
}

impl Field {
    fn new(env: &Env) -> Field {
        let input = Input::new(env.shaper.clone(), TextStyle::body(), env.device_scale());
        Field { text: String::new(), input }
    }

    /// Puts `text` in it, all of it selected.
    fn set(&mut self, text: String) {
        let old = std::mem::replace(&mut self.text, text);
        self.input.editing.reset(&old, &self.text);
        self.input.replaced(&self.text);
        self.input.choose(&(0..self.text.len()), &self.text);
    }
}

/// The match to go to as soon as it is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// The first that starts at this byte or after it.
    From(usize),
    /// The last that starts before it.
    Before(usize),
}

/// The find bar, and what was found.
pub(super) struct FindBar {
    /// What stands over the text now.
    pub(super) shows: Option<Shows>,
    /// The part that has the keyboard, when the text does not.
    pub(super) at: Option<Part>,
    words: Field,
    with: Field,
    line: Field,
    query: Query,
    /// The part of the document that is searched, when it is not all.
    within: Option<Range<usize>>,
    /// The pattern of `query`.
    pattern: Option<Result<Pattern, Wrong>>,
    /// What was found, in order and apart, in the text as it is now.
    all: Vec<Range<usize>>,
    /// What a search found since an edit, until it is through.
    fresh: Option<Vec<Range<usize>>>,
    /// The search on the pool.
    looking: Option<Looking>,
    /// When to search again, after a pause in the typing.
    again: Option<Duration>,
    /// Whether `all` is not of the text and the query as they are.
    stale: bool,
    /// The matches that are not in `all`.
    left_out: LeftOut,
    want: Option<Want>,
    /// What the reader is to be told.
    said: Vec<Text>,
    /// Whether to say the count when the search is through.
    says_count: bool,
    /// The time of the last event or tick.
    now: Duration,
    /// The part under the pointer, and the one it pressed.
    hovered: Option<Part>,
    pressed: Option<Part>,
    placed: Placed,
}

impl FindBar {
    pub(super) fn new(env: &Env) -> FindBar {
        FindBar {
            shows: None,
            at: None,
            words: Field::new(env),
            with: Field::new(env),
            line: Field::new(env),
            query: Query::default(),
            within: None,
            pattern: None,
            all: Vec::new(),
            fresh: None,
            looking: None,
            again: None,
            stale: false,
            left_out: LeftOut::default(),
            want: None,
            said: Vec::new(),
            says_count: false,
            now: Duration::ZERO,
            hovered: None,
            pressed: None,
            placed: Placed::default(),
        }
    }

    /// Whether matches are marked in the text.
    fn finds(&self) -> bool {
        matches!(self.shows, Some(Shows::Find | Shows::Replace))
    }

    /// Whether more may be found yet.
    fn is_looking(&self) -> bool {
        self.stale || self.looking.is_some() || self.again.is_some()
    }

    /// What is not right with the pattern.
    fn wrong(&self) -> Option<Wrong> {
        self.pattern.as_ref().and_then(|pattern| pattern.as_ref().err().copied())
    }

    fn regex(&self) -> Option<&Regex> {
        Some(&self.pattern.as_ref()?.as_ref().ok()?.regex)
    }

    /// When the bar wants the clock.
    pub(super) fn due(&self) -> Option<Duration> {
        let news = self.looking.as_ref().map(|_| self.now + POLL);
        [news, self.again].into_iter().flatten().min()
    }

    pub(super) fn take_said(&mut self) -> Vec<Text> {
        std::mem::take(&mut self.said)
    }

    /// The first match that starts at `at` or after it.
    fn first_from(&self, at: usize) -> usize {
        self.all.partition_point(|find| find.start < at)
    }
}

impl EditorWidget {
    /// The matches marked in the text, in order.
    pub(super) fn finds(&self) -> &[Range<usize>] {
        if self.find.finds() { &self.find.all } else { &[] }
    }

    /// The matches that show in the bytes `range`.
    pub(super) fn finds_in(&self, range: &Range<usize>) -> &[Range<usize>] {
        let finds = self.finds();
        let first = finds.partition_point(|find| find.end <= range.start);
        let shown = finds[first..].partition_point(|find| find.start < range.end);
        &finds[first..first + shown]
    }

    /// Which match is selected.
    pub(super) fn current_find(&self) -> Option<usize> {
        let selection = self.input.editing.selections()[0].range();
        let at = self.find.first_from(selection.start);
        (self.find.all.get(at) == Some(&selection)).then_some(at)
    }

    /// Moves what was found with the text through `changes`.
    pub(super) fn finds_moved(&mut self, changes: &[Change]) {
        let moves = Moves::new(changes);
        if let Some(within) = &mut self.find.within {
            *within = moves.map(within.start, false)..moves.map(within.end, true);
        }
        let empty = self.find.query.words.is_empty();
        if self.find.finds() {
            self.find.all.retain_mut(|find| {
                *find = moves.range(find);
                find.start < find.end
            });
        } else {
            self.find.all.clear();
        }
        self.find.fresh = None;
        self.find.looking = None;
        self.find.again = None;
        self.find.stale = !empty;
    }

    /// Forgets what was found: the text is another one.
    pub(super) fn finds_forgotten(&mut self) {
        self.find.within = None;
        self.finds_moved(&[]);
        self.find.all.clear();
        self.find.want = None;
    }

    /// Searches again where an edit made what was found out of date: at
    /// once, or in a large document once the typing pauses.
    pub(super) fn refresh_finds(&mut self) {
        if !self.find.stale || !self.find.finds() {
            return;
        }
        if self.work.len() > LARGE {
            self.find.stale = false;
            self.find.again = Some(self.find.now + PAUSE);
        } else {
            self.look(true);
        }
    }

    /// Searches for what the bar says, from the start. What was found stays
    /// marked until the search is through when only the text is another
    /// (`edited`), as it moved with it.
    fn look(&mut self, edited: bool) {
        let find = &mut self.find;
        (find.looking, find.again, find.fresh) = (None, None, None);
        (find.stale, find.left_out) = (false, LeftOut::default());
        if find.query.words.is_empty() {
            find.pattern = None;
        } else if find.pattern.is_none() {
            find.pattern = Some(find.query.compile());
        }
        let Some(Ok(pattern)) = find.pattern.clone() else {
            find.all.clear();
            (find.want, find.says_count) = (None, false);
            return;
        };
        let within = find.within.clone().unwrap_or(0..self.work.len());
        let small = within.len() <= SMALL;
        let mut search = Search::new(self.work.rope().clone(), pattern, within);
        let mut found = Vec::new();
        let until = Instant::now() + SOON;
        let through = search
            .run(&mut found, &mut |found| (small && found.len() < FEW) || Instant::now() < until);
        find.left_out = search.left_out();
        if through {
            find.all = found;
        } else {
            find.looking = Some(Looking::start(search));
            if edited { find.fresh = Some(found) } else { find.all = found }
        }
        self.settle_want();
    }

    /// Takes what the pool found, and searches again when it is time.
    /// Returns whether anything is another.
    pub(super) fn find_tick(&mut self, now: Duration) -> bool {
        self.find.now = now;
        if self.find.again.is_some_and(|again| again <= now) {
            self.look(true);
            return true;
        }
        let Some(looking) = &self.find.looking else { return false };
        let news = looking.news();
        if news.found.is_empty() && news.through.is_none() {
            return false;
        }
        self.find.fresh.as_mut().unwrap_or(&mut self.find.all).extend(news.found);
        if let Some(left_out) = news.through {
            self.find.looking = None;
            self.find.left_out = left_out;
            if let Some(fresh) = self.find.fresh.take() {
                self.find.all = fresh;
            }
        }
        self.settle_want();
        true
    }

    /// Goes to the match the person wants, once it is known which it is.
    fn settle_want(&mut self) {
        let through = !self.find.is_looking();
        let count = self.find.all.len();
        let to = match self.find.want {
            None => None,
            Some(Want::From(at)) => {
                let first = self.find.first_from(at);
                (first < count).then_some(first).or((through && count > 0).then_some(0))
            }
            Some(Want::Before(at)) => {
                let after = self.find.first_from(at);
                let known = through || after < count;
                let before = after.checked_sub(1).or((through && count > 0).then(|| count - 1));
                before.filter(|_| known)
            }
        };
        if let Some(to) = to {
            self.find.want = None;
            self.choose_find(to);
        }
        if through {
            self.find.want = None;
        }
        if self.find.says_count && (through || to.is_some()) {
            self.find.says_count = false;
            self.find.said.extend(self.count_text());
            self.find.said.extend(self.left_out_text());
        }
    }

    /// Selects the match `at` and brings it into sight.
    fn choose_find(&mut self, at: usize) {
        let find = self.find.all[at].clone();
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

    /// Which match is selected and how many there are, or none when nothing
    /// is looked for.
    fn count_text(&self) -> Option<Text> {
        let find = &self.find;
        find.regex()?;
        let count = find.all.len();
        let (message, place) = match self.current_find() {
            _ if count == 0 && find.is_looking() => ("dukui-find-looking", None),
            _ if count == 0 => ("dukui-find-none", None),
            _ if find.is_looking() && find.fresh.is_none() => ("dukui-find-so-far", None),
            Some(place) if find.left_out.many => ("dukui-find-place-of-more", Some(place)),
            Some(place) => ("dukui-find-place", Some(place)),
            None if find.left_out.many => ("dukui-find-more", None),
            None => ("dukui-find-count", None),
        };
        let mut text = Text::message(message);
        if count > 0 {
            text = text.arg("count", count as f64);
        }
        Some(match place {
            Some(place) => text.arg("place", (place + 1) as f64),
            None => text,
        })
    }

    /// That long matches are left out, when one may be.
    fn left_out_text(&self) -> Option<Text> {
        (self.find.finds() && self.find.left_out.long).then(|| Text::message("dukui-find-missed"))
    }

    /// The place `line:column` of the document, each counted from 1 and held
    /// to the text, that `words` say.
    fn place_said(&self, words: &str) -> Option<usize> {
        let mut parts = words.split([':', ',']).map(str::trim);
        let number = |part: &str| -> Option<usize> {
            let digits = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            // A number past what a machine counts is past the end.
            digits.then(|| part.parse().unwrap_or(usize::MAX))
        };
        let line = number(parts.next()?)?.max(1);
        let column = match parts.next() {
            None | Some("") => 1,
            Some(column) => number(column)?,
        };
        if parts.next().is_some() {
            return None;
        }
        let last = self.work.lines().len().max(1);
        let start = self.work.paragraph_start(line.min(last) - 1)?;
        let range = Source::paragraph(&self.work, start);
        let rope = self.work.rope();
        let first = rope.byte_to_char(start);
        let end = rope.byte_to_char(range.end);
        Some(rope.char_to_byte(first.saturating_add(column.max(1) - 1).min(end)))
    }

    /// The line and the column of the cursor, as [`EditorWidget::place_said`]
    /// reads them.
    fn place_of_cursor(&self) -> String {
        let head = self.input.editing.selections()[0].head;
        let start = Source::paragraph(&self.work, head).start;
        let rope = self.work.rope();
        let column = rope.byte_to_char(head) - rope.byte_to_char(start) + 1;
        format!("{}:{column}", self.line_of_cursor() + 1)
    }
}
