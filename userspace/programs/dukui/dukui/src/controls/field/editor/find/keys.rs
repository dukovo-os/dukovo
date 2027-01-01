// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person does with the find bar: the commands that open it, the
//! keys and the pointer on its parts, and what each part does. When a key
//! goes to the text and not to the bar, or the other way, start at
//! `EditorWidget::find_event`.

use dukui_platform::{Key, Named};
use dukui_text::edit::{Change, Selection};

use super::super::super::input::{Outcome, Rules};
use super::super::typing::Made;
use super::super::widget::EditorWidget;
use super::bar::Part;
use super::search::{matches, replacement};
use super::{Field, FindBar, Shows, Want};
use crate::access::Action;
use crate::document::EditKind;
use crate::standard::Standard;
use crate::widget::{
    Content, Event, EventCx, Handled, KeyEvent, KeyPhase, PointerButton, PointerEvent,
    PointerPhase, TextInputState,
};
use crate::{CommandState, Text};

/// The longest selection that is what is looked for when the bar opens, in
/// bytes: more is a part of the text to look in.
const WORDS: usize = 200;

/// The rules of the bar's fields.
fn rules() -> Rules {
    Rules { paste_most: Some(super::super::super::input::PASTE_MOST), ..Rules::default() }
}

/// What `with` says is put in with a pattern. The field has one line, so a
/// line break is written `\n`, a tab `\t` and a backslash `\\`.
fn unescaped(with: &str, line_break: &str) -> String {
    let mut text = String::with_capacity(with.len());
    let mut rest = with;
    while let Some(at) = rest.find('\\') {
        text.push_str(&rest[..at]);
        let (letters, put) = match rest[at + 1..].chars().next() {
            Some('n') => (2, line_break),
            Some('t') => (2, "\t"),
            Some('\\') => (2, "\\"),
            _ => (1, "\\"),
        };
        text.push_str(put);
        rest = &rest[at + letters..];
    }
    text + rest
}

impl FindBar {
    /// The field `part` is.
    pub(super) fn field(&self, part: Part) -> Option<&Field> {
        match part {
            Part::Words => Some(&self.words),
            Part::With => Some(&self.with),
            Part::Line => Some(&self.line),
            _ => None,
        }
    }

    fn field_mut(&mut self, part: Part) -> Option<&mut Field> {
        match part {
            Part::Words => Some(&mut self.words),
            Part::With => Some(&mut self.with),
            Part::Line => Some(&mut self.line),
            _ => None,
        }
    }

    /// The field that has the keyboard.
    pub(in super::super) fn field_in_use(&self) -> Option<&Field> {
        self.field(self.at?)
    }

    /// What the field in use tells the input method.
    pub(in super::super) fn text_input(&self) -> Option<TextInputState> {
        let field = self.field_in_use()?;
        Some(field.input.text_input(&field.text, Content::Text, rules()))
    }

    /// Whether `part` is a switch that is on.
    pub(super) fn is_on(&self, part: Part) -> bool {
        match part {
            Part::Case => self.query.case,
            Part::Whole => self.query.whole,
            Part::Pattern => self.query.pattern,
            Part::Within => self.within.is_some(),
            _ => false,
        }
    }
}

impl EditorWidget {
    /// The commands of the find bar, and those of the field in use.
    pub(in super::super) fn find_standards(&self) -> Vec<(Standard, CommandState)> {
        let replacing = if self.kind.read_only {
            CommandState::unavailable(Text::message("dukui-field-read-only"))
        } else {
            CommandState::available()
        };
        let mut standards = self
            .find
            .field_in_use()
            .map_or_else(Vec::new, |field| field.input.standards(&field.text, rules()));
        standards.extend([
            (Standard::Find, CommandState::available()),
            (Standard::FindNext, CommandState::available()),
            (Standard::FindPrevious, CommandState::available()),
            (Standard::Replace, replacing),
            (Standard::GoToLine, CommandState::available()),
        ]);
        standards
    }

