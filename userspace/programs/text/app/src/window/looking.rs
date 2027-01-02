// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the text is checked, and what is done with what is found (design
//! section 7.1). A check runs on the CPU pool over a copy of the text, and
//! ends as soon as a key changes the text.

use std::sync::Arc;

use dukui::prelude::*;

use super::{Editor, EditorCommand};
use crate::checks::{self, Checked};
use crate::colors::Colors;
use crate::kept::{KeptCommand, Said};
use crate::page::is_short;
use crate::schemas::{self, Held, Sources};
use crate::sizes::{LARGE, Part};
use crate::words::Counted;

/// How many lines are looked at for the schema that a file names.
const NAMED_IN_LINES: usize = 40;

/// The longest text of which a setting is explained, since each card reads
/// all of it.
const EXPLAINED_MOST: usize = 1 << 20;

impl Editor {
    /// Whether the text is checked while the person writes.
    pub(super) fn is_checked_by_itself(&self) -> bool {
        let is_small = self.doc.get().text.len() as u64 <= LARGE;
        self.has_text()
            && is_small
            && !self.unchecked
            && self.follow.is_none()
            && self.prefs.get().checks
    }

    /// Whether the text is still to be checked.
    pub(super) fn wants_check(&self) -> bool {
        self.is_checked_by_itself()
            && !self.is_blank()
            && !self.checks.is_of(self.doc.get().text.revision())
    }

    /// Whether the foot says how many words there are: those of prose, and
    /// not of a settings file or of a part of a huge one.
    fn has_words(&self) -> bool {
        let content = self.doc.get();
        let is_whole = content.how.part == Part::Whole && content.text.len() as u64 <= LARGE;
        self.has_text() && self.kind.is_prose() && content.known.is_none() && is_whole
    }

    /// Whether the words are still to be counted.
    pub(super) fn wants_words(&self) -> bool {
        let text = &self.doc.get().text;
        self.has_words() && !self.counted.is_some_and(|counted| counted.is_of(text))
    }

    /// Counts the words again after an edit, those of a long text once the
    /// person rests.
    pub(super) fn keep_words(&mut self) {
        if !self.has_words() {
            self.counted = None;
        } else if self.wants_words() && is_short(&self.text()) {
            self.counted = Some(Counted::of(&self.text()));
        }
    }

    /// Counts the words of a long text beside the window.
    pub(super) fn count_words(&self, cx: &mut Cx<Editor>) {
        let text = self.text();
        cx.spawn_compute(move || Counted::of(&text), EditorCommand::WordsCounted).latest("words");
    }

    /// Has the text checked.
    pub(super) fn check(&mut self, cx: &mut Cx<Editor>) {
        let stop = self.checks.begin();
        let (text, kind) = (self.text(), self.kind);
        let schema = match &self.schema {
            Held::To(schema, _) => Some(Arc::clone(schema)),
            _ => None,
        };
        let work = move || checks::run(&text, kind, schema.as_deref(), &stop);
        cx.spawn_compute(work, EditorCommand::Checked).latest("check");
    }

    /// Shows what a check found, unless the text is another by now.
    pub(super) fn checked(&mut self, checked: Checked, cx: &mut Cx<Editor>) {
        let text = self.text();
        if checked.revision != text.revision() || checked.findings.stopped {
            return;
        }
        let was_asked = std::mem::take(&mut self.check_asked);
        let line = text.line_of(self.selected.end.min(text.len()));
        // What the file came with is no news of what the person types.
        let typed = text.revision() != self.in_file && !was_asked;
        self.checks.came(checked, &text, typed.then_some(line));
        if was_asked {
            let (mistakes, others) = self.checks.counts();
            self.listing = mistakes + others > 0;
            cx.announce(if mistakes + others == 0 {
                t!("text-stands-well")
            } else {
                t!("text-findings-count", count = mistakes + others)
            });
        }
    }

    /// Has the schema found that the file is held to.
    pub(super) fn find_schema(&mut self, cx: &mut Cx<Editor>) {
        let said = self.file.as_ref().map(|file| self.kept.get().said(file));
        self.find_schema_of(said.and_then(|said| said.schema), cx);
    }

