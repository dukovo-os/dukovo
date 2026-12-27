// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients can do with the documents that are open (design section
//! 11, ADR 1268).
//!
//! A person lets a client use the editor as they let it use an app
//! (actionsd(8)): each look at a text and each change is asked about on a
//! card. This model has the queries and commands that are offered. Each
//! window tells it what it holds ([`Held`]), and a change goes back to the
//! window as an [`Order`](crate::papers::Order), so that it is a step of
//! that window's undo.
//!
//! A document that is private or holds secrets is not listed, and its
//! number does as if nothing had it: [`Door`] says which is which. What a
//! file says reaches a client as [`Quoted`]. What is not here cannot be
//! done: to open a file by its path, to save one elsewhere or as an
//! administrator, to close one, and to change Preferences.

pub mod changes;

use std::collections::BTreeMap;

use dukui::prelude::*;
use dukui::{ActsOn, TextDocument};

use self::changes::{Edits, Hunk, Replacement};
use crate::content::Content;
use crate::kinds::{Kind, OTHERS, USUAL};
use crate::papers::{Order, PaperCommand, PaperId, Papers};

/// How many lines and how many bytes of a text one answer has at the most.
const LINES: usize = 1000;
const BYTES: usize = 64 * 1024;
/// How many places a search and how many mistakes one answer has.
const ROWS: usize = 100;
/// The most bytes of a line that a search found.
const LINE: usize = 400;

/// Whether AI clients get to a document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Door {
    /// They do, each time the person says yes.
    Open,
    /// The file is hidden, the system's or on another computer, so they do
    /// once the person said so for it.
    #[default]
    Private,
    /// It holds secrets, so they never do.
    Secret,
}

/// Something that is wrong with a text.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrong {
    /// Its line, from 1.
    pub line: u32,
    /// Whether it is a mistake, and not advice.
    pub is_mistake: bool,
    /// What it is.
    pub words: Text,
}

/// What a window holds, as it tells the clients' model.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// The file's name and the path of its folder, once it has one.
    pub file: Option<(String, String)>,
    /// Its kind.
    pub kind: Kind,
    /// How it is indented.
    pub indent: Indent,
    /// The text.
    pub text: TextDocument,
    /// Whether clients get to it.
    pub door: Door,
    /// Whether all of it is in the file.
    pub is_saved: bool,
    /// Whether it can be edited.
    pub is_editable: bool,
    /// The version of the text that was checked last.
    pub checked: Option<u64>,
    /// What the check found.
    pub wrong: Vec<Wrong>,
}

/// The documents that are open, as AI clients can use them.
pub struct Desk {
    held: BTreeMap<PaperId, Held>,
    papers: Shared<Papers>,
}

/// What a client can do with a document.
#[derive(Commands)]
#[commands(prefix = "text", model = Desk, uses(PaperCommand))]
pub enum DeskCommand {
    /// Replaces passages of a document, all of them or none. It is one step
    /// for the person to undo.
    #[command(local, returns = ClientChanged)]
    Replace {
        /// Its number.
        document: PaperId,
        /// The version that you read. A text that was changed since then is
        /// left as it is.
        version: u64,
        /// The passages, 100 at the most. None may overlap another.
        passages: Vec<Replacement>,
    },
    /// Puts text into a document, before a line of it.
    #[command(local, returns = ClientChanged)]
    Insert {
        /// Its number.
        document: PaperId,
        /// The version that you read.
        version: u64,
        /// The number of the line, from 1. One more than there are puts it
        /// at the end.
        line: u32,
        /// What to put there, with a line break at its end.
        text: String,
    },
    /// Puts JSON and TOML in order by moving spaces and line breaks alone.
    #[command(local, returns = ClientChanged)]
    TidyUp {
        /// Its number.
        document: PaperId,
        /// The version that you read.
        version: u64,
    },
    /// Opens a new document with a text of yours, which has no file yet.
    #[command(local, returns = ClientChanged)]
    Create {
        /// The text.
        text: String,
        /// What kind of text it is.
        kind: Kind,
    },
    /// Shows a line of a document to the person.
    #[command(view, local)]
    GoToLine {
        /// Its number.
        document: PaperId,
        /// The number of the line, from 1.
        line: u32,
    },
    /// Saves a document over its file.
    #[command(always_ask, local, long)]
    SaveFile {
        /// Its number.
        document: PaperId,
    },
    /// A window holds this.
    #[command(internal)]
    Holds(PaperId, Held),
    /// A window was closed.
    #[command(internal)]
    Gone(PaperId),
    /// A window did what it was ordered to.
    #[command(internal)]
    Changed(ClientChanged),
    /// It did not, and why.
    #[command(internal)]
    Refused(Text),
}

