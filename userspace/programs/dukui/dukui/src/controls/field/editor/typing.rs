// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What typing does in a code editor besides putting letters in (section
//! 14.9 of the design): Enter keeps the indentation and goes on with a list,
//! Tab indents, a bracket brings its pair, and the commands on whole lines
//! move, copy, delete and comment them.
//!
//! Each makes one [`Change`] or several of the document as the editor has
//! it, which go the way typed text does, so one undo takes each back. When
//! a key does the wrong one, start at `EditorWidget::type_in`; when the
//! cursor stands in the wrong place after one, at `EditorWidget::make`.

use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_text::edit::{Change, ChangeKind, Intent, Selection, Source};

use super::widget::EditorWidget;
use crate::document::{EditKind, TextDocument};
use crate::standard::Standard;
use crate::widget::{Event, EventCx, KeyEvent, KeyPhase};

/// How many lines of a document say how it is indented, and how many bytes
/// of each are read.
const SAMPLE: usize = 10_000;
const SAMPLE_BYTES: usize = 256;

/// The widest indentation of spaces that is one level: as wide as a tab
/// ever is.
const WIDEST: u8 = 8;

/// How many bytes each way a bracket's pair is looked for: a farther one is
/// screens away, and the search runs at each move of the cursor.
const PAIR_REACH: usize = 64 * 1024;

/// The brackets that are marked with their pair, and after an opening one
/// of which Enter adds a level.
const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// What one level of indentation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Indent {
    /// This many spaces, from 1 to 8.
    Spaces(u8),
    /// A tab, which shows as wide as four letters.
    Tabs,
}

impl Default for Indent {
    fn default() -> Indent {
        Indent::Spaces(4)
    }
}

impl Indent {
    /// How `document` is indented, by the steps between its lines: a tab, or
    /// the number of spaces most lines go in by. Four spaces where nothing
    /// says.
    #[must_use]
    pub fn of(document: &TextDocument) -> Indent {
        let mut tabs = 0_usize;
        let mut steps = [0_usize; WIDEST as usize + 1];
        let mut before = 0;
        for line in document.line_bytes_from(0).take(SAMPLE) {
            let mut start = line.take(SAMPLE_BYTES);
            let mut spaces = 0_usize;
            let first = loop {
                match start.next() {
                    Some(b' ') => spaces += 1,
                    first => break first,
                }
            };
            if spaces == 0 && first == Some(b'\t') {
                tabs += 1;
                continue;
            }
            if first.is_none() {
                continue;
            }
            // One space is how the lines of a comment are set, and no step.
            if let Some(step) =
                steps.get_mut(spaces.saturating_sub(before)).filter(|_| spaces > before + 1)
            {
                *step += 1;
            }
            before = spaces;
        }
        let (width, most) = steps
            .iter()
            .enumerate()
            .max_by_key(|(width, count)| (**count, usize::MAX - width))
            .unwrap_or((0, &0));
        if tabs > steps.iter().sum() {
            Indent::Tabs
        } else if *most > 0 {
            Indent::Spaces(u8::try_from(width).unwrap_or(WIDEST))
        } else {
            Indent::default()
        }
    }

    /// How many columns wide a level is.
    pub(super) fn columns(self) -> u8 {
        match self {
            Indent::Spaces(spaces) => spaces.clamp(1, WIDEST),
            Indent::Tabs => 4,
        }
    }

    /// The text of one level.
    fn text(self) -> String {
        match self {
            Indent::Spaces(_) => " ".repeat(usize::from(self.columns())),
            Indent::Tabs => "\t".to_owned(),
        }
    }
}

/// Whether the line after a line that ends so is one level further in.
type IndentsAfter = Rc<dyn Fn(&str) -> bool>;

/// How the text of a code editor is typed, as the app says it.
#[derive(Clone, Default)]
pub(super) struct Typing {
    pub(super) indent: Indent,
    pub(super) pairs: Vec<(char, char)>,
    pub(super) comments: Comments,
    pub(super) lists: bool,
    pub(super) indents_after: Option<IndentsAfter>,
}

/// What makes a line or a part a comment.
#[derive(Clone, Default)]
pub(super) struct Comments {
    pub(super) line: Option<String>,
    pub(super) block: Option<(String, String)>,
}

