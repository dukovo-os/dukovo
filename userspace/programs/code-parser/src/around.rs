// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is around a place in a text: the next larger thing of the
//! language's, and the bracket that belongs to the one there.

use std::iter::successors;
use std::ops::Range;

use dukui_code_protocol::Around;
use tree_sitter::{Node, Tree};

/// What opens something, and what closes it, as the grammars call them.
const PAIRS: &[(&str, &str)] = &[
    ("(", ")"),
    ("[", "]"),
    ("{", "}"),
    ("<", ">"),
    ("[[", "]]"),
    ("((", "))"),
    ("$(", ")"),
    ("$((", "))"),
    ("${", "}"),
    ("<(", ")"),
    (">(", ")"),
    ("</", ">"),
    ("<", "/>"),
    ("|", "|"),
    ("\"", "\""),
    ("'", "'"),
    ("`", "`"),
    ("\"\"\"", "\"\"\""),
    ("'''", "'''"),
    ("string_start", "string_end"),
    ("do", "done"),
    ("if", "fi"),
    ("case", "esac"),
];

/// How many parts beside a bracket are gone through for the other one, if
/// it is not the first or the last: only a text with mistakes has it so.
const BESIDE_MAX: usize = 1000;

pub(crate) fn around(tree: &Tree, range: &Range<usize>) -> Around {
    let is_around =
        |node: &Node<'_>| node.start_byte() <= range.start && node.end_byte() >= range.end;
    let mut larger = None;
    let mut cursor = tree.walk();
    while is_around(&cursor.node()) {
        let node = cursor.node().byte_range();
        if node.len() > range.len() {
            larger = Some(node);
        }
        if cursor.goto_first_child_for_byte(range.start).is_none() {
            break;
        }
    }
    // A caret is at the bracket after it, or else at the one before it.
    let at = [Some(range.start), range.start.checked_sub(1)];
    let brackets = at.into_iter().flatten().find_map(|at| brackets(tree, at));
    Around { node: larger, brackets }
}

/// The bracket that has the byte `at`, and the one that belongs to it.
fn brackets(tree: &Tree, at: usize) -> Option<(Range<usize>, Range<usize>)> {
    let mut cursor = tree.walk();
    let mut depth = 0;
    while cursor.goto_first_child_for_byte(at).is_some() {
        depth += 1;
    }
    let here = cursor.node();
    if depth == 0 || !here.byte_range().contains(&at) {
        return None;
    }
    let kind = here.kind();
    let (opens, closes) = (|pair: &&(_, _)| pair.0 == kind, |pair: &&(_, _)| pair.1 == kind);
    if !PAIRS.iter().any(|pair| opens(&pair) || closes(&pair)) {
        return None;
    }
    cursor.goto_parent();
    let mut other = cursor.clone();
    let is_other = |node: Node<'_>, opens_it: bool| {
        PAIRS.iter().any(|(open, close)| {
            let (first, last) = if opens_it { (node.kind(), kind) } else { (kind, node.kind()) };
            *open == first && *close == last
        })
    };
    // The other one is at the far end, as a rule.
    if other.goto_last_child()
        && other.node().start_byte() >= here.end_byte()
        && is_other(other.node(), false)
    {
        return Some((here.byte_range(), other.node().byte_range()));
    }
    let mut first = cursor.clone();
    if first.goto_first_child()
        && first.node().end_byte() <= here.start_byte()
        && is_other(first.node(), true)
        && cursor.goto_last_child()
        && cursor.node().id() == here.id()
    {
        return Some((first.node().byte_range(), here.byte_range()));
    }
    // Between other things: the nearest on the side where it is.
    let mut after = successors(here.next_sibling(), Node::next_sibling).take(BESIDE_MAX);
    if let Some(node) = after.find(|node| is_other(*node, false)) {
        return Some((here.byte_range(), node.byte_range()));
    }
    let mut before = successors(here.prev_sibling(), Node::prev_sibling).take(BESIDE_MAX);
    let node = before.find(|node| is_other(*node, true))?;
    Some((node.byte_range(), here.byte_range()))
}

#[cfg(test)]
mod tests {
    use dukui_code_protocol::{Around, Language};

    use crate::document::Document;

    fn around(language: Language, text: &str, start: usize, end: usize) -> Around {
        let mut document = Document::new(text.into(), 1, language);
        document.finish();
        document.around(&(start..end))
    }

    fn pair(language: Language, text: &str, at: usize) -> Option<(usize, usize)> {
        let brackets = around(language, text, at, at).brackets;
        brackets.map(|(open, close)| (open.start, close.start))
    }

    #[test]
    fn each_time_the_next_larger_thing_is_around() {
        let text = r#"{"a": [10, 2]}"#;
        let mut range = 8..8;
        let mut all = Vec::new();
        while let Some(node) = around(Language::Json, text, range.start, range.end).node {
            range = node;
            all.push(&text[range.clone()]);
        }
        assert_eq!(all, ["10", "[10, 2]", "\"a\": [10, 2]", text]);
    }

    #[test]
    fn a_bracket_has_the_one_that_belongs_to_it() {
        let text = r#"{"a": [[1], 2]}"#;
        for (at, found) in
            [(0, (0, 14)), (6, (6, 13)), (7, (7, 9)), (9, (7, 9)), (13, (6, 13)), (14, (0, 14))]
        {
            assert_eq!(pair(Language::Json, text, at), Some(found), "{at}");
        }
        // After the last one.
        assert_eq!(pair(Language::Json, text, 15), Some((0, 14)));
        assert_eq!(pair(Language::Json, text, 12), None);
        assert_eq!(pair(Language::Json, "", 0), None);
    }

    #[test]
    fn a_bracket_between_other_things_has_one_too() {
        let table = "[a]\nb = 1\n";
        assert_eq!(pair(Language::Toml, table, 0), Some((0, 2)));
        assert_eq!(pair(Language::Toml, table, 3), Some((0, 2)));
        let shell = "for a in b; do c; done\n";
        assert_eq!(pair(Language::Shell, shell, 12), Some((12, 18)));
        assert_eq!(pair(Language::Rust, "fn a(b: C) {}", 9), Some((4, 9)));
    }
}
