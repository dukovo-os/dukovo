// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window does for AI clients (design section 11, drawing 08): it
//! tells [`Desk`](crate::clients::Desk) what it holds, and does what a
//! client had it do. An order comes in the client's chain of commands, so
//! its edit is a step of undo that names the client. The lines it changed
//! are marked until the text is saved.

use dukui::prelude::*;
use dukui::{Edit, EditKind, GutterMark, GutterMarks, Origin, TextDocument};

use super::{Editor, EditorCommand};
use crate::checks::moved;
use crate::clients::changes::{Edits, hunks};
use crate::clients::{ClientChanged, DeskCommand, Door, Held, Wrong, count, lines_of};
use crate::papers::Order;

/// The most characters of a client's name that show.
const NAME: usize = 60;

/// How many findings are told: as many as one answer has.
const TOLD: usize = 100;

/// How AI clients get to a file, which takes a look at the disk to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reach {
    /// Whether they reach it as they reach files in Atlas.
    pub is_reached: bool,
    /// Whether it has the name of one that holds secrets, where its links
    /// lead.
    pub is_secret: bool,
}

/// A save that a client waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Saves {
    /// It was asked for.
    Asked,
    /// It has begun.
    UnderWay,
}

/// The lines that a client changed since the text was saved.
pub(super) struct ByClient {
    /// The client's name.
    name: String,
    /// Where the lines begin.
    at: Vec<usize>,
    /// How many lines were changed.
    lines: usize,
    marks: GutterMarks<EditorCommand>,
    /// The revision of the text that `at` is of.
    revision: u64,
    /// The text as it was before.
    before: TextDocument,
}

/// What [`Held`] is made of, to tell whether it is another one.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Told {
    text: u64,
    is_saved: bool,
    checked: Option<u64>,
    findings: (usize, usize),
    door: Door,
    is_editable: bool,
    kind: crate::kinds::Kind,
    indent: Indent,
    place: Option<std::path::PathBuf>,
}

impl Editor {
    /// Whether AI clients get to the document.
    pub(super) fn door(&self) -> Door {
        if self.is_secret {
            Door::Secret
        } else if self.has_text() && (self.doc.is_untitled() || self.is_reached || self.for_clients)
        {
            Door::Open
        } else {
            Door::Private
        }
    }

    /// Whether the person can let clients use the document, or take that
    /// back.
    pub(super) fn may_let_clients(&self) -> CommandState {
        if self.is_secret {
            CommandState::unavailable(t!("text-secret-stays"))
        } else if self.doc.is_untitled() || self.is_reached {
            CommandState::unavailable(t!("text-clients-may-ask"))
        } else {
            CommandState::available()
        }
    }

    /// Tells what clients can use, if it is another than it was.
    pub(super) fn tell_clients(&mut self, cx: &mut Cx<Editor>) {
        self.is_secret |= self.doc.get().is_secret() || self.leads_to_secret;
        let told = Told {
            text: self.doc.get().text.revision(),
            is_saved: !self.doc.is_untitled() && self.is_saved(),
            checked: self.checks.revision(),
            findings: self.checks.counts(),
            door: self.door(),
            is_editable: self.is_editable(),
            kind: self.kind,
            indent: self.indent,
            place: self.file.as_ref().map(FileRef::place),
        };
        if self.told.as_ref() == Some(&told) {
            return;
        }
        let file = self.file.as_ref().map(|file| {
            let folder = file.place().parent().map(|folder| folder.to_string_lossy().into_owned());
            (file.name(), folder.unwrap_or_default())
        });
        let held = Held {
            file,
            kind: told.kind,
            indent: told.indent,
            text: self.text(),
            door: told.door,
            is_saved: told.is_saved,
            is_editable: told.is_editable,
            checked: told.checked,
            wrong: self.wrong(),
        };
        self.told = Some(told);
        cx.send(&self.desk, DeskCommand::Holds(self.id, held));
    }

    fn wrong(&self) -> Vec<Wrong> {
        let text = self.text();
        let line = |at: usize| count(text.line_of(at) + 1);
        let said = self.checks.said_by_program(&text).map(|(range, words)| Wrong {
            line: line(range.start),
            is_mistake: true,
            words: words.clone(),
        });
        let found = self.checks.listed().filter_map(|(_, finding)| {
            Some(Wrong {
                line: line(self.checks.place(&finding.range, &text)?.start),
                is_mistake: finding.severity == text_checks::Severity::Mistake,
                words: crate::checks::words(finding),
            })
        });
        said.chain(found).take(TOLD).collect()
    }

