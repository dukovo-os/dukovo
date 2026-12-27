// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The document of a window: a text with the way its file spells it, and
//! what is known of the file (design sections 5 and 6).
//!
//! DukUI opens, saves and restores it, as it does every document
//! ([`Document`]): it reads the file with [`Content::of`], writes what
//! [`Document::write`] gives, and asks here when a file is saved by itself,
//! whether earlier versions are kept, and which program looks at it before a
//! save. When something is saved in the wrong way, look here; when a file
//! reads wrongly, in [`file`](crate::file).

use std::io::{Read as _, Write as _};
use std::ops::Range;

use dukui::document::LineEnding;
use dukui::prelude::*;
use dukui::print::{self, PrintJob};
use dukui::{DocumentReader, DocumentWriter, Edit, EditKind, SystemFile, TextDocument, TextStyle};

use crate::file::{self, Form, How, encoding_name};
use crate::kept::Kept;
use crate::kinds::Kind;
use crate::papers::{PaperId, Papers};
use crate::prefs::Prefs;
use crate::secrets;
use crate::sizes::{self, Huge, LONG_LINE, Part};
use crate::system::Known;
use crate::window::EditorCommand;

/// What the file turned out to hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holds {
    /// Text, which shows.
    #[default]
    Text,
    /// So much that the person is to say which part they want.
    TooMuch(Huge),
    /// Something else, such as a picture or a program.
    NoText,
}

/// A text and what is known of its file. `Default` is an untitled one with
/// nothing in it.
#[derive(Clone, Debug, Default)]
pub struct Content {
    /// The text. Its lines all end with a line feed, unless the file mixes
    /// its endings.
    pub text: TextDocument,
    /// How the file spells it, as it is saved next.
    pub form: Form,
    /// What the file turned out to hold.
    pub holds: Holds,
    /// How the file was read.
    pub how: How,
    /// The letters of a text that came all in one long line, until it is
    /// edited.
    pub in_one_line: Option<usize>,
    /// The number the document goes by, for one that had it before its
    /// window.
    pub number: Option<PaperId>,
    /// The kind of a text that the editor made itself.
    pub made_as: Option<Kind>,
    /// What Dukovo knows of the file.
    pub known: Option<Known>,
    /// Whether the file has the name of one that holds secrets.
    pub has_secret_name: bool,
    file: Option<FileRef>,
    /// Whether writing the text would not give back the bytes of the file.
    loses: bool,
    /// How many bytes of the file are in the text of this revision and form.
    read: Option<(u64, Form, u64)>,
}

impl Content {
    /// An untitled text of the kind `kind`.
    #[must_use]
    pub fn made(text: TextDocument, kind: Kind) -> Content {
        Content { text, made_as: Some(kind), ..Content::default() }
    }

    /// The same, which goes by the number `number`.
    #[must_use]
    pub fn numbered(self, number: Option<PaperId>) -> Content {
        Content { number, ..self }
    }

    /// What `bytes` are, the part of a file up to its byte `end` that was
    /// read as `how` says.
    #[must_use]
    pub fn of(bytes: &[u8], how: How, end: u64) -> Content {
        if how.encoding.is_none() && !how.anyway && !file::is_text(bytes) {
            return Content { holds: Holds::NoText, how, ..Content::default() };
        }
        let (text, form, lossy) = file::decoded(bytes, how.encoding);
        let is_same = || text.encode(form.encoding, form.ending).is_ok_and(|back| back == bytes);
        Content {
            loses: lossy || !is_same(),
            in_one_line: letters_in_one_line(&text),
            read: Some((text.revision(), form, end)),
            text,
            form,
            how,
            ..Content::default()
        }
    }

    /// The document as DukUI takes it, with why its file is to be left alone
    /// if it is.
    #[must_use]
    pub fn loaded(self) -> Loaded<Content> {
        let why = match self.how {
            _ if self.holds != Holds::Text => None,
            How { part: Part::End, .. } => Some(t!("text-only-end")),
            How { part: Part::Beginning, .. } => Some(t!("text-only-beginning")),
            How { anyway: true, .. } => Some(t!("text-only-anyway")),
            _ => self.loses.then(|| t!("text-only-not-exact")),
        };
        let loaded = Loaded::new(self);
        match why {
            Some(why) => loaded.only_to_read(why),
            None => loaded,
        }
    }

    /// The document once a log has `text` in `read` bytes.
    #[must_use]
    pub fn grown(self, text: TextDocument, read: u64) -> Content {
        let read = Some((text.revision(), self.form, read));
        Content { text, read, in_one_line: None, ..self }
    }

    /// How many bytes of the file are in the text, counted from the file's
    /// start, for a text that is all saved.
    #[must_use]
    pub fn bytes_read(&self) -> u64 {
        match self.read {
            Some((revision, form, read))
                if (revision, form) == (self.text.revision(), self.form) =>
            {
                read
            }
            _ => {
                let bytes = self.text.encode(self.form.encoding, self.form.ending);
                bytes.map_or(0, |bytes| bytes.len() as u64)
            }
        }
    }

