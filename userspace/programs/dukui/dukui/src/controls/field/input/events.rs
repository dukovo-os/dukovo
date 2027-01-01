// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an event does to a text: the keys, the pointer, what is typed,
//! pasted and composed, and the standard commands, translated into the
//! editing core's intents within the control's rules. When a key does
//! something unexpected, start at `key_intent` and `Input::event`.

use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

use dukui_platform::{CursorShape, Key, Named};
use dukui_render::geometry::{Point, Vector};
use dukui_text::edit::{
    Change, ChangeKind, Changes, Intent, Motion, Selection, Source, Unit, graphemes,
};

use super::{Input, Outcome, PASTE_CUT, Rules, on_one_line};
use crate::access::Action;
use crate::clipboard::ClipboardData;
use crate::standard::Standard;
use crate::widget::{
    Event, EventCx, KeyEvent, KeyPhase, PointerButton, PointerEvent, PointerPhase, ScrollDelta,
};
use crate::{CommandState, Text};

impl Input {
    /// What the text does with `event`, which the control has not taken
    /// itself. The control makes the changes of [`Outcome::Changed`].
    pub(in super::super) fn event(
        &mut self,
        cx: &mut EventCx<'_>,
        event: &Event,
        source: &dyn Source,
        rules: Rules,
    ) -> Outcome {
        let mut cut = false;
        let outcome = self.take_event(cx, event, source, rules, &mut cut);
        if cut || matches!(outcome, Outcome::Changed(_)) {
            if cut {
                cx.announce(Text::message(PASTE_CUT));
            }
            if std::mem::replace(&mut self.cut, cut) != cut {
                cx.relayout();
            }
        }
        outcome
    }

    /// [`Input::event`], which says in `cut` whether only the first part of
    /// a paste went in.
    fn take_event(
        &mut self,
        cx: &mut EventCx<'_>,
        event: &Event,
        source: &dyn Source,
        rules: Rules,
        cut: &mut bool,
    ) -> Outcome {
        match event {
            // Nothing can be typed here, so the key is for whoever else has
            // something to do with it.
            Event::Text(_) if rules.read_only => Outcome::Ignored,
            Event::Text(text) => self.insert(cx, source, rules, text, Intent::Type),
            Event::Pasted(text) => {
                self.place_middle(cx, source, rules);
                let fits = rules.paste_most.map_or(&text[..], |most| first_part(text, most));
                *cut = fits.len() < text.len() && !rules.read_only;
                self.insert(cx, source, rules, fits, Intent::Paste)
            }
            Event::Commit(text) => {
                let kind = ChangeKind::InputMethod;
                self.insert(cx, source, rules, text, |text| Intent::Commit { text, kind })
            }
            Event::Compose(composition) => {
                self.edit(cx, source, rules, Intent::Compose(composition.clone()))
            }
            Event::DeleteAround(before, after) => {
                let intent = Intent::DeleteAround { before: *before, after: *after };
                self.edit(cx, source, rules, intent)
            }
            Event::Standard(standard) => self.standard(cx, source, rules, *standard),
            Event::Key(key) => self.key(cx, source, rules, key),
            Event::Pointer(pointer) => self.pointer(cx, source, rules, pointer),
            Event::Scroll(scroll) => self.scroll_by(cx, source, scroll),
            Event::Action(Action::SetSelection(bytes)) => {
                let (anchor, head) = (
                    self.source_offset(source, bytes.start),
                    self.source_offset(source, bytes.end),
                );
                self.select(cx, source, rules, vec![Selection::new(anchor, head)]);
                Outcome::Handled
            }
            _ => Outcome::Ignored,
        }
    }

    /// Puts the caret where a middle press landed, once the primary
    /// selection it asked for comes to be pasted there.
    pub(in super::super) fn place_middle(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
    ) {
        if let Some(at) = self.middle.take() {
            self.act(cx, source, rules, Intent::Place { at, extend: false });
        }
    }

    /// Types, pastes or commits `text`, as `intent` makes it, within the
    /// rules.
    fn insert(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        text: &str,
        intent: impl FnOnce(String) -> Intent,
    ) -> Outcome {
        if rules.read_only {
            return Outcome::Handled;
        }
        let one_line = if rules.multiline { Cow::Borrowed(text) } else { on_one_line(text) };
        let fitted = match rules.max_length {
            Some(most) => self.limited(source, &one_line, most),
            None => (&*one_line, false),
        };
        if fitted.1 {
            let most = rules.max_length.unwrap_or_default();
            cx.announce(Text::message("dukui-field-length-limit").arg("count", most as f64));
        }
        if fitted.0.is_empty() {
            return Outcome::Handled;
        }
        self.edit(cx, source, rules, intent(fitted.0.to_owned()))
    }

