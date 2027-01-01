// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JSON, JSON with comments and JSON Lines: a reader of our own, so that the
//! words and the places of its mistakes are the ones a person needs.
//!
//! [`lex`] cuts the text into tokens and says what is wrong within one;
//! [`reader`] puts them together, says what is wrong between them and, when
//! asked, builds the [`Tree`] a schema is held against. After a mistake the
//! reader goes on, so one look finds several, and says one thing for one
//! cause: see [`reader`] for how. Nothing here calls itself, so no depth of
//! nesting overflows the stack.
//!
//! When a file is wrongly refused or passed, start with the suite in
//! `tests/suites.rs`; when its words are wrong, with `tests/words/`.

pub(crate) mod lex;
mod reader;

pub(crate) use reader::quote;

use crate::Finding;
use crate::finding::{Report, Severity};
use crate::lines::Lines;
use crate::stop::Stop;
use crate::tree::Tree;
use crate::what::What;

/// Which of the JSON kinds a text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flavor {
    Strict,
    Comments,
    Lines,
}

/// Reads `text`, reports what is wrong with it and, if `build`, gives its
/// values. A file of lines has a tree for no line: a schema is of one value.
pub(crate) fn check(
    text: &str,
    flavor: Flavor,
    build: bool,
    lines: &Lines,
    stop: &Stop<'_>,
    report: &mut Report,
) -> Tree {
    let start = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let context = reader::Context { text, lines, flavor, stop };
    if flavor == Flavor::Lines {
        check_lines(&context, start, report);
        return Tree::default();
    }
    reader::read(&context, start..text.len(), build, report)
}

fn check_lines(context: &reader::Context<'_>, start: usize, report: &mut Report) {
    let text = context.text;
    let mut at = start;
    for line in text[start..].split_inclusive('\n') {
        let end = at + line.trim_end_matches(['\n', '\r']).len();
        if context.stop.at(at) {
            return;
        }
        if text[at..end].trim().is_empty() {
            let range = at..at + line.len();
            report.add(Finding::new(range, Severity::Advice, What::EmptyLine));
        } else {
            reader::read(context, at..end, false, report);
        }
        at += line.len();
    }
}
