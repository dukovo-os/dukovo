// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text in each of the languages that code-parser(8) reads, and edits of it
//! (ADR 1358): the grammars and what tree-sitter does with them are C, and
//! the text may be from anybody.
//!
//! The input is a byte for the language and the text, and after each byte
//! 0xff, which no text has, an edit: where in two bytes, how much goes in
//! one, and what comes there. Whatever they are, each color, fold, bracket,
//! name and item of a list lies in the text, in order and on characters'
//! bounds.
//! `code-parser/tests/edits.rs` holds the trees to those of a new reading.

#![forbid(unsafe_code)]
#![no_main]

use std::ops::Range;
use std::time::{Duration, Instant};

use code_parser::document::Document;
use code_parser::syntax::Queries;
use dukui_code_protocol::{Language, Replace, Span};
use libfuzzer_sys::fuzz_target;

/// The most edits of one run.
const EDITS_MOST: usize = 16;

/// How long the look for colors may take: a run that has this long is slow.
const COLORS_MOST: Duration = Duration::from_secs(10);

thread_local! {
    /// The queries are made of files of the program's, once.
    static QUERIES: Queries = Queries::default();
}

/// Holds what is told of `range` to the text.
fn hold(text: &str, range: &Range<usize>, told: &Range<usize>, spans: &[Span]) {
    assert!(told.start == range.start && told.end <= range.end);
    let mut end = told.start;
    for Span { range, .. } in spans {
        assert!(end <= range.start && !range.is_empty() && range.end <= told.end);
        assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
        end = range.end;
    }
}

/// Looks at all that is told of a text.
fn look(document: &mut Document, text: &str, at: usize) {
    let shown = at..text.len();
    QUERIES.with(|queries| {
        let until = Instant::now() + COLORS_MOST;
        if let Some((told, spans)) = document.early_colors(shown.clone(), queries, until) {
            hold(text, &shown, &told, &spans);
        }
        document.finish();
        let (told, spans) = document.colors(shown.clone(), queries, until);
        hold(text, &shown, &told, &spans);
    });
    let folds = document.folds(&mut || false).expect("nothing stops it");
    let around = document.around(&(at..at));
    let brackets = around.brackets.into_iter().flat_map(|(open, close)| [open, close]);
    for place in folds.into_iter().chain(around.node).chain(brackets) {
        assert!(text.get(place).is_some());
    }
    look_at_the_whole(document, text);
}

/// Looks at what a merge asks about a text. It may be too much to tell.
fn look_at_the_whole(document: &Document, text: &str) {
    if let Ok(names) = document.names(&mut || false) {
        let defined = names.defined.into_iter().flat_map(|name| [Some(name.at), name.within]);
        for place in defined.flatten().chain(names.used) {
            assert!(text.get(place).is_some());
        }
    }
    let errors = document.errors(&mut || false);
    let Ok(structure) = document.structure(&mut || false) else { return };
    assert!(errors.is_ok_and(|errors| errors == structure.errors));
    for list in structure.lists {
        let mut end = 0;
        for item in list.items {
            assert!(end <= item.range.start && !item.range.is_empty());
            assert!(item.range.start <= item.key.start && item.key.end <= item.range.end);
            assert!(text.get(item.range.clone()).is_some() && text.get(item.key).is_some());
            end = item.range.end;
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&which, rest)) = data.split_first() else { return };
    let language = Language::ALL[usize::from(which) % Language::ALL.len()];
    let mut parts = rest.split(|&byte| byte == 0xff);
    let mut text = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
    let mut document = Document::new(text.as_str().into(), 0, language);
    look(&mut document, &text, 0);
    for (step, edit) in (1..).zip(parts.take(EDITS_MOST)) {
        let [low, high, taken, typed @ ..] = edit else { return };
        let at = usize::from(u16::from_le_bytes([*low, *high])) % (text.len() + 1);
        let at = text.floor_char_boundary(at);
        let end = text.ceil_char_boundary((at + usize::from(*taken)).min(text.len()));
        let typed = String::from_utf8_lossy(typed);
        let parts = [Replace { range: at..end, text: &typed }];
        document.edit(&parts, step).expect("the edit is of the text");
        text.replace_range(at..end, &typed);
        look(&mut document, &text, at);
    }
});
