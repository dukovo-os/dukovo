// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list as people write it, `userspace/types/CLASS.toml` (types(5)).
//! The crate's build script reads it, and its tests.

use std::fs;
use std::path::Path;

use serde::Deserialize;

use super::form::HEAD;

/// The classes of the list, in its order, which is that of their files'
/// names.
pub(crate) const CLASSES: [&str; 8] =
    ["text", "document", "picture", "song", "video", "archive", "program", "other"];

/// The most bytes that a run of a pattern has.
const RUN_MAX: usize = 255;

/// The file of a class, `CLASS.toml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfClass {
    /// The icon of the kinds that name none.
    icon: String,
    /// The parent of the kinds that name none, but for itself.
    parent: Option<String>,
    #[serde(rename = "kind")]
    rows: Vec<Written>,
}

/// A kind as the file has it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(rename = "type")]
    name: String,
    words: String,
    #[serde(default)]
    also: Vec<String>,
    icon: Option<String>,
    parent: Option<String>,
    #[serde(default)]
    endings: Vec<String>,
    #[serde(default)]
    names: Vec<String>,
    #[serde(default)]
    bytes: Vec<String>,
    #[serde(default)]
    text: Vec<String>,
    #[serde(default)]
    interpreters: Vec<String>,
    acts: Option<Acts>,
}

/// What `file_types::Acts` has, by the words of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Acts {
    Program,
    Script,
    ForeignProgram,
    Library,
    Bundle,
    Launcher,
    Link,
}

/// A kind.
#[derive(Debug)]
pub(crate) struct Row {
    /// One of [`CLASSES`].
    pub(crate) class: &'static str,
    pub(crate) name: String,
    pub(crate) words: String,
    pub(crate) also: Vec<String>,
    pub(crate) icon: String,
    /// The type it is a kind of.
    pub(crate) parent: Option<String>,
    pub(crate) endings: Vec<String>,
    /// Whole names, for files that are known by them.
    pub(crate) names: Vec<String>,
    /// How its files begin, each as [`pattern`] gives it.
    pub(crate) bytes: Vec<Vec<u8>>,
    /// What its files begin with if they are text, in any case.
    pub(crate) text: Vec<String>,
    /// The programs that run its files, by their names after `#!`.
    pub(crate) interpreters: Vec<String>,
    pub(crate) acts: Option<Acts>,
}

/// Reads the list in `folder`.
///
/// # Errors
///
/// When a file is not there or does not read, saying which and why.
pub(crate) fn read(folder: &Path) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for class in CLASSES {
        let path = folder.join(class).with_extension("toml");
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        rows.extend(of_class(class, &text)?);
    }
    Ok(rows)
}

/// The kinds of `class`, whose file has `text`.
///
/// # Errors
///
/// When it does not read, saying why.
pub(crate) fn of_class(class: &'static str, text: &str) -> Result<Vec<Row>, String> {
    let within = |why: String| format!("{class}.toml: {why}");
    let OfClass { icon, parent, rows } = toml::from_str(text).map_err(|e| within(e.to_string()))?;
    let row = |row: Written| {
        let bytes: Result<_, _> = row.bytes.iter().map(|text| pattern(text)).collect();
        let bytes = bytes.map_err(|why| within(format!("{}: {why}", row.name)))?;
        let of_all = parent.clone().filter(|parent| *parent != row.name);
        Ok(Row {
            class,
            words: row.words,
            also: row.also,
            icon: row.icon.unwrap_or_else(|| icon.clone()),
            parent: row.parent.or(of_all),
            endings: row.endings,
            names: row.names,
            bytes,
            text: row.text,
            interpreters: row.interpreters,
            acts: row.acts,
            name: row.name,
        })
    };
    rows.into_iter().map(row).collect()
}

/// The pattern that `text` writes: bytes as two hexadecimal digits,
/// characters in `'` and `'`, `..` for a byte that may be any, and `@8` for a
/// place to go on at. It is given as its runs of bytes: the place of each in
/// two bytes, its length in one, and itself.
///
/// # Errors
///
/// When it is none, saying why.
pub(crate) fn pattern(text: &str) -> Result<Vec<u8>, String> {
    let mut bytes: Vec<(usize, u8)> = Vec::new();
    let mut at = 0;
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let after;
        if let Some(quoted) = rest.strip_prefix('\'') {
            let (characters, beyond) =
                quoted.split_once('\'').ok_or_else(|| format!("{text:?} has no second '"))?;
            for byte in characters.bytes() {
                bytes.push((at, byte));
                at += 1;
            }
            after = beyond;
        } else {
            let (word, beyond) = rest.split_once(' ').unwrap_or((rest, ""));
            let wrong = || format!("{word:?} in {text:?} is no byte and no place");
            if let Some(place) = word.strip_prefix('@') {
                at = place.parse().map_err(|_| wrong())?;
            } else if word == ".." {
                at += 1;
            } else if word.len() == 2 && word.bytes().all(|digit| digit.is_ascii_hexdigit()) {
                bytes.push((at, u8::from_str_radix(word, 16).map_err(|_| wrong())?));
                at += 1;
            } else {
                return Err(wrong());
            }
            after = beyond;
        }
        rest = after.trim_start();
    }
    if bytes.is_empty() || bytes.iter().any(|(at, _)| *at >= HEAD) {
        return Err(format!("{text:?} is not in a file's first {HEAD} bytes"));
    }
    let mut runs = Vec::new();
    for together in bytes.chunk_by(|(before, _), (at, _)| *at == before + 1) {
        for run in together.chunks(RUN_MAX) {
            // Less than `HEAD` and than `RUN_MAX`.
            runs.extend((run[0].0 as u16).to_le_bytes());
            runs.push(run.len() as u8);
            runs.extend(run.iter().map(|(_, byte)| byte));
        }
    }
    Ok(runs)
}
