// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The find bar, which stands over a text and covers none of it: what the
//! person looks for, how they mean it and how much of it there is, and for a
//! text that has them replace and go to a line.
//!
//! The widget whose text is searched draws the bar and takes its events, as
//! parts of its own, so an app has it with no work and the text stays the one
//! control. It keeps a [`FindBar`], is [`Searchable`], and hands the bar its
//! layout, its events and what the reader asks before it looks at them
//! itself. A code editor (`editor/find.rs`) and a view of two versions
//! (`controls/versions/find.rs`) do.
//!
//! `query` makes a pattern of what is typed, `search` looks for it, `bar`
//! lays the bar out, draws it and tells the reader of it, and `keys` is what
//! the person does with it. What was found, and which match the person is at,
//! the widget knows, as it knows its text. When the count is wrong, look at
//! its [`Searchable::tally`].

mod bar;
mod keys;
mod query;
mod search;

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::Rect;
use dukui_text::TextStyle;
use regex_automata::meta::Regex;

pub(in crate::controls) use bar::{Part, describe, ink_of_find, lay_out, mark_find, paint};
pub(super) use keys::{close, give_keyboard};
pub(in crate::controls) use keys::{event, open, standards};
pub(in crate::controls) use query::{Pattern, Query};
pub(in crate::controls) use search::{LeftOut, Looking, Search, Searched, for_a_moment};
pub(super) use search::{matches, replacement};

use bar::Placed;
use query::Wrong;

use super::input::Input;
use crate::element::{IntoElement, Node};
use crate::widget::EventCx;
use crate::window_tree::env::Env;
use crate::{Text, text};

/// How often a widget asks for what the pool found.
const POLL: Duration = Duration::from_millis(20);

/// What stands over the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::controls) enum Shows {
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
    pub(super) fn set(&mut self, text: String) {
        let old = std::mem::replace(&mut self.text, text);
        self.input.editing.reset(&old, &self.text);
        self.input.replaced(&self.text);
        self.input.choose(&(0..self.text.len()), &self.text);
    }
}

/// The match to go to as soon as it is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::controls) enum Want<P> {
    /// The first that starts at this place or after it.
    From(P),
    /// The last that starts before it.
    Before(P),
}

impl<P: Copy> Want<P> {
    /// Which of `count` matches that is, once it is known. `first_from` says
    /// which is the first from a place on, and `is_through` whether all are
    /// found: then the first comes after the last.
    pub(in crate::controls) fn among(
        self,
        count: usize,
        is_through: bool,
        first_from: impl Fn(P) -> usize,
    ) -> Option<usize> {
        match self {
            Want::From(at) => {
                let first = first_from(at);
                (first < count).then_some(first).or((is_through && count > 0).then_some(0))
            }
            Want::Before(at) => {
                let after = first_from(at);
                let known = is_through || after < count;
                let last = (is_through && count > 0).then(|| count - 1);
                after.checked_sub(1).or(last).filter(|_| known)
            }
        }
    }
}

/// Those of `finds`, matches in order and apart, that are in the bytes `range`.
pub(in crate::controls) fn within<'a>(
    finds: &'a [Range<usize>],
    range: &Range<usize>,
) -> &'a [Range<usize>] {
    let first = finds.partition_point(|find| find.end <= range.start);
    let count = finds[first..].partition_point(|find| find.start < range.end);
    &finds[first..first + count]
}

/// What was found, as the bar says it.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::controls) struct Tally {
    /// How many matches there are.
    pub(in crate::controls) count: usize,
    /// Which of them the person is at.
    pub(in crate::controls) place: Option<usize>,
    /// Whether more may be found yet.
    pub(in crate::controls) is_looking: bool,
    /// Whether the count is of a part of the text so far.
    pub(in crate::controls) is_partial: bool,
    /// The matches that are not counted.
    pub(in crate::controls) left_out: LeftOut,
}

impl Tally {
    /// That there is no match, when that is known.
    pub(in crate::controls) fn none(&self) -> Option<&'static str> {
        (self.count == 0 && !self.is_looking).then_some("dukui-find-none")
    }
}

/// A widget whose text the person searches: what the bar over it asks.
pub(in crate::controls) trait Searchable {
    fn find_bar(&self) -> &FindBar;

    fn find_bar_mut(&mut self) -> &mut FindBar;

    /// How wide the widget is, and how far in from its edge its parts begin.
    fn bar_room(&self) -> (f64, f64);

    /// Whether the widget has the keyboard.
    fn has_keyboard(&self) -> bool;

    fn tally(&self) -> Tally;

    /// The switch that has only a part of the text searched, and whether it is
    /// on.
    fn only_in(&self) -> (Part, bool);

    /// Why `part`, one that not every text has, cannot be used now.
    fn why_not(&self, part: Part) -> Option<&'static str>;

