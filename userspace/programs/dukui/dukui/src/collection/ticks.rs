// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tick boxes at the start of the rows of a list, a table or a tree
//! (`.ticks(state_of, make)`), which mark what an act is to take without
//! choosing it.
//!
//! A row, a section's header and a tree's folder show off, partly or on.
//! The list keeps no ticks: it asks the app for the state of each item it
//! shows, and sends one command with the keys and the state they are to
//! have. A header stands for its section's items and a folder for the
//! leaves under it, so each shows partly where they differ.
//!
//! What the person does is kept as a request ([`TickAsk`]) until the host
//! fills the list, where the component is at hand to say what a header or a
//! folder holds. A box that does not answer is looked for there
//! (`host/lists.rs`, `WindowHost::fill_list`); the rows leave its room
//! in `row.rs`, and the box itself is painted by `checks.rs`.
//!
//! Only the box that was pressed stands for what is in it. A drag or a range
//! goes over the boxes of open folders and sections, whose rows it meets one
//! by one, or it would tick rows past its end.

use std::any::Any;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use crate::widget::{EventCx, Handled, PointerEvent, PointerPhase};
use crate::{Keys, Text};

use super::entries::Entry;
use super::source::{ListSource, Snapshot};
use super::widget::{EntryKey, ListWidget};

/// Whether what a box stands for is ticked: the row of a list, a table or a
/// tree with `.ticks(..)`, or a part of a [`diff_editor`](crate::diff_editor).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TickState {
    /// None of it is.
    #[default]
    Off,
    /// Some of it is.
    Partly,
    /// All of it is.
    On,
}

impl TickState {
    /// The state of all of `states`, off where there is none. It asks for no
    /// more of them once two differ.
    pub(super) fn of(states: impl IntoIterator<Item = TickState>) -> TickState {
        let mut states = states.into_iter();
        let first = states.next().unwrap_or_default();
        let mixed = first == TickState::Partly || states.any(|state| state != first);
        if mixed { TickState::Partly } else { first }
    }
}

impl From<bool> for TickState {
    fn from(on: bool) -> TickState {
        if on { TickState::On } else { TickState::Off }
    }
}

/// Says the state of what a key names.
type StateOf<T, K> = Rc<dyn Fn(&T, &K) -> TickState>;

/// The app's two functions of `.ticks(..)`.
pub(super) struct Ticks<T, C, K> {
    pub(super) state_of: StateOf<T, K>,
    pub(super) make: Rc<dyn Fn(Keys<K>, bool) -> C>,
}

impl<T, C, K> Clone for Ticks<T, C, K> {
    fn clone(&self) -> Self {
        Ticks { state_of: Rc::clone(&self.state_of), make: Rc::clone(&self.make) }
    }
}

impl<T: 'static, C, K> Ticks<T, C, K> {
    pub(super) fn new(
        state_of: impl Fn(&T, &K) -> TickState + 'static,
        make: impl Fn(Keys<K>, bool) -> C + 'static,
    ) -> Self {
        Ticks { state_of: Rc::new(state_of), make: Rc::new(make) }
    }

    pub(super) fn state(&self, owner: &dyn Any, key: &K) -> Option<TickState> {
        Some((self.state_of)(owner.downcast_ref::<T>()?, key))
    }

    /// The command that gives `keys` the state `on`, or with none turns them
    /// on unless all are; none without a key.
    pub(super) fn command(&self, owner: &dyn Any, keys: Vec<K>, on: Option<bool>) -> Option<C>
    where
        K: Clone,
    {
        if keys.is_empty() {
            return None;
        }
        let on = on.unwrap_or_else(|| {
            keys.iter().any(|key| self.state(owner, key) != Some(TickState::On))
        });
        Some((self.make)(keys.into(), on))
    }
}

/// What of a run of rows a request is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    /// The row whose box was pressed, and all under it where it is a folder.
    Row,
    /// The section whose header's box was pressed.
    Section,
    /// Rows a drag or a range goes over, each for itself.
    Each,
}

impl Takes {
    /// What a press on the box of `entry` is about.
    fn pressed(entry: Entry) -> Takes {
        match entry {
            Entry::Item(_) => Takes::Row,
            Entry::Header(_) => Takes::Section,
        }
    }
}

/// What the person asked of the boxes of some rows.
pub(super) struct TickAsk {
    /// The first and the last row of each run, by key, as items may be read
    /// again before the host answers.
    runs: Vec<(EntryKey, EntryKey, Takes)>,
    /// The state they are to have, or none for on unless all are.
    on: Option<bool>,
}

