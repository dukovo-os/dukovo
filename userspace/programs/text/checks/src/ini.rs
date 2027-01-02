// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! INI in its loose form: `[sections]`, `key = value` or `key: value`, and
//! comments on lines that start with `#` or `;`. The programs that read such
//! files disagree about everything else, so nothing else is said.

use std::collections::HashMap;
use std::ops::Range;

use crate::finding::{Finding, Fix, Report};
use crate::lines::Lines;
use crate::stop::Stop;
use crate::what::{FixKind, What, excerpt};

/// Reports what is wrong with `text`, and gives its comments and quoted
/// values, where odd spaces are text like any other.
pub(crate) fn check(
    text: &str,
    lines: &Lines,
    stop: &Stop<'_>,
    report: &mut Report,
) -> Vec<Range<usize>> {
    let mut quiet = Vec::new();
    let mut keys: HashMap<&str, usize> = HashMap::new();
    let mut at = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    for line in text[at..].split_inclusive(['\n', '\r']) {
        if stop.at(at) {
            break;
        }
        let start = at + line.len() - line.trim_start().len();
        let words = line.trim();
        // A comment or a quoted value runs to the line's end, odd spaces and
        // all, which trimming would take off.
        let end = at + line.trim_end_matches(['\n', '\r']).len();
        at += line.len();
        if words.starts_with(['#', ';']) {
            quiet.push(start..end);
        } else if words.starts_with('[') {
            keys.clear();
            if !words.contains(']') {
                let end = start + words.len();
                let what = What::NotClosed { closer: ']', line: lines.of(start) };
                let fix = Fix::one(FixKind::Close { closer: ']' }, end..end, "]");
                report.add(Finding::mistake(start..end, what).fixed_by(fix));
            }
        } else if let Some(separator) = words.find(['=', ':']) {
            let key = words[..separator].trim_end();
            let value = words[separator + 1..].trim_start();
            if value.starts_with(['"', '\'']) {
                quiet.push(start + words.len() - value.len()..end);
            }
            if key.is_empty() {
                continue;
            }
            if let Some(&first) = keys.get(key) {
                let what = What::KeyTwice { name: excerpt(key), line: lines.of(first) };
                let finding = Finding::advice(start..start + key.len(), what);
                report.add(finding.also(first..first + key.len()));
            } else {
                keys.insert(key, start);
            }
        }
    }
    quiet
}