    /// The kind that the person said the file is.
    #[must_use]
    pub fn said_kind(&self) -> Option<Kind> {
        let kept = Shared::<Kept>::of_app();
        self.file.as_ref().and_then(|file| kept.get().said(file).kind)
    }

    /// The kind that the file's name and the text's first line say.
    #[must_use]
    pub fn found_kind(&self) -> Kind {
        let known = self.known.as_ref().map(|known| known.kind);
        known.unwrap_or_else(|| {
            let name = self.file.as_ref().map_or_default(FileRef::name);
            Kind::of(&name, &self.text.line(0).unwrap_or_default())
        })
    }

    /// Whether it holds a secret, by the name of its file or as its text
    /// begins.
    #[must_use]
    pub fn is_secret(&self) -> bool {
        let start = 0..=secrets::LOOKED_AT.min(self.text.len());
        let start = start.rev().find(|at| self.text.is_char_boundary(*at)).unwrap_or(0);
        self.has_secret_name || secrets::begins_as_key(&self.text.slice(0..start))
    }

    /// The letter that the file's encoding does not have, if there is one.
    #[must_use]
    pub fn lacking(&self) -> Option<Range<usize>> {
        let letter = self.text.encode(self.form.encoding, self.form.ending).err()?;
        Some(letter.offset()..letter.offset() + letter.character().len_utf8())
    }

    /// The edits that take out spaces at the ends of lines and add the last
    /// line break, as far as `prefs` say so.
    fn finishing(&self, prefs: &Prefs) -> Vec<(Range<usize>, String)> {
        let mut ranges = Vec::new();
        if prefs.trims {
            let mut start = 0;
            for piece in self.text.to_string().split_inclusive('\n') {
                let line = piece.trim_end_matches(['\n', '\r']);
                let kept = line.trim_end_matches([' ', '\t']);
                if kept.len() < line.len() {
                    ranges.push((start + kept.len()..start + line.len(), String::new()));
                }
                start += piece.len();
            }
        }
        let len = self.text.len();
        if prefs.ends_with_break && len > 0 && !self.text.slice(len - 1..len).ends_with('\n') {
            ranges.push((len..len, "\n".to_owned()));
        }
        ranges
    }
}

fn letters_in_one_line(text: &TextDocument) -> Option<usize> {
    let is_one = text.line_start(1) >= text.len();
    (is_one && text.len() > LONG_LINE)
        .then(|| text.chunks().map(|chunk| chunk.chars().count()).sum())
        .filter(|letters| *letters > LONG_LINE)
}

/// How a draft names the ends of lines.
const ENDINGS: [(LineEnding, &str); 4] = [
    (LineEnding::Lf, "lf"),
    (LineEnding::CrLf, "crlf"),
    (LineEnding::Cr, "cr"),
    (LineEnding::Mixed, "mixed"),
];

/// The first line of a draft: `windows-1252 crlf`, and the kind of a text
/// that the editor made itself.
fn about_draft(form: Form, made_as: Option<Kind>) -> String {
    let ending = ENDINGS.iter().find(|(ending, _)| *ending == form.ending);
    let ending = ending.map_or("lf", |(_, name)| name);
    format!("{} {ending} {}", file::code(form.encoding), made_as.map_or("", Kind::key))
}

/// What [`about_draft`] wrote.
fn said_of_draft(about: &str) -> Option<(Form, Option<Kind>)> {
    let mut words = about.split(' ');
    let encoding = file::encoding(words.next()?);
    let ending = words.next()?;
    let (ending, _) = ENDINGS.into_iter().find(|(_, name)| *name == ending)?;
    Some((Form { encoding, ending }, words.next().and_then(Kind::of_key)))
}

impl Document for Content {
    fn reads() -> Vec<FileKind> {
        // A file of any other kind is read as the first of them.
        vec![FileKind::Text, FileKind::Markdown, FileKind::Json]
    }

    fn writes() -> Vec<FileKind> {
        Content::reads()
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Content>, DocumentError> {
        Ok(Content::of(bytes, How::default(), bytes.len() as u64).loaded())
    }

    fn read_from(
        reader: &mut DocumentReader,
        kind: &FileKind,
    ) -> Result<Loaded<Content>, DocumentError> {
        if let Some(huge) = sizes::huge(reader.size()?, sizes::free_memory()) {
            let holds = Holds::TooMuch(huge);
            return Ok(Content { holds, ..Content::default() }.loaded());
        }
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Content::read(&bytes, kind)
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        if self.holds != Holds::Text {
            return Err(DocumentError::new(t!("text-no-text")));
        }
        self.text.encode(self.form.encoding, self.form.ending).map_err(|letter| {
            let encoding = encoding_name(self.form.encoding);
            let letter = letter.character().to_string();
            DocumentError::new(t!("text-no-letter", encoding = encoding, letter = letter))
                .fix(EditorCommand::SaveInUnicode)
                .fix(EditorCommand::GoToLetter)
        })
    }

    /// A draft is the text in UTF-8 after a line with how its file spells it
    /// ([`about_draft`]). A file would not do: its encoding is guessed as it
    /// is read, it may lack a letter, and a text can hold what makes it look
    /// like none.
    fn write_draft(
        &self,
        writer: &mut DocumentWriter<'_>,
        _kind: &FileKind,
    ) -> Result<(), DocumentError> {
        if self.holds != Holds::Text {
            return Err(DocumentError::new(t!("text-no-text")));
        }
        writeln!(writer, "{}", about_draft(self.form, self.made_as))?;
        for chunk in self.text.chunks() {
            writer.write_all(chunk.as_bytes())?;
        }
        Ok(())
    }

    fn read_draft(reader: &mut DocumentReader, _kind: &FileKind) -> Result<Content, DocumentError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        let whole = str::from_utf8(&bytes).ok().and_then(|whole| whole.split_once('\n'));
        let (about, text) = whole.ok_or_else(DocumentError::damaged)?;
        let (form, made_as) = said_of_draft(about).ok_or_else(DocumentError::damaged)?;
        Ok(Content { text: TextDocument::from(text), form, made_as, ..Content::default() })
    }

