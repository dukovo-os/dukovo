// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A [`ScrollMark`]: one place beside a list's scroll bar where something
//! lies in the content (section 11.6).

use std::fmt;
use std::hash::Hash;
use std::rc::Rc;

use crate::Text;
use crate::command::{Commands, Route};
use crate::element::Act;
use crate::key::ElementKey;

/// Says what a mark marks, which sets how it looks and how the screen reader counts it.
#[derive(Clone, Debug, PartialEq)]
pub enum MarkKind {
    /// A match of a search.
    Match,
    /// An error.
    Error,
    /// A warning.
    Warning,
    /// A changed line or item.
    Change,
    /// A place with a name of its own, which shows beside the thumb while
    /// the person drags it: a month of photos, a chapter.
    Label(Text),
}

impl MarkKind {
    /// How much a kind matters where marks too close to tell apart share
    /// one tick: the greater shows.
    pub(crate) fn rank(&self) -> u8 {
        match self {
            MarkKind::Label(_) => 0,
            MarkKind::Match => 1,
            MarkKind::Change => 2,
            MarkKind::Warning => 3,
            MarkKind::Error => 4,
        }
    }
}

/// Where a mark lies in the list's content.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MarkPlace {
    /// A fraction of the content's length, from 0 at its start to 1 at its
    /// end.
    Fraction(f64),
    /// The item with this key, which a mark of an item no longer in the
    /// list loses.
    Key(ElementKey),
    /// The item at this position, from 0.
    Line(usize),
}

/// A mark beside a list's scroll bar: where something lies in the content,
/// what it is, and the command a click on it sends after scrolling to it.
/// `C` is the component's command type.
///
/// ```ignore
/// fn scroll_marks(&self) -> Vec<ScrollMark<LogCommand>> {
///     self.errors.iter().map(|line| ScrollMark::at_line(*line, MarkKind::Error)).collect()
/// }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollMark<C> {
    pub(crate) place: MarkPlace,
    pub(crate) kind: MarkKind,
    pub(crate) command: Option<C>,
}

impl<C> ScrollMark<C> {
    fn new(place: MarkPlace, kind: MarkKind) -> ScrollMark<C> {
        ScrollMark { place, kind, command: None }
    }

    /// A mark at `fraction` of the content's length, from 0 at its start
    /// to 1 at its end; a fraction outside that is held to the nearest
    /// end, and one that is not a number is no mark.
    #[must_use]
    pub fn at_fraction(fraction: f64, kind: MarkKind) -> ScrollMark<C> {
        ScrollMark::new(MarkPlace::Fraction(fraction), kind)
    }

    /// A mark at the item whose key is `key`: DukUI places it where the
    /// item is, wherever its row has moved to, and a key that is no
    /// longer among the items has no mark.
    #[must_use]
    pub fn at_key<K: Hash + Eq + fmt::Debug + 'static>(key: K, kind: MarkKind) -> ScrollMark<C> {
        ScrollMark::new(MarkPlace::Key(ElementKey::new(key)), kind)
    }

    /// A mark at the item at position `line`, counted from 0: a line of a
    /// log or a row of a file, in a list of them. A position past the last
    /// item has no mark.
    #[must_use]
    pub fn at_line(line: usize, kind: MarkKind) -> ScrollMark<C> {
        ScrollMark::new(MarkPlace::Line(line), kind)
    }

    /// The command a click on the mark sends, after the list scrolls to
    /// it: select the match, open the problem.
    #[must_use]
    pub fn command(mut self, command: C) -> ScrollMark<C> {
        self.command = Some(command);
        self
    }
}

/// A mark as the window tree holds it, with its command made ready to
/// send.
#[derive(Clone)]
pub(crate) struct Mark {
    pub(crate) place: MarkPlace,
    pub(crate) kind: MarkKind,
    pub(crate) act: Option<Act>,
}

impl<C: Commands> ScrollMark<C> {
    /// The mark without the command's type.
    pub(crate) fn erase(self) -> Mark {
        let act = self.command.map(|command| Act::new(Rc::new(command), Route::Own));
        Mark { place: self.place, kind: self.kind, act }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_greater_rank_is_the_kind_a_shared_tick_shows() {
        let kinds = [
            MarkKind::Label(Text::verbatim("March")),
            MarkKind::Match,
            MarkKind::Change,
            MarkKind::Warning,
            MarkKind::Error,
        ];
        let ranks: Vec<u8> = kinds.iter().map(MarkKind::rank).collect();
        assert_eq!(ranks, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_key_place_is_the_key_whatever_its_type() {
        let mark = ScrollMark::<()>::at_key(7_u32, MarkKind::Match);
        assert_eq!(mark.place, MarkPlace::Key(ElementKey::new(7_u32)));
        assert_ne!(mark.place, MarkPlace::Key(ElementKey::new(7_u64)));
    }
}