/// A run of items a request is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TickRun {
    pub(crate) items: Range<usize>,
    pub(crate) takes: Takes,
}

/// The rows of `runs` whose boxes answer, in order: not a busy one's, nor an
/// open folder's that a drag or a range goes over. A header takes its
/// section's busy rows along, or its box would never come to be on.
pub(super) fn answering(
    source: &dyn ListSource,
    owner: &dyn Any,
    snapshot: &Snapshot,
    runs: &[TickRun],
) -> Vec<usize> {
    let open =
        |row: usize| source.tree().is_some_and(|tree| tree.first_child(snapshot, row).is_some());
    let mut answering = Vec::new();
    for run in runs {
        if run.takes == Takes::Section {
            answering.extend(run.items.clone());
            continue;
        }
        let rows: Vec<usize> =
            run.items.clone().filter(|row| run.takes == Takes::Row || !open(*row)).collect();
        let busy = source.busy(owner, snapshot, &rows);
        answering.extend(rows.into_iter().filter(|row| !busy.contains(row)));
    }
    // A range and the row at its end may both name a row.
    answering.sort_unstable();
    answering.dedup();
    answering
}

/// What the app says of a list's boxes, which the host reads and the widget
/// shows.
#[derive(Default)]
pub(crate) struct Ticked {
    /// The states of the rows described, and of some that were before.
    pub(crate) states: HashMap<Entry, TickState>,
    /// Why it takes no ticks, where it does not.
    pub(crate) refusal: Option<Text>,
}

/// A press on a box, which a drag over other boxes goes on with.
#[derive(Clone)]
pub(super) struct TickDrag {
    on: bool,
    /// The row whose box was reached last.
    last: EntryKey,
}

impl ListWidget {
    /// Whether the rows have tick boxes.
    pub(crate) fn has_ticks(&self) -> bool {
        self.source.ticks() && self.source.grid().is_none()
    }

    /// The state the box of `entry` shows.
    pub(super) fn tick_state(&self, entry: Entry) -> TickState {
        self.ticked.states.get(&entry).copied().unwrap_or_default()
    }

    /// What the app said of the boxes so far.
    pub(crate) fn ticked(&self) -> &Rc<Ticked> {
        &self.ticked
    }

    /// Takes what the app says of the boxes of the rows the host describes.
    pub(crate) fn set_ticked(&mut self, ticked: Rc<Ticked>) {
        self.ticked = ticked;
    }

    /// Why the app takes no ticks, where it does not.
    pub(crate) fn tick_refusal(&self) -> Option<&Text> {
        self.ticked.refusal.as_ref()
    }

    /// The items `entry` stands for: its own, or its section's.
    pub(crate) fn items_of_entry(&self, entry: Entry) -> Range<usize> {
        match entry {
            Entry::Item(row) => row..row + 1,
            Entry::Header(section) => self.entries.section_items(section),
        }
    }

    /// The items from `from` to `to`, whichever comes first, that a drag or
    /// a range goes over: a header at an end has its items only where the
    /// section is folded.
    fn items_between(&self, from: Entry, to: Entry) -> Range<usize> {
        let place = |entry: Entry| self.entries.index_of(entry);
        let (first, last) = if place(from) <= place(to) { (from, to) } else { (to, from) };
        let start = self.items_of_entry(first).start;
        let end = match last {
            Entry::Header(section) if !self.entries.folded(section) => {
                self.items_of_entry(last).start
            }
            _ => self.items_of_entry(last).end,
        };
        start..end.max(start)
    }

    /// Asks for the boxes of `runs`, each from a row to a row, or says why
    /// the app takes no ticks.
    fn ask_ticks(
        &mut self,
        cx: &mut EventCx<'_>,
        runs: impl IntoIterator<Item = (Entry, Entry, Takes)>,
        on: Option<bool>,
    ) {
        if let Some(refusal) = self.tick_refusal() {
            self.tick_said = Some(refusal.clone());
            return cx.relayout();
        }
        let keyed = |(from, to, takes)| Some((self.entry_key(from)?, self.entry_key(to)?, takes));
        let runs: Vec<_> = runs.into_iter().filter_map(keyed).collect();
        if !runs.is_empty() {
            self.tick_asks.push(TickAsk { runs, on });
            cx.relayout();
        }
    }

    /// Whether requests wait for the host.
    pub(super) fn ticks_asked(&self) -> bool {
        !self.tick_asks.is_empty()
    }

