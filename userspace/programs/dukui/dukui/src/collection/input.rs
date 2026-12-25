// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a list does with the person's input: the wheel and the touchpad,
//! clicks, keys and the screen reader's actions (sections 13.1 and 16.1).
//!
//! Clicks and keys select as the platform's lists do: a click selects one
//! row, Ctrl-click toggles one, Shift-click extends from the anchor; the
//! arrows move and select, from the selection's anchor (else its first
//! item, else the first row) where no row has the keyboard, Shift+arrows
//! extend, Ctrl+arrows move without selecting;
//! Space toggles the keyboard's row in a list that selects many rows and
//! selects it alone in one that selects one row, Ctrl+Space toggles it in
//! either, and a list that selects nothing leaves Space to the window;
//! Ctrl+A selects every item. Enter and a
//! double-click activate. Alt+Up and Alt+Down move the selected rows when
//! the list reorders. Left and Right fold and unfold a section from its
//! header, and letters typed together find the item whose name starts
//! with them. A tree's list also expands and collapses with Left, Right
//! and `*` (`tree/input.rs`). F2 and a click on the text of a selected
//! row after a pause rename the row in a list that renames its rows
//! (`rename.rs`).

use std::ops::Range;
use std::time::Duration;

use dukui_platform::{Key, Modifiers, Named};

use crate::access::Action;
use crate::element::Act;
use crate::layout::{Snap, next_page};
use crate::standard::Standard;
use crate::widget::{
    Event, EventCx, Handled, KeyEvent, KeyPhase, PointerButton, PointerEvent, PointerPhase,
    ScrollDelta,
};

use super::entries::{Entries, Entry};
use super::find::Found;
use super::moves;
use super::source::{Folds, Gesture, Selects};
use super::widget::ListWidget;

/// The longest between two presses that make a double-click, in
/// microseconds, as pointer events are timed.
const DOUBLE_CLICK: u64 = 500_000;

impl ListWidget {
    pub(super) fn handle(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if self.index.zoom.out {
            return self.zoomed_event(cx, event);
        }
        // The keys the field of a row being renamed leaves are the
        // window's: the list's would move off the row, or find another
        // as the person types.
        if matches!(event, Event::Key(_)) && self.comes_from_field(cx.via_child()) {
            return Handled::No;
        }
        match event {
            Event::Scroll(scroll) => self.scrolled(cx, scroll),
            Event::Pointer(pointer) => self.pointed(cx, pointer),
            Event::Key(key) if key.phase() != KeyPhase::Up => self.keyed(cx, key),
            Event::Action(action) => self.acted(cx, action),
            Event::Standard(Standard::Rename) => self.rename_cursor(cx),
            Event::Standard(Standard::ZoomOut) => self.zoom_out(cx),
            Event::Key(_)
            | Event::Text(_)
            | Event::Commit(_)
            | Event::Compose(_)
            | Event::DeleteAround(..)
            | Event::Pasted(_)
            | Event::Standard(_)
            | Event::Popup(_)
            | Event::Pad(_)
            | Event::Focus(_) => Handled::No,
        }
    }

    /// Moves the rows as the wheel or the touchpad says. A touchpad's
    /// fingers stretch the rows past an end, and a flick coasts on when
    /// they lift; the render thread runs the coast.
    fn scrolled(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        if scroll.precise() != self.touchpad {
            self.touchpad = scroll.precise();
            cx.relayout();
        }
        let (snap, entries, page) = (self.scrolling.snap, &self.entries, cx.size().height);
        let from = self.offset;
        let snapped = |stop: f64| snapped(snap, entries, from, page, stop);
        let stretches = scroll.precise() && !cx.reduce_motion();
        let delta = scroll.delta().y;
        let moved =
            self.coasting.scrolled(self.offset, self.limit, delta, scroll, stretches, snapped);
        self.offset = moved.offset;
        if !moved.handled {
            // At its end, the wheel goes to the scroll around the list.
            return Handled::No;
        }
        cx.relayout();
        Handled::Yes
    }