    /// The part of `text` that fits in a text of at most `most` characters
    /// once what is selected is replaced, and whether some did not.
    fn limited<'t>(&self, source: &dyn Source, text: &'t str, most: usize) -> (&'t str, bool) {
        let count = |text: &str| graphemes(text).len() - 1;
        let held = count(&source.slice(0..source.len()));
        let replaced: usize = self
            .editing
            .selections()
            .iter()
            .map(|selection| count(&source.slice(selection.range())))
            .sum();
        let room = most.saturating_sub(held - replaced);
        let ends = graphemes(text);
        match ends.get(room) {
            Some(&end) if end < text.len() => (&text[..end], true),
            _ => (text, false),
        }
    }

    /// Does `intent` and says what came of it, unless the rules forbid an
    /// edit that it is.
    fn edit(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        intent: Intent,
    ) -> Outcome {
        if rules.read_only && edits(&intent) {
            return Outcome::Handled;
        }
        match self.act(cx, source, rules, intent) {
            Some(changes) => Outcome::Changed(changes),
            None => Outcome::Handled,
        }
    }

    /// Selects the bytes `range` and brings them into sight, as the app says
    /// and not the person.
    pub(in super::super) fn choose(&mut self, range: &Range<usize>, source: &dyn Source) {
        self.returning = None;
        self.editing.select(vec![Selection::new(range.start, range.end)], source);
        self.relay(source);
    }

    /// Selects `selections`, as the reader's action or a script does.
    fn select(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        selections: Vec<Selection>,
    ) {
        self.returning = None;
        self.editing.select(selections, source);
        self.editing.moved_by_person();
        self.relay(source);
        cx.relayout();
        self.offer(cx, source, rules);
    }

    /// Does `intent`, which the control made of the person's event, and gives
    /// the changes it is for the control to make.
    pub(in super::super) fn intend(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        intent: Intent,
    ) -> Option<Changes> {
        let changes = self.act(cx, source, Rules::default(), intent);
        if changes.is_some() && std::mem::take(&mut self.cut) {
            cx.relayout();
        }
        changes
    }

    /// Puts the selection where the control says the person's event leaves
    /// it.
    pub(in super::super) fn go_to(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        selection: Selection,
    ) {
        self.returning = None;
        self.editing.place(vec![selection], source);
        self.relay(source);
        cx.relayout();
        self.offer(cx, source, Rules::default());
    }

    /// Hands `intent` to the editing core, and keeps what follows the
    /// selection: the caret, the redraw and the primary selection, which a
    /// drag offers once it ends. The control lays the text out itself when
    /// the intent changes it.
    fn act(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        intent: Intent,
    ) -> Option<Changes> {
        self.returning = None;
        let dragged = matches!(intent, Intent::Drag { .. });
        self.editing.set_movement(crate::system::cursor_movement());
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        let changes = self.editing.act(intent, source, &mut layouts, cx.now());
        cx.relayout();
        if changes.is_none() {
            self.relay(source);
        }
        // `source` is the text before the changes, so a selection left over
        // them is offered once the control has made them.
        let offered =
            changes.is_none() || self.editing.selections().iter().all(Selection::is_empty);
        if !dragged && offered {
            self.offer(cx, source, rules);
        }
        changes
    }

    /// Offers the selected text as the primary selection when the
    /// selections differ from those it was last offered for, or takes the
    /// offer back when nothing is selected.
    pub(in super::super) fn offer(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
    ) {
        if rules.secret || self.editing.selections() == self.offered_for.as_slice() {
            return;
        }
        self.offered_for = self.editing.selections().to_vec();
        match self.editing.selected_text(source) {
            Some(selected) => {
                self.offering = true;
                cx.set_primary_selection(Some(selected));
            }
            None if self.offering => {
                self.offering = false;
                cx.set_primary_selection(None);
            }
            None => {}
        }
    }

    /// Deletes all the text as a step of its own, as the clear button of a
    /// search field does.
    pub(in super::super) fn clear(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
    ) -> Outcome {
        self.replace_all_as(cx, source, rules, "", ChangeKind::Delete)
    }

    /// Replaces all the text with `text` as a step of its own, as a step
    /// of a number field does.
    pub(in super::super) fn replace_all(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        text: &str,
    ) -> Outcome {
        self.replace_all_as(cx, source, rules, text, ChangeKind::Replace)
    }

    fn replace_all_as(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        text: &str,
        kind: ChangeKind,
    ) -> Outcome {
        self.editing.moved_by_person();
        if std::mem::take(&mut self.cut) {
            cx.relayout();
        }
        let everything = Change { range: 0..source.len(), text: text.to_owned() };
        self.edit(cx, source, rules, Intent::Replace(vec![everything], kind))
    }

    /// What `standard` does to the text.
    fn standard(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        standard: Standard,
    ) -> Outcome {
        let selected = self.editing.selected_text(source);
        match standard {
            Standard::Copy | Standard::Cut => {
                if rules.secret || (standard == Standard::Cut && rules.read_only) {
                    return Outcome::Handled;
                }
                let Some(selected) = selected else {
                    cx.announce(Text::message("dukui-field-nothing-selected"));
                    return Outcome::Handled;
                };
                cx.copy(ClipboardData::text(selected));
                if standard == Standard::Copy {
                    cx.announce(Text::message("dukui-field-copied"));
                    return Outcome::Handled;
                }
                self.edit(cx, source, rules, Intent::Cut)
            }
            Standard::Paste | Standard::PasteAsText => {
                if !rules.read_only {
                    self.middle = None;
                    cx.paste();
                }
                Outcome::Handled
            }
            Standard::SelectAll => {
                self.act(cx, source, rules, Intent::SelectAll);
                Outcome::Handled
            }
            Standard::Delete => {
                self.edit(cx, source, rules, Intent::DeleteForward(Unit::Character))
            }
            _ => Outcome::Handled,
        }
    }

    /// What a key does to the text: it moves the cursor, selects, deletes,
    /// or is Enter or Escape.
    fn key(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        key: &KeyEvent,
    ) -> Outcome {
        if !matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) {
            return Outcome::Ignored;
        }
        match key.key() {
            Key::Named(Named::Enter) if rules.multiline => {
                self.edit(cx, source, rules, Intent::Type("\n".to_owned()))
            }
            Key::Named(Named::Enter) => Outcome::Submit,
            Key::Named(Named::Escape) => Outcome::Cancel,
            _ => {
                let page = self.view.height();
                match key_intent(key, rules.multiline, page) {
                    Some(intent) => self.edit(cx, source, rules, intent),
                    None => Outcome::Ignored,
                }
            }
        }
    }

    /// What a press, a drag and a release do to the selection. A middle
    /// press notes where it landed: the window pastes the primary selection
    /// there, when middle-click paste is on.
    fn pointer(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        pointer: &PointerEvent,
    ) -> Outcome {
        if self.in_view(pointer.position()) || self.dragging {
            cx.set_cursor(CursorShape::Text);
        }
        let at = self.text_point(pointer.position());
        match (pointer.phase(), pointer.button()) {
            (PointerPhase::Down, Some(PointerButton::Primary)) => {
                self.middle = None;
                let count = self.clicks.press(pointer.position(), pointer.time());
                let intent = match count {
                    1 => Intent::Place { at, extend: pointer.modifiers().shift },
                    _ => {
                        let unit = if count == 2 { Unit::Word } else { Unit::Paragraph };
                        let offset = self.offset_at(source, at);
                        Intent::Select(unit, offset)
                    }
                };
                self.dragging = true;
                self.act(cx, source, rules, intent);
                Outcome::Handled
            }
            (PointerPhase::Down, Some(PointerButton::Middle)) => {
                self.middle = Some(at);
                Outcome::Handled
            }
            (PointerPhase::Move, _) if self.dragging => {
                self.act(cx, source, rules, Intent::Drag { to: at });
                Outcome::Handled
            }
            (PointerPhase::Up, Some(PointerButton::Primary)) if self.dragging => {
                self.dragging = false;
                self.offer(cx, source, rules);
                Outcome::Handled
            }
            (PointerPhase::Leave | PointerPhase::Cancel, _) => {
                self.dragging = false;
                Outcome::Ignored
            }
            _ => Outcome::Ignored,
        }
    }

    /// Whether the pointer that pressed on the text still holds it.
    pub(in super::super) fn dragging(&self) -> bool {
        self.dragging
    }

    /// The offset of `source` nearest `at`, in the text's coordinates.
    fn offset_at(&mut self, source: &dyn Source, at: Point) -> usize {
        let mut probe = self.editing.clone();
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        probe.act(Intent::Place { at, extend: false }, source, &mut layouts, Duration::ZERO);
        probe.selections()[0].head
    }

    /// Scrolls the text by a wheel's or a touchpad's `scroll`, within the
    /// text: a field of one line, which has nowhere to go down, moves
    /// across with the wheel. Ignored when the text cannot move that way,
    /// so a scroll area around the control moves instead.
    fn scroll_by(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        scroll: &ScrollDelta,
    ) -> Outcome {
        let mut delta = scroll.delta();
        if self.size.height <= self.view.height() && delta.x == 0.0 {
            delta = Vector::new(delta.y, 0.0);
        }
        let to = Vector::new(self.scroll.x + delta.x, self.scroll.y + delta.y);
        if !self.scroll_to(source, to) {
            return Outcome::Ignored;
        }
        cx.repaint();
        cx.accessibility_changed();
        Outcome::Handled
    }

    /// What the control offers in the Edit menu and the palette: Cut,
    /// Copy, Paste, Paste as Text, Select All, Delete and Emoji & Symbols,
    /// each with why it cannot run when it cannot.
    pub(in super::super) fn standards(
        &self,
        source: &dyn Source,
        rules: Rules,
    ) -> Vec<(Standard, CommandState)> {
        let len = source.len();
        let selected = self
            .editing
            .selections()
            .iter()
            .any(|selection| !selection.is_empty() && selection.range().end <= len);
        let unavailable = |reason: &'static str| CommandState::unavailable(Text::message(reason));
        let copying = if rules.secret {
            unavailable("dukui-field-secret-not-copied")
        } else if !selected {
            unavailable("dukui-field-nothing-selected")
        } else {
            CommandState::available()
        };
        let editing = if rules.read_only {
            unavailable("dukui-field-read-only")
        } else {
            CommandState::available()
        };
        let cutting = if rules.read_only { editing.clone() } else { copying.clone() };
        vec![
            (Standard::Cut, cutting),
            (Standard::Copy, copying),
            (Standard::Paste, editing.clone()),
            (Standard::PasteAsText, editing.clone()),
            (Standard::SelectAll, CommandState::available()),
            (Standard::Delete, editing.clone()),
            (Standard::EmojiAndSymbols, editing),
        ]
    }
}

