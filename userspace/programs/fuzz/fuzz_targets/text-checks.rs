// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's checks and tidying (the `text-checks` crate) of a file
//! a stranger wrote: nothing panics, every range a finding or a change gives
//! is on whole characters of the text, and a tidied file is right, tidy and
//! still tidy.
//!
//! The input's first byte picks the kind of file, the rest is its text.

#![forbid(unsafe_code)]
#![no_main]

use std::ops::Range;

use libfuzzer_sys::fuzz_target;
use text_checks::{Indent, Kind, LISTED_MAX, Severity, check, one_line, tidy};

const KINDS: [Kind; 7] = [
    Kind::Text,
    Kind::Json,
    Kind::JsonComments,
    Kind::JsonLines,
    Kind::Toml,
    Kind::Yaml,
    Kind::Ini,
];

fn apply(text: &str, edits: &[(Range<usize>, String)]) -> String {
    assert!(edits.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start), "{edits:?}");
    let mut out = text.to_string();
    for (range, with) in edits.iter().rev() {
        out.replace_range(range.clone(), with);
    }
    out
}

fn right(text: &str, kind: Kind) -> bool {
    check(text, kind, None, &|| false).listed.iter().all(|f| f.severity != Severity::Mistake)
}

fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let kind = KINDS[usize::from(pick) % KINDS.len()];
    let findings = check(text, kind, None, &|| false);
    assert!(findings.listed.len() <= LISTED_MAX);
    for finding in &findings.listed {
        assert!(!finding.range.is_empty() || text.is_empty());
        assert!(text.get(finding.range.clone()).is_some());
        assert!(finding.also.clone().is_none_or(|also| text.get(also).is_some()));
        if let Some(fix) = &finding.fix {
            apply(text, &fix.edits);
        }
    }
    if let Ok(edits) = tidy(text, kind, Indent::Spaces(2)) {
        let tidied = apply(text, &edits);
        assert!(right(&tidied, kind), "{tidied:?}");
        assert_eq!(tidy(&tidied, kind, Indent::Spaces(2)), Ok(Vec::new()), "{tidied:?}");
    }
    if let Ok(edits) = one_line(text) {
        let line = apply(text, &edits);
        assert_eq!(one_line(&line), Ok(Vec::new()), "{line:?}");
    }
});