    /// Selects, activates or folds what the primary button pressed.
    fn pointed(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if let Some(handled) =
            self.bar_pointer(cx, pointer).or_else(|| self.index_pointer(cx, pointer))
        {
            return handled;
        }
        if self.settle_pressed(cx, pointer) {
            return Handled::Yes;
        }
        if pointer.phase() == PointerPhase::Down
            && pointer.button() == Some(PointerButton::Secondary)
        {
            self.select_pointed_for_menu(cx, pointer);
            return Handled::No;
        }
        if pointer.phase() != PointerPhase::Down || pointer.button() != Some(PointerButton::Primary)
        {
            return Handled::No;
        }
        let nanos = pointer.time().saturating_mul(1_000);
        self.slow_click = None;
        if let Some(here) = self.coasting.stop(nanos) {
            // A touch stops a coast where it is, and does nothing more.
            self.offset = here;
            cx.relayout();
            return Handled::Yes;
        }
        let Some(entry) = self.entry_at(pointer.position().y) else { return Handled::No };
        self.cursor = Some(entry);
        cx.repaint();
        let row = match entry {
            Entry::Header(section) => {
                self.toggle_fold(cx, section);
                return Handled::Yes;
            }
            Entry::Item(row) => row,
        };
        self.cell = self.cell_at(pointer.position().x, cx.size().width, cx.direction());
        let index = self.item_at(row);
        if self.press_arrow(cx, pointer, index) == Handled::Yes {
            return Handled::Yes;
        }
        let Some(snapshot) = &self.snapshot else { return Handled::No };
        // The items may be read again before the next press or the lift,
        // so both know the item by its key.
        let key = self.source.item_key(snapshot, index);
        let double = self.last_press.as_ref().is_some_and(|(at, item)| {
            *item == key && pointer.time().saturating_sub(*at) <= DOUBLE_CLICK
        });
        self.last_press = (!double).then(|| (pointer.time(), key.clone()));
        if double {
            self.activate(cx, index);
            return Handled::Yes;
        }
        let gesture_on: fn(usize) -> Gesture = match pointer.modifiers() {
            Modifiers { shift: true, .. } => Gesture::Extend,
            Modifiers { control: true, .. } => Gesture::Toggle,
            _ => Gesture::Only,
        };
        let gesture = gesture_on(index);
        if self.waits_for_lift(gesture, index) {
            // The press may begin a drag of the whole selection, so the
            // selection changes only when the button lifts.
            self.narrows_to = Some((gesture_on, key));
            return Handled::Yes;
        }
        if matches!(gesture, Gesture::Only(_)) {
            let due = nanos.saturating_add(DOUBLE_CLICK.saturating_mul(1_000));
            self.slow_click(index, due, cx.via());
        }
        self.select(cx, gesture);
        Handled::Yes
    }

    /// Whether a press on the item `index` changes the selection only
    /// when the button lifts, as a drag of the selection may begin first:
    /// a plain press on one of several selected items, and, in a list
    /// whose rows drag, a Ctrl or Shift press on a selected one, since
    /// those keys ask a drag for a copy or a move (section 16.4).
    fn waits_for_lift(&self, gesture: Gesture, index: usize) -> bool {
        let Some(snapshot) = &self.snapshot else { return false };
        if !self.source.item_selected(snapshot, index) {
            return false;
        }
        match gesture {
            Gesture::Only(_) => self.source.selected_indices(snapshot).len() > 1,
            _ => self.source.drags(),
        }
    }

