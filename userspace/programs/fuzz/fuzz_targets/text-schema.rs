// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A schema a stranger wrote held against a file a stranger wrote
//! (`text_checks::Schema`): nothing panics or runs on, and every range is on
//! whole characters of the file.
//!
//! The input's first byte picks the kind of file; the schema follows it up
//! to the first zero byte, and the file is the rest.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use text_checks::{Kind, Schema, check};

fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else {
        return;
    };
    let Some(end) = rest.iter().position(|&byte| byte == 0) else {
        return;
    };
    let (Ok(schema), Ok(text)) =
        (std::str::from_utf8(&rest[..end]), std::str::from_utf8(&rest[end + 1..]))
    else {
        return;
    };
    let Ok(schema) = Schema::from_json(schema) else {
        return;
    };
    let kind = [Kind::Json, Kind::Toml, Kind::Yaml][usize::from(pick) % 3];
    for finding in check(text, kind, Some(&schema), &|| false).listed {
        assert!(text.get(finding.range).is_some());
        for (range, _) in finding.fix.into_iter().flat_map(|fix| fix.edits) {
            assert!(text.get(range).is_some());
        }
    }
    for offset in [0, text.len() / 2, text.len()] {
        if let Some(about) = schema.about(text, kind, offset) {
            assert!(text.get(about.range).is_some());
        }
    }
});
