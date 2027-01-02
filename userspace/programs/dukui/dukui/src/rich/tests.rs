// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the value: what Markdown gives, and that every form it is
//! written in reads back as it was.

mod finding;
mod forms;
mod hostile;
mod reading;
mod there_and_back;

use super::{BlockKind, RichText, StyledText};

/// The blocks of `text` in short, a line each: how deep it stands, its kind
/// and its words.
fn told(text: &RichText) -> Vec<String> {
    let line = |block: &super::Block| {
        let words = |words: &StyledText| words.text().replace('\n', "/");
        let own = match block.kind() {
            BlockKind::Paragraph(own) => format!("p {}", words(own)),
            BlockKind::Heading(level, own) => format!("h{level} {}", words(own)),
            BlockKind::Item(mark, own) => format!("{} {}", mark.sign(), words(own)),
            BlockKind::Quote(own) => format!("> {}", words(own)),
            BlockKind::Note(kind, own) => format!("{kind:?} {}", words(own)),
            BlockKind::Code(code) => {
                format!("code {:?} {:?}", code.language().unwrap_or_default(), code.text())
            }
            BlockKind::Table(table) => {
                let row = |row| {
                    let cell = |at| table.cell(row, at).map_or(String::new(), words);
                    (0..table.columns().len()).map(cell).collect::<Vec<_>>().join("|")
                };
                format!("table {}", (0..table.rows()).map(row).collect::<Vec<_>>().join(" / "))
            }
            BlockKind::Picture(picture) => {
                format!("picture {} {:?}", picture.address(), picture.description())
            }
            BlockKind::Break => "break".into(),
            BlockKind::Source(source) => format!("source {source:?}"),
            BlockKind::Other(other) => format!("{} {}", other.kind(), words(other.words())),
        };
        format!("{}{own}", "  ".repeat(block.depth()))
    };
    text.blocks().iter().map(line).collect()
}
