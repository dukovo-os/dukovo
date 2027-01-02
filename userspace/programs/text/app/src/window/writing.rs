// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is done to the text: edits, tidying up, line endings and
//! indentation (design sections 4, 6.2 and 7.4). Each act is one edit and so
//! one step of undo with the name of its command.

use std::ops::Range;

use dukui::document::LineEnding;
use dukui::prelude::*;
use dukui::{Edit, EditKind, TextDocument};
use text_checks::NotTidied;

use super::{Editor, EditorCommand, TEXT};
use crate::clients::changes::as_checked;
use crate::file::Form;

/// The longest text that is compared with the one in the file, to see that
/// the person took a change back. A longer one counts as changed until it
/// is saved, since each key would go over all of it.
const COMPARED: usize = 4 * 1024 * 1024;

/// Whether two texts are the same.
pub(super) fn same(one: &TextDocument, other: &TextDocument) -> bool {
    one.revision() == other.revision()
        || one.len() == other.len()
            && one.len() <= COMPARED
            && one.chunks().flat_map(str::bytes).eq(other.chunks().flat_map(str::bytes))
}

/// The edits that tidy up a text, or why there are none.
type Tidying = Result<Vec<(Range<usize>, String)>, NotTidied>;

impl Editor {
    /// Edits the text. The inverse is a step of undo.
    pub(super) fn edit(&mut self, edit: Edit, cx: &mut Cx<Editor>) {
        if edit.ranges().is_empty() {
            return;
        }
        let mut content = self.doc.edit();
        let edited = content.text.apply(edit);
        content.in_one_line = None;
        drop(content);
        if let Ok(inverse) = edited {
            cx.undo(EditorCommand::Edit(inverse));
            self.text_changed();
            if self.doc.saves_itself() && cx.origin().is_person() {
                // The person went on from what the client did.
                self.by_client = None;
            }
        }
    }

    /// The text is edited: has the colors follow it, and ends the check of
    /// what it was.
    pub(super) fn text_changed(&mut self) {
        let text = self.text();
        self.seen = text.revision();
        self.checks.end();
        if let Some(colors) = &mut self.colors {
            colors.changed(&text);
        }
    }

    /// The person selected `range`. What waited for them to leave the line
    /// shows.
    pub(super) fn selected(&mut self, range: Range<usize>) {
        let end =
            |text: &TextDocument, range: &Range<usize>| text.line_of(range.end.min(text.len()));
        let text = self.text();
        let left = end(&text, &self.selected) != end(&text, &range);
        self.selected = range;
        if left && self.checks.is_held() {
            self.checks.show_held(&text);
        }
    }

    /// Selects `range` and puts the keyboard there.
    pub(super) fn reveal(&mut self, range: Range<usize>, cx: &mut Cx<Editor>) {
        let end = range.end.min(self.doc.get().text.len());
        self.needs_text_elsewhere();
        self.chosen = Some(range.start.min(end)..end);
        cx.focus(TEXT);
    }

    /// Finds how the text is indented, or takes what is usual for its kind.
    pub(super) fn find_indent(&mut self) {
        let text = self.text();
        self.indent_found = text.lines().take(1000).any(|line| line.starts_with([' ', '\t']));
        self.indent = if self.indent_found { Indent::of(&text) } else { self.kind.indent() };
        if self.kind == crate::kinds::Kind::Yaml && self.indent == Indent::Tabs {
            // A tab cannot indent there.
            self.indent = self.kind.indent();
        }
    }

    /// Tidies up the text, or what is selected of it.
    pub(super) fn tidy(&mut self, cx: &mut Cx<Editor>) {
        self.tidied(self.tidying(self.selected.clone()), cx);
    }