    /// Changes the selection as a press on the selection left it to, when
    /// the button lifts; a press that is canceled, as by a drag, leaves the
    /// selection. Returns whether `pointer` was that lift.
    fn settle_pressed(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> bool {
        if self.narrows_to.is_none() {
            return false;
        }
        match pointer.phase() {
            PointerPhase::Up => {
                if let Some((gesture_on, key)) = self.narrows_to.take()
                    && let Some(snapshot) = &self.snapshot
                    && let Some(index) = self.source.item_position(snapshot, &key)
                {
                    self.select(cx, gesture_on(index));
                }
                true
            }
            PointerPhase::Down | PointerPhase::Move | PointerPhase::Enter => false,
            _ => {
                self.narrows_to = None;
                false
            }
        }
    }

    /// A secondary press on a row that is not in the selection selects it
    /// alone, so the context menu that the press goes on to open acts on
    /// what the person pointed at (section 16.6 of the design). A row
    /// that is selected keeps the selection it is part of.
    fn select_pointed_for_menu(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) {
        let Some(Entry::Item(row)) = self.entry_at(pointer.position().y) else { return };
        let Some(snapshot) = &self.snapshot else { return };
        let index = self.item_at(row);
        self.cursor = Some(Entry::Item(row));
        cx.repaint();
        if !self.source.selected_indices(snapshot).contains(&index) {
            self.select(cx, Gesture::Only(index));
        }
    }

    /// Moves, selects, activates, reorders, folds or finds as `key` says.
    fn keyed(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        self.slow_click = None;
        if let Some(handled) = self.move_cell(cx, key) {
            return handled;
        }
        let page = (cx.size().height / self.entries.estimate().max(1.0)).floor().max(1.0) as usize;
        let step = match key.key() {
            Key::Named(Named::Up) => Some(Step::Back(1)),
            Key::Named(Named::Down) => Some(Step::On(1)),
            Key::Named(Named::PageUp) => Some(Step::Back(page)),
            Key::Named(Named::PageDown) => Some(Step::On(page)),
            Key::Named(Named::Home) => Some(Step::First),
            Key::Named(Named::End) => Some(Step::Last),
            _ => None,
        };
        if let Some(step) = step {
            if held.alt && matches!(step, Step::Back(1) | Step::On(1)) {
                return self.reorder(cx, matches!(step, Step::Back(_)));
            }
            return self.step(cx, step, held);
        }
        match key.key() {
            Key::Named(Named::Enter) => match self.keyboard_entry() {
                Some(Entry::Item(row)) => self.activate(cx, self.item_at(row)),
                Some(Entry::Header(section)) => self.toggle_fold(cx, section),
                None => Handled::No,
            },
            // A space within a word being typed goes on with the word.
            Key::Named(Named::Space) if self.find.typing(nanos(key.time())) => self.typed(cx, key),
            Key::Named(Named::Space) if !held.alt => match self.keyboard_entry() {
                Some(Entry::Item(_)) if self.source.selects() == Selects::Nothing => Handled::No,
                Some(Entry::Item(row)) => {
                    let index = self.item_at(row);
                    let gesture = if held.control || self.source.selects() == Selects::Many {
                        Gesture::Toggle(index)
                    } else {
                        Gesture::Only(index)
                    };
                    self.select(cx, gesture);
                    Handled::Yes
                }
                _ => Handled::No,
            },
            Key::Named(Named::Left | Named::Right) if self.source.tree().is_some() => {
                self.branch_key(cx, key)
            }
            Key::Named(Named::Left | Named::Right) => self.fold_key(cx, key),
            // The number pad's `*` types it, as does Shift+8.
            Key::Character(star)
                if star == "*"
                    && self.source.tree().is_some()
                    && !(held.control || held.alt || held.logo) =>
            {
                self.expand_all_key(cx)
            }
            Key::Character(letter) if held.control && letter == "-" => self.zoom_out(cx),
            Key::Character(letter) if held.control && letter.eq_ignore_ascii_case("a") => {
                if self.source.selects() != Selects::Many {
                    return Handled::No;
                }
                self.select(cx, Gesture::All);
                Handled::Yes
            }
            _ => self.typed(cx, key),
        }
    }

    /// Moves the keyboard's row by `step`: selecting it alone, extending
    /// the selection to it with Shift, or neither with Ctrl.
    fn step(&mut self, cx: &mut EventCx<'_>, step: Step, held: Modifiers) -> Handled {
        let count = self.entries.len();
        if count == 0 {
            return Handled::No;
        }
        let from = self
            .cursor
            .or_else(|| self.selection_start())
            .and_then(|entry| self.entries.index_of(self.folded_into(entry)));
        let headers_stop = !matches!(self.source.folds(), Folds::Never);
        let stops = |at: usize| headers_stop || matches!(self.entries.entry(at), Entry::Item(_));
        let target = match (step, from) {
            // With no row the keyboard's and nothing selected, any arrow
            // starts at the first.
            (Step::First, _) | (Step::On(_) | Step::Back(_), None) => {
                (0..count).find(|at| stops(*at))
            }
            (Step::Last, _) => (0..count).rev().find(|at| stops(*at)),
            (Step::On(by), Some(at)) => {
                let wanted = at.saturating_add(by).min(count - 1);
                (wanted..count)
                    .find(|at| stops(*at))
                    .or_else(|| (at..wanted).rev().find(|at| stops(*at)))
            }
            (Step::Back(by), Some(at)) => {
                let wanted = at.saturating_sub(by);
                (0..=wanted)
                    .rev()
                    .find(|at| stops(*at))
                    .or_else(|| (wanted..at).find(|at| stops(*at)))
            }
        };
        let Some(target) = target else { return Handled::No };
        let entry = self.entries.entry(target);
        if Some(entry) == self.cursor && !matches!(step, Step::First | Step::Last) {
            return Handled::Yes;
        }
        self.cursor = Some(entry);
        self.reveal(entry);
        if let Entry::Item(row) = entry
            && !held.control
        {
            let index = self.item_at(row);
            let gesture = if held.shift { Gesture::Extend(index) } else { Gesture::Only(index) };
            self.select(cx, gesture);
        }
        cx.relayout();
        Handled::Yes
    }

    /// The row that the keys act on: the keyboard's, or the header of the
    /// section that it is in while that is folded.
    pub(super) fn keyboard_entry(&self) -> Option<Entry> {
        self.cursor.map(|entry| self.folded_into(entry))
    }

    /// The header of the section `entry` is in where that is folded, else
    /// `entry`.
    fn folded_into(&self, entry: Entry) -> Entry {
        let (Entry::Item(row), None) = (entry, self.entries.index_of(entry)) else { return entry };
        self.entries.section_of(row).map_or(entry, Entry::Header)
    }

    /// The row the arrows start from while none has the keyboard: the one
    /// of the selection's anchor, or else of its first item, as after the
    /// app restored or set the selection.
    fn selection_start(&mut self) -> Option<Entry> {
        let snapshot = self.snapshot.as_ref()?;
        let item = self
            .source
            .anchor(snapshot)
            .or_else(|| self.source.selected_indices(snapshot).first().copied())?;
        let row = self.source.row_of(snapshot, item)?;
        self.cell = item.saturating_sub(self.source.item_of(snapshot, row, 0));
        Some(Entry::Item(row))
    }

    /// Sends the selection's change `gesture` asks for, if it changes it.
    pub(super) fn select(&mut self, cx: &mut EventCx<'_>, gesture: Gesture) {
        let Some(snapshot) = &self.snapshot else { return };
        if let Some(act) = self.source.select(snapshot, gesture) {
            cx.send(act);
        }
    }

    /// Sends `.on_activate`'s command for the item `index`.
    fn activate(&mut self, cx: &mut EventCx<'_>, index: usize) -> Handled {
        let Some(snapshot) = &self.snapshot else { return Handled::No };
        let made = self.activations.iter().find(|(item, _)| *item == index).map(|(_, act)| act);
        match made.cloned().or_else(|| self.source.activate(snapshot, index)) {
            Some(act) => {
                cx.send(act);
                Handled::Yes
            }
            None => Handled::No,
        }
    }

    /// Moves the selected rows one place up or down, as `.reorder` lets
    /// Alt+Up and Alt+Down.
    fn reorder(&mut self, cx: &mut EventCx<'_>, up: bool) -> Handled {
        let (Some(snapshot), Some(across)) = (&self.snapshot, self.source.reorders()) else {
            return Handled::No;
        };
        let mut moved = self.source.selected_indices(snapshot);
        if moved.is_empty()
            && let Some(Entry::Item(index)) = self.keyboard_entry()
        {
            moved.push(index);
        }
        let entries = &self.entries;
        let section_of = |item: usize| entries.section_of(item);
        let section = |at: usize| entries.section_items(at);
        let Some(step) = moves::step(&moved, snapshot.len, up, across, &section_of, &section)
        else {
            return Handled::Yes;
        };
        if let Some(act) = self.source.reorder(snapshot, &moved, step) {
            cx.send(act);
        }
        Handled::Yes
    }

    /// Folds a section with Left on its header, or on a row of it, and
    /// unfolds it with Right on its header.
    fn fold_key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        if matches!(self.source.folds(), Folds::Never) {
            return Handled::No;
        }
        let fold = matches!(key.key(), Key::Named(Named::Left));
        let section = match self.keyboard_entry() {
            Some(Entry::Header(section)) => section,
            Some(Entry::Item(item)) if fold => match self.entries.section_of(item) {
                Some(section) => section,
                None => return Handled::No,
            },
            _ => return Handled::No,
        };
        self.cursor = Some(Entry::Header(section));
        if self.entries.folded(section) != fold {
            self.toggle_fold(cx, section);
        }
        cx.repaint();
        Handled::Yes
    }

