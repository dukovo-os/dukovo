// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a list does with the person's input: the wheel and the touchpad,
//! keys and the screen reader's actions (sections 13.1 and 16.1). What the
//! pointer's presses do is in `press.rs`.
//!
//! Keys select as the platform's lists do: the
//! arrows move and select, from the selection's anchor (else its first
//! item, else the first row) where no row has the keyboard, Shift+arrows
//! extend, Ctrl+arrows move without selecting;
//! Space toggles the keyboard's row in a list that selects many rows and
//! selects it alone in one that selects one row, Ctrl+Space toggles it in
//! either, and a list that selects nothing, or whose [`Selecting`] says so,
//! leaves Space to the window;
//! Ctrl+A selects every item and Ctrl+Shift+I the others. Enter activates;
//! with Ctrl or Shift held it is left to the window, whose commands may open
//! the item elsewhere. Alt+Up and Alt+Down move the selected rows when
//! the list reorders; every other key with Alt or the logo key is the
//! window's, whose commands may go back or show what the row is. Left and
//! Right fold and unfold a section from its
//! header, and letters typed together find the item whose name starts
//! with them. They also open and close a row by the part of it that does,
//! as a graph's square. A tree's list also expands and collapses with Left, Right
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
use crate::widget::{Event, EventCx, Handled, KeyEvent, KeyPhase, ScrollDelta};
use crate::window_tree::env::Direction;

