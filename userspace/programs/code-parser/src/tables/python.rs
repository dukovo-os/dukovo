// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Python.

use std::ops::Range;

use tree_sitter::Node;

use super::{
    DefinedBy, How, ListOf, NamesOf, Order, Place, UP_MAX, directly, field, field_key, often, once,
};

pub(super) const LISTS: &[ListOf] = &[
    // Tools sort them, and a module that minds who was loaded first is broken.
    // `from __future__` has to come before all else and is another part, and
    // after `*` a name is that of the last module that has it. Of those within
    // `try` the first that is missing ends the rest.
    ListOf {
        within: &["module", "block"],
        items: &["import_statement", "import_from_statement"],
        key: module_and_names,
        order: Order::FreeIf(is_sure_to_run),
        is_item: |_, import, _| {
            let mut cursor = import.walk();
            import.children(&mut cursor).all(|part| part.kind() != "wildcard_import")
        },
        ..ListOf::LINES
    },
    ListOf {
        within: &["import_from_statement"],
        items: &["dotted_name", "aliased_import"],
        field: Some("name"),
        separator: Some(','),
        order: Order::Free,
        ..ListOf::LINES
    },
    // A set has no order. What is worked out in one may have.
    ListOf {
        within: &["set"],
        items: &["string", "integer", "float", "identifier", "attribute", "none"],
        separator: Some(','),
        order: Order::Free,
        ..ListOf::LINES
    },
    // A dictionary gives its keys back in the order they were put in.
    ListOf {
        within: &["dictionary"],
        items: &["pair", "dictionary_splat"],
        separator: Some(','),
        key: field_key,
        ..ListOf::LINES
    },
];

/// Whether what is at this place is never left in the middle as a matter of
/// course.
fn is_sure_to_run(place: &Place<'_, '_>) -> bool {
    place.around.len() <= UP_MAX && !place.around.iter().any(|part| part.kind() == "try_statement")
}

/// Of `from module import (names)` all before the names, as two with the same
/// module would better be one. Without the brackets each is a line that many
/// write.
fn module_and_names(import: &Node<'_>) -> Range<usize> {
    let mut cursor = import.walk();
    let bracket = import.children(&mut cursor).find(|part| part.kind() == "(");
    import.start_byte()..bracket.map_or(import.end_byte(), |bracket| bracket.start_byte())
}

/// A name within a part that gives names alone.
const fn given(part: &'static str) -> DefinedBy {
    directly(part, "identifier", How::Often)
}

pub(super) const NAMES: NamesOf = NamesOf {
    names: &["identifier"],
    defined: &[
        // With a decorator there may be several, as `@property` and its setter.
        DefinedBy {
            of: Some(("decorated_definition", "definition")),
            ..often("function_definition", "name")
        },
        once("function_definition", "name"),
        once("class_definition", "name"),
        often("aliased_import", "alias"),
        given("parameters"),
        given("lambda_parameters"),
        given("typed_parameter"),
        often("default_parameter", "name"),
        often("typed_default_parameter", "name"),
        given("list_splat_pattern"),
        given("dictionary_splat_pattern"),
        // A name may be given a value as often as one likes.
        often("assignment", "left"),
        DefinedBy { of: Some(("assignment", "left")), ..often("attribute", "attribute") },
        often("named_expression", "name"),
        often("for_statement", "left"),
        often("for_in_clause", "left"),
        given("pattern_list"),
        given("tuple_pattern"),
        given("list_pattern"),
        given("as_pattern_target"),
    ],
    owners: &[("class_definition", |node| field(node, "name"))],
    // One of two definitions holds, by a condition.
    inner: &[
        "function_definition",
        "lambda",
        "if_statement",
        "try_statement",
        "for_statement",
        "while_statement",
        "with_statement",
    ],
    ..NamesOf::NONE
};