    /// Folds `section` if it shows, or unfolds it.
    pub(super) fn toggle_fold(&mut self, cx: &mut EventCx<'_>, section: usize) -> Handled {
        // The header's folded state, which its wrapper tells the reader,
        // changes with the rows that show.
        self.restate = true;
        let folds = self.source.folds();
        let Some(snapshot) = &self.snapshot else { return Handled::No };
        let fold = !self.entries.folded(section);
        match folds {
            Folds::Never => return Handled::No,
            Folds::Widget(_) => {
                let Some(key) = self.source.section_key(snapshot, section) else {
                    return Handled::No;
                };
                self.folded.retain(|folded| *folded != key);
                if fold {
                    self.folded.push(key);
                }
                self.entries.fold(section, fold);
            }
            Folds::App(_) => {
                let mut folded: Vec<usize> =
                    (0..self.entries.sections()).filter(|at| self.entries.folded(*at)).collect();
                folded.retain(|at| *at != section);
                if fold {
                    folded.push(section);
                    folded.sort_unstable();
                }
                if let Some(act) = self.source.folded(snapshot, &folded) {
                    cx.send(act);
                }
            }
        }
        cx.relayout();
        Handled::Yes
    }

    /// Starts or goes on with typing to find, for a letter typed with no
    /// modifier but Shift.
    fn typed(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        if self.source.letters_act() {
            return Handled::No;
        }
        let held = key.modifiers();
        let Some(text) = key.text().filter(|text| !text.is_empty()) else {
            return Handled::No;
        };
        if text.trim().is_empty() && !self.find.typing(nanos(key.time())) {
            return Handled::No;
        }
        if held.control || held.alt || held.logo || self.entries.items() == 0 {
            return Handled::No;
        }
        let from = match self.cursor {
            Some(Entry::Item(index)) => index,
            _ => 0,
        };
        self.find.typed(text, nanos(key.time()), from);
        // The host goes on with the search in the frame it lays out.
        cx.relayout();
        Handled::Yes
    }

