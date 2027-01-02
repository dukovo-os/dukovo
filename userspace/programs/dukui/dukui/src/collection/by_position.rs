// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `paged_list` and `paged_table`: views of the rows of a `Paged`, which are
//! read from elsewhere by their position.
//!
//! A row's key is its position, and its place in the list is counted from
//! the first position there is, so nothing here costs more for ten million
//! rows than for a hundred: no row is looked at that is not near the view,
//! what the person chose is ranges, and the rows are all as tall as the
//! tallest of those near the view.

use std::any::Any;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use super::arranging::Look;
use super::busy::word_button;
use super::entries::Entry;
use super::list::Parts;
use super::moves::Step;
use super::paged::{Held, Need, PAGE, Paged, Ranges, Reading, TRIES, page_of};
use super::source::{Folds, Gesture, ListSource, Selects, Snapshot};
use super::state::RowLook;
use super::steady::Pictures;
use super::table::{Shared, TableColumn, columns_of, element_of, row_of};
use crate::command::Route;
use crate::controls::text;
use crate::element::{Act, Element, IntoElement, MadeAt, Node};
use crate::key::ElementKey;
use crate::layout::{Edge, Inset, ScrollOptions, Space};
use crate::{Component, Text, row};

/// How long a need waits for its answer before the list asks again. It waits
/// twice as long each time, [`WAITS`] times: a source that is slow gets no
/// more to do for that, and one that never answers next to nothing.
const AGAIN: Duration = Duration::from_secs(10);

/// How often the wait for an answer doubles.
const WAITS: u32 = 5;

/// How long the thumb of the scroll bar rests before what it is at is read.
const RESTS: Duration = Duration::from_millis(100);

type RowFn<T, R> = Rc<dyn Fn(&T, &R) -> Element<<T as Component>::Command>>;
type MakeOf<T, A> = Rc<dyn Fn(A) -> <T as Component>::Command>;

/// A list of the rows of a [`Paged`], made by [`paged_list`].
pub struct PagedList<T: Component, R> {
    source: ByPosition<T, R>,
    scrolling: ScrollOptions,
    look: Look,
    made: MadeAt,
}

/// A table of the rows of a [`Paged`], made by [`paged_table`].
pub struct PagedTable<T: Component, R> {
    list: PagedList<T, R>,
    shared: Rc<Shared>,
}

