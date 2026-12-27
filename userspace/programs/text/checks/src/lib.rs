// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's checks: what is wrong with a file, where, and how to
//! mend it (design sections 5, 7 and 8).
//!
//! [`Kind::of`] tells what a file is, [`check`] what is wrong with it, and
//! [`Known`] which of Dukovo's own settings files it is (`known`). The
//! crate draws nothing and writes no sentences: a [`Finding`] carries a
//! [`What`] with its facts, which the app says through Fluent
//! (`text-checks.ftl`). Every range is in bytes of the text given, on
//! character boundaries.
//!
//! A check takes the app's `stop`, which it asks at least every 64 KB, but
//! for a string longer than that and while the parsers of TOML and YAML read,
//! which cannot be told to stop: the check of a text that a key has changed
//! ends soon. Nothing in the crate reaches a file or the network.

#![forbid(unsafe_code)]

mod chars;
mod finding;
mod ini;
mod json;
mod kind;
mod known;
mod lines;
mod schema;
mod stop;
#[cfg(feature = "testing")]
pub mod testing;
mod tidy;
mod toml;
mod tree;
mod what;
mod yaml;

#[cfg(test)]
mod tests;

pub use finding::{Finding, Findings, Fix, LISTED_MAX, Severity};
pub use kind::Kind;
pub use known::{After, KNOWN_PATH, Known, KnownError, KnownFile, ProgramCheck, SCHEMAS_DIR};
pub use schema::{About, SCHEMA_BYTES_MAX, SCHEMA_DEPTH_MAX, Schema, SchemaError};
pub use tidy::{Indent, NotTidied, one_line, tidy, tidy_selection};
pub use what::{Fact, FixKind, What};

/// The English words of every [`What`] and [`FixKind`], in Fluent: what
/// `text-checks.ftl` holds.
pub const MESSAGES: &str = include_str!("../text-checks.ftl");

use finding::Report;
use json::Flavor;
use lines::Lines;
use stop::Stop;
use tree::{NodeId, Tree};

/// The most bytes of a TOML or YAML file that are read for its syntax. Their
/// parsers keep up to 140 bytes for each of the text, so the largest takes a
/// gigabyte at the worst and a tenth of that as a rule.
const PARSED_MAX: usize = 8 * 1024 * 1024;

/// The most bytes of a JSON file whose values are kept to hold a schema to
/// them. The syntax of a larger one is checked all the same.
const KEPT_MAX: usize = 20 * 1024 * 1024;

/// What is wrong with `text`, a file of `kind`, on its own and against
/// `schema`, which JSON, TOML and YAML are held to once their syntax is
/// right. `stop` says whether to give up; the answer then says that it is
/// not the whole one.
pub fn check(text: &str, kind: Kind, schema: Option<&Schema>, stop: &dyn Fn() -> bool) -> Findings {
    let stop = Stop::new(stop);
    let lines = Lines::new(text);
    let mut report = Report::default();
    let kept = text.len() <= KEPT_MAX;
    let (tree, roots) = read(text, kind, schema.is_some() && kept, &lines, &stop, &mut report);
    let parsed = !matches!(kind, Kind::Toml | Kind::Yaml) || text.len() <= PARSED_MAX;
    if !parsed || schema.is_some() && !kept {
        report.add(Finding::new(0..0, Severity::Note, What::TooLarge));
    }
    stop.rewind();
    chars::hidden(text, &stop, &mut report);
    // Carriage returns that TOML refuses are the same complaint.
    if !report.found().iter().any(|finding| finding.what == What::ReturnAlone) {
        chars::mixed_endings(text, &stop, &mut report);
    }
    // A file whose syntax is wrong has values that are guesses, and what a
    // schema says of them would be a second complaint of one cause.
    let sound = report.found().iter().all(|finding| finding.severity != Severity::Mistake);
    if let Some(schema) = schema
        && sound
        && !stop.stopped()
    {
        schema::hold(schema, &tree, &roots, text, kind, &stop, &mut report);
    }
    report.finish(text, stop.stopped())
}

/// Reads `text` as its kind has it: reports what is wrong, and gives its
/// values where the kind has them, one root for each document. JSON builds
/// them only if `build`.
fn read(
    text: &str,
    kind: Kind,
    build: bool,
    lines: &Lines,
    stop: &Stop<'_>,
    report: &mut Report,
) -> (Tree, Vec<NodeId>) {
    let tree = match kind {
        Kind::Toml | Kind::Yaml if text.len() > PARSED_MAX => Tree::default(),
        Kind::Json => json::check(text, Flavor::Strict, build, lines, stop, report),
        Kind::JsonComments => json::check(text, Flavor::Comments, build, lines, stop, report),
        Kind::JsonLines => json::check(text, Flavor::Lines, false, lines, stop, report),
        Kind::Toml => {
            let read = toml::check(text, lines, stop, report);
            stop.rewind();
            chars::odd_spaces(text, &read.quiet, Severity::Mistake, stop, report);
            one_cause_a_line(lines, report);
            read.tree
        }
        Kind::Yaml => {
            let read = yaml::check(text, lines, stop, report);
            stop.rewind();
            chars::odd_spaces(text, &read.quiet, Severity::Advice, stop, report);
            return (read.tree, read.documents);
        }
        Kind::Ini => {
            let quiet = ini::check(text, lines, stop, report);
            stop.rewind();
            chars::odd_spaces(text, &quiet, Severity::Advice, stop, report);
            Tree::default()
        }
        _ => Tree::default(),
    };
    let roots = tree.root.into_iter().collect();
    (tree, roots)
}

/// The values of `text`, for what asks about a place in it.
fn values(text: &str, kind: Kind) -> (Tree, Vec<NodeId>) {
    let stop = Stop::new(&|| false);
    if text.len() > KEPT_MAX {
        return (Tree::default(), Vec::new());
    }
    read(text, kind, true, &Lines::new(text), &stop, &mut Report::default())
}

/// Leaves out what a parser says of a line that holds an odd space: that
/// space is why.
fn one_cause_a_line(lines: &Lines, report: &mut Report) {
    let odd: Vec<usize> = report
        .found()
        .iter()
        .filter(|finding| matches!(finding.what, What::OddSpace { .. }))
        .map(|finding| lines.of(finding.range.start))
        .collect();
    report.retain(|finding| {
        matches!(finding.what, What::OddSpace { .. })
            || finding.severity != Severity::Mistake
            || !odd.contains(&lines.of(finding.range.start))
    });
}
