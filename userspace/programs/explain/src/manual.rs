// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's line in its manual page.

use std::io::BufRead;

/// The summary line of `name`'s manual page under `dir`, from `.Nd`
/// (mdoc) or the line after `.SH NAME` (man).
#[must_use]
pub fn manual_summary(dir: &str, name: &str) -> Option<String> {
    for section in ["1", "8", "6", "7", "5"] {
        let path = format!("{dir}/man{section}/{name}.{section}");
        let Ok(file) = std::fs::File::open(&path) else { continue };
        let mut lines = std::io::BufReader::new(file).lines().map_while(Result::ok).take(400);
        while let Some(line) = lines.next() {
            if let Some(about) = line.strip_prefix(".Nd ") {
                return Some(tidy(about));
            }
            // `.Sh NAME` (mdoc) is followed by `.Nd`; only man's `.SH`.
            if matches!(line.trim(), ".SH NAME" | ".SH \"NAME\"") {
                let next = lines.find(|l| !l.starts_with('.') || l.trim() == ".")?;
                let next = if next.trim() == "." { lines.next()? } else { next };
                // `\-` in man pages, a plain ` - ` in scdoc's.
                return next
                    .split_once("\\-")
                    .or_else(|| next.split_once(" - "))
                    .map(|(_, about)| tidy(about));
            }
        }
    }
    None
}

/// Roff text as plain text, starting with a capital and without a full
/// stop.
fn tidy(text: &str) -> String {
    let text = text
        .replace("\\*(Aq", "'")
        .replace("\\(aq", "'")
        .replace("\\-", "-")
        .replace("\\fB", "")
        .replace("\\fI", "")
        .replace("\\fR", "")
        .replace("\\fP", "")
        .replace("\\&", "")
        .replace('"', "");
    let text = text.trim().trim_end_matches('.');
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}