/// A document.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientDocument {
    /// Its number, by which the other actions know it.
    pub document: PaperId,
    /// The name of its file; none for one that has no file yet.
    pub name: Option<Quoted>,
    /// The path of the folder it is in.
    pub folder: Option<Quoted>,
    /// What kind of text it is.
    pub kind: Kind,
    /// How many lines it has.
    pub lines: u32,
    /// The version of its text, which each change makes another one.
    pub version: u64,
    /// Whether all of it is in the file.
    pub saved: bool,
    /// Whether it can be changed.
    pub may_change: bool,
}

/// Lines of a document.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientText {
    /// The version of the text they are of.
    pub version: u64,
    /// The lines.
    pub text: Quoted,
    /// The number of the first of them.
    pub from: u32,
    /// How many lines the document has.
    pub of: u32,
    /// What to give as `from` for the ones after these; none at the end.
    pub next: Option<u32>,
    /// Whether the last of these lines is too long and goes on.
    pub cut: bool,
}

/// A line with the words that were looked for.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientLine {
    /// Its number.
    pub line: u32,
    /// What it says.
    pub text: Quoted,
}

/// What a search found in a document.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientLines {
    /// The version of the text that was searched.
    pub version: u64,
    /// The lines, 100 at the most.
    pub lines: Vec<ClientLine>,
    /// How many there are in all.
    pub of: u32,
}

/// Something that is wrong with a text.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientWrong {
    /// The number of its line.
    pub line: u32,
    /// Whether it is a mistake, and not advice.
    pub mistake: bool,
    /// What it is.
    pub words: Quoted,
}

/// What is wrong with a document.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientCheck {
    /// The version of the text that was checked last; none for a kind that
    /// has no checks and for a text that nobody looked at yet.
    pub version: Option<u64>,
    /// What was found, 100 at the most.
    pub found: Vec<ClientWrong>,
}

/// What came of a change.
#[derive(Clone, Copy, Debug, PartialEq, QueryValue)]
pub struct ClientChanged {
    /// The document.
    pub document: PaperId,
    /// The version of its text by now.
    pub version: u64,
    /// How many lines were changed.
    pub lines: u32,
}

/// How many there are, as an answer says it.
pub fn count(of: usize) -> u32 {
    u32::try_from(of).unwrap_or(u32::MAX)
}

impl Desk {
    /// No open documents.
    #[must_use]
    pub fn new(papers: Shared<Papers>) -> Desk {
        Desk { held: BTreeMap::new(), papers }
    }

    /// What the window of `id` holds, if clients get to it.
    fn of(&self, id: PaperId) -> Option<&Held> {
        self.held.get(&id).filter(|held| held.door == Door::Open)
    }

    /// The same, or why there is none.
    fn find(&self, id: PaperId) -> Result<&Held, Text> {
        self.of(id).ok_or_else(|| t!("text-client-no-document"))
    }

    /// The document that `command` changes and the edits it makes to it, or
    /// why it makes none.
    fn edits(&self, command: &DeskCommand) -> Option<(PaperId, Result<Edits, Text>)> {
        let (id, version) = match command {
            DeskCommand::Replace { document, version, .. }
            | DeskCommand::Insert { document, version, .. }
            | DeskCommand::TidyUp { document, version } => (*document, *version),
            _ => return None,
        };
        let edits = self.find(id).and_then(|held| {
            if !held.is_editable {
                return Err(t!("text-client-only-reading"));
            }
            if held.text.revision() != version {
                return Err(t!("text-client-changed"));
            }
            match command {
                DeskCommand::Replace { passages, .. } => changes::replace(&held.text, passages),
                DeskCommand::Insert { line, text, .. } => changes::insert(&held.text, *line, text),
                _ => changes::tidy(&held.text, held.kind, held.indent),
            }
        });
        Some((id, edits))
    }