    /// Does what `part` does, one that not every text has.
    fn press_own(&mut self, cx: &mut EventCx<'_>, part: Part);

    /// The text that is selected, when it is no longer than `most` bytes.
    fn selected_text(&self, most: usize) -> Option<String>;

    /// Looks for what the bar says now, from the match or the place that the
    /// person is at.
    fn look_anew(&mut self);

    /// Goes to the next match, or to the one before.
    fn go_to_find(&mut self, down: bool);

    /// Goes to no match that is still to be found.
    fn stay(&mut self);

    /// Whether the person is selecting in the text.
    fn drags_text(&self) -> bool;

    /// The person is at the bar, and no longer rests on a place in the text.
    fn leave_text(&mut self);
}

/// What the pointer rests on in the bar, and the card that says it.
struct Tip {
    card: Rc<Node>,
    place: Rect,
    /// Whether the pointer has left the widget since, perhaps for the card.
    left: bool,
}

/// The find bar.
pub(in crate::controls) struct FindBar {
    /// What stands over the text now.
    pub(in crate::controls) shows: Option<Shows>,
    /// The part that has the keyboard, when the text does not.
    pub(in crate::controls) at: Option<Part>,
    words: Field,
    pub(super) with: Field,
    pub(super) line: Field,
    /// How many lines the text has, where it has the part that goes to one.
    pub(super) lines: usize,
    pub(in crate::controls) query: Query,
    /// The pattern of `query`.
    pattern: Option<Result<Pattern, Wrong>>,
    /// What the reader is to be told.
    said: Vec<Text>,
    /// Whether to say the count when the search is through.
    pub(super) says_count: bool,
    /// The time of the last event or tick.
    pub(in crate::controls) now: Duration,
    /// The part under the pointer, and the one it pressed.
    hovered: Option<Part>,
    pressed: Option<Part>,
    tip: Option<Tip>,
    placed: Placed,
}

impl FindBar {
    pub(in crate::controls) fn new(env: &Env) -> FindBar {
        FindBar {
            shows: None,
            at: None,
            words: Field::new(env),
            with: Field::new(env),
            line: Field::new(env),
            lines: 0,
            query: Query::default(),
            pattern: None,
            said: Vec::new(),
            says_count: false,
            now: Duration::ZERO,
            hovered: None,
            pressed: None,
            tip: None,
            placed: Placed::default(),
        }
    }

    /// Whether matches are marked in the text.
    pub(in crate::controls) fn finds(&self) -> bool {
        matches!(self.shows, Some(Shows::Find | Shows::Replace))
    }

    /// What is not right with the pattern.
    fn wrong(&self) -> Option<Wrong> {
        self.pattern.as_ref().and_then(|pattern| pattern.as_ref().err().copied())
    }

    pub(super) fn regex(&self) -> Option<&Regex> {
        Some(&self.pattern.as_ref()?.as_ref().ok()?.regex)
    }

    /// The pattern to look for, or none when nothing is typed or it is not
    /// right.
    pub(in crate::controls) fn pattern(&mut self) -> Option<Pattern> {
        if self.query.words.is_empty() {
            self.pattern = None;
            self.says_count = false;
            return None;
        }
        let pattern = self.pattern.get_or_insert_with(|| self.query.compile()).clone().ok();
        self.says_count &= pattern.is_some();
        pattern
    }

    /// When to ask for what the pool found, as it is looking.
    pub(in crate::controls) fn next_news(&self) -> Duration {
        self.now + POLL
    }

    /// Has the reader say `text`.
    pub(super) fn say(&mut self, text: Text) {
        self.said.push(text);
    }

    /// Has the reader say how many matches there are, when it is to.
    pub(in crate::controls) fn say_count(&mut self, tally: &Tally) {
        if std::mem::take(&mut self.says_count) {
            self.said.extend(self.count_text(tally));
            self.said.extend(self.left_out_text(tally));
        }
    }

    pub(in crate::controls) fn take_said(&mut self) -> Vec<Text> {
        std::mem::take(&mut self.said)
    }

    /// Which match is selected and how many there are, or none when nothing
    /// is looked for.
    fn count_text(&self, tally: &Tally) -> Option<Text> {
        self.regex()?;
        let many = tally.left_out.many;
        let (message, place) = match tally.place {
            _ if tally.count == 0 && tally.is_looking => ("dukui-find-looking", None),
            _ if tally.count == 0 => ("dukui-find-none", None),
            _ if tally.is_partial => ("dukui-find-so-far", None),
            Some(place) if many => ("dukui-find-place-of-more", Some(place)),
            Some(place) => ("dukui-find-place", Some(place)),
            None if many => ("dukui-find-more", None),
            None => ("dukui-find-count", None),
        };
        let mut text = Text::message(message);
        if tally.count > 0 {
            text = text.arg("count", tally.count as f64);
        }
        Some(match place {
            Some(place) => text.arg("place", (place + 1) as f64),
            None => text,
        })
    }

    /// That long matches are left out, when one may be.
    fn left_out_text(&self, tally: &Tally) -> Option<Text> {
        (self.finds() && tally.left_out.long).then(|| Text::message("dukui-find-missed"))
    }

    /// Rests the pointer on the part at `place`, of which `says` is all there
    /// is to say.
    fn rest_on(&mut self, place: Rect, says: Text) {
        let card = IntoElement::<()>::into_element(text(says)).node;
        self.tip = Some(Tip { card, place, left: false });
    }

    /// The card of the part that the pointer rests on, and its place; one that
    /// the pointer has left is given only while it may be `on_card`.
    pub(in crate::controls) fn resting_card(&self, on_card: bool) -> Option<(Rc<Node>, Rect)> {
        let tip = self.tip.as_ref().filter(|tip| on_card || !tip.left)?;
        Some((Rc::clone(&tip.card), tip.place))
    }
}
