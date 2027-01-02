// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the find bar has in an editor and not over a text that is only read:
//! Replace, and the line to go to. [`EditorWidget::find_command`] opens the
//! bar for them.

use std::ops::Range;

use dukui_text::edit::{Change, Selection, Source};

use super::super::super::find_bar::{self, Part, Searchable, Shows, Want, matches, replacement};
use super::super::marks::Moves;
use super::super::typing::Made;
use super::super::widget::EditorWidget;
use crate::document::EditKind;
use crate::standard::Standard;
use crate::widget::EventCx;
use crate::{CommandState, Text};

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

impl EditorWidget {
    /// The commands of the find bar, and those of the field in use.
    pub(in super::super) fn find_standards(&self) -> Vec<(Standard, CommandState)> {
        let replacing = if self.kind.read_only {
            CommandState::unavailable(Text::message("dukui-field-read-only"))
        } else {
            CommandState::available()
        };
        let mut standards = find_bar::standards(&self.find);
        standards.push((Standard::Replace, replacing));
        standards.push((Standard::GoToLine, CommandState::available()));
        standards
    }

    /// Opens the bar for `standard`, when it is a command of an editor's bar
    /// alone.
    pub(in super::super) fn find_command(
        &mut self,
        cx: &mut EventCx<'_>,
        standard: Standard,
    ) -> bool {
        match standard {
            Standard::Replace if !self.kind.read_only => {
                find_bar::open(self, cx, Shows::Replace);
            }
            Standard::GoToLine => {
                let place = self.place_of_cursor();
                self.find.line.set(place);
                self.find.shows = Some(Shows::Line);
                find_bar::give_keyboard(self, cx, Some(Part::Line));
            }
            _ => return false,
        }
        true
    }

    /// Goes to the line and the column the field says.
    pub(super) fn go_to_place(&mut self, cx: &mut EventCx<'_>) {
        let Some(at) = self.place_said() else { return };
        find_bar::close(self, cx);
        let before = self.input.scroll().y;
        self.input.go_to(cx, &self.work, Selection::caret(at));
        self.open_at_cursor();
        self.in_the_middle(before);
        self.moved_into(cx);
        let line = (self.line_of_cursor() + 1) as f64;
        cx.announce(Text::message("dukui-find-at-line").arg("line", line));
    }

    /// The place `line:column` of the document, each counted from 1 and held
    /// to the text, that the field says.
    pub(super) fn place_said(&self) -> Option<usize> {
        let mut parts = self.find.line.text.split([':', ',']).map(str::trim);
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

    /// Whether the match `at` is one in the text as it is, which an edit may
    /// have changed since the search.
    fn still_matches(&self, at: usize) -> bool {
        let regex = self.find.regex().filter(|_| self.found.is_looking());
        regex.is_none_or(|regex| matches(self.work.rope(), regex, &self.found.all[at]))
    }

    /// What is put in place of each of `finds`.
    fn replacements(&self, finds: &[Range<usize>]) -> Vec<Change> {
        let Some(regex) = self.find.regex() else { return Vec::new() };
        let mut with = self.find.with.text.clone();
        let mut groups = false;
        if self.find.query.pattern {
            with = unescaped(&with, &self.line_break(0));
            groups = with.contains('$');
        }
        let rope = self.work.rope();
        let text = |find: &Range<usize>| {
            if groups { replacement(rope, regex, find, &with) } else { with.clone() }
        };
        finds.iter().map(|find| Change { range: find.clone(), text: text(find) }).collect()
    }

    /// Replaces the match the person is at and goes to the next; without
    /// one, goes to the next.
    pub(super) fn replace_one(&mut self, cx: &mut EventCx<'_>) {
        self.find.says_count = true;
        let Some(at) = self.current_find().filter(|at| self.still_matches(*at)) else {
            return self.go_to_find(true);
        };
        let changes = self.replacements(&self.found.all[at..=at]);
        let Some(first) = changes.first() else { return };
        // An empty match is not found again where it was.
        let empty = usize::from(first.range.is_empty());
        let after = first.range.start + first.text.len();
        let made = Made { changes, after: Some(Selection::caret(after)) };
        self.make(cx, made, EditKind::Replace);
        self.found.want = Some(Want::From(after + empty));
        self.refresh_finds();
        self.settle_want();
    }

    /// Replaces every match, as one edit.
    pub(super) fn replace_all(&mut self, cx: &mut EventCx<'_>) {
        let changes = self.replacements(&self.found.all);
        let count = changes.len();
        let head = self.input.editing.selections()[0].range().start;
        let after = Moves::new(&changes).map(head, false);
        let made = Made { changes, after: Some(Selection::caret(after)) };
        self.make(cx, made, EditKind::Replace);
        self.refresh_finds();
        self.find.say(Text::message("dukui-find-replaced").arg("count", count as f64));
    }
}
