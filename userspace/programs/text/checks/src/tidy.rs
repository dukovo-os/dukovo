// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tidying up JSON and TOML, and JSON on one line: the program goes over the
//! tokens and changes only the space between them, so numbers, strings,
//! comments and the order of keys stay as the person wrote them (design
//! section 7.4). A file with a mistake is left alone, since its tokens may
//! not mean what they seem to.
//!
//! The rules of each format are in [`json`] and [`toml`]; `tests/tidy.rs`
//! holds both to the tokens of random files.

mod json;
mod toml;

use std::ops::Range;

use crate::finding::{Report, Severity};
use crate::json::Flavor;
use crate::kind::Kind;
use crate::lines::Lines;
use crate::stop::Stop;

/// How deep a file may nest and still be tidied: each line of it is indented
/// as deep as it lies, so the text would grow with the square of the depth.
const DEPTH_MAX: usize = 200;

/// The most bytes of space that tidying writes beyond the text's own size.
/// Many short items that lie deep take far more space than text.
const GROWN_MAX: usize = 64 * 1024 * 1024;

/// The space one level of nesting is indented by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indent {
    /// This many spaces.
    Spaces(u8),
    /// One tab.
    Tab,
}

impl Indent {
    fn text(self) -> String {
        match self {
            Indent::Spaces(count) => " ".repeat(count.into()),
            Indent::Tab => "\t".to_string(),
        }
    }
}

/// Why a text was not tidied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotTidied {
    /// This kind of file is not tidied.
    Kind,
    /// The file has a mistake, the first of them here.
    Mistake(Range<usize>),
    /// It nests too deep to be indented.
    TooDeep,
    /// A comment that ends its line, or spans lines, cannot go on one line.
    Comment(Range<usize>),
    /// What is selected is no whole value and no whole lines of settings.
    Selection,
}

impl NotTidied {
    /// Every message a reason is said with.
    pub const IDS: &'static [&'static str] = &[
        "not-tidied-kind",
        "not-tidied-mistake",
        "not-tidied-too-deep",
        "not-tidied-comment",
        "not-tidied-selection",
    ];

    /// The Fluent message that says it, which takes no arguments.
    pub fn id(&self) -> &'static str {
        match self {
            NotTidied::Kind => "not-tidied-kind",
            NotTidied::Mistake(_) => "not-tidied-mistake",
            NotTidied::TooDeep => "not-tidied-too-deep",
            NotTidied::Comment(_) => "not-tidied-comment",
            NotTidied::Selection => "not-tidied-selection",
        }
    }
}

/// The changes that tidy `text`, a file of `kind`, in the text's order: each
/// range's bytes, which are space, are replaced by the string. A tidy text
/// gives none.
///
/// # Errors
///
/// [`NotTidied`] says why the text is left as it is.
pub fn tidy(
    text: &str,
    kind: Kind,
    indent: Indent,
) -> Result<Vec<(Range<usize>, String)>, NotTidied> {
    match kind {
        Kind::Json => {
            sound_json(text, Flavor::Strict)?;
            json::tidy(text, &indent.text())
        }
        Kind::JsonComments => {
            sound_json(text, Flavor::Comments)?;
            json::tidy(text, &indent.text())
        }
        Kind::Toml => {
            sound(text, kind)?;
            toml::tidy(text, &indent.text())
        }
        _ => Err(NotTidied::Kind),
    }
}

/// The changes of [`tidy`] that lie within `selection`, which is indented as
/// deep as it lies in the file. It is one whole value or, in TOML, whole lines
/// of settings and tables; space around it does not count.
///
/// # Errors
///
/// [`NotTidied`] says why the text is left as it is. A mistake anywhere in the
/// file counts, since what is selected may then not be what it seems to.
pub fn tidy_selection(
    text: &str,
    kind: Kind,
    indent: Indent,
    selection: Range<usize>,
) -> Result<Vec<(Range<usize>, String)>, NotTidied> {
    let mut edits = tidy(text, kind, indent)?;
    let selected = text.get(selection.clone()).ok_or(NotTidied::Selection)?;
    let start = selection.end - selected.trim_start().len();
    let selection = start..start + selected.trim().len();
    let whole = match kind {
        Kind::Toml => toml::is_whole(text, &selection),
        _ => json::is_whole(text, &selection),
    };
    if !whole {
        return Err(NotTidied::Selection);
    }
    // The space on either side of the selection touches it and is not in it.
    edits.retain(|(gap, _)| selection.start < gap.start && gap.end < selection.end);
    Ok(edits)
}

/// The changes that write the JSON value `text` on one line.
///
/// # Errors
///
/// [`NotTidied`] says why the text is left as it is.
pub fn one_line(text: &str) -> Result<Vec<(Range<usize>, String)>, NotTidied> {
    sound_json(text, Flavor::Comments)?;
    json::one_line(text)
}

fn sound_json(text: &str, flavor: Flavor) -> Result<(), NotTidied> {
    let stop = Stop::new(&|| false);
    let mut report = Report::default();
    crate::json::check(text, flavor, false, &Lines::new(text), &stop, &mut report);
    first_mistake(report.finish(text, false))
}

fn sound(text: &str, kind: Kind) -> Result<(), NotTidied> {
    first_mistake(crate::check(text, kind, None, &|| false))
}

fn first_mistake(findings: crate::Findings) -> Result<(), NotTidied> {
    let mistake = findings.listed.into_iter().find(|f| f.severity == Severity::Mistake);
    match mistake {
        Some(finding) => Err(NotTidied::Mistake(finding.range)),
        None => Ok(()),
    }
}

/// The changes of the space between tokens, as they are gathered.
#[derive(Default)]
struct Spacing {
    edits: Vec<(Range<usize>, String)>,
    written: usize,
}

impl Spacing {
    /// Notes the change of the space at `gap` to `wanted`, if it is one.
    fn set(&mut self, text: &str, gap: Range<usize>, wanted: String) -> Result<(), NotTidied> {
        self.written += wanted.len();
        if self.written > text.len() + GROWN_MAX {
            return Err(NotTidied::TooDeep);
        }
        if text[gap.clone()] != wanted {
            self.edits.push((gap, wanted));
        }
        Ok(())
    }
}