    /// The requests that wait, each with the state its items are to have,
    /// or none for on unless all are.
    pub(crate) fn take_tick_asks(&mut self) -> Vec<(Vec<TickRun>, Option<bool>)> {
        let asks = std::mem::take(&mut self.tick_asks);
        asks.into_iter()
            .map(|ask| {
                let runs = ask.runs.iter().filter_map(|(from, to, takes)| {
                    let (from, to) = (self.entry_of(from)?, self.entry_of(to)?);
                    let items = match takes {
                        Takes::Row | Takes::Section => self.items_of_entry(to),
                        Takes::Each => self.items_between(from, to),
                    };
                    Some(TickRun { items, takes: *takes })
                });
                (runs.collect(), ask.on)
            })
            .collect()
    }

    fn entry_of(&self, key: &EntryKey) -> Option<Entry> {
        let snapshot = self.snapshot.as_ref()?;
        match key {
            EntryKey::Item(key) => self.source.position(snapshot, key).map(Entry::Item),
            EntryKey::Header(key) => (0..self.entries.sections())
                .find(|at| self.source.section_key(snapshot, *at).as_ref() == Some(key))
                .map(Entry::Header),
        }
    }

    /// A press on the box of `entry`: it turns on, unless it is on. With
    /// Shift, the rows from the last one pressed get the same state.
    pub(super) fn press_tick(&mut self, cx: &mut EventCx<'_>, entry: Entry, extends: bool) {
        let on = self.tick_state(entry) != TickState::On;
        let from = self.tick_anchor.as_ref().filter(|_| extends).and_then(|key| self.entry_of(key));
        let range = from.map(|from| (from, entry, Takes::Each));
        let runs = range.into_iter().chain([(entry, entry, Takes::pressed(entry))]);
        self.ask_ticks(cx, runs, Some(on));
        let Some(key) = self.entry_key(entry) else { return };
        self.tick_anchor = Some(key.clone());
        // Where the app takes no ticks it says so once, not for each row.
        self.tick_drag = self.tick_refusal().is_none().then_some(TickDrag { on, last: key });
    }

    /// Goes on with a press on a box as the pointer moves: each row it
    /// comes to gets the state of the first, with those it passed over.
    pub(super) fn drag_ticks(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
    ) -> Option<Handled> {
        let drag = self.tick_drag.clone()?;
        match pointer.phase() {
            PointerPhase::Move | PointerPhase::Enter => {}
            PointerPhase::Leave => return Some(Handled::Yes),
            PointerPhase::Down | PointerPhase::Up => {
                self.tick_drag = None;
                return (pointer.phase() == PointerPhase::Up).then_some(Handled::Yes);
            }
            _ => {
                self.tick_drag = None;
                return None;
            }
        }
        if let Some((entry, _)) = self.under(pointer.position())
            && let Some(key) = self.entry_key(entry)
            && key != drag.last
        {
            // The last row may have gone meanwhile; the drag goes on from
            // where it is.
            let from = self.entry_of(&drag.last).unwrap_or(entry);
            self.ask_ticks(cx, [(from, entry, Takes::Each)], Some(drag.on));
            self.tick_drag = Some(TickDrag { on: drag.on, last: key });
        }
        Some(Handled::Yes)
    }

    /// Space: ticks the keyboard's row, or all chosen rows where it is one
    /// of them, on unless all are.
    pub(super) fn tick_by_key(&mut self, cx: &mut EventCx<'_>) -> Handled {
        let Some(entry) = self.keyboard_entry() else { return Handled::No };
        let chosen = self
            .snapshot
            .as_ref()
            .map_or_else(Vec::new, |snapshot| self.source.selected_indices(snapshot));
        let rows = match entry {
            Entry::Item(row) if chosen.binary_search(&row).is_ok() => {
                chosen.into_iter().map(Entry::Item).collect()
            }
            _ => vec![entry],
        };
        self.tick_anchor = self.entry_key(entry);
        self.ask_ticks(cx, rows.into_iter().map(|row| (row, row, Takes::pressed(row))), None);
        Handled::Yes
    }

    /// The reader's ask to tick the row or the header `entry`, which it
    /// reads, whatever is chosen.
    pub(super) fn tick_read(&mut self, cx: &mut EventCx<'_>, entry: Entry) -> Handled {
        self.cursor = Some(entry);
        self.tick_anchor = self.entry_key(entry);
        self.ask_ticks(cx, [(entry, entry, Takes::pressed(entry))], None);
        Handled::Yes
    }
}