    fn order(&self, id: PaperId, order: Order, cx: &mut ModelCx<Desk>) {
        cx.send(&self.papers, PaperCommand::Order(id, order));
    }
}

impl Model for Desk {
    type Command = DeskCommand;

    fn declare(d: &mut Declare<Desk>) {
        d.reports_touched().names::<PaperId>().queries();
    }

    /// Whether the person is to be asked at all: a card for a change that
    /// would not be made asks for nothing.
    fn command_state(&self, command: &DeskCommand) -> CommandState {
        let refused = match command {
            DeskCommand::GoToLine { document, .. } | DeskCommand::SaveFile { document } => {
                self.find(*document).err()
            }
            _ => self.edits(command).and_then(|(_, edits)| edits.err()),
        };
        refused.map_or_else(CommandState::available, CommandState::gone)
    }

    /// The lines before and after.
    fn acts_on(&self, command: &DeskCommand, on: &mut ActsOn) {
        if let Some((id, Ok(edits))) = self.edits(command)
            && let Some(held) = self.of(id)
        {
            for argument in ["passages", "text", "version", "line"] {
                on.instead_of(argument);
            }
            let hunks = changes::hunks(&held.text, &edits);
            on.text(t!("text-client-lines"), Text::data(&changes::shown(&hunks)));
        }
    }

    fn run(&mut self, command: DeskCommand, cx: &mut ModelCx<Desk>) {
        if let Some((id, edits)) = self.edits(&command) {
            match (edits, command) {
                (
                    Ok(edits),
                    DeskCommand::Replace { version, .. }
                    | DeskCommand::Insert { version, .. }
                    | DeskCommand::TidyUp { version, .. },
                ) => {
                    self.order(id, Order::Change { version, edits }, cx);
                }
                (Err(why), _) => cx.fail(why),
                _ => {}
            }
            return;
        }
        match command {
            DeskCommand::Create { text, kind } => {
                let document = self.papers.get().number();
                let text = TextDocument::from(text.as_str());
                let (version, lines) = (text.revision(), count(text.lines().len()));
                cx.new_document_with(Content::made(text, kind).numbered(Some(document)));
                cx.touched(document);
                cx.reply(ClientChanged { document, version, lines });
            }
            DeskCommand::GoToLine { document, line } => match self.find(document) {
                Ok(_) => self.order(document, Order::ToLine(line), cx),
                Err(why) => cx.fail(why),
            },
            DeskCommand::SaveFile { document } => match self.find(document) {
                Ok(_) => self.order(document, Order::Save, cx),
                Err(why) => cx.fail(why),
            },
            DeskCommand::Holds(id, held) => {
                self.held.insert(id, held);
            }
            DeskCommand::Gone(id) => {
                self.held.remove(&id);
                cx.removed(id);
            }
            DeskCommand::Changed(changed) => {
                cx.touched(changed.document);
                cx.reply(changed);
            }
            DeskCommand::Refused(why) => cx.fail(why),
            _ => {}
        }
    }
}

impl Names<PaperId> for Desk {
    /// What a card calls a document, which is never its number.
    fn name(&self, id: &PaperId) -> Option<Text> {
        let held = self.of(*id)?;
        Some(match &held.file {
            Some((name, _)) => Text::data(name),
            None => t!("text-untitled"),
        })
    }
}

#[queries]
impl Desk {
    /// The kinds of text that the editor knows.
    #[query(local)]
    #[expect(clippy::unused_self, reason = "a query is a method of its model")]
    fn kinds(&self) -> Vec<Kind> {
        USUAL.into_iter().chain(OTHERS).collect()
    }

