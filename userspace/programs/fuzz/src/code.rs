// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The seeds of what reads code for its colors (ADR 1358): each message there
//! is, and a text in each language with some edits, in the forms that
//! `code-protocol` and `code-grammars` take.

use std::ops::Range;
use std::path::Path;

use dukui_code_protocol::frame::put;
use dukui_code_protocol::{
    Answer, Around, Defined, FromParser, Item, Language, List, Names, NoColors, Question, Replace,
    Span, Structure, ToParser, Token,
};

/// The texts that code-parser's tests read, by language.
const SAMPLES: [(&str, Language); 14] = [
    ("css", Language::Css),
    ("diff", Language::Diff),
    ("html", Language::Html),
    ("ini", Language::Ini),
    ("json", Language::Json),
    ("jsonc", Language::JsonWithComments),
    ("jsonl", Language::JsonLines),
    ("log", Language::Log),
    ("md", Language::Markdown),
    ("py", Language::Python),
    ("rs", Language::Rust),
    ("sh", Language::Shell),
    ("toml", Language::Toml),
    ("yaml", Language::Yaml),
];

/// Three edits: a quote is typed, a part goes, and a bracket and a line come.
const EDITS: [&[u8]; 3] = [b"\x10\x00\x00\"", b"\x40\x00\x20", b"\x20\x01\x01{\n"];

/// The seeds of `code-protocol`, by name.
///
/// # Panics
///
/// Never: a vector takes what is written to it.
#[must_use]
pub fn messages() -> Vec<(&'static str, Vec<u8>)> {
    let open = ToParser::Open { document: 1, revision: 1, language: Language::Json, length: 40 };
    let parts = vec![Replace { range: 0..1, text: "" }, Replace { range: 4..4, text: "é" }];
    let told = [
        open,
        ToParser::Show { document: 1, range: 0..40 },
        ToParser::Edit { document: 1, revision: 2, parts },
        ToParser::Folds { document: 1 },
        ToParser::Around { document: 1, range: 3..5 },
        ToParser::Ask { document: 1, question: Question::Structure },
        ToParser::Ask { document: 1, question: Question::Names },
        ToParser::Ask { document: 1, question: Question::Errors },
        ToParser::Close { document: 1 },
    ];
    let mut app = vec![0];
    for message in &told {
        put(&mut app, |out| message.write(out));
    }
    let (document, revision, range) = (1, 2, 0..9);
    let spans =
        vec![Span { range: 0..2, token: Token::Key }, Span { range: 2..9, token: Token::Number }];
    let around = Around { node: Some(1..9), brackets: Some((1..2, 8..9)) };
    let item = |range: Range<usize>| Item { key: range.start..range.start + 1, range };
    let list = List { items: vec![item(1..3), item(5..7)], ordered: false, separator: Some(',') };
    let structure = Structure { lists: vec![list], errors: 1 };
    let defined =
        vec![Defined { at: 0..2, within: Some(3..4) }, Defined { at: 5..6, within: None }];
    let names = Names { defined, used: vec![7..9] };
    let answered = |answer| FromParser::Answered { document, revision, answer };
    let answers = [
        ("structure", answered(Answer::Structure(Some(structure)))),
        ("names", answered(Answer::Names(Some(names)))),
        ("errors", answered(Answer::Errors(None))),
        ("colored", FromParser::Colored { document, revision, range: range.clone(), spans }),
        ("folds", FromParser::Folds { document, revision, folds: vec![0..9, 3..5] }),
        ("around", FromParser::Around { document, revision, range, around }),
        ("refused", FromParser::Refused { document, why: NoColors::TooSlow }),
        ("working", FromParser::Working),
    ];
    let answers = answers.into_iter().map(|(name, answer)| {
        let mut bytes = vec![1];
        answer.write(&mut bytes);
        (name, bytes)
    });
    answers.chain([("app", app)]).collect()
}

/// The seeds of `code-grammars`, by name.
///
/// # Panics
///
/// When a text of code-parser's tests is missing.
#[must_use]
pub fn texts() -> Vec<(&'static str, Vec<u8>)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../code-parser/tests/samples");
    let seed = |(name, language): (&'static str, Language)| {
        let which = Language::ALL.iter().position(|&one| one == language).expect("it is one");
        let text = std::fs::read(folder.join(format!("all.{name}"))).expect("a text of the tests");
        let edits = EDITS.iter().flat_map(|edit| [b"\xff", *edit].concat());
        (name, [which as u8].into_iter().chain(text).chain(edits).collect())
    };
    SAMPLES.map(seed).into()
}
