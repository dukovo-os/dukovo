// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TOML 1.1: `toml_parser` cuts the text and tells its syntax, and what it
//! leaves to its caller is here: keys and tables defined twice, the values
//! of numbers and dates, and the [`Tree`] a schema is held against.
//!
//! The parser goes on after a mistake and may say several things of one
//! line; the first one of a line counts, and a line with a mistake in its
//! syntax says nothing of its keys. When a file is wrongly refused or
//! passed, start with the public suite in `tests/suites.rs`.
//!
//! The parser cannot be told to stop, so the app is asked before and after
//! it; it reads a megabyte in some hundredths of a second.

mod syntax;
mod tables;

use toml_parser::parser::{Event, RecursionGuard, ValidateWhitespace, parse_document};
use toml_parser::{ParseError, Source};

use crate::chars;
use crate::finding::Report;
use crate::lines::Lines;
use crate::stop::Stop;
use crate::tree::Tree;

/// How deep arrays and inline tables may nest: `toml`, which the programs'
/// settings are read with, refuses more, and the parser calls itself for
/// each level.
const DEPTH_MAX: u32 = 80;

/// What reading a TOML file gives besides its findings.
#[derive(Default)]
pub(crate) struct Read {
    pub tree: Tree,
    /// The strings and comments, where odd spaces are text like any other.
    pub quiet: Vec<std::ops::Range<usize>>,
}

pub(crate) fn check(text: &str, lines: &Lines, stop: &Stop<'_>, report: &mut Report) -> Read {
    // The parser takes a carriage return alone for a mistake wherever it
    // stands, and what it says of the rest would come of that.
    if chars::lone_returns(text, report) {
        return Read::default();
    }
    let source = Source::new(text);
    let mut tokens = Vec::new();
    for token in source.lex() {
        if stop.at(token.span().start()) {
            return Read::default();
        }
        tokens.push(token);
    }
    let mut events: Vec<Event> = Vec::new();
    let mut errors: Vec<ParseError> = Vec::new();
    {
        let mut sink = |event| events.push(event);
        let mut guard = RecursionGuard::new(&mut sink, DEPTH_MAX);
        let mut spaces = ValidateWhitespace::new(&mut guard, source);
        parse_document(&tokens, &mut spaces, &mut errors);
    }
    drop(tokens);
    if stop.now() {
        return Read::default();
    }
    let mut read = tables::read(source, &events, lines, stop, &mut errors, report);
    syntax::report(text, lines, &errors, report);
    read.quiet.sort_by_key(|range| range.start);
    read
}
