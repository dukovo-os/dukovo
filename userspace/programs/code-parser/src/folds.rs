// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of a text can be folded: the parts of its tree that
//! [`Syntax::folds`] names and that have more than one line.

use std::ops::Range;

use dukui_code_protocol::FOLDS_MAX;
use tree_sitter::{Node, Tree};

use crate::syntax::Syntax;
use crate::text::Text;

/// How many parts of a tree are looked at between two looks at the time.
const AT_A_TIME: u32 = 512;

/// Each from its first byte to its last, in the order of the first. None
/// when `stops`, which is asked now and then, says so.
pub(crate) fn folds(
    text: &Text,
    tree: &Tree,
    syntax: Syntax,
    stops: &mut dyn FnMut() -> bool,
) -> Option<Vec<Range<usize>>> {
    let grammar = syntax.grammar();
    let kinds: Vec<u16> =
        syntax.folds().iter().map(|kind| grammar.id_for_node_kind(kind, true)).collect();
    let has_lines = |node: &Node<'_>| node.start_position().row < node.end_position().row;
    let mut folds = Vec::new();
    let mut cursor = tree.walk();
    let mut looked = 0;
    loop {
        looked += 1;
        if looked % AT_A_TIME == 0 && stops() {
            return None;
        }
        let node = cursor.node();
        // What is on one line holds nothing that has more.
        let goes_in = has_lines(&node);
        if goes_in && kinds.contains(&node.kind_id()) {
            folds.extend(without_end(text, node));
            if folds.len() == FOLDS_MAX {
                return Some(folds);
            }
        }
        if goes_in && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Some(folds);
            }
        }
    }
}

/// The bytes of `node` but for the ends of lines after it, which some
/// grammars count in; none if one line is left.
fn without_end(text: &Text, node: Node<'_>) -> Option<Range<usize>> {
    let (start, mut end) = (node.start_byte(), node.end_byte());
    while end > start && matches!(text.rest(end - 1).first(), Some(b'\n' | b'\r')) {
        end -= 1;
    }
    (text.point(end).row > node.start_position().row).then_some(start..end)
}

#[cfg(test)]
mod tests {
    use dukui_code_protocol::Language;

    use crate::document::Document;

    fn folds(language: Language, text: &str) -> Vec<&str> {
        let mut document = Document::new(text.into(), 1, language);
        document.finish();
        let folds = document.folds(&mut || false).unwrap();
        folds.into_iter().map(|fold| &text[fold]).collect()
    }

    #[test]
    fn what_has_more_than_one_line_folds() {
        let json = "{\"a\": [1, 2],\n \"b\": [\n3]\n}\n";
        assert_eq!(folds(Language::Json, json), [json.trim_end(), "[\n3]"]);
        let markdown = "# A\n\nb\n\n## C\n\nd\n\n# E\n";
        let sections = ["# A\n\nb\n\n## C\n\nd", "## C\n\nd"];
        assert_eq!(folds(Language::Markdown, markdown), sections);
        assert_eq!(folds(Language::Python, "def a():\n  b\n\n\nc\n"), ["def a():\n  b"]);
        assert_eq!(folds(Language::Yaml, "a:\n  - b\nc: 1\n"), ["a:\n  - b"]);
        assert_eq!(folds(Language::Log, "a\nb"), [""; 0]);
    }

    #[test]
    fn it_stops_when_it_is_told_to() {
        let text = "[\n1]\n".repeat(2000);
        let mut document = Document::new(text.as_str().into(), 1, Language::Json);
        document.finish();
        assert_eq!(document.folds(&mut || true), None);
        assert_eq!(document.folds(&mut || false).unwrap().len(), 2000);
    }
}
