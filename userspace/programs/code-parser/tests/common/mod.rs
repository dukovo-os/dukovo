// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the grammars say of a text, as a merge takes it, without a process
//! between the two.

use code_parser::document::Document;
use dukui::merging::{List, Merge, Rules, Side, Structure, Structures};
use dukui_code_protocol::Language;

fn read(language: Language, text: &str) -> Document {
    let mut document = Document::new(text.into(), 0, language);
    document.finish();
    document
}

/// The lists of `text`, and its errors.
pub fn structure(language: Language, text: &str) -> Structure {
    let Ok(told) = read(language, text).structure(&mut || false) else {
        return Structure::default();
    };
    let lists = told.lists.into_iter().map(|list| {
        let (items, keys): (Vec<_>, Vec<_>) =
            list.items.into_iter().map(|item| (item.range, item.key)).unzip();
        let range =
            items.first().map_or(0, |first| first.start)..items.last().map_or(0, |last| last.end);
        let separator = list.separator.map_or_default(String::from);
        List { range, items, keys, ordered: list.ordered, separator }
    });
    Structure { lists: lists.collect(), errors: told.errors }
}

/// How many errors `text` has.
pub fn errors(language: Language, text: &[u8]) -> usize {
    read(language, str::from_utf8(text).unwrap()).errors(&mut || false).unwrap()
}

/// The three texts brought together by every rule.
pub fn merged(language: Language, [base, one, other]: [&str; 3]) -> Merge {
    let mut merge = Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &Rules::ALL);
    let of = |side| structure(language, str::from_utf8(merge.text(side)).unwrap());
    let structures =
        Structures { base: of(Side::Base), one: of(Side::One), other: of(Side::Other) };
    merge.use_structure(&structures, &Rules::ALL, |text| errors(language, text));
    merge
}