    /// Does what a client had this window do.
    pub(super) fn ordered(&mut self, order: Order, cx: &mut Cx<Editor>) {
        if self.door() != Door::Open {
            // It was open to them when they asked.
            return self.refuse(t!("text-client-no-document"), cx);
        }
        match order {
            Order::Change { version, edits } => {
                if !self.is_editable() {
                    self.refuse(t!("text-client-only-reading"), cx);
                } else if self.doc.get().text.revision() != version {
                    self.refuse(t!("text-client-changed"), cx);
                } else {
                    self.change_for_client(edits, cx);
                }
            }
            Order::ToLine(line) => self.goes_to_line(line, cx),
            Order::Save => {
                if self.doc.is_untitled() {
                    self.refuse(t!("text-client-no-file"), cx);
                } else if self.doc.needs_administrator()
                    || self.doc.is_only_read()
                    || !self.has_text()
                {
                    self.refuse(t!("text-client-not-saved-here"), cx);
                } else if self.doc.state() == DocState::Conflict {
                    self.refuse(t!("text-client-file-changed"), cx);
                } else if self.doc.state() == DocState::Saving {
                    self.refuse(t!("text-client-busy"), cx);
                } else if !self.is_saved() || self.doc.begins_file() {
                    self.saves_for_client = Some(Saves::Asked);
                    self.doc.save(cx);
                }
            }
        }
    }

    pub(super) fn refuse(&self, why: Text, cx: &mut Cx<Editor>) {
        cx.send(&self.desk, DeskCommand::Refused(why));
    }

    fn change_for_client(&mut self, edits: Edits, cx: &mut Cx<Editor>) {
        let before = self.text();
        let hunks = hunks(&before, &edits);
        self.edit(Edit::new(edits, EditKind::Replace, true), cx);
        let lines = lines_of(&hunks);
        let text = self.text();
        let changed = hunks.iter().flat_map(|hunk| {
            // Where lines went, the one that is there by now has the mark.
            (hunk.is..hunk.is + hunk.after.len().max(1)).map(|line| text.line_start(line))
        });
        let mut at: Vec<usize> = changed.collect();
        let mut all = lines;
        let mut first = before;
        if let Some(earlier) = self.by_client.take()
            && let Some(since) = text.edits_since(earlier.revision)
        {
            // A line that this change made anew has its mark already.
            let kept = earlier.at.iter().filter_map(|at| moved(&(*at..*at), &since));
            let kept: Vec<_> =
                kept.map(|range| range.start).filter(|old| !at.contains(old)).collect();
            all += kept.len();
            at.extend(kept);
            first = earlier.before;
        }
        let name = match cx.origin() {
            Origin::Client(client) => client.name().to_owned(),
            _ => String::new(),
        };
        let name: String = name.chars().filter(|c| !c.is_control()).take(NAME).collect();
        let marks = at
            .iter()
            .map(|at| GutterMark::new(*at, "starred", t!("text-client-mark", name = name.clone())));
        self.by_client = Some(ByClient {
            marks: GutterMarks::new(&text, marks),
            name,
            at,
            lines: all,
            revision: text.revision(),
            before: first,
        });
        let version = text.revision();
        let changed = ClientChanged { document: self.id, version, lines: count(lines) };
        cx.send(&self.desk, DeskCommand::Changed(changed));
    }

    /// Takes the marks away once the person took back what clients did.
    pub(super) fn look_at_marks(&mut self) {
        let is_back = |by: &ByClient| super::writing::same(&self.doc.get().text, &by.before);
        if self.by_client.as_ref().is_some_and(is_back) {
            self.by_client = None;
        }
    }

    /// The signs beside the lines that a client changed.
    pub(super) fn client_marks(&self) -> Option<&GutterMarks<EditorCommand>> {
        self.by_client.as_ref().map(|by| &by.marks)
    }

    /// What a client did, for the foot.
    pub(super) fn client_words(&self) -> Option<Element<EditorCommand>> {
        let by = self.by_client.as_ref()?;
        let words = t!("text-client-did", name = by.name.clone(), count = by.lines);
        let words = row![dukui::icon::decorative("starred"), text(words).single_line()];
        Some(words.spacing(Space::Tight).align(Align::Center).into_element())
    }
}