/// Shows the rows of `rows`, each described by `row`, a method of the component whose view shows
/// the list. Only those near the view are kept, so a log of ten million lines costs what a short
/// list does.
///
/// `.on_need` sends the rows the list needs, which the app reads and gives to [`Paged::take`]. Until
/// then a placeholder stands for each. The rows are all of one height.
///
/// A row is known by its position: that is what [`Ranges`] holds of those chosen, what
/// `.on_activate` is given, and what `cx.reveal(name, position)` goes to, as a `u64`. For the row
/// nearest to a time, ask where the rows are read from for its position.
#[track_caller]
pub fn paged_list<T, R, E>(rows: &Paged<R>, row: impl Fn(&T, &R) -> E + 'static) -> PagedList<T, R>
where
    T: Component,
    R: 'static,
    E: IntoElement<T::Command>,
{
    PagedList {
        source: ByPosition {
            rows: rows.clone(),
            row: Rc::new(move |component, item| row(component, item).into_element()),
            selection: None,
            single: false,
            on_activate: None,
            on_need: None,
            last_first: false,
            empty: None,
            of_cells: false,
        },
        scrolling: ScrollOptions::default(),
        look: Look::default(),
        made: MadeAt::here(),
    }
}

/// Shows the rows of `rows` as a table laid out in `columns`, as [`paged_list`] does as a list.
#[track_caller]
pub fn paged_table<T, R>(
    rows: &Paged<R>,
    columns: impl IntoIterator<Item = TableColumn<T, R>>,
) -> PagedTable<T, R>
where
    T: Component,
    R: 'static,
{
    let (shared, cells) = columns_of(columns);
    let mut list = paged_list(rows, row_of(&shared, &cells));
    list.source.of_cells = true;
    PagedTable { list, shared }
}

macro_rules! paged_options {
    ($builder:ident, $($part:ident).+) => {
        impl<T: Component, R: 'static> $builder<T, R> {
            /// Sends the rows the view needs that are not kept: those in view, and then those a
            /// screen past it on each side. A row that the thumb of the scroll bar flies over is
            /// not asked for. The app reads them and gives them to [`Paged::take`], or says so with
            /// [`Paged::fail`]; where no answer comes, the view asks again.
            #[must_use]
            pub fn on_need(mut self, make: impl Fn(Need) -> T::Command + 'static) -> Self {
                self.$($part).+.on_need = Some(Rc::new(make));
                self
            }

            /// The positions chosen, which the app holds, and the command with those that the
            /// person chose in their place.
            #[must_use]
            pub fn selection(
                mut self,
                chosen: &Ranges,
                make: impl Fn(Ranges) -> T::Command + 'static,
            ) -> Self {
                self.$($part).+.selection = Some((chosen.clone(), Rc::new(make)));
                self
            }

            /// One row at a time is chosen.
            #[must_use]
            pub fn single(mut self) -> Self {
                self.$($part).+.single = true;
                self
            }

            /// The command that Enter or a double click on the row at a position sends.
            #[must_use]
            pub fn on_activate(mut self, make: impl Fn(u64) -> T::Command + 'static) -> Self {
                self.$($part).+.on_activate = Some(Rc::new(make));
                self
            }

            /// Shows the row at the last position first, as a log with the newest line on top does.
            #[must_use]
            pub fn last_first(mut self) -> Self {
                self.$($part).+.last_first = true;
                self
            }

            /// Shows `content` where there are no rows.
            #[must_use]
            pub fn empty(mut self, content: impl IntoElement<T::Command>) -> Self {
                self.$($part).+.empty = Some(content.into_element().node);
                self
            }
        }
    };
}

paged_options!(PagedList, source);
paged_options!(PagedTable, list.source);

impl<T: Component, R: 'static> PagedList<T, R> {
    /// Keeps the list at its end as rows come, as long as the person is there, or with `Edge::Top`
    /// at its first row.
    #[must_use]
    pub fn anchor(mut self, edge: Edge) -> Self {
        self.scrolling.anchor = Some(edge);
        self
    }

    /// Says what came at the end the list is kept at, as a list's `.tells_new`.
    #[must_use]
    pub fn tells_new(mut self, words: impl Fn(usize) -> Text + 'static) -> Self {
        self.scrolling.anchor.get_or_insert(Edge::Bottom);
        self.scrolling.tells_new = Some(Rc::new(words));
        self
    }

    /// Lets rows be wider than the view, which then scrolls sideways too, as a list's `.wide` does:
    /// the lines of a log. The view is as wide as the widest row that came near it so far.
    #[must_use]
    pub fn wide(mut self) -> Self {
        self.look.wide = true;
        self
    }

    fn into_parts(self) -> Parts {
        Parts {
            source: Rc::new(self.source),
            scrolling: self.scrolling,
            look: self.look,
            drag: super::drag::Dragger::default(),
            made: self.made,
        }
    }
}

impl<T: Component, R: 'static> PagedTable<T, R> {
    /// Keeps the table at its end as rows come, as a [`PagedList`]'s `.anchor` does.
    #[must_use]
    pub fn anchor(mut self, edge: Edge) -> Self {
        self.list = self.list.anchor(edge);
        self
    }

    /// Keeps every column as wide as it asks to be and scrolls sideways, as a table's `.wide` does.
    #[must_use]
    pub fn wide(mut self) -> Self {
        self.list = self.list.wide();
        self
    }

    /// Says what came at the end the table is kept at, as a list's `.tells_new`.
    #[must_use]
    pub fn tells_new(mut self, words: impl Fn(usize) -> Text + 'static) -> Self {
        self.list = self.list.tells_new(words);
        self
    }
}