    /// Does what the screen reader asks of the row it acts on, or of the
    /// keyboard's row when it acts on the list. Its focus on a row puts
    /// the keyboard's row there.
    fn acted(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        let target = match cx.via_child() {
            // A child past the rows is the list's own part, as its marks.
            Some(child) => match self.shown.get(child) {
                Some(entry) => Some(*entry),
                None => return Handled::No,
            },
            None => self.keyboard_entry(),
        };
        match (action, target) {
            (Action::Focus, Some(entry)) if cx.via_child().is_some() => {
                self.cursor = Some(entry);
                cx.relayout();
                Handled::Yes
            }
            (Action::Default, Some(Entry::Item(row))) => self.activate(cx, self.item_at(row)),
            (Action::Expand | Action::Collapse, Some(Entry::Item(row))) => {
                self.expand_item(cx, self.item_at(row), matches!(action, Action::Expand))
            }
            (Action::Expand | Action::Collapse, Some(Entry::Header(section))) => {
                let fold = matches!(action, Action::Collapse);
                if self.entries.folded(section) == fold {
                    return Handled::Yes;
                }
                self.toggle_fold(cx, section)
            }
            _ => Handled::No,
        }
    }

    /// Goes on with typing to find among the rows the list described, for
    /// a list with no `.row_name`: `names` holds the name the screen reader
    /// reads for each of the list's children.
    pub(crate) fn find_described(&mut self, names: Vec<Option<String>>) -> Found {
        let mut named: Vec<(usize, String)> = self
            .shown
            .iter()
            .zip(names)
            .filter_map(|(entry, name)| match entry {
                Entry::Item(item) => Some((*item, name?)),
                Entry::Header(_) => None,
            })
            .collect();
        // The keyboard's row and the pinned header are described out of
        // the items' order.
        named.sort_unstable_by_key(|(item, _)| *item);
        self.find.search_among(&named)
    }

    /// The items of the folded sections, in order, which typing to find
    /// passes over: their rows do not show.
    pub(crate) fn folded_items(&self) -> Vec<Range<usize>> {
        (0..self.entries.sections())
            .filter(|section| self.entries.folded(*section))
            .map(|section| self.entries.section_items(section))
            .collect()
    }

    /// Puts the keyboard on the item `index` the search found, and gives
    /// the change that selects it alone, as an arrow would.
    pub(crate) fn found(&mut self, index: usize) -> Option<Act> {
        let entry = Entry::Item(index);
        self.cursor = Some(entry);
        self.reveal(entry);
        self.source.select(self.snapshot.as_ref()?, Gesture::Only(index))
    }
}

/// Where a key moves the keyboard's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Back(usize),
    On(usize),
    First,
    Last,
}

/// Where `snap` brings a coast from `from` to rest, for the stop `stop`
/// its speed would reach, in a view `page` tall.
fn snapped(snap: Option<Snap>, entries: &Entries, from: f64, page: f64, stop: f64) -> f64 {
    match snap {
        None => stop,
        Some(Snap::Pages) => next_page(from, page, stop),
        Some(Snap::Items) if entries.len() == 0 => stop,
        Some(Snap::Items) => {
            let at = entries.at(stop.max(0.0));
            let (top, height) = (entries.top(at), entries.height(at));
            if stop - top < height / 2.0 { top } else { top + height }
        }
    }
}

/// `time` as nanoseconds.
fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}