    /// Why `part` cannot be used now.
    pub(super) fn unavailable(&self, part: Part) -> Option<&'static str> {
        let none = || {
            let nothing = self.find.all.is_empty() && !self.find.is_looking();
            nothing.then_some("dukui-find-none")
        };
        match part {
            Part::Previous | Part::Next => none(),
            Part::Replace | Part::ReplaceAll if self.kind.read_only => {
                Some("dukui-field-read-only")
            }
            Part::ReplaceAll if self.find.is_looking() => Some("dukui-find-looking"),
            Part::Replace | Part::ReplaceAll => none(),
            Part::Within => {
                let selected = !self.input.editing.selections()[0].is_empty();
                (!selected && self.find.within.is_none()).then_some("dukui-field-nothing-selected")
            }
            Part::Go => {
                self.place_said(&self.find.line.text).is_none().then_some("dukui-find-no-line")
            }
            _ => None,
        }
    }

    /// Does what `event` does to the bar or by its commands. None when it
    /// is the text's.
    pub(in super::super) fn find_event(
        &mut self,
        cx: &mut EventCx<'_>,
        event: &Event,
    ) -> Option<Handled> {
        self.find.now = cx.now();
        if let Event::Standard(standard) = event {
            match standard {
                Standard::Find => self.open_find(cx, Shows::Find),
                Standard::Replace if !self.kind.read_only => self.open_find(cx, Shows::Replace),
                Standard::GoToLine => self.open_line(cx),
                Standard::FindNext => self.find_next(cx, true),
                Standard::FindPrevious => self.find_next(cx, false),
                _ => return self.hand_to_field(cx, event),
            }
            return Some(Handled::Yes);
        }
        self.find.shows?;
        match event {
            Event::Action(action) => {
                let part = cx.part().and_then(Part::of_key)?;
                match action {
                    Action::Default => self.press(cx, part),
                    _ => {
                        self.give_keyboard(cx, Some(part));
                        self.hand_to_field(cx, event);
                    }
                }
                Some(Handled::Yes)
            }
            Event::Pointer(pointer) => {
                self.point_at_bar(cx, event, pointer).then_some(Handled::Yes)
            }
            Event::Scroll(_) => None,
            Event::Key(key) if matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) => {
                self.key_in_bar(cx, event, key)
            }
            Event::Key(_) => self.find.at.map(|_| Handled::Yes),
            _ => self.hand_to_field(cx, event),
        }
    }

    /// Hands `event` to the field in use. None when the bar has not the
    /// keyboard.
    fn hand_to_field(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Option<Handled> {
        let part = self.find.at?;
        let Some(field) = self.find.field_mut(part) else { return Some(Handled::No) };
        match field.input.event(cx, event, &field.text, rules()) {
            Outcome::Changed(changes) => {
                changes.apply(&mut field.text);
                field.input.made(&field.text, &changes);
                if part == Part::Words {
                    self.words_changed();
                }
                cx.relayout();
            }
            Outcome::Ignored | Outcome::Submit | Outcome::Cancel => return Some(Handled::No),
            Outcome::Handled => cx.relayout(),
        }
        Some(Handled::Yes)
    }

    /// Looks for what the field and the switches say now, from the match or
    /// the place the person is at.
    fn words_changed(&mut self) {
        self.find.query.words.clone_from(&self.find.words.text);
        self.find.pattern = None;
        self.find.want = Some(Want::From(self.input.editing.selections()[0].range().start));
        self.find.says_count = true;
        self.look(false);
        if let Some(wrong) = self.find.wrong() {
            self.find.says_count = false;
            self.find.said.push(wrong.text());
        }
    }

    /// Opens the bar, with the word that is selected in it.
    fn open_find(&mut self, cx: &mut EventCx<'_>, shows: Shows) {
        let selection = self.input.editing.selections()[0].range();
        let is_words = (1..=WORDS).contains(&selection.len());
        if is_words && (self.current_find().is_none() || self.find.query.words.is_empty()) {
            let words = self.work.slice(selection).into_owned();
            if !words.contains(['\n', '\r']) {
                self.find.words.set(if self.find.query.pattern {
                    regex_syntax::escape(&words)
                } else {
                    words
                });
            }
        }
        let field = &mut self.find.words;
        field.input.choose(&(0..field.text.len()), &field.text);
        self.find.shows = Some(shows);
        self.give_keyboard(cx, Some(Part::Words));
        self.words_changed();
    }

    /// Opens the bar that goes to a line, at the line the cursor is on.
    fn open_line(&mut self, cx: &mut EventCx<'_>) {
        self.find.line.set(self.place_of_cursor());
        self.find.shows = Some(Shows::Line);
        self.give_keyboard(cx, Some(Part::Line));
    }

    /// Closes the bar and gives the keyboard back to the text, whose
    /// selection stays.
    fn close_find(&mut self, cx: &mut EventCx<'_>) {
        self.find.shows = None;
        self.find.hovered = None;
        self.find.pressed = None;
        self.find.want = None;
        self.give_keyboard(cx, None);
    }

    /// Gives the keyboard to `part`, or to the text.
    fn give_keyboard(&mut self, cx: &mut EventCx<'_>, part: Option<Part>) {
        self.find.at = part;
        self.leave();
        cx.relayout();
    }

    /// Goes to the next match after the cursor, or to the one before it.
    fn find_next(&mut self, cx: &mut EventCx<'_>, down: bool) {
        if self.find.query.words.is_empty() {
            self.open_find(cx, Shows::Find);
            return;
        }
        let selection = self.input.editing.selections()[0].range();
        self.find.want = Some(match (down, self.current_find()) {
            // Past the match the person is at, one with nothing in it too.
            (true, Some(_)) => Want::From(selection.end.max(selection.start + 1)),
            (true, None) => Want::From(selection.start),
            (false, _) => Want::Before(selection.start),
        });
        self.find.says_count = true;
        if self.find.stale {
            self.look(false);
        } else {
            self.settle_want();
        }
        cx.relayout();
    }

    /// What Enter in the field `part` does.
    fn press_enter(&mut self, cx: &mut EventCx<'_>, part: Part, back: bool) {
        match part {
            Part::Words => self.find_next(cx, !back),
            Part::With => self.press(cx, Part::Replace),
            _ => self.press(cx, Part::Go),
        }
    }

    /// What a key does while the bar is open. None when it is the text's.
    fn key_in_bar(
        &mut self,
        cx: &mut EventCx<'_>,
        event: &Event,
        key: &KeyEvent,
    ) -> Option<Handled> {
        let modifiers = key.modifiers();
        let plain = !modifiers.control && !modifiers.alt && !modifiers.logo;
        let named = match key.key() {
            Key::Named(named) if plain => Some(*named),
            _ => None,
        };
        if named == Some(Named::Escape) {
            self.close_find(cx);
            return Some(Handled::Yes);
        }
        let part = self.find.at?;
        match named {
            Some(Named::Tab) => {
                let mut order = self.find.placed.order();
                order.retain(|one| *one == part || self.unavailable(*one).is_none());
                let at = order.iter().position(|one| *one == part).unwrap_or(0);
                let next = if modifiers.shift { at.checked_sub(1) } else { Some(at + 1) };
                let next = next.and_then(|next| order.get(next)).copied();
                self.give_keyboard(cx, next);
            }
            Some(Named::Enter) if self.find.field(part).is_some() => {
                self.press_enter(cx, part, modifiers.shift);
            }
            Some(Named::Enter | Named::Space) if self.find.field(part).is_none() => {
                self.press(cx, part);
            }
            // A key that is nothing to the bar may be a shortcut.
            _ => return self.hand_to_field(cx, event),
        }
        Some(Handled::Yes)
    }

    /// What the pointer does on the bar.
    fn point_at_bar(
        &mut self,
        cx: &mut EventCx<'_>,
        event: &Event,
        pointer: &PointerEvent,
    ) -> bool {
        let at = pointer.position();
        // A drag that began in a field stays that field's.
        if self.find.field_in_use().is_some_and(|field| field.input.dragging()) {
            return self.hand_to_field(cx, event).is_some();
        }
        let in_bar = at.y < self.find_height();
        let part = if in_bar { self.find.placed.at(at) } else { None };
        if std::mem::replace(&mut self.find.hovered, part) != part {
            cx.repaint();
            match part {
                Some(part) => self.rest_on_part(part),
                None => self.leave(),
            }
        }
        let primary = pointer.button() == Some(PointerButton::Primary);
        match pointer.phase() {
            PointerPhase::Down if !in_bar => {
                if primary && self.find.at.is_some() {
                    self.give_keyboard(cx, None);
                }
                false
            }
            PointerPhase::Down => {
                if let Some(part) = part {
                    if self.find.field(part).is_some() {
                        self.give_keyboard(cx, Some(part));
                        self.hand_to_field(cx, event);
                    } else if primary {
                        self.find.pressed = Some(part);
                        cx.repaint();
                    }
                }
                true
            }
            PointerPhase::Up => {
                let Some(pressed) = self.find.pressed.take() else { return in_bar };
                cx.repaint();
                if part == Some(pressed) {
                    self.press(cx, pressed);
                }
                true
            }
            PointerPhase::Leave | PointerPhase::Cancel => {
                self.find.hovered = None;
                self.find.pressed = None;
                false
            }
            _ => {
                if part.is_some_and(|part| self.find.field(part).is_some()) {
                    cx.set_cursor(dukui_platform::CursorShape::Text);
                }
                in_bar && !self.input.dragging()
            }
        }
    }

    /// Rests the pointer on `part`, whose tip names it where it has no
    /// words, and says why where it cannot be used.
    fn rest_on_part(&mut self, part: Part) {
        let no_words = matches!(part, Part::Previous | Part::Next | Part::Close);
        let says = self.unavailable(part).or(no_words.then(|| part.name()));
        match (says, self.find.placed.place(part)) {
            (Some(says), Some(place)) => self.rest_on_words(place, Text::message(says)),
            _ => self.leave(),
        }
    }

    /// Does what `part` does.
    fn press(&mut self, cx: &mut EventCx<'_>, part: Part) {
        cx.relayout();
        if let Some(reason) = self.unavailable(part) {
            cx.announce(Text::message(reason));
            return;
        }
        match part {
            Part::Case => self.find.query.case ^= true,
            Part::Whole => self.find.query.whole ^= true,
            Part::Pattern => self.find.query.pattern ^= true,
            Part::Within => {
                self.find.within = match self.find.within {
                    Some(_) => None,
                    None => Some(self.input.editing.selections()[0].range()),
                };
            }
            Part::Previous => self.find_next(cx, false),
            Part::Next => self.find_next(cx, true),
            Part::Close => self.close_find(cx),
            Part::Replace => self.replace_one(cx),
            Part::ReplaceAll => self.replace_all(cx),
            Part::Go => self.go_to_place(cx),
            Part::Words | Part::With | Part::Line => self.give_keyboard(cx, Some(part)),
        }
        if part.is_switch() {
            self.words_changed();
        }
    }

    /// Goes to the line and the column the field says.
    fn go_to_place(&mut self, cx: &mut EventCx<'_>) {
        let Some(at) = self.place_said(&self.find.line.text) else { return };
        self.close_find(cx);
        let before = self.input.scroll().y;
        self.input.go_to(cx, &self.work, Selection::caret(at));
        self.open_at_cursor();
        self.in_the_middle(before);
        self.moved_into(cx);
        let line = (self.line_of_cursor() + 1) as f64;
        cx.announce(Text::message("dukui-find-at-line").arg("line", line));
    }

    /// Whether the match `at` is one in the text as it is, which an edit may
    /// have changed since the search.
    fn still_matches(&self, at: usize) -> bool {
        let regex = self.find.regex().filter(|_| self.find.is_looking());
        regex.is_none_or(|regex| matches(self.work.rope(), regex, &self.find.all[at]))
    }

    /// What is put in place of each of `finds`.
    fn replacements(&self, finds: &[std::ops::Range<usize>]) -> Vec<Change> {
        let Some(regex) = self.find.regex() else { return Vec::new() };
        let mut with = self.find.with.text.clone();
        let mut groups = false;
        if self.find.query.pattern {
            with = unescaped(&with, &self.line_break(0));
            groups = with.contains('$');
        }
        let rope = self.work.rope();
        let text = |find: &std::ops::Range<usize>| {
            if groups { replacement(rope, regex, find, &with) } else { with.clone() }
        };
        finds.iter().map(|find| Change { range: find.clone(), text: text(find) }).collect()
    }

    /// Replaces the match the person is at and goes to the next; without
    /// one, goes to the next.
    fn replace_one(&mut self, cx: &mut EventCx<'_>) {
        let Some(at) = self.current_find().filter(|at| self.still_matches(*at)) else {
            return self.find_next(cx, true);
        };
        let changes = self.replacements(&self.find.all[at..=at]);
        let Some(first) = changes.first() else { return };
        // An empty match is not found again where it was.
        let empty = usize::from(first.range.is_empty());
        let after = first.range.start + first.text.len();
        let made = Made { changes, after: Some(Selection::caret(after)) };
        self.make(cx, made, EditKind::Replace);
        self.find.want = Some(Want::From(after + empty));
        self.find.says_count = true;
        self.refresh_finds();
        self.settle_want();
    }

    /// Replaces every match, as one edit.
    fn replace_all(&mut self, cx: &mut EventCx<'_>) {
        let changes = self.replacements(&self.find.all);
        let count = changes.len();
        let head = self.input.editing.selections()[0].range().start;
        let after = super::super::marks::Moves::new(&changes).map(head, false);
        let made = Made { changes, after: Some(Selection::caret(after)) };
        self.make(cx, made, EditKind::Replace);
        self.refresh_finds();
        self.find.said.push(Text::message("dukui-find-replaced").arg("count", count as f64));
    }
}