    /// The documents that are open. One that is private or holds secrets is
    /// not among them.
    #[query(sensitive, local)]
    fn documents(&self) -> Vec<ClientDocument> {
        let open = self.held.iter().filter(|(_, held)| held.door == Door::Open);
        let told = open.map(|(id, held)| ClientDocument {
            document: *id,
            name: held.file.as_ref().map(|(name, _)| Quoted::new(name)),
            folder: held.file.as_ref().map(|(_, folder)| Quoted::new(folder)),
            kind: held.kind,
            lines: count(held.text.lines().len()),
            version: held.text.revision(),
            saved: held.is_saved,
            may_change: held.is_editable,
        });
        told.collect()
    }

    /// The text of a document, 1000 lines at a time.
    #[query(sensitive, local)]
    fn read(
        &self,
        document: PaperId,
        from: Option<u32>,
        lines: Option<u32>,
    ) -> Result<ClientText, Text> {
        let held = self.find(document)?;
        Ok(part(&held.text, from.unwrap_or(1), lines))
    }

    /// The lines of a document that have some words, in capitals or not.
    #[query(sensitive, local)]
    fn find_words(&self, document: PaperId, words: String) -> Later<Result<ClientLines, Text>> {
        let text = self.find(document).map(|held| held.text.clone());
        Later::spawn_blocking(move || Ok(found(&text?, &words)))
    }

    /// What is wrong with a document: mistakes, and advice.
    #[query(sensitive, local)]
    fn mistakes(&self, document: PaperId) -> Later<Result<ClientCheck, Text>> {
        let held = self.find(document).map(|held| (held.checked, held.wrong.clone()));
        Later::spawn_blocking(move || {
            let (version, wrong) = held?;
            let told = wrong.iter().take(ROWS).map(|wrong| ClientWrong {
                line: wrong.line,
                mistake: wrong.is_mistake,
                // They name what stands in the file.
                words: Quoted::new(wrong.words.in_english()),
            });
            Ok(ClientCheck { version, found: told.collect() })
        })
    }
}

/// `lines` lines of `text` from the one with the number `from` on, as many
/// as an answer takes.
fn part(text: &TextDocument, from: u32, lines: Option<u32>) -> ClientText {
    let of = text.lines().len();
    let first = usize::try_from(from.max(1) - 1).unwrap_or(usize::MAX).min(of);
    let most = lines.map_or(LINES, |lines| usize::try_from(lines).unwrap_or(LINES)).min(LINES);
    let (mut said, mut next, mut cut) = (String::new(), first, false);
    while next < of && next - first < most {
        let line = text.slice(text.line_start(next)..text.line_start(next + 1));
        if said.len() + line.len() > BYTES {
            if said.is_empty() {
                said.push_str(&line[..line.floor_char_boundary(BYTES)]);
                cut = true;
                next += 1;
            }
            break;
        }
        said.push_str(&line);
        next += 1;
    }
    ClientText {
        version: text.revision(),
        text: Quoted::new(said),
        from: count(first + 1),
        of: count(of),
        next: (next < of).then(|| count(next + 1)),
        cut,
    }
}

/// The lines of `text` that have `words`.
fn found(text: &TextDocument, words: &str) -> ClientLines {
    let words = words.to_lowercase();
    let (mut lines, mut of) = (Vec::new(), 0_usize);
    for (at, line) in text.lines().enumerate() {
        if words.is_empty() || !line.to_lowercase().contains(&words) {
            continue;
        }
        of += 1;
        if lines.len() < ROWS {
            let line = line.trim_end_matches(['\n', '\r']);
            let text = Quoted::new(&line[..line.floor_char_boundary(LINE)]);
            lines.push(ClientLine { line: count(at + 1), text });
        }
    }
    ClientLines { version: text.revision(), lines, of: count(of) }
}

/// How many lines `hunks` change.
pub fn lines_of(hunks: &[Hunk]) -> usize {
    hunks.iter().map(|hunk| hunk.before.len().max(hunk.after.len())).sum()
}