impl<T: Component, R: 'static> IntoElement<T::Command> for PagedList<T, R> {
    fn into_element(self) -> Element<T::Command> {
        self.into_parts().element()
    }
}

impl<T: Component, R: 'static> IntoElement<T::Command> for PagedTable<T, R> {
    fn into_element(self) -> Element<T::Command> {
        element_of(self.list.into_parts(), self.shared)
    }
}

/// When a page was asked for last, by which question and after how many
/// failures.
struct Asked {
    question: u64,
    tries: u32,
    at: Duration,
    /// The position after the last that was asked for.
    end: u64,
    /// How often it was asked for before without an answer.
    waited: u32,
}

impl Asked {
    /// When it is asked for again without an answer.
    fn again(&self) -> Duration {
        self.at + AGAIN * (1 << self.waited.min(WAITS))
    }
}

/// What a list by position has asked for, which its widget keeps.
#[derive(Default)]
pub(crate) struct Needs {
    /// The pages asked for, by their first positions.
    asked: HashMap<u64, Asked>,
    /// How many needs were sent.
    sent: u64,
    /// When the view is looked at next for what it needs: at once where
    /// this is zero.
    look: Option<Duration>,
    /// What the view showed when that was set: the items, and which of them.
    shown: Option<(Rc<dyn Any>, Range<usize>)>,
}

impl Needs {
    /// Has the view looked at where it shows other rows than before, or
    /// other rows are here: those `shown` of the items `held`.
    pub(super) fn shows(&mut self, held: &Rc<dyn Any>, shown: Range<usize>) {
        let before = self.shown.as_ref();
        if before.is_some_and(|(rows, at)| *at == shown && Rc::ptr_eq(rows, held)) {
            return;
        }
        self.shown = Some((Rc::clone(held), shown));
        self.look = Some(Duration::ZERO);
    }

    pub(super) fn due(&self) -> Option<Duration> {
        self.look
    }

    /// Whether what the view needs is asked for at `now`: not before the
    /// thumb rests, where it is `held`.
    pub(super) fn looks(&mut self, now: Duration, held: bool) -> bool {
        match self.look {
            Some(Duration::ZERO) if held => {
                self.look = Some(now + RESTS);
                false
            }
            Some(at) if at <= now => {
                self.look = None;
                true
            }
            _ => false,
        }
    }
}

/// The source of the rows of a `Paged`.
struct ByPosition<T: Component, R> {
    rows: Paged<R>,
    row: RowFn<T, R>,
    selection: Option<(Ranges, MakeOf<T, Ranges>)>,
    single: bool,
    on_activate: Option<MakeOf<T, u64>>,
    on_need: Option<MakeOf<T, Need>>,
    last_first: bool,
    empty: Option<Rc<Node>>,
    /// Whether the rows are a table's, whose cells keep the room at their
    /// sides and not the row.
    of_cells: bool,
}

