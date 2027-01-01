// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text that nobody wrote on purpose: the suites' files cut, doubled and
//! mixed at random, and long runs of one thing. Nothing panics, every range
//! a finding or a fix gives can be used, and each check ends soon. The fuzz
//! targets `text-checks` and `text-schema` go further.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use text_checks::{Findings, Indent, Kind, LISTED_MAX, Schema, check, one_line, tidy};

const KINDS: &[Kind] = &[
    Kind::Text,
    Kind::Json,
    Kind::JsonComments,
    Kind::JsonLines,
    Kind::Toml,
    Kind::Yaml,
    Kind::Ini,
];

const PIECES: &[&str] = &[
    "{", "}", "[", "]", ",", ":", "\"", "'", "=", "#", "\n", "\r", "\t", " ", "- ", "&a", "*a",
    "<<", "|", ">", "//", "/*", "*/", "\\", "\\u", "é", "\u{a0}", "\u{202e}", "\u{200d}",
    "\u{feff}", "\0", "[[", "]]", ".", "1", "-", "e+", "\"\"\"", "'''", "---", "...", "?", "!",
    "%", "@", "`",
];

struct Random(u64);

impl Random {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count.max(1) as u64) as usize
    }
}

fn files(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("a folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn usable(text: &str, findings: &Findings) {
    assert!(findings.listed.len() <= LISTED_MAX);
    for finding in &findings.listed {
        let ranges = [Some(&finding.range), finding.also.as_ref()];
        let edits = finding.fix.iter().flat_map(|fix| &fix.edits);
        for range in ranges.into_iter().flatten().chain(edits.clone().map(|edit| &edit.0)) {
            assert!(text.get(range.clone()).is_some(), "{range:?} in {text:?}: {finding:?}");
        }
        assert!(!finding.range.is_empty() || text.is_empty(), "{text:?}: {finding:?}");
        let edits: Vec<_> = edits.collect();
        assert!(edits.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start), "{finding:?}");
    }
}

/// `text` with `edits` made, which are on whole characters and in order.
fn apply(text: &str, edits: &[(Range<usize>, String)]) -> String {
    assert!(edits.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start), "{edits:?}");
    let mut out = text.to_string();
    for (range, with) in edits.iter().rev() {
        out.replace_range(range.clone(), with);
    }
    out
}

fn try_all(text: &str, schema: &Schema) {
    for &kind in KINDS {
        let findings = check(text, kind, Some(schema), &|| false);
        usable(text, &findings);
        for offset in [0, text.len() / 2, text.len()] {
            schema.about(text, kind, offset);
        }
        if let Ok(edits) = tidy(text, kind, Indent::Spaces(2)) {
            let tidied = apply(text, &edits);
            let again = tidy(&tidied, kind, Indent::Spaces(2));
            assert_eq!(again, Ok(Vec::new()), "{kind:?} {text:?} became {tidied:?}");
        }
        if let Ok(edits) = one_line(text) {
            let line = apply(text, &edits);
            assert_eq!(one_line(&line), Ok(Vec::new()), "{text:?} became {line:?}");
        }
    }
}

#[test]
fn cut_and_mixed_files_are_read_without_a_panic() {
    let mut paths = Vec::new();
    files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/suites"), &mut paths);
    paths.sort();
    let texts: Vec<String> = paths
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .filter(|text| text.len() < 4000)
        .collect();
    let schema = Schema::from_json(include_str!("words/schema.json")).expect("a schema");
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    for _ in 0..30_000 {
        let mut text = texts[random.below(texts.len())].clone();
        for _ in 0..=random.below(6) {
            let at = text.floor_char_boundary(random.below(text.len() + 1));
            let to = text.floor_char_boundary(at + random.below(12));
            match random.below(4) {
                0 => text.insert_str(at, PIECES[random.below(PIECES.len())]),
                1 => text.replace_range(at..to.max(at), ""),
                2 => text.replace_range(at..to.max(at), PIECES[random.below(PIECES.len())]),
                _ => {
                    let other = &texts[random.below(texts.len())];
                    let cut = other.floor_char_boundary(random.below(other.len() + 1));
                    text.insert_str(at, &other[cut..]);
                }
            }
        }
        try_all(&text, &schema);
    }
}

#[test]
fn a_long_run_of_one_thing_is_checked_soon() {
    let schema = Schema::from_json("{\"items\": {\"$ref\": \"#\"}}").expect("a schema");
    for piece in [
        "[",
        "{",
        "]",
        "\"",
        "{\"a\":",
        "a: ",
        "- ",
        "? ",
        "&a ",
        "[a, ",
        "a.",
        "a=1\n",
        "[a]\n",
        "1 ",
        "x ",
        "\"k\" 1, ",
        "a=",
        "[1 ",
        "q = 1 2 ",
        "[[a]]\n",
        "x = [",
        "x = {",
        "a: 1\n",
        "'",
        "#",
        "\u{200b}",
        "é",
        "\r",
        "/*",
    ] {
        // Enough that a reader whose time grows with the square shows it.
        let text = piece.repeat((1 << 18) / piece.len());
        for &kind in &KINDS[1..] {
            let start = Instant::now();
            usable(&text, &check(&text, kind, Some(&schema), &|| false));
            // Generous for a build without optimization on a busy machine.
            let took = start.elapsed();
            assert!(took < Duration::from_secs(20), "{piece:?} as {kind:?}: {took:?}");
        }
    }
}

#[test]
fn a_long_file_is_tidied_soon() {
    for (piece, kind) in [
        ("# c\n", Kind::Toml),
        (
            "a = [\"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"]\n",
            Kind::Toml,
        ),
        ("[[t]]\n# c\n", Kind::Toml),
        ("[1,2],", Kind::Json),
    ] {
        let mut text = piece.repeat((1 << 19) / piece.len());
        if kind == Kind::Json {
            text = format!("[{text}3]");
        }
        // The many keys of one name are mistakes, so each table is its own.
        if piece.starts_with("a =") {
            let mut named = String::new();
            for (number, line) in text.lines().enumerate() {
                writeln!(named, "k{number}{line}").expect("written");
            }
            text = named;
        }
        let start = Instant::now();
        tidy(&text, kind, Indent::Spaces(2)).unwrap_or_else(|no| panic!("{piece:?}: {no:?}"));
        assert!(start.elapsed() < Duration::from_secs(20), "{piece:?}: {:?}", start.elapsed());
    }
}
