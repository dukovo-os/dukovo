//! A page of Markdown: how it is read from a file and written to one, and
//! what DukUI asks to know of it.

use dukui::document::{Encoding, LineEnding};
use dukui::prelude::*;
use dukui::print::{self, Paper, PrintJob};
use dukui::rich::RichText;
use dukui::{Document, DocumentError, Loaded, TextDocument};

use crate::MarkdownCommand;

/// The text of a file, with how the file spells it, which saving keeps.
#[derive(Clone, Default)]
pub struct Page {
    pub text: TextDocument,
    pub encoding: Encoding,
    pub line_ending: LineEnding,
}

impl Page {
    /// The page as it reads. A long page takes a while: read it beside the
    /// window.
    pub fn read(&self) -> RichText {
        RichText::from_markdown(&self.text.to_string())
    }

    /// How many words it has. A long page takes a while: count beside the
    /// window.
    pub fn words(&self) -> u64 {
        let words = |line: &str| line.split_whitespace().filter(|word| is_word(word)).count();
        self.text.lines().map(|line| words(&line) as u64).sum()
    }
}

/// Whether `word` has a letter or a number, which the marks of a heading or
/// a list do not.
fn is_word(word: &str) -> bool {
    word.contains(char::is_alphanumeric)
}

impl Document for Page {
    fn reads() -> Vec<FileKind> {
        vec![FileKind::Markdown, FileKind::Text]
    }

    fn writes() -> Vec<FileKind> {
        vec![FileKind::Markdown, FileKind::Text]
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Page>, DocumentError> {
        let decoded = TextDocument::decode(bytes);
        let (encoding, line_ending) = (decoded.encoding(), decoded.line_ending());
        // Bytes that are no text would be lost in saving, so the person says
        // first that they may be.
        let lossy = decoded.lossy();
        let page = Page {
            text: decoded.into_document(),
            encoding,
            line_ending,
        };
        Ok(Loaded::new(page).lossy(lossy))
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        // An old encoding does not have every character. The message that says
        // so has the button that changes to one that does.
        let written = self.text.encode(self.encoding, self.line_ending);
        written.map_err(|error| DocumentError::from(error).fix(MarkdownCommand::UseUtf8))
    }

    /// The first heading or line, without the marks before it.
    fn begins_with(&self) -> Option<String> {
        let first = self.text.lines().find(|line| is_word(line))?;
        Some(
            first
                .trim_start_matches(|c: char| !c.is_alphanumeric())
                .to_owned(),
        )
    }

    fn summary(&self) -> Option<Text> {
        Some(t!("markdown-words", count = self.words()))
    }

    fn print_job(&self) -> Option<Box<dyn PrintJob>> {
        let read = self.read();
        Some(Box::new(print::View::new(move |_: &Paper| {
            rich_text(&read)
        })))
    }
}