use super::entries::{Entries, Entry};
use super::find::Found;
use super::moves;
use super::source::{Folds, Gesture, Selects};
use super::widget::ListWidget;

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
            | Event::MenuAt(_)
            | Event::Pad(_)
            | Event::PointerLock(_)
            | Event::Own(_)
            | Event::News
            | Event::Focus(_) => Handled::No,
        }
    }

    /// Moves the rows as the wheel or the touchpad says. A touchpad's
    /// fingers stretch the rows past an end, and a flick coasts on when
    /// they lift; the render thread runs the coast.
    fn scrolled(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        if let Some(handled) = self.sized(cx, scroll) {
            return handled;
        }
        if scroll.precise() != self.touchpad {
            self.touchpad = scroll.precise();
            cx.relayout();
        }
        if self.sideways.on {
            return self.scrolled_sideways(cx, scroll);
        }
        let (snap, entries, page) = (self.scrolling.snap, &self.entries, cx.size().height);
        let from = self.offset;
        let snapped = |stop: f64| snapped(snap, entries, from, page, stop);
        let stretches = scroll.precise() && !cx.reduce_motion();
        let delta = scroll.delta().y;
        let moved =
            self.coasting.scrolled(self.offset, self.limit, delta, scroll, stretches, snapped);
        self.offset = moved.offset;
        let across = self.scrolled_across(cx, scroll.delta().x);
        if !moved.handled && !across {
            // At its end, the wheel goes to the scroll around the list.
            return Handled::No;
        }
        cx.relayout();
        Handled::Yes
    }

    /// Moves, selects, activates, reorders, folds or finds as `key` says.
    fn keyed(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        self.slow_click = None;
        if let Some(handled) = self.grid_key(cx, key) {
            return handled;
        }
        if held.alt || held.logo {
            return match key.key() {
                Key::Named(Named::Up) if held.alt => self.reorder(cx, true, 1),
                Key::Named(Named::Down) if held.alt => self.reorder(cx, false, 1),
                _ => Handled::No,
            };
        }
        let page = self.viewport.height / self.entries.estimate().max(1.0);
        let page = page.floor().max(1.0) as usize;
        let step = match key.key() {
            Key::Named(Named::Up) => Some(Step::Back(1)),
            Key::Named(Named::Down) => Some(Step::On(1)),
            Key::Named(Named::PageUp) => Some(Step::Back(page)),
            Key::Named(Named::PageDown) => Some(Step::On(page)),
            Key::Named(Named::Home) => {
                // The first row is read from its start.
                self.push_across(cx, f64::NEG_INFINITY);
                Some(Step::First)
            }
            Key::Named(Named::End) => Some(Step::Last),
            _ => None,
        };
        if let Some(step) = step {
            return self.step(cx, step, held);
        }
        match key.key() {
            Key::Named(Named::Enter) if held.control || held.shift => Handled::No,
            Key::Named(Named::Escape) => self.escaped(cx),
            Key::Named(Named::Enter) => match self.keyboard_entry() {
                Some(Entry::Item(row)) => self.activate(cx, self.item_at(row)),
                Some(Entry::Header(section)) => self.toggle_fold(cx, section),
                None => Handled::No,
            },
            // A space within a word being typed goes on with the word.
            Key::Named(Named::Space) if self.find.typing(nanos(key.time())) => self.typed(cx, key),
            Key::Named(Named::Space) if self.source.selecting().leaves_space && !held.control => {
                Handled::No
            }
            Key::Named(Named::Space) if self.has_ticks() && !held.control => self.tick_by_key(cx),
            Key::Named(Named::Space) => match self.keyboard_entry() {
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
            Key::Named(Named::Left | Named::Right) => {
                let mut handled = row_fold_key(cx, key);
                if handled == Handled::No {
                    handled = match self.source.tree() {
                        Some(_) => self.branch_key(cx, key),
                        None => self.fold_key(cx, key),
                    };
                }
                if handled == Handled::Yes { handled } else { self.across_key(cx, key) }
            }
            // The number pad's `*` types it, as does Shift+8.
            Key::Character(star)
                if star == "*" && self.source.tree().is_some() && !held.control =>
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
            Key::Character(letter)
                if held.control && held.shift && letter.eq_ignore_ascii_case("i") =>
            {
                if self.source.selects() != Selects::Many {
                    return Handled::No;
                }
                self.select(cx, Gesture::Others);
                Handled::Yes
            }
            _ => self.typed(cx, key),
        }
    }

    /// Escape takes a frame away, and in a collection that frames choose in
    /// selects nothing; else it is the window's.
    fn escaped(&mut self, cx: &mut EventCx<'_>) -> Handled {
        if self.cancel_frame(cx) {
            return Handled::Yes;
        }
        let chosen = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| !self.source.selected_indices(snapshot).is_empty());
        let selecting = self.source.selecting();
        if !selecting.frame || selecting.leaves_escape || !chosen {
            return Handled::No;
        }
        self.select(cx, Gesture::Nothing);
        Handled::Yes
    }

    /// Moves the keyboard's row by `step`: selecting it alone, extending
    /// the selection to it with Shift, or neither with Ctrl.
    pub(super) fn step(&mut self, cx: &mut EventCx<'_>, step: Step, held: Modifiers) -> Handled {
        let from = self.keyboard_entry().and_then(|entry| self.entries.index_of(entry));
        self.step_from(cx, from, step, held)
    }

    /// [`ListWidget::step`] from the entry at the index `from`.
    pub(super) fn step_from(
        &mut self,
        cx: &mut EventCx<'_>,
        from: Option<usize>,
        step: Step,
        held: Modifiers,
    ) -> Handled {
        let count = self.entries.len();
        if count == 0 {
            return Handled::No;
        }
        let headers_stop = !matches!(self.source.folds(), Folds::Never);
        let is_item = |at: usize| matches!(self.entries.entry(at), Entry::Item(_));
        let stops = |at: usize| headers_stop || is_item(at);
        let target = match (step, from) {
            // With no row the keyboard's and nothing selected, any arrow
            // starts at the first. Up goes on from it to its header, where
            // that folds.
            (Step::First, _) | (Step::On(_) | Step::Back(_), None) => {
                let under_header = !is_item(0) && count > 1 && is_item(1);
                if under_header { Some(1) } else { (0..count).find(|at| stops(*at)) }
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
        if self.cursor.is_some()
            && Some(target) == from
            && !matches!(step, Step::First | Step::Last)
        {
            return Handled::Yes;
        }
        let entry = self.entries.entry(target);
        self.note_step(cx.now());
        self.go_to_entry(entry);
        let entry = self.step_lands(entry, step);
        self.bring_into_sight(entry);
        if let Entry::Item(row) = entry
            && !held.control
        {
            let index = self.item_at(row);
            self.lands_on(cx, index, held.shift);
        }
        cx.relayout();
        Handled::Yes
    }

    /// The row that the keys act on: the keyboard's, or the header of the
    /// section that it is in while that is folded. None while nothing is
    /// chosen and no key or press has made one the keyboard's.
    pub(super) fn keyboard_entry(&self) -> Option<Entry> {
        self.cursor.map(|entry| self.folded_into(entry))
    }

    /// The header of the section `entry` is in where that is folded, else
    /// `entry`.
    fn folded_into(&self, entry: Entry) -> Entry {
        let (Entry::Item(row), None) = (entry, self.entries.index_of(entry)) else { return entry };
        self.entries.section_of(row).map_or(entry, Entry::Header)
    }

    /// Sends the selection's change `gesture` asks for, if it changes it.
    pub(super) fn select(&mut self, cx: &mut EventCx<'_>, gesture: Gesture) {
        if let Some(act) = self.selected_by(gesture) {
            cx.send(act);
        }
    }

    /// Sends what a key that put the keyboard on the item `index` does there,
    /// where it `extends` the selection or not.
    pub(super) fn lands_on(&self, cx: &mut EventCx<'_>, index: usize, extends: bool) {
        let act =
            if extends { self.selected_by(Gesture::Extend(index)) } else { self.comes_to(index) };
        if let Some(act) = act {
            cx.send(act);
        }
    }

    /// What the keyboard does as it comes to the item `index` by an arrow or by
    /// letters: it selects it alone, unless `.on_walk` has a command for it.
    fn comes_to(&self, index: usize) -> Option<Act> {
        let snapshot = self.snapshot.as_ref()?;
        let walked = self.source.walk(snapshot, index);
        walked.or_else(|| self.selected_by(Gesture::Only(index)))
    }

    fn selected_by(&self, gesture: Gesture) -> Option<Act> {
        let snapshot = self.snapshot.as_ref()?;
        if self.checks_alone() {
            self.by_checks(snapshot, gesture)
        } else {
            self.source.select(snapshot, gesture)
        }
    }

    /// Sends `.on_activate`'s command for the item `index`.
    pub(super) fn activate(&mut self, cx: &mut EventCx<'_>, index: usize) -> Handled {
        let Some(snapshot) = &self.snapshot else { return Handled::No };
        if self.busy.contains(&index) {
            return Handled::Yes;
        }
        let made = self.activations.iter().find(|(item, _)| *item == index).map(|(_, act)| act);
        match made.cloned().or_else(|| self.source.activate(snapshot, index)) {
            Some(act) => {
                cx.send(act);
                Handled::Yes
            }
            None => Handled::No,
        }
    }

    /// Moves the selected items `by` places back or on, as `.reorder` lets
    /// Alt and the arrows.
    pub(super) fn reorder(&mut self, cx: &mut EventCx<'_>, back: bool, by: usize) -> Handled {
        let (Some(snapshot), Some(across)) = (&self.snapshot, self.source.reorders()) else {
            return Handled::No;
        };
        let mut moved = self.source.selected_indices(snapshot);
        if moved.is_empty()
            && let Some(Entry::Item(row)) = self.keyboard_entry()
        {
            moved.push(self.item_at(row));
        }
        let count = self.source.items(snapshot);
        let section_of = |item: usize| self.section_of_item(item);
        let section = |at: usize| self.items_of_section(at).unwrap_or(count..count);
        let way = moves::Way { back, by, across };
        let Some(step) = moves::step(&moved, count, way, &section_of, &section) else {
            return Handled::Yes;
        };
        if let Some(act) = self.source.reorder(snapshot, &moved, step) {
            cx.send(act);
        }
        Handled::Yes
    }

    /// The path, from the list's children down, of the row that `event` may
    /// open or close by a part the row holds, as a graph's square: the
    /// keyboard's row by Left and Right, and the one the reader acts on. A
    /// branch of a tree opens and closes by itself.
    pub(super) fn row_to_fold(&self, event: &Event, below: &[usize]) -> Option<Vec<usize>> {
        let keyboards = || Some(vec![self.child_of(self.keyboard_entry()?)?]);
        let arrow = |key: &KeyEvent| matches!(key.key(), Key::Named(Named::Left | Named::Right));
        let path = match event {
            Event::Action(Action::Expand | Action::Collapse) if below.is_empty() => keyboards()?,
            Event::Action(Action::Expand | Action::Collapse) => below.to_vec(),
            // A grid's Left and Right go from cell to cell.
            Event::Key(key) if arrow(key) && self.source.grid().is_none() => keyboards()?,
            _ => return None,
        };
        let Entry::Item(index) = *self.shown.get(path[0])? else { return None };
        let place = self.snapshot.as_ref().zip(self.source.tree());
        let place = place.and_then(|(snapshot, tree)| tree.place(snapshot, index));
        place.and_then(|place| place.expanded).is_none().then_some(path)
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
        self.go_to_entry(Entry::Header(section));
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
        if held.control || self.entries.items() == 0 {
            return Handled::No;
        }
        let from = match self.cursor {
            Some(Entry::Item(row)) => self.item_at(row),
            _ => 0,
        };
        self.find.typed(text, nanos(key.time()), from);
        self.find.show(cx.now());
        // Its word is one of the parts the host builds with the rows.
        self.restate = true;
        // The host goes on with the search in the frame it lays out.
        cx.relayout();
        Handled::Yes
    }

    /// Does what the screen reader asks of the row it acts on, or of the
    /// keyboard's row when it acts on the list. Its focus on a row puts
    /// the keyboard's row there.
    fn acted(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        if let (Some(_), [_, _, cell, ..]) = (self.source.grid(), cx.via()) {
            self.cell = *cell;
        }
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
                match entry {
                    Entry::Header(_) => self.go_to_entry(entry),
                    Entry::Item(_) => self.cursor = Some(entry),
                }
                cx.relayout();
                Handled::Yes
            }
            (Action::Default, Some(Entry::Item(row))) if self.checks_alone() => {
                self.select(cx, Gesture::Toggle(self.item_at(row)));
                Handled::Yes
            }
            (Action::Default, Some(Entry::Item(row))) => {
                match self.activate(cx, self.item_at(row)) {
                    // A row that opens nothing is ticked.
                    Handled::No if self.has_ticks() => self.tick_read(cx, Entry::Item(row)),
                    handled => handled,
                }
            }
            (Action::Default, Some(entry @ Entry::Header(_))) | (Action::Tick, Some(entry))
                if self.has_ticks() =>
            {
                self.tick_read(cx, entry)
            }
            (Action::Expand | Action::Collapse, _) if cx.row_fold().is_some() => {
                cx.fold_row(matches!(action, Action::Expand));
                Handled::Yes
            }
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
            (Action::ShowMenu, Some(Entry::Item(row))) if cx.via_child().is_some() => {
                self.select_for_menu(cx, row);
                // The menu around the list opens for it.
                Handled::No
            }
            _ => Handled::No,
        }
    }

    /// Goes on with typing to find among the rows the list described, for
    /// a list with no `.row_name`: `names` holds the names the screen reader
    /// reads for each of the list's children, one for each cell in a grid.
    pub(crate) fn find_described(&mut self, names: Vec<Vec<Option<String>>>) -> Found {
        let Some(snapshot) = &self.snapshot else { return Found::Nothing };
        let mut named = Vec::new();
        for (entry, names) in self.shown.iter().zip(names) {
            let Entry::Item(row) = *entry else { continue };
            for (cell, name) in names.into_iter().enumerate() {
                if let Some(name) = name {
                    named.push((self.source.item_of(snapshot, row, cell), name));
                }
            }
        }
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
            .filter_map(|section| self.items_of_section(section))
            .collect()
    }

    /// Puts the keyboard on the item `index` the search found, and gives
    /// the change that an arrow would make: it selects it alone.
    pub(crate) fn found(&mut self, index: usize) -> Option<Act> {
        let entry = self.put_cursor(index)?;
        self.bring_into_sight(entry);
        self.comes_to(index)
    }
}

/// Where a key moves the keyboard's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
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

/// Has the part of the keyboard's row that opens and closes it do so: open
/// with the arrow toward the end of a line, and close with the other. An
/// arrow that would change nothing is left to the list.
fn row_fold_key(cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
    let held = key.modifiers();
    let right = matches!(key.key(), Key::Named(Named::Right));
    let onward = right == (cx.direction() == Direction::LeftToRight);
    if held.control || held.shift || cx.row_fold() != Some(!onward) {
        return Handled::No;
    }
    cx.fold_row(onward);
    Handled::Yes
}
