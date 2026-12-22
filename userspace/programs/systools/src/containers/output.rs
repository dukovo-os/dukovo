// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What containers(1) prints: one JSON value with `--json`, or a line or a
//! table for people (ADR 1156), and the reading of Podman's own JSON that
//! both come from.

use std::io::Write;

use serde::de::{DeserializeOwned, Deserializer};
use serde::{Deserialize, Serialize};

use super::podman::Podman;
use crate::util::{Fail, fail, failed};

/// Writes `text` and a newline to the standard output.
pub fn line(text: &str) -> Result<(), Fail> {
    writeln!(std::io::stdout().lock(), "{text}")
        .map_err(|error| failed(&"cannot write the answer", error))
}

/// `value` as one line of JSON.
pub fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<String, Fail> {
    serde_json::to_string(value)
        .map_err(|error| fail(format!("cannot write the answer as JSON: {error} (CTR-114)")))
}

/// A read's answer: `value` as JSON with `--json`, else what `text` makes
/// of it.
pub fn answer<T: Serialize + ?Sized>(
    json: bool,
    value: &T,
    text: impl FnOnce() -> String,
) -> Result<(), Fail> {
    if json {
        return line(&to_json(value)?);
    }
    let text = text();
    if text.is_empty() { Ok(()) } else { line(text.trim_end()) }
}

/// What a change did, as `--json` prints it.
#[derive(Debug, Serialize)]
pub struct Change {
    pub changed: bool,
    /// The container a run made.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The checkpoint file written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// What a health check that was run says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<String>,
}

impl Change {
    pub fn new(changed: bool) -> Change {
        Change { changed, id: None, file: None, health: None }
    }

    /// Prints it: the JSON object with `--json`, else `said`.
    pub fn print(&self, json: bool, said: &str) -> Result<(), Fail> {
        answer(json, self, || said.to_string())
    }
}

/// A table with a row of `headings` above `rows`, each column as wide as
/// its widest cell.
pub fn table(headings: &[&str], rows: &[Vec<String>]) -> String {
    let widths: Vec<usize> = headings
        .iter()
        .enumerate()
        .map(|(column, heading)| {
            let cells = rows.iter().filter_map(|row| row.get(column));
            cells.map(|cell| crate::util::width(cell)).fold(heading.len(), usize::max)
        })
        .collect();
    let row_text = |cells: &[&str]| {
        let mut text = String::new();
        for (cell, width) in cells.iter().zip(&widths) {
            text.push_str(cell);
            text.push_str(&" ".repeat(width.saturating_sub(crate::util::width(cell)) + 2));
        }
        text.truncate(text.trim_end().len());
        text
    };
    let mut lines = vec![row_text(headings)];
    for row in rows {
        let cells: Vec<&str> = row.iter().map(String::as_str).collect();
        lines.push(row_text(&cells));
    }
    lines.join("\n")
}

/// `text` as JSON of Podman's `what`.
pub fn parse<T: DeserializeOwned>(what: &str, text: &[u8]) -> Result<T, Fail> {
    serde_json::from_slice(text)
        .map_err(|error| fail(format!("Podman's {what} does not read: {error} (CTR-114)")))
}

/// The rows of Podman's JSON list `text`: Go writes an empty list as
/// `null`, and some commands write nothing at all.
pub fn rows<T: DeserializeOwned>(what: &str, text: &[u8]) -> Result<Vec<T>, Fail> {
    if text.iter().all(u8::is_ascii_whitespace) {
        return Ok(Vec::new());
    }
    Ok(parse::<Option<Vec<T>>>(what, text)?.unwrap_or_default())
}

/// The rows of Podman's JSON list that `args` print.
pub fn podman_rows<T: DeserializeOwned>(
    podman: &Podman,
    what: &str,
    args: &[&str],
) -> Result<Vec<T>, Fail> {
    rows(what, &podman.output(args)?)
}

/// A field that Go writes as `null` when it is empty.
pub fn nullable<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_list_reads_however_podman_writes_it() {
        for text in ["", "\n", "null", "[]"] {
            assert!(rows::<String>("list", text.as_bytes()).unwrap().is_empty(), "{text:?}");
        }
        let failure = rows::<String>("list", b"{").unwrap_err().message;
        assert!(failure.ends_with("(CTR-114)"), "{failure}");
    }

    #[test]
    fn a_table_is_as_wide_as_its_widest_cells() {
        let rows = vec![vec!["web".to_string(), "up".to_string()]];
        assert_eq!(table(&["NAME", "STATE"], &rows), "NAME  STATE\nweb   up");
    }

    #[test]
    fn a_change_says_only_what_it_has() {
        assert_eq!(to_json(&Change::new(false)).unwrap(), r#"{"changed":false}"#);
    }
}
