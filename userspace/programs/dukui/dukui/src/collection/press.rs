// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a list does with the pointer's presses, and with its resting
//! (sections 13.1 and 16.1).
//!
//! A click selects one row, Ctrl-click toggles one, Shift-click extends from
//! the anchor, a double-click activates and a press on a section's header
//! folds it. `.selecting(..)` changes parts of that: one press opens, a
//! press on a header selects its section, a frame selects what it is drawn
//! around (`frame.rs`), and check boxes put items in the selection
//! (`checks.rs`). A press that may begin a drag of the selection changes it
//! only when the button lifts, and so does the press that opens.

use std::ops::Range;
use std::time::Duration;

use dukui_platform::{CursorShape, Modifiers};

use crate::key::ElementKey;
use crate::layout::Point;
use crate::widget::{EventCx, Handled, PointerButton, PointerEvent, PointerKind, PointerPhase};

use super::choice::{Choice, Join};
use super::entries::Entry;
use super::row::HEADER_ARROW;
use super::source::{Folds, Gesture, Selects};
use super::widget::ListWidget;

/// The longest between two presses that make a double-click, in
/// microseconds, as pointer events are timed.
const DOUBLE_CLICK: u64 = 500_000;

/// How long the pointer rests on an item before it selects it, where one
/// press opens.
const REST: Duration = Duration::from_millis(500);

/// The pointer resting on an item that it is about to select.
pub(super) struct Rest {
    /// The key of the item.
    key: ElementKey,
    /// When it selects it.
    due: Duration,
}

impl ListWidget {
    /// Selects, activates or folds what the primary button pressed.
    pub(super) fn pointed(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        self.hover(cx, pointer);
        if let Some(handled) = self
            .bar_pointer(cx, pointer)
            .or_else(|| self.across_pointer(cx, pointer))
            .or_else(|| self.index_pointer(cx, pointer))
            .or_else(|| self.drag_ticks(cx, pointer))
            .or_else(|| self.frame_pointer(cx, pointer))
        {
            return handled;
        }
        if self.settle_pressed(cx, pointer) || self.settle_opening(cx, pointer) {
            return Handled::Yes;
        }
        if pointer.phase() == PointerPhase::Cancel {
            // A press that became a drag is no half of a double-click.
            self.last_press = None;
        }
        if pointer.phase() != PointerPhase::Down {
            return Handled::No;
        }
        match pointer.button() {
            Some(PointerButton::Primary) => self.pressed(cx, pointer),
            Some(PointerButton::Middle) => self.pressed_middle(cx, pointer),
            Some(PointerButton::Secondary) => {
                if let Some(on_nothing) = &self.on_nothing {
                    on_nothing.set(self.item_under(pointer.position()).is_none());
                }
                self.select_pointed_for_menu(cx, pointer);
                Handled::No
            }
            _ => Handled::No,
        }
    }

    /// A press of the primary button.
    fn pressed(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        self.slow_click = None;
        if let Some(here) = self.coasting.stop(pointer.time().saturating_mul(1_000)) {
            // A touch stops a coast where it is, and does nothing more.
            self.offset = here;
            cx.relayout();
            return Handled::Yes;
        }
        let under = self.under(pointer.position());
        if let Some((entry, cell)) = under
            && self.on_tick(pointer.position(), entry)
        {
            // Ticking is not choosing: the selection stays as it is.
            self.cursor = Some(entry);
            self.cell = cell;
            self.frame = None;
            self.last_press = None;
            self.press_tick(cx, entry, pointer.modifiers().shift);
            cx.repaint();
            return Handled::Yes;
        }
        self.note_frame(cx, pointer, under);
        let Some((entry, cell)) = under else { return self.pressed_empty(cx, pointer) };
        cx.repaint();
        match entry {
            Entry::Header(section) => {
                self.go_to_entry(entry);
                self.pressed_header(cx, pointer, section);
                Handled::Yes
            }
            Entry::Item(row) => {
                self.cursor = Some(entry);
                self.cell = cell;
                self.pressed_item(cx, pointer, row)
            }
        }
    }