    /// What other programs read as it changes is saved when the person says
    /// so: a service that starts with half a setting does not start.
    fn autosave(&self) -> Autosave {
        let kind = self.said_kind().unwrap_or_else(|| self.found_kind());
        if kind.is_prose() && self.known.is_none() && !self.is_secret() {
            Autosave::Setting
        } else {
            Autosave::Drafts
        }
    }

    fn keeps_versions(&self) -> bool {
        !self.is_secret()
    }

    fn placed_in(&mut self, file: &FileRef) {
        let place = file.place();
        let papers = Shared::<Papers>::of_app();
        let papers = papers.get();
        self.known = papers.system.known(&place);
        self.has_secret_name = secrets::is_named(&place);
        self.file = Some(file.clone());
        if let Holds::TooMuch(huge) = &mut self.holds {
            huge.free = (papers.system.free_memory)();
        }
    }

    fn system_file(&self) -> Option<SystemFile> {
        let known = self.known.as_ref()?;
        let file = SystemFile::new().then(known.after.clone());
        let file = match &known.command {
            Some(command) => file.command(command.clone()),
            None => file,
        };
        Some(match &known.check {
            Some(check) => file.checked_by(check.clone()),
            None => file,
        })
    }

    fn finished(&self) -> Option<Content> {
        let edits = self.finishing(&Shared::<Prefs>::of_app().get());
        let mut text = self.text.clone();
        let is_done =
            !edits.is_empty() && text.apply(Edit::new(edits, EditKind::Replace, true)).is_ok();
        is_done.then(|| Content { text, ..self.clone() })
    }

    fn begins_files() -> bool {
        true
    }

    fn has_lines() -> bool {
        true
    }

    fn print_job(&self) -> Option<Box<dyn PrintJob>> {
        if self.holds != Holds::Text {
            return None;
        }
        let job = print::Text::new(&self.text);
        let is_prose = self.made_as.unwrap_or_else(|| self.found_kind()).is_prose();
        Some(Box::new(if is_prose { job } else { job.style(TextStyle::mono()) }))
    }

    fn begins_with(&self) -> Option<String> {
        self.text.lines().take(20).find(|line| !line.trim().is_empty()).map(|line| line.to_string())
    }

    fn summary(&self) -> Option<Text> {
        (!self.text.is_empty()).then(|| t!("text-holds-lines", count = self.text.lines().len()))
    }
}

#[cfg(test)]
mod tests {
    use dukui::document::{Encoding, LineEnding};

    use super::{Content, ENDINGS, Holds, about_draft, said_of_draft};
    use crate::file::{self, Form, How};
    use crate::kinds::Kind;

    fn of(bytes: &[u8]) -> Content {
        Content::of(bytes, How::default(), bytes.len() as u64)
    }

    #[test]
    fn a_file_whose_bytes_would_come_back_as_others_is_one_that_a_save_loses_of() {
        assert!(!of(b"one\r\ntwo\r\n").loses);
        assert!(!of(b"one\r\ntwo\n").loses);
        assert!(of(b"\xff\xfea\0b").loses, "half a letter of UTF-16");
        assert_eq!(of(b"a\0\xff\xfeb").holds, Holds::NoText);
    }

    #[test]
    fn a_draft_says_how_its_text_is_spelled_and_of_what_kind_it_is() {
        for name in file::UNICODE.iter().chain(&file::LEGACY) {
            for (ending, _) in ENDINGS {
                let form = Form { encoding: file::encoding(name), ending };
                for made_as in [None, Some(Kind::JsonLines)] {
                    let about = about_draft(form, made_as);
                    assert_eq!(said_of_draft(&about), Some((form, made_as)), "{about}");
                }
            }
        }
        assert_eq!(said_of_draft("utf-8"), None);
    }

    #[test]
    fn the_bytes_of_a_text_are_those_that_were_read_or_would_be_written() {
        let mut content = of(b"one\r\n");
        assert_eq!(content.bytes_read(), 5);
        content.form = Form { encoding: Encoding::Utf16Le, ending: LineEnding::Lf };
        assert_eq!(content.bytes_read(), 10, "with the mark at its start");
    }
}