/// The spaces and tabs `line` starts with.
fn blank(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// The sign of the list item `line` is, with the room around it, and the
/// one the next item has: a dash, a star, a plus, a number, and a box to
/// tick after one of them.
fn list_sign(line: &str) -> Option<(&str, String)> {
    let start = blank(line).len();
    let rest = &line[start..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (sign, next) = if digits > 0 {
        let after = rest[digits..].chars().next().filter(|after| matches!(after, '.' | ')'))?;
        // A number this long is no item's.
        let number: u32 = rest[..digits].parse().ok()?;
        (digits + 1, format!("{}{after}", number.checked_add(1)?))
    } else {
        let sign = rest.chars().next().filter(|sign| matches!(sign, '-' | '*' | '+'))?;
        (1, sign.to_string())
    };
    let gap = rest[sign..].bytes().take_while(|byte| *byte == b' ').count();
    if gap == 0 {
        return None;
    }
    let mut end = start + sign + gap;
    let mut next = format!("{}{next}{}", blank(line), " ".repeat(gap));
    if ["[ ] ", "[x] ", "[X] "].iter().any(|tick| line[end..].starts_with(tick)) {
        end += 4;
        next.push_str("[ ] ");
    }
    Some((&line[..end], next))
}

/// Changes made together, with where the selections are after them when that
/// is not where the changes leave them.
pub(super) struct Made {
    pub(super) changes: Vec<Change>,
    pub(super) after: Option<Selection>,
}

impl EditorWidget {
    fn typing(&self) -> Typing {
        self.kind.code.as_ref().map_or_else(Typing::default, |code| code.typing.clone())
    }

    /// Does what `event` does otherwise in code than in other text. Returns
    /// whether it did.
    pub(super) fn type_in(&mut self, cx: &mut EventCx<'_>, event: &Event) -> bool {
        if self.kind.read_only || self.input.editing.composition().is_some() {
            return false;
        }
        match event {
            Event::Key(key) => self.key_in(cx, key),
            Event::Text(text) => {
                let mut letters = text.chars();
                match (letters.next(), letters.next()) {
                    (Some(letter), None) => self.letter_in(cx, letter),
                    _ => false,
                }
            }
            Event::Standard(standard) => {
                let made = match standard {
                    Standard::MoveLineUp => self.lines_moved(false),
                    Standard::MoveLineDown => self.lines_moved(true),
                    Standard::Duplicate => Some(self.lines_twice()),
                    Standard::DeleteLine => Some(self.lines_deleted()),
                    Standard::ToggleComment => self.commented(),
                    _ => return false,
                };
                if let Some(made) = made {
                    self.make(cx, made, EditKind::Format(*standard));
                }
                true
            }
            _ => false,
        }
    }

    fn key_in(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> bool {
        let held = key.modifiers();
        if !matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat)
            || held.control
            || held.alt
            || held.logo
        {
            return false;
        }
        let (made, kind) = match key.key() {
            Key::Named(Named::Tab) if held.shift => {
                (self.indented(false), EditKind::Format(Standard::Outdent))
            }
            Key::Named(Named::Tab) => {
                let selection = self.selection();
                let line = self.work.paragraph(selection.start);
                if selection.end > line.end {
                    (self.indented(true), EditKind::Format(Standard::Indent))
                } else {
                    let to_stop = self.to_next_stop(selection.start);
                    return self.put(cx, to_stop);
                }
            }
            Key::Named(Named::Enter) if !held.shift => return self.enter(cx),
            Key::Named(Named::Backspace) => {
                let Some(pair) = self.empty_pair() else { return false };
                let gone = Change { range: pair, text: String::new() };
                (Some(Made { changes: vec![gone], after: None }), EditKind::Delete)
            }
            _ => return false,
        };
        if let Some(made) = made {
            self.make(cx, made, kind);
        }
        true
    }

    /// The bytes selected.
    fn selection(&self) -> Range<usize> {
        self.input.editing.selections()[0].range()
    }

    /// `range` selected the way the selection is, from its start on or from
    /// its end back.
    fn as_selected(&self, range: Range<usize>) -> Selection {
        let selection = self.input.editing.selections()[0];
        if selection.head < selection.anchor {
            Selection::new(range.end, range.start)
        } else {
            Selection::new(range.start, range.end)
        }
    }

    /// The letter before `at` and the one after it.
    fn letters_around(&self, at: usize) -> (Option<char>, Option<char>) {
        let line = self.work.paragraph(at);
        let start = Source::floor_char(&self.work, at.saturating_sub(4).max(line.start));
        let end = Source::floor_char(&self.work, (at + 4).min(line.end)).max(at);
        let before = self.work.slice(start..at).chars().next_back();
        let after = self.work.slice(at..end).chars().next();
        (before, after)
    }

    /// The start of the text `range`, at most `most` bytes of it and whole
    /// letters.
    fn start_of(&self, range: &Range<usize>, most: usize) -> Cow<'_, str> {
        let end = Source::floor_char(&self.work, range.end.min(range.start + most));
        self.work.slice(range.start..end)
    }

    /// The bracket and its pair with the cursor between them and nothing
    /// else.
    fn empty_pair(&self) -> Option<Range<usize>> {
        let selection = self.selection();
        let at = selection.is_empty().then_some(selection.start)?;
        let (Some(before), Some(after)) = self.letters_around(at) else { return None };
        let pairs = &self.kind.code.as_ref()?.typing.pairs;
        pairs.contains(&(before, after)).then(|| at - before.len_utf8()..at + after.len_utf8())
    }

    /// Types `letter` where it is a bracket: an opening one brings its pair
    /// or goes around what is selected, and a closing one that is there
    /// already is gone past.
    fn letter_in(&mut self, cx: &mut EventCx<'_>, letter: char) -> bool {
        let typing = self.typing();
        let selection = self.selection();
        let (before, after) = self.letters_around(selection.start);
        let closes = typing.pairs.iter().any(|(_, close)| *close == letter);
        if closes && selection.is_empty() && after == Some(letter) {
            let past = selection.start + letter.len_utf8();
            self.input.go_to(cx, &self.work, Selection::caret(past));
            return true;
        }
        if let Some((_, close)) = typing.pairs.iter().find(|(open, _)| *open == letter) {
            let put = |at: usize, letter: char| Change { range: at..at, text: letter.to_string() };
            let within = selection.start + letter.len_utf8();
            if !selection.is_empty() {
                let made = Made {
                    changes: vec![put(selection.start, letter), put(selection.end, *close)],
                    after: Some(self.as_selected(within..within + selection.len())),
                };
                self.make(cx, made, EditKind::Typing);
                return true;
            }
            // A quote after a letter is an apostrophe, or ends a text.
            let quote = *close == letter && before.is_some_and(char::is_alphanumeric);
            let free = after.is_none_or(|after| {
                after.is_whitespace() || typing.pairs.iter().any(|(_, close)| *close == after)
            });
            if free && !quote {
                let both = Change {
                    range: selection.start..selection.start,
                    text: [letter, *close].iter().collect(),
                };
                let after = Some(Selection::caret(within));
                self.make(cx, Made { changes: vec![both], after }, EditKind::Typing);
                return true;
            }
        }
        // A closing bracket alone on its line goes out a level.
        if BRACKETS.iter().any(|(_, close)| *close == letter) && selection.is_empty() {
            let line = self.work.paragraph(selection.start);
            let first = self.start_of(&(line.start..selection.start), SAMPLE).into_owned();
            let is_all = first.len() == selection.start - line.start;
            if is_all && !first.is_empty() && blank(&first) == first {
                let less = without_level(&first, typing.indent);
                let change =
                    Change { range: line.start + less..selection.start, text: letter.to_string() };
                self.make(cx, Made { changes: vec![change], after: None }, EditKind::Typing);
                return true;
            }
        }
        false
    }

    /// The line break the text has around `at`.
    pub(super) fn line_break(&self, at: usize) -> String {
        let line = self.work.paragraph(at);
        let gap = Source::break_at(&self.work, line.end);
        let range = if gap > 0 {
            line.end..line.end + gap
        } else {
            line.start - Source::break_before(&self.work, line.start)..line.start
        };
        let found = self.work.slice(range);
        if found.is_empty() { "\n".to_owned() } else { found.into_owned() }
    }

    /// Types a line break, with what the line after it starts with.
    fn enter(&mut self, cx: &mut EventCx<'_>) -> bool {
        let typing = self.typing();
        let selection = self.selection();
        let line = self.work.paragraph(selection.start);
        // The start of a line of megabytes says how it is indented.
        let from = Source::floor_char(&self.work, selection.start.saturating_sub(SAMPLE));
        let start = self.start_of(&(line.start..selection.start), SAMPLE).into_owned();
        let before = self.work.slice(line.start.max(from)..selection.start).into_owned();
        let line_break = self.line_break(selection.start);
        if typing.lists
            && let Some((sign, next)) = list_sign(&start)
        {
            if self.start_of(&line, SAMPLE).trim_end() == sign.trim_end() {
                // An item with nothing in it ends the list.
                let gone = Change { range: line.clone(), text: String::new() };
                self.make(cx, Made { changes: vec![gone], after: None }, EditKind::Typing);
                return true;
            }
            return self.put(cx, line_break + &next);
        }
        let kept = blank(&start).to_owned();
        let said = before.trim_end();
        let opened = said
            .chars()
            .next_back()
            .and_then(|last| BRACKETS.iter().find(|(open, _)| *open == last));
        let deeper = opened.is_some() || typing.indents_after.is_some_and(|says| says(said));
        if !deeper {
            return self.put(cx, line_break + &kept);
        }
        let level = format!("{line_break}{kept}{}", typing.indent.text());
        let (_, after) = self.letters_around(selection.end);
        if let Some((_, close)) = opened
            && after == Some(*close)
        {
            // The closing bracket goes to a line of its own.
            let caret = Selection::caret(selection.start + level.len());
            let change = Change { range: selection, text: format!("{level}{line_break}{kept}") };
            self.make(cx, Made { changes: vec![change], after: Some(caret) }, EditKind::Typing);
            return true;
        }
        self.put(cx, level)
    }

    /// Types `text` in place of the selection.
    fn put(&mut self, cx: &mut EventCx<'_>, text: String) -> bool {
        if let Some(changes) = self.input.intend(cx, &self.work, Intent::Type(text)) {
            self.commit(cx, &changes, None);
        }
        true
    }

    /// Makes `made`, one edit of the kind `kind`.
    pub(super) fn make(&mut self, cx: &mut EventCx<'_>, made: Made, kind: EditKind) {
        let core = match kind {
            EditKind::Typing => ChangeKind::Typing,
            EditKind::Delete => ChangeKind::Delete,
            EditKind::Replace => ChangeKind::Replace,
            _ => ChangeKind::Format,
        };
        let intent = Intent::Replace(made.changes, core);
        let Some(changes) = self.input.intend(cx, &self.work, intent) else { return };
        self.commit(cx, &changes, Some(kind));
        if let Some(after) = made.after {
            self.input.go_to(cx, &self.work, after);
        }
    }

    /// The spaces or the tab from `at` to the next stop.
    fn to_next_stop(&self, at: usize) -> String {
        let indent = self.typing().indent;
        let width = usize::from(indent.columns());
        match indent {
            Indent::Tabs => "\t".to_owned(),
            Indent::Spaces(_) => {
                let line = self.work.paragraph(at);
                let from =
                    Source::floor_char(&self.work, line.start.max(at.saturating_sub(SAMPLE)));
                let column = self.work.slice(from..at).chars().fold(0, |column, letter| {
                    if letter == '\t' { (column / width + 1) * width } else { column + 1 }
                });
                " ".repeat(width - column % width)
            }
        }
    }

    /// The lines the selection is on: one that it only reaches the start of
    /// is not.
    fn lines_selected(&self) -> Vec<Range<usize>> {
        let selection = self.selection();
        let mut lines = vec![self.work.paragraph(selection.start)];
        loop {
            let end = lines[lines.len() - 1].end;
            let next = end + Source::break_at(&self.work, end);
            if next == end || next >= selection.end {
                return lines;
            }
            lines.push(self.work.paragraph(next));
        }
    }

    /// The lines selected one level further in, or out.
    fn indented(&self, deeper: bool) -> Option<Made> {
        let indent = self.typing().indent;
        let level = indent.text();
        let change = |line: Range<usize>| {
            let at = line.start;
            if deeper {
                return (!line.is_empty()).then(|| Change { range: at..at, text: level.clone() });
            }
            let start = self.start_of(&line, 2 * usize::from(WIDEST));
            let gone = first_level(blank(&start), indent);
            (gone > 0).then(|| Change { range: at..at + gone, text: String::new() })
        };
        let changes: Vec<Change> = self.lines_selected().into_iter().filter_map(change).collect();
        let first = changes.first()?;
        let selection = self.selection();
        if deeper && selection.start == first.range.start && !selection.is_empty() {
            // What was selected from a line's start still is.
            let more = changes.len() * level.len();
            let after = self.as_selected(selection.start..selection.end + more);
            return Some(Made { changes, after: Some(after) });
        }
        Some(Made { changes, after: None })
    }

    /// The lines selected moved over the one before them, or after.
    fn lines_moved(&self, down: bool) -> Option<Made> {
        let lines = self.lines_selected();
        let whole = lines[0].start..lines[lines.len() - 1].end;
        let selection = self.input.editing.selections()[0];
        let shifted = |by: isize| {
            Selection::new(
                selection.anchor.saturating_add_signed(by),
                selection.head.saturating_add_signed(by),
            )
        };
        let (gone, put, by) = if down {
            let gap = Source::break_at(&self.work, whole.end);
            let next = (gap > 0).then(|| self.work.paragraph(whole.end + gap))?;
            let line_break = self.work.slice(whole.end..whole.end + gap);
            let text = format!("{}{line_break}", self.work.slice(next.clone()));
            let by = text.len().cast_signed();
            (whole.end..next.end, Change { range: whole.start..whole.start, text }, by)
        } else {
            let gap = Source::break_before(&self.work, whole.start);
            let before = (gap > 0).then(|| self.work.paragraph(whole.start - gap))?;
            let line_break = self.work.slice(whole.start - gap..whole.start);
            let text = format!("{line_break}{}", self.work.slice(before.clone()));
            let by = -text.len().cast_signed();
            (before.start..whole.start, Change { range: whole.end..whole.end, text }, by)
        };
        let changes = vec![Change { range: gone, text: String::new() }, put];
        Some(Made { changes, after: Some(shifted(by)) })
    }

    /// The lines selected once more after themselves, with the selection on
    /// the new ones.
    fn lines_twice(&self) -> Made {
        let lines = self.lines_selected();
        let whole = lines[0].start..lines[lines.len() - 1].end;
        let text = format!("{}{}", self.line_break(whole.end), self.work.slice(whole.clone()));
        let selection = self.input.editing.selections()[0];
        let after = Selection::new(selection.anchor + text.len(), selection.head + text.len());
        let change = Change { range: whole.end..whole.end, text };
        Made { changes: vec![change], after: Some(after) }
    }

    /// The lines selected gone, with one of their line breaks.
    fn lines_deleted(&self) -> Made {
        let lines = self.lines_selected();
        let whole = lines[0].start..lines[lines.len() - 1].end;
        let gap = Source::break_at(&self.work, whole.end);
        let range = if gap > 0 {
            whole.start..whole.end + gap
        } else {
            whole.start - Source::break_before(&self.work, whole.start)..whole.end
        };
        let gone = Change { range, text: String::new() };
        Made { changes: vec![gone], after: None }
    }

    /// The lines selected made a comment, or no longer one when all of them
    /// are.
    fn commented(&self) -> Option<Made> {
        let comments = self.typing().comments;
        let lines = self.lines_selected();
        let Some(sign) = comments.line else {
            let (open, close) = comments.block?;
            return Some(self.commented_around(&open, &close));
        };
        let starts: Vec<(usize, String)> = lines
            .iter()
            .map(|line| (line.start, self.start_of(line, SAMPLE).into_owned()))
            .filter(|(_, text)| lines.len() == 1 || !text.trim().is_empty())
            .collect();
        let all = starts.iter().all(|(_, text)| text[blank(text).len()..].starts_with(&sign));
        let depth = starts.iter().map(|(_, text)| blank(text).len()).min()?;
        let change = |(at, text): &(usize, String)| {
            if all {
                let from = blank(text).len();
                let after = &text[from + sign.len()..];
                let room = usize::from(after.starts_with(' '));
                let range = at + from..at + from + sign.len() + room;
                return Change { range, text: String::new() };
            }
            Change { range: at + depth..at + depth, text: format!("{sign} ") }
        };
        Some(Made { changes: starts.iter().map(change).collect(), after: None })
    }

    /// What is selected, or its line, between `open` and `close`, or no
    /// longer between them.
    fn commented_around(&self, open: &str, close: &str) -> Made {
        let selection = self.selection();
        let whole = if selection.is_empty() {
            let line = self.work.paragraph(selection.start);
            let text = self.work.slice(line.clone());
            line.start + blank(&text).len()..line.end
        } else {
            selection
        };
        let text = self.work.slice(whole.clone());
        let gone = |range: Range<usize>| Change { range, text: String::new() };
        let mut after = None;
        let changes = if text.len() >= open.len() + close.len()
            && text.starts_with(open)
            && text.ends_with(close)
        {
            let within = &text[open.len()..text.len() - close.len()];
            let before = usize::from(within.starts_with(' '));
            let behind = usize::from(within.len() > 1 && within.ends_with(' '));
            vec![
                gone(whole.start..whole.start + open.len() + before),
                gone(whole.end - close.len() - behind..whole.end),
            ]
        } else {
            // The cursor stays inside.
            let by = |at: usize| if at < whole.start { at } else { at + open.len() + 1 };
            let selection = self.input.editing.selections()[0];
            after = Some(Selection::new(by(selection.anchor), by(selection.head)));
            vec![
                Change { range: whole.start..whole.start, text: format!("{open} ") },
                Change { range: whole.end..whole.end, text: format!(" {close}") },
            ]
        };
        Made { changes, after }
    }

    /// Finds the bracket the cursor is at, the one before it first, and its
    /// pair.
    pub(super) fn find_brackets(&mut self) {
        let head = self.input.editing.selections()[0].head;
        let (before, after) = self.letters_around(head);
        let at = |letter: Option<char>, at: Option<usize>| Some((letter?, at?));
        let here = [at(before, head.checked_sub(1)), at(after, Some(head))];
        self.brackets = here.into_iter().flatten().find_map(|(letter, at)| {
            let of = |(open, close): &(char, char)| {
                (*open == letter)
                    .then_some((*close, true))
                    .or((*close == letter).then_some((*open, false)))
            };
            let (pair, forward) = BRACKETS.iter().find_map(of)?;
            Some([at, self.pair_of(at, letter, pair, forward)?])
        });
    }

    /// Where the `pair` of the bracket `letter` at `at` is, `forward` of it
    /// or before it.
    fn pair_of(&self, at: usize, letter: char, pair: char, forward: bool) -> Option<usize> {
        let mut depth = 0_usize;
        let mut closes = |found: u8| {
            // The brackets are one byte each, which no part of another
            // letter is.
            if char::from(found) == letter {
                depth += 1;
            } else if char::from(found) == pair {
                depth -= 1;
                return depth == 0;
            }
            false
        };
        if forward {
            let end = Source::floor_char(&self.work, (at + PAIR_REACH).min(self.work.len()));
            let text = self.work.slice(at..end);
            text.bytes().position(&mut closes).map(|found| at + found)
        } else {
            let start = Source::floor_char(&self.work, at.saturating_sub(PAIR_REACH));
            let text = self.work.slice(start..at + 1);
            text.bytes().rposition(closes).map(|found| start + found)
        }
    }
}

/// How many bytes `blank` keeps when its last level of `indent` goes.
fn without_level(blank: &str, indent: Indent) -> usize {
    if blank.ends_with('\t') {
        return blank.len() - 1;
    }
    let spaces = blank.bytes().rev().take_while(|byte| *byte == b' ').count();
    blank.len() - spaces.min(usize::from(indent.columns()))
}

/// How many bytes the first level of `indent` in `blank` takes: a tab, with
/// the spaces before it that do not reach the stop it goes to, or spaces.
fn first_level(blank: &str, indent: Indent) -> usize {
    let level = usize::from(indent.columns());
    let spaces = blank.bytes().take_while(|byte| *byte == b' ').count();
    if spaces < level && blank[spaces..].starts_with('\t') { spaces + 1 } else { spaces.min(level) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_says_how_it_is_indented() {
        for (text, indent) in [
            ("", Indent::Spaces(4)),
            ("a\nb\n", Indent::Spaces(4)),
            ("a\n  b\n    c\n  d\n", Indent::Spaces(2)),
            ("a\n\tb\n\t\tc\n", Indent::Tabs),
            ("/*\n * a\n */\na\n    b\n", Indent::Spaces(4)),
            ("a\n        b\na\n        b\n", Indent::Spaces(8)),
        ] {
            assert_eq!(Indent::of(&TextDocument::from(text)), indent, "{text:?}");
        }
    }

    #[test]
    fn a_list_goes_on_with_the_sign_it_has() {
        for (line, sign, next) in [
            ("- milk", "- ", "- "),
            ("  * milk", "  * ", "  * "),
            ("9. milk", "9. ", "10. "),
            ("3)  milk", "3)  ", "4)  "),
            ("- [x] milk", "- [x] ", "- [ ] "),
        ] {
            assert_eq!(list_sign(line), Some((sign, next.to_owned())), "{line:?}");
        }
        for line in ["milk", "-milk", "1.5 l", "2026", "", "99999999999. x"] {
            assert_eq!(list_sign(line), None, "{line:?}");
        }
    }
}