/// The whole characters of `text` in its first `most` bytes.
fn first_part(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    // Cut a little further on, so that the last cluster within `most` is
    // seen whole.
    let ends = graphemes(&text[..text.floor_char_boundary(most.saturating_add(64))]);
    &text[..ends[ends.partition_point(|end| *end <= most) - 1]]
}

/// Whether `intent` changes the text.
fn edits(intent: &Intent) -> bool {
    matches!(
        intent,
        Intent::Type(_)
            | Intent::Commit { .. }
            | Intent::Compose(_)
            | Intent::DeleteBackward(_)
            | Intent::DeleteForward(_)
            | Intent::DeleteAround { .. }
            | Intent::Paste(_)
            | Intent::Cut
            | Intent::Replace(..)
    )
}

/// What a key that moves the cursor, selects or deletes asks of the
/// editing core: Backspace and Delete by character or by word with Ctrl,
/// the arrows by character or word, Home and End by line or by text with
/// Ctrl, and Up, Down, Page Up and Page Down where the text has lines,
/// each extending the selection with Shift. `page` is the height of the
/// text's box.
fn key_intent(key: &KeyEvent, multiline: bool, page: f64) -> Option<Intent> {
    let modifiers = key.modifiers();
    if modifiers.alt || modifiers.logo {
        return None;
    }
    let (by_word, extend) = (modifiers.control, modifiers.shift);
    let motion = |motion| Some(Intent::Move { motion, extend });
    let Key::Named(named) = key.key() else { return None };
    match named {
        Named::Backspace => Some(Intent::DeleteBackward(unit_of(by_word))),
        Named::Delete => Some(Intent::DeleteForward(unit_of(by_word))),
        Named::Left => motion(if by_word { Motion::WordLeft } else { Motion::Left }),
        Named::Right => motion(if by_word { Motion::WordRight } else { Motion::Right }),
        Named::Home => motion(if by_word { Motion::Start } else { Motion::LineStart }),
        Named::End => motion(if by_word { Motion::End } else { Motion::LineEnd }),
        Named::Up if multiline => motion(Motion::Up),
        Named::Down if multiline => motion(Motion::Down),
        Named::PageUp if multiline => motion(Motion::PageUp(page)),
        Named::PageDown if multiline => motion(Motion::PageDown(page)),
        _ => None,
    }
}

/// The unit a deleting key takes: a word with Ctrl, else a character.
fn unit_of(by_word: bool) -> Unit {
    if by_word { Unit::Word } else { Unit::Character }
}