    /// Has the schema found that the file is held to, when the person chose
    /// `chosen`.
    pub(super) fn find_schema_of(&mut self, chosen: Option<FileToken>, cx: &mut Cx<Editor>) {
        let Some(file) = self.file.as_ref().filter(|_| self.kind.is_data()) else {
            self.schema = Held::None;
            return;
        };
        let folder = file.place().parent().map(std::path::Path::to_path_buf);
        let content = self.doc.get();
        let start = content.text.line_start(NAMED_IN_LINES);
        let named = schemas::named(&content.text.slice(0..start)).zip(folder);
        let sources = Sources {
            chosen,
            known: content.known.as_ref().and_then(|known| known.schema.clone()),
            named,
        };
        cx.spawn_blocking(move || schemas::find(sources), EditorCommand::SchemaCame)
            .latest("schema");
    }

    /// Holds the file to what was found.
    pub(super) fn schema_came(&mut self, schema: Held) {
        let had_none = matches!(self.schema, Held::None);
        if !(had_none && matches!(schema, Held::None)) {
            self.schema = schema;
            self.checks.look_again();
        }
    }

    /// Asks for the schema of the file.
    pub(super) fn choose_schema(cx: &mut Cx<Editor>) {
        cx.choose_file(FileRequest::open().kinds([FileKind::Json]), EditorCommand::SchemaChosen);
    }

    /// Holds the file to the schema that the person chose, or to the one
    /// that is found, and remembers it.
    pub(super) fn hold_to(&mut self, chosen: Option<FileToken>, cx: &mut Cx<Editor>) {
        let kept = chosen.clone();
        self.say(|said| said.schema = kept, cx);
        self.find_schema_of(chosen, cx);
    }

    /// Whether the person chose the schema.
    pub(super) fn has_chosen_schema(&self) -> bool {
        self.file.as_ref().is_some_and(|file| self.kept.get().said(file).schema.is_some())
    }

    /// Remembers something of the file that the person said.
    pub(super) fn say(&self, change: impl FnOnce(&mut Said), cx: &mut Cx<Editor>) {
        if let Some(file) = &self.file {
            let mut said = self.kept.get().said(file);
            change(&mut said);
            cx.send(&self.kept, KeptCommand::Said(said));
        }
    }

    /// Whether the text has no colors because it is large.
    pub(super) fn is_plain(&self) -> bool {
        self.colors.as_ref().is_some_and(Colors::is_large)
    }

    /// What the schema says of the setting at the byte `at`, for a card.
    pub(super) fn about(&self, at: usize) -> Option<Element<EditorCommand>> {
        let Held::To(schema, _) = &self.schema else { return None };
        let content = self.doc.get();
        if !self.prefs.get().explains || content.text.len() > EXPLAINED_MOST {
            return None;
        }
        let about = schema.about(&content.text.to_string(), self.kind.checked(), at)?;
        let title = row![
            text(Text::data(&about.name)).color(Token::Link).single_line(),
            types(&about.types).map(|types| text(types).color(Token::Muted).single_line()),
        ];
        let says = about.description.or(about.title).map(|says| text(Text::data(&says)));
        let manual = content.known.as_ref().map(|known| {
            text(t!("text-manual", page = known.manual.clone())).color(Token::Muted).single_line()
        });
        Some(col![title.spacing(Space::Tight), says, manual].spacing(Space::Tight).into_element())
    }

    /// Mends what the finding with the number `at` is about.
    pub(super) fn mend(&mut self, at: usize, cx: &mut Cx<Editor>) {
        let edit = self.checks.mending(at, &self.doc.get().text);
        match edit {
            Some(edit) if self.is_editable() => self.edit(edit, cx),
            _ => self.check(cx),
        }
    }
}

/// The types a setting takes, in words.
fn types(types: &[String]) -> Option<Text> {
    let word = |name: &str| {
        Some(match name {
            "string" => t!("text-type-text"),
            "integer" => t!("text-type-whole-number"),
            "number" => t!("text-type-number"),
            "boolean" => t!("text-type-yes-no"),
            "array" => t!("text-type-list"),
            "object" => t!("text-type-group"),
            _ => return None,
        })
    };
    let mut words = types.iter().filter_map(|name| word(name));
    let first = words.next()?;
    Some(words.fold(first, |all, next| t!("text-type-or", one = all, other = next)))
}
