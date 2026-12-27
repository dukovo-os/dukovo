// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A document that DukUI opens and saves, by a letter.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{
    DocChange, DocEdit, DocRead, FileCheck, RecentDocument, SystemFile, doc_states,
    recent_documents,
};

const LETTER: FileKind = FileKind::named("application/x-letter").ending("letter");

/// What a letter's file begins with.
const MARK: &str = "letter 1\n";

#[derive(Clone, Default)]
struct Letter {
    words: String,
    /// Whether another program sends it as soon as the file changes.
    is_sent: bool,
}

impl Document for Letter {
    fn reads() -> Vec<FileKind> {
        vec![LETTER]
    }

    fn writes() -> Vec<FileKind> {
        vec![LETTER]
    }

    // ANCHOR: Loaded
    // ANCHOR: DocumentError
    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Letter>, DocumentError> {
        // What is no text is damaged, and so is a file with another mark.
        let whole = String::from_utf8_lossy(bytes);
        let words = whole.strip_prefix(MARK).ok_or_else(DocumentError::damaged)?;
        let left_out = words.contains(char::REPLACEMENT_CHARACTER);
        // The window says that some of it could not be read.
        Ok(Loaded::new(Letter { words: words.to_owned(), is_sent: false }).lossy(left_out))
    }
    // ANCHOR_END: DocumentError
    // ANCHOR_END: Loaded

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        Ok(format!("{MARK}{}", self.words).into_bytes())
    }

    // ANCHOR: Autosave
    /// A letter that is sent as its file changes is written only when the
    /// person presses Save. Any other is saved as they chose in Settings.
    fn autosave(&self) -> Autosave {
        if self.is_sent { Autosave::Drafts } else { Autosave::Setting }
    }
    // ANCHOR_END: Autosave

    // ANCHOR: SystemFile
    /// The letters that go out with the post service's own file.
    fn system_file(&self) -> Option<SystemFile> {
        self.is_sent.then(|| {
            SystemFile::new()
                .checked_by(FileCheck::Service("post".into()))
                .then(t!("letter-goes-out"))
                .command("service reload post")
        })
    }
    // ANCHOR_END: SystemFile
}

struct Desk {
    letter: Doc<Letter>,
    /// What the window says of the last change that was not its own.
    news: Option<Text>,
    /// Why the letter could not be saved.
    trouble: Option<Text>,
}

#[derive(Commands)]
#[commands(prefix = "letter")]
enum LetterCommand {
    /// Adds a greeting.
    Greet,
    /// Opens a letter that was open before.
    #[command(internal)]
    Again(FileToken),
    #[command(internal)]
    Put(String),
    #[command(internal)]
    Changed(DocChange),
    #[command(internal)]
    Stands,
}

impl Desk {
    // ANCHOR: DocRead
    /// The words, without a copy of them.
    fn first_line(&self) -> Text {
        let letter: DocRead<'_, Letter> = self.letter.get();
        Text::data(letter.words.lines().next().unwrap_or_default())
    }
    // ANCHOR_END: DocRead

    // ANCHOR: DocState
    /// Whether the letter can go into the envelope.
    fn is_ready(&self) -> bool {
        self.letter.state() == DocState::Saved
    }
    // ANCHOR_END: DocState

    // ANCHOR: DocEdit
    fn greet(&mut self, cx: &mut Cx<Self>) {
        let mut letter: DocEdit<'_, Letter> = self.letter.edit();
        cx.undo(LetterCommand::Put(letter.words.clone()));
        letter.words.push_str("Kind regards\n");
    }
    // ANCHOR_END: DocEdit

    // ANCHOR: DocChange
    /// What `doc_changes(&self.letter, LetterCommand::Changed)` tells.
    fn changed(&mut self, change: DocChange) {
        self.news = match change {
            DocChange::Reloaded => Some(t!("letter-reloaded")),
            DocChange::Restored => Some(t!("letter-restored")),
            _ => None,
        };
    }
    // ANCHOR_END: DocChange

    // ANCHOR: recent_documents
    /// The letters that were open last, which a press opens again.
    fn lately(&self) -> Element<LetterCommand> {
        list(|_: &Desk| recent_documents(), Self::recent)
            .key_by(RecentDocument::file)
            .on_activate(LetterCommand::Again)
            .accessible_name(t!("letter-recent"))
            .into_element()
    }
    // ANCHOR_END: recent_documents

    // ANCHOR: RecentDocument
    fn recent(&self, letter: &RecentDocument) -> Element<LetterCommand> {
        col![text(Text::data(&letter.name())), text(letter.folder()).caption()].into_element()
    }
    // ANCHOR_END: RecentDocument
}

impl Component for Desk {
    type Command = LetterCommand;

    fn view(&self) -> Element<LetterCommand> {
        col![
            text(self.first_line()).heading(),
            text(if self.is_ready() { t!("letter-ready") } else { t!("letter-open") }),
            self.news.clone().map(text),
            self.trouble.clone().map(text),
            button(LetterCommand::Greet),
            self.lately().height(Length::Fill),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: LetterCommand, cx: &mut Cx<Self>) {
        match command {
            LetterCommand::Greet => self.greet(cx),
            LetterCommand::Again(file) => cx.open_document(file),
            LetterCommand::Put(words) => {
                let before = std::mem::replace(&mut self.letter.edit().words, words);
                cx.undo(LetterCommand::Put(before));
            }
            LetterCommand::Changed(change) => self.changed(change),
            LetterCommand::Stands => self.trouble = self.letter.trouble(),
        }
    }

    // ANCHOR: doc_states
    /// `Stands` runs each time that the letter is saved or could not be,
    /// and looks at what is in the way.
    fn subscriptions(&self) -> Subscriptions<LetterCommand> {
        subscriptions![
            doc_changes(&self.letter, LetterCommand::Changed),
            doc_states(&self.letter, LetterCommand::Stands),
        ]
    }
    // ANCHOR_END: doc_states
}

fn letters() -> App {
    App::new("org.example.letters").documents(|letter: Doc<Letter>| Desk {
        letter,
        news: None,
        trouble: None,
    })
}

#[test]
fn a_letter_is_ready_once_it_is_saved() {
    let mut app = TestApp::new(letters());
    let file = app.open_document("aunt.letter", "letter 1\nDear aunt\n");
    app.expect(Role::Heading, "Dear aunt");
    app.click(Role::Button, "Greet");
    app.expect(Role::Label, "Not saved yet");
    app.advance(Duration::from_secs(3));
    app.expect(Role::Label, "Ready to send");
    assert_eq!(file.bytes(), b"letter 1\nDear aunt\nKind regards\n");
    app.expect(Role::ListItem, "aunt.letter");
}

#[test]
fn another_program_s_change_is_told() {
    let mut app = TestApp::new(letters());
    let file = app.open_document("aunt.letter", "letter 1\nDear aunt\n");
    file.write("letter 1\nDearest aunt\n");
    app.settle();
    app.expect(Role::Label, "Another program changed the letter.");
}

#[test]
fn a_letter_that_is_sent_waits_for_save() {
    let sent = Letter { is_sent: true, ..Letter::default() };
    assert_eq!(sent.autosave(), Autosave::Drafts);
    assert!(sent.system_file().is_some() && Letter::default().system_file().is_none());
    assert_eq!(Letter::default().autosave(), Autosave::Setting);
    let read = Letter::read(b"no letter", &LETTER);
    assert!(read.is_err(), "the file is damaged");
}