    /// The edits that tidy up what `selected` holds, or the whole text when
    /// it is empty.
    pub(super) fn tidying(&self, selected: Range<usize>) -> Tidying {
        let whole = self.text().to_string();
        let (kind, indent) = (self.kind.checked(), as_checked(self.indent));
        if selected.is_empty() {
            text_checks::tidy(&whole, kind, indent)
        } else {
            text_checks::tidy_selection(&whole, kind, indent, selected)
        }
    }

    /// Puts JSON on one line.
    pub(super) fn one_line(&mut self, cx: &mut Cx<Editor>) {
        self.tidied(text_checks::one_line(&self.text().to_string()), cx);
    }

    fn tidied(&mut self, edits: Tidying, cx: &mut Cx<Editor>) {
        match edits {
            Ok(edits) if edits.is_empty() => cx.announce(t!("text-tidy-already")),
            Ok(edits) => {
                self.edit(Edit::new(edits, EditKind::Replace, true), cx);
                cx.focus(TEXT);
            }
            Err(why) => {
                if let NotTidied::Mistake(range) | NotTidied::Comment(range) = &why {
                    self.reveal(range.clone(), cx);
                }
                Editor::not_tidied(&why, cx);
            }
        }
    }

    /// Says why the text was not tidied up.
    pub(super) fn not_tidied(why: &NotTidied, cx: &mut Cx<Editor>) {
        cx.show_note(crate::checks::said(why.id(), Vec::new()));
    }

    /// Has the file end its lines with `ending`, all of them.
    pub(super) fn end_lines(&mut self, ending: LineEnding, cx: &mut Cx<Editor>) {
        let form = self.form();
        if form.ending == LineEnding::Mixed {
            let text = self.text().to_string();
            let breaks = text.match_indices('\r').map(|(at, _)| {
                let end = if text[at..].starts_with("\r\n") { at + 2 } else { at + 1 };
                (at..end, "\n".to_owned())
            });
            self.edit(Edit::new(breaks.collect(), EditKind::Replace, true), cx);
        }
        self.spell(Form { ending, ..form }, cx);
    }

    /// Has the file spelled as `form` when it is saved. Undo takes it back.
    pub(super) fn spell(&mut self, form: Form, cx: &mut Cx<Editor>) {
        let before = self.form();
        if form != before {
            self.doc.edit().form = form;
            cx.undo(EditorCommand::Spell(before));
        }
    }

    /// How many lines the text has, and how many of them end in another way
    /// than most.
    pub(super) fn endings(&self) -> (usize, usize) {
        let (mut feeds, mut both, mut returns) = (0_usize, 0_usize, 0_usize);
        let text = self.text().to_string();
        let mut bytes = text.bytes().peekable();
        while let Some(byte) = bytes.next() {
            match byte {
                b'\n' => feeds += 1,
                b'\r' if bytes.next_if_eq(&b'\n').is_some() => both += 1,
                b'\r' => returns += 1,
                _ => {}
            }
        }
        let all = feeds + both + returns;
        (all, all - feeds.max(both).max(returns))
    }

    /// Writes the indentation of every line in levels of `to`.
    pub(super) fn indent_all(&mut self, to: Indent, cx: &mut Cx<Editor>) {
        let text = self.text();
        let from = match Indent::of(&text) {
            Indent::Spaces(count) => usize::from(count),
            Indent::Tabs => 1,
        };
        let level = match to {
            Indent::Spaces(count) => " ".repeat(count.into()),
            Indent::Tabs => "\t".to_owned(),
        };
        let mut ranges = Vec::new();
        let mut start = 0;
        for line in text.to_string().split_inclusive('\n') {
            let blank = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
            let tabs = blank.bytes().filter(|byte| *byte == b'\t').count();
            let spaces = blank.len() - tabs;
            let (levels, rest) = (tabs + spaces / from, spaces % from);
            let new = level.repeat(levels) + &" ".repeat(rest);
            if new != blank {
                ranges.push((start..start + blank.len(), new));
            }
            start += line.len();
        }
        self.edit(Edit::new(ranges, EditKind::Replace, true), cx);
        self.indent = to;
    }
}