    /// A primary press on the row `row`, at the keyboard's cell of it.
    fn pressed_item(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
        row: usize,
    ) -> Handled {
        let index = self.item_at(row);
        if self.press_arrow(cx, pointer, index) == Handled::Yes {
            return Handled::Yes;
        }
        if self.checks_alone() || self.on_check(pointer.position(), row) {
            self.frame = None;
            let extends = self.checks_alone() && pointer.modifiers().shift;
            let gesture = if extends { Gesture::Extend(index) } else { Gesture::Toggle(index) };
            self.select(cx, gesture);
            return Handled::Yes;
        }
        let Some(snapshot) = &self.snapshot else { return Handled::No };
        // The items may be read again before the next press or the lift,
        // so both know the item by its key.
        let key = self.source.item_key(snapshot, index);
        let plain = matches!(pointer.modifiers(), Modifiers { control: false, shift: false, .. });
        let one_press = plain && self.source.selecting().one_press;
        let double = plain
            && self.last_press.as_ref().is_some_and(|(at, item)| {
                // Where one press opens, the second of two may land on
                // what the first one opened, and is not meant for it.
                (one_press || *item == key) && pointer.time().saturating_sub(*at) <= DOUBLE_CLICK
            });
        self.last_press = (!double && plain).then(|| (pointer.time(), key.clone()));
        if double {
            self.frame = None;
            if !one_press {
                self.activate(cx, index);
            }
            return Handled::Yes;
        }
        self.opening = one_press.then(|| key.clone());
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
        if plain && !one_press {
            let due = pointer.time().saturating_add(DOUBLE_CLICK).saturating_mul(1_000);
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
                // The lift may open the item as well.
                self.opening.is_none()
            }
            PointerPhase::Down | PointerPhase::Move | PointerPhase::Enter => false,
            _ => {
                self.narrows_to = None;
                false
            }
        }
    }

    /// Opens the item pressed, where one press does, when the button lifts
    /// over it. Returns whether `pointer` was that lift.
    fn settle_opening(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> bool {
        match pointer.phase() {
            PointerPhase::Up => {
                let Some(key) = self.opening.take() else { return false };
                let Some(snapshot) = &self.snapshot else { return false };
                let under = self.item_under(pointer.position());
                if let Some(index) =
                    under.filter(|index| self.source.item_key(snapshot, *index) == key)
                {
                    self.activate(cx, index);
                }
                true
            }
            PointerPhase::Down | PointerPhase::Move | PointerPhase::Enter => false,
            _ => {
                self.opening = None;
                false
            }
        }
    }

    /// Forgets what the press was to do when the button lifts, as a frame
    /// is being drawn from it.
    pub(super) fn let_go_of_press(&mut self) {
        self.narrows_to = None;
        self.opening = None;
        self.slow_click = None;
        self.last_press = None;
    }

    /// A primary press on the header of `section`: it folds the section,
    /// or selects its items where the headers do that, and then the arrow
    /// folds it.
    fn pressed_header(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent, section: usize) {
        let selects = self.source.selecting().headers && self.source.selects() == Selects::Many;
        let folds = !matches!(self.source.folds(), Folds::Never);
        let across = self.read_from_start(pointer.position()).x - self.inset;
        if !selects || (folds && across < HEADER_ARROW) {
            self.toggle_fold(cx, section);
            return;
        }
        let Some(items) = self.items_of_section(section) else { return };
        if self.checks_alone() {
            let snapshot = self.snapshot.as_ref();
            if let Some(act) = snapshot.and_then(|held| self.check_section(held, &items)) {
                cx.send(act);
            }
            return;
        }
        let held = pointer.modifiers();
        let beside = if held.control || held.shift { self.source.selection() } else { None };
        let choice = Choice {
            anchor: (!items.is_empty()).then_some(items.start),
            items: std::slice::from_ref(&items),
            beside: beside.as_deref().map(|before| (before, Join::Add)),
        };
        let Some(snapshot) = &self.snapshot else { return };
        if let Some(act) = self.source.choose(snapshot, &choice) {
            cx.send(act);
        }
    }

    /// The items of `section`, a grid's in place of its rows.
    pub(super) fn items_of_section(&self, section: usize) -> Option<Range<usize>> {
        let (Some(grid), Some(snapshot)) = (self.source.grid(), &self.snapshot) else {
            return Some(self.entries.section_items(section));
        };
        let counts = grid.sections(snapshot)?;
        let start: usize = counts.iter().take(section).sum();
        counts.get(section).map(|count| start..start + count)
    }

    /// A press of the middle button: `.on_middle_press`'s command for the
    /// item under it.
    fn pressed_middle(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        let (Some(index), Some(snapshot)) = (self.item_under(pointer.position()), &self.snapshot)
        else {
            return Handled::No;
        };
        let Some(act) = self.source.middle(snapshot, index) else { return Handled::No };
        cx.send(act);
        Handled::Yes
    }

    /// A secondary press on a row that is not in the selection selects it
    /// alone, so the context menu that the press goes on to open acts on
    /// what the person pointed at (section 16.6 of the design). A row
    /// that is selected keeps the selection it is part of, and so does a
    /// press where there is no row.
    fn select_pointed_for_menu(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) {
        let Some((Entry::Item(row), cell)) = self.under(pointer.position()) else { return };
        self.cell = cell;
        self.select_for_menu(cx, row);
    }

    /// The same for the row `row`, on which the reader asks for the menu.
    pub(super) fn select_for_menu(&mut self, cx: &mut EventCx<'_>, row: usize) {
        let Some(snapshot) = &self.snapshot else { return };
        let index = self.item_at(row);
        self.cursor = Some(Entry::Item(row));
        cx.repaint();
        if !self.source.item_selected(snapshot, index) {
            self.select(cx, Gesture::Only(index));
        }
    }

    /// Follows the pointer, which lights the item under it, and shows by
    /// its shape that a press opens the item.
    fn hover(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) {
        if pointer.kind() == PointerKind::Touch {
            if pointer.phase() == PointerPhase::Down && !self.fingers {
                self.fingers = true;
                // The items may make room for check boxes now.
                self.redescribe = true;
                cx.relayout();
            }
            self.pointer = None;
        } else {
            let gone = matches!(pointer.phase(), PointerPhase::Leave | PointerPhase::Cancel);
            self.pointer = (!gone).then(|| pointer.position());
        }
        if self.find_hovered() {
            cx.repaint();
        }
        if !self.source.selecting().one_press {
            return;
        }
        if self.hovered.is_some() {
            cx.set_cursor(CursorShape::Pointer);
        }
        let free = pointer.modifiers() == Modifiers::default()
            && matches!(pointer.phase(), PointerPhase::Move | PointerPhase::Enter);
        self.rest = if free { self.resting(cx.now()) } else { None };
    }

    /// Finds the item under the pointer. Returns whether it is another than
    /// before.
    pub(super) fn find_hovered(&mut self) -> bool {
        let still = self.frame_drawn() || self.coasting.active();
        let under = |point: Point| self.under(point).filter(|(at, _)| matches!(at, Entry::Item(_)));
        let hovered = self.pointer.filter(|_| !still).and_then(under);
        let other = hovered != self.hovered;
        self.hovered = hovered;
        other
    }

    /// The rest of the pointer on the item under it, from `now` or from
    /// when it came to it.
    fn resting(&mut self, now: Duration) -> Option<Rest> {
        let (entry, cell) = self.hovered?;
        let (Entry::Item(row), Some(snapshot)) = (entry, &self.snapshot) else { return None };
        let item = self.source.item_of(snapshot, row, cell);
        let key = self.source.item_key(snapshot, item);
        match self.rest.take() {
            Some(rest) if rest.key == key => Some(rest),
            _ => Some(Rest { key, due: now + REST }),
        }
    }

    /// When the pointer has rested long enough to select an item.
    pub(super) fn rest_due(&self) -> Option<Duration> {
        self.rest.as_ref().map(|rest| rest.due)
    }

    /// Selects the item that the pointer has rested on by `now`. Returns
    /// whether it did.
    pub(super) fn select_rested(&mut self, now: Duration) -> bool {
        let Some(rest) = self.rest.take_if(|rest| rest.due <= now) else { return false };
        let Some(snapshot) = &self.snapshot else { return false };
        let Some(item) = self.source.item_position(snapshot, &rest.key) else { return false };
        if self.source.item_selected(snapshot, item) {
            return false;
        }
        self.outbox.extend(self.source.select(snapshot, Gesture::Only(item)));
        self.put_cursor(item);
        true
    }
}