impl<T: Component, R: 'static> ByPosition<T, R> {
    fn held(snapshot: &Snapshot) -> Option<&Held<R>> {
        snapshot.held.downcast_ref()
    }

    /// The positions the list has a row for: one more than there are while
    /// the end is not known, for what comes next.
    fn shown_of(held: &Held<R>) -> Range<u64> {
        held.all.start..held.all.end.saturating_add(u64::from(!held.whole))
    }

    /// The position of the row `index`.
    fn at(&self, held: &Held<R>, index: usize) -> u64 {
        let all = Self::shown_of(held);
        if self.last_first {
            all.end.saturating_sub(index as u64 + 1)
        } else {
            all.start + index as u64
        }
    }

    /// The row of the position `at`.
    fn index(&self, held: &Held<R>, at: u64) -> Option<usize> {
        let all = Self::shown_of(held);
        if !all.contains(&at) {
            return None;
        }
        let index = if self.last_first { all.end - 1 - at } else { at - all.start };
        usize::try_from(index).ok()
    }

    /// The positions of the rows `rows`.
    fn positions(&self, held: &Held<R>, rows: &Range<usize>) -> Range<u64> {
        if rows.is_empty() {
            return 0..0;
        }
        let (one, other) = (self.at(held, rows.start), self.at(held, rows.end - 1));
        one.min(other)..one.max(other) + 1
    }

    fn act(command: T::Command) -> Act {
        Act::new(Rc::new(command), Route::Own)
    }

    /// The row where one could not be read, with a button that asks for its
    /// page again.
    fn unread(&self, held: &Held<R>, at: u64) -> Element<T::Command> {
        // Each row is as tall as every other, so its words have one line.
        let words = text(Text::message("dukui-list-row-unread")).muted().max_lines(1);
        let line = match &self.on_need {
            Some(make) => {
                let page = page_of(at);
                let need = held.need(0, page.start.max(held.all.start)..page.end, at..at + 1);
                let act = Self::act(make(need));
                let again = word_button(Text::message("dukui-list-row-try-again"), act);
                let again = again.shrink_priority(1);
                row![words, again].spacing(Space::Related).into_element()
            }
            None => words.into_element(),
        };
        if self.of_cells { line.padding(Inset::default().horizontal(Space::Related)) } else { line }
    }
}

