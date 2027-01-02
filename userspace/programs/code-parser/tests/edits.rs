// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tree that was brought up to date with an edit is the tree that the
//! text gets when it is read for the first time, for each grammar; and what
//! is told of any text has its bounds.

#![forbid(unsafe_code)]

use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use code_parser::document::Document;
use code_parser::syntax::Queries;
use dukui_code_protocol::{Language, Replace};

/// A text of each language with much of what the language has.
const SAMPLES: [(&str, Language); 14] = [
    ("all.json", Language::Json),
    ("all.jsonc", Language::JsonWithComments),
    ("all.jsonl", Language::JsonLines),
    ("all.toml", Language::Toml),
    ("all.yaml", Language::Yaml),
    ("all.ini", Language::Ini),
    ("all.log", Language::Log),
    ("all.sh", Language::Shell),
    ("all.diff", Language::Diff),
    ("all.html", Language::Html),
    ("all.css", Language::Css),
    ("all.py", Language::Python),
    ("all.rs", Language::Rust),
    ("all.md", Language::Markdown),
];

/// What is typed, besides parts of the text itself.
const TYPED: [&str; 20] = [
    "", " ", "\n", "\t", "a", "0", "é", "\"", "'", "`", "{", "}", "(", "]", "<", "/*", "#", "- ",
    "```\n", "\r\n",
];

fn sample(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples").join(name);
    std::fs::read_to_string(path).unwrap()
}

/// SplitMix64, below `end`.
fn random(state: &mut u64, end: usize) -> usize {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((mixed ^ (mixed >> 31)) % end.max(1) as u64) as usize
}

fn new(text: &str, language: Language) -> Document {
    let mut document = Document::new(text.into(), 0, language);
    document.finish();
    document
}

/// Of a text with mistakes tree-sitter makes the best it can, and with a part
/// of an old tree at hand that is now and then something else than without:
/// about once in ten thousand edits here. Once the mistakes are gone the
/// trees are the same again, which is what must hold.
#[test]
fn a_tree_after_edits_is_that_of_a_new_text() {
    let (mut edits, mut differ) = (0, 0);
    for (name, language) in SAMPLES {
        let start = sample(name);
        for seed in 0..8 {
            let mut state = seed;
            let mut text = start.clone();
            let mut document = new(&text, language);
            // Each edit is taken back later, the last one first.
            let mut back: Vec<(Range<usize>, String)> = Vec::new();
            for step in 0..60 {
                let (range, typed) = if step < 30 {
                    let from = text.floor_char_boundary(random(&mut state, text.len() + 1));
                    let length = [0, 0, 1, 3, 40][random(&mut state, 5)];
                    let to = text.ceil_char_boundary((from + length).min(text.len()));
                    let typed = TYPED[random(&mut state, TYPED.len())].to_owned();
                    back.push((from..from + typed.len(), text[from..to].to_owned()));
                    (from..to, typed)
                } else {
                    back.pop().unwrap()
                };
                document.edit(&[Replace { range: range.clone(), text: &typed }], step).unwrap();
                document.finish();
                text.replace_range(range, &typed);
                let new = new(&text, language).tree_text().unwrap_or_default();
                let edited = document.tree_text().unwrap_or_default();
                edits += 1;
                if edited != new {
                    differ += 1;
                    let is_right = !new.contains("ERROR") && !new.contains("MISSING");
                    assert!(!is_right, "{name}, {seed}, {step}:\n{edited}\n{new}\n{text}");
                }
            }
            assert_eq!(text, start);
        }
    }
    assert!(differ * 500 < edits, "{differ} of {edits} differ");
}

#[test]
fn edits_that_come_while_a_text_is_read_are_not_lost() {
    for (name, language) in SAMPLES {
        let mut text = sample(name).repeat(8);
        let mut document = Document::new(text.as_str().into(), 0, language);
        for step in 1..20 {
            // No time at all: it stops as soon as it can.
            document.read_on(Instant::now());
            let at = text.floor_char_boundary(text.len() / 20 * step);
            document.edit(&[Replace { range: at..at, text: "x\n" }], step as u64).unwrap();
            text.insert_str(at, "x\n");
        }
        document.finish();
        assert_eq!(document.revision(), 19);
        assert_eq!(document.tree_text(), new(&text, language).tree_text(), "{name}");
    }
}

/// Holds the names, the lists and the errors of `document` to its `text`.
fn hold_what_a_merge_asks(document: &Document, text: &str) {
    if let Ok(names) = document.names(&mut || false) {
        let defined = names.defined.into_iter().flat_map(|name| [Some(name.at), name.within]);
        assert!(defined.flatten().chain(names.used).all(|range| text.get(range).is_some()));
    }
    let Ok(structure) = document.structure(&mut || false) else { return };
    assert_eq!(document.errors(&mut || false), Ok(structure.errors), "{text}");
    for list in structure.lists {
        let mut end = 0;
        for item in list.items {
            let (range, key) = (item.range, item.key);
            assert!(end <= range.start && !range.is_empty(), "{range:?} after {end}");
            assert!(range.start <= key.start && key.end <= range.end, "{key:?} in {range:?}");
            assert!(text.get(range.clone()).is_some() && text.get(key).is_some());
            end = range.end;
        }
    }
}

#[test]
fn what_is_told_of_any_text_is_within_it_and_in_order() {
    let queries = Queries::default();
    let until = Instant::now() + Duration::from_secs(600);
    for (name, language) in SAMPLES {
        let whole = sample(name);
        // Cut anywhere, a text is as wrong as texts are while one types.
        for cut in (0..whole.len()).step_by(41).chain([whole.len()]) {
            let text = &whole[..whole.floor_char_boundary(cut)];
            let document = new(text, language);
            let middle = text.floor_char_boundary(text.len() / 3);
            for range in [0..text.len(), middle..text.len(), middle..middle] {
                let (told, spans) = document.colors(range.clone(), &queries, until);
                assert_eq!(told, range);
                let mut end = range.start;
                for span in spans {
                    assert!(end <= span.range.start && !span.range.is_empty(), "{name}");
                    assert!(text.get(span.range.clone()).is_some(), "{name}: {span:?}");
                    end = span.range.end;
                }
                assert!(end <= range.end);
            }
            for fold in document.folds(&mut || false).unwrap() {
                assert!(text[fold].contains('\n'), "{name}");
            }
            for at in (0..text.len()).step_by(13).map(|at| text.floor_char_boundary(at)) {
                let around = document.around(&(at..at));
                let brackets = around.brackets.into_iter().flat_map(|(open, close)| [open, close]);
                assert!(brackets.chain(around.node).all(|range| text.get(range).is_some()));
            }
            hold_what_a_merge_asks(&document, text);
        }
    }
}

#[test]
fn every_language_colors_its_sample() {
    let until = Instant::now() + Duration::from_secs(600);
    for (name, language) in SAMPLES {
        let text = sample(name);
        let (_, spans) = new(&text, language).colors(0..text.len(), &Queries::default(), until);
        let colored: usize = spans.iter().map(|span| span.range.len()).sum();
        // A diff's lines without a mark and the words of a page are plain.
        assert!(colored * 5 > text.len(), "{name}: {colored} of {}", text.len());
    }
}