impl<T: Component, R: 'static> ListSource for ByPosition<T, R> {
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn read(
        &self,
        _owner: &dyn Any,
        last: Option<&Snapshot>,
        _hold: Option<&Pictures>,
    ) -> Option<Snapshot> {
        let held = self.rows.held();
        let before = last.and_then(Self::held);
        let same = before.is_some_and(|before| std::ptr::eq(before, Rc::as_ptr(held)));
        let all = Self::shown_of(held);
        Some(Snapshot {
            held: Rc::clone(held) as Rc<dyn Any>,
            len: usize::try_from(all.end - all.start).unwrap_or(usize::MAX),
            sections: None,
            changed: !same,
            changes: None,
            waits: false,
        })
    }

    fn describe(&self, owner: &dyn Any, snapshot: &Snapshot, entry: Entry) -> Option<Rc<Node>> {
        let (owner, held) = (owner.downcast_ref::<T>()?, Self::held(snapshot)?);
        let Entry::Item(index) = entry else { return None };
        let at = self.at(held, index);
        let row = match held.reading(at) {
            Reading::Here(row) => (self.row)(owner, row),
            Reading::Coming => text(Text::message("dukui-loading")).placeholder_while(true),
            Reading::Failed => self.unread(held, at),
        };
        Some(row.node)
    }

    fn row_name(&self, _owner: &dyn Any, snapshot: &Snapshot, index: usize) -> Option<Text> {
        self.stands_in(snapshot, index).then(|| {
            let held = Self::held(snapshot);
            let failed = held
                .is_some_and(|held| matches!(held.reading(self.at(held, index)), Reading::Failed));
            Text::message(if failed { "dukui-list-row-unread" } else { "dukui-loading" })
        })
    }

    fn names_rows(&self) -> bool {
        false
    }

    fn key(&self, snapshot: &Snapshot, index: usize) -> ElementKey {
        ElementKey::new(Self::held(snapshot).map_or(0, |held| self.at(held, index)))
    }

    fn position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        self.index(Self::held(snapshot)?, *key.downcast::<u64>()?)
    }

    /// Of a row that fell away it is the nearest that is left: one who reads
    /// the first lines of a log as they go is then at the first there are.
    fn position_since(&self, snapshot: &Snapshot, key: &ElementKey, _was: usize) -> Option<usize> {
        let (held, at) = (Self::held(snapshot)?, *key.downcast::<u64>()?);
        let all = Self::shown_of(held);
        let last = all.end.checked_sub(1).filter(|last| *last >= all.start)?;
        self.index(held, at.clamp(all.start, last))
    }

    /// Where no row was known yet, the first that are read are no news.
    fn goes_on(&self, last: &Snapshot, now: &Snapshot) -> bool {
        Self::held(last)
            .zip(Self::held(now))
            .is_some_and(|(last, now)| last.question() == now.question() && !last.all.is_empty())
    }

    fn section_key(&self, _snapshot: &Snapshot, _section: usize) -> Option<ElementKey> {
        None
    }

    fn selects(&self) -> Selects {
        match (&self.selection, self.single) {
            (None, _) => Selects::Nothing,
            (Some(_), true) => Selects::One,
            (Some(_), false) => Selects::Many,
        }
    }

    fn selected(&self, snapshot: &Snapshot, index: usize) -> bool {
        let chosen = self.selection.as_ref().zip(Self::held(snapshot));
        chosen.is_some_and(|((chosen, _), held)| chosen.contains(self.at(held, index)))
    }

    /// The first two at most: what a list by position has of what it asks
    /// for all of them, which are moves and drags, it does not offer.
    fn selected_indices(&self, snapshot: &Snapshot) -> Vec<usize> {
        let Some(((chosen, _), held)) = self.selection.as_ref().zip(Self::held(snapshot)) else {
            return Vec::new();
        };
        let positions = chosen.ranges().iter().flat_map(Range::clone).take(2);
        let mut indices: Vec<usize> = positions.filter_map(|at| self.index(held, at)).collect();
        indices.sort_unstable();
        indices
    }

    fn anchor(&self, snapshot: &Snapshot) -> Option<usize> {
        let (chosen, _) = self.selection.as_ref()?;
        self.index(Self::held(snapshot)?, chosen.anchor()?)
    }

    fn selection_start(&self) -> Option<ElementKey> {
        let (chosen, _) = self.selection.as_ref()?;
        let first = chosen.ranges().first().map(|range| range.start);
        chosen.anchor().or(first).map(ElementKey::new)
    }

    fn select(&self, snapshot: &Snapshot, gesture: Gesture) -> Option<Act> {
        let (chosen, make) = self.selection.as_ref()?;
        let held = Self::held(snapshot)?;
        let next = match gesture {
            Gesture::Only(index) => Ranges::one(self.at(held, index)),
            Gesture::Extend(index) if self.single => Ranges::one(self.at(held, index)),
            Gesture::Toggle(index) => {
                let at = self.at(held, index);
                match (self.single, chosen.contains(at)) {
                    (true, true) => Ranges::new(),
                    (true, false) => Ranges::one(at),
                    (false, _) => chosen.toggled(at).from(Some(at)),
                }
            }
            Gesture::Extend(index) => {
                let at = self.at(held, index);
                let from = chosen.anchor().unwrap_or(at);
                Ranges::all(from.min(at)..from.max(at) + 1).from(Some(from))
            }
            Gesture::All | Gesture::Others if self.single => return None,
            Gesture::All => Ranges::all(held.all.clone()).from(chosen.anchor()),
            Gesture::Others => chosen.others(held.all.clone()).from(chosen.anchor()),
            Gesture::Nothing => Ranges::new(),
            Gesture::Collapse { folder, .. } => Ranges::one(self.at(held, folder)),
        };
        (next != *chosen).then(|| Self::act(make(next)))
    }

    fn pruned(&self, snapshot: &Snapshot) -> Option<Act> {
        let (chosen, make) = self.selection.as_ref()?;
        let held = Self::held(snapshot)?;
        // While the end is not known, what was chosen may lie past what is.
        let end = if held.whole { held.all.end } else { u64::MAX };
        let left = chosen.within(&(held.all.start..end));
        (snapshot.changed && left != *chosen).then(|| Self::act(make(left)))
    }

    fn activate(&self, snapshot: &Snapshot, index: usize) -> Option<Act> {
        let make = self.on_activate.as_ref()?;
        if self.stands_in(snapshot, index) {
            return None;
        }
        Some(Self::act(make(self.at(Self::held(snapshot)?, index))))
    }

    fn activations(&self, _: &dyn Any, _: &Snapshot, _: &[Entry]) -> Vec<(usize, Act)> {
        Vec::new()
    }

    fn look(&self, _owner: &dyn Any, _snapshot: &Snapshot, _item: usize) -> Option<RowLook> {
        None
    }

    fn reorders(&self) -> Option<bool> {
        None
    }

    fn reorder(&self, _snapshot: &Snapshot, _moved: &[usize], _step: Step) -> Option<Act> {
        None
    }

    fn visible(&self, _: &Snapshot, _: Range<usize>, _: Range<usize>) -> Option<Act> {
        None
    }

    fn near_end(&self) -> Option<Act> {
        None
    }

    fn folds(&self) -> Folds {
        Folds::Never
    }

    fn folded(&self, _snapshot: &Snapshot, _folded: &[usize]) -> Option<Act> {
        None
    }

    fn empty(&self) -> Option<Rc<Node>> {
        self.empty.clone()
    }

    fn even(&self) -> bool {
        true
    }

    fn stands_in(&self, snapshot: &Snapshot, index: usize) -> bool {
        let held = Self::held(snapshot);
        held.is_none_or(|held| !matches!(held.reading(self.at(held, index)), Reading::Here(_)))
    }

    fn needs(
        &self,
        snapshot: &Snapshot,
        shown: Range<usize>,
        ahead: Range<usize>,
        needs: &mut Needs,
        now: Duration,
    ) -> Vec<Act> {
        let (Some(make), Some(held)) = (&self.on_need, Self::held(snapshot)) else {
            return Vec::new();
        };
        let (shown, ahead) = (self.positions(held, &shown), self.positions(held, &ahead));
        let question = held.question();
        // What came is forgotten, as it may be dropped and needed again.
        let seen = [&shown, &ahead];
        let is_seen = |page: &Range<u64>| {
            seen.iter().any(|part| page.start < part.end && part.start < page.end)
        };
        needs.asked.retain(|page, asked| {
            let page = page_of(*page);
            let waits = is_seen(&page) || asked.again() > now;
            waits && asked.question == question && held.lacking(page).is_some()
        });
        let mut wanted: Vec<Range<u64>> = Vec::new();
        for part in [&shown, &ahead] {
            let mut page = page_of(part.start);
            let before = wanted.len();
            while page.start < part.end {
                let tries = held.tries(page.start);
                let failed = tries >= TRIES;
                let lacking = held.lacking(page.clone()).filter(|lacking| {
                    // A page that rows were added to since is asked for again.
                    let asked = needs.asked.get(&page.start);
                    !failed
                        && asked.is_none_or(|asked| {
                            asked.tries != tries || asked.end < lacking.end || asked.again() <= now
                        })
                });
                if let Some(lacking) = lacking {
                    let end = lacking.end;
                    let last = needs.asked.get(&page.start);
                    let last = last.filter(|asked| asked.tries == tries && asked.end >= end);
                    let waited = last.map_or(0, |asked| asked.waited.saturating_add(1));
                    let asked = Asked { question, tries, at: now, end, waited };
                    needs.asked.insert(page.start, asked);
                    match wanted[before..].last_mut() {
                        Some(last) if last.end == lacking.start => last.end = end,
                        _ => wanted.push(lacking),
                    }
                }
                page = page.end..page.end.saturating_add(PAGE);
            }
        }
        // Where an answer never comes, the view is looked at again.
        let waiting = needs.asked.iter().filter(|(page, _)| is_seen(&page_of(**page)));
        needs.look = waiting.map(|(_, asked)| asked.again()).min();
        let mut send = |range: Range<u64>| {
            needs.sent += 1;
            Self::act(make(held.need(needs.sent, range, shown.clone())))
        };
        wanted.into_iter().map(&mut send).collect()
    }
}
