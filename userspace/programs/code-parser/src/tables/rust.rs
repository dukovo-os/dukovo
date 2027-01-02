// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rust.

use std::ops::Range;

use tree_sitter::Node;

use super::{DefinedBy, How, ListOf, NamesOf, Order, directly, field, often, once, word};

pub(super) const LISTS: &[ListOf] = &[
    // What is imported is there in the whole module, above the line too. Two
    // of one name are an error in either order.
    ListOf {
        within: &["source_file", "declaration_list", "block"],
        items: &["use_declaration"],
        key: imported_path,
        order: Order::Free,
        ..ListOf::LINES
    },
    // As the lines.
    ListOf {
        within: &["use_list"],
        items: &[
            "identifier",
            "scoped_identifier",
            "scoped_use_list",
            "use_as_clause",
            "use_list",
            "use_wildcard",
            "self",
            "crate",
            "super",
        ],
        separator: Some(','),
        order: Order::Free,
        ..ListOf::LINES
    },
    // A file's modules see each other wherever they stand. Only
    // `#[macro_use]` lends macros to what is below it, so such a line ends the
    // list.
    ListOf {
        within: &["source_file", "declaration_list"],
        items: &["mod_item"],
        key: |module| field(module, "name").unwrap_or(module.byte_range()),
        order: Order::Free,
        is_item: |place, module, above| {
            let attributes = above..module.start_byte();
            module.child_by_field_name("body").is_none()
                && !place.text.slice(attributes).contains("macro_use")
        },
        ..ListOf::LINES
    },
    // Each trait is implemented for itself.
    ListOf {
        within: &["token_tree"],
        items: &["identifier", "::", "crate"],
        separator: Some(','),
        order: Order::Free,
        is_item: |place, _, _| {
            let [.., attribute, _] = place.around else { return false };
            attribute.kind() == "attribute"
                && attribute
                    .named_child(0)
                    .and_then(|name| word(place.text, name.byte_range()))
                    .is_some_and(|name| name == "derive")
        },
        ..ListOf::LINES
    },
    // All of them hold at once.
    ListOf {
        within: &["where_clause"],
        items: &["where_predicate"],
        separator: Some(','),
        order: Order::Free,
        ..ListOf::LINES
    },
    // Variants are numbered from the first, and `derive(PartialOrd)` compares
    // by their order.
    ListOf {
        within: &["enum_variant_list"],
        items: &["enum_variant"],
        separator: Some(','),
        ..ListOf::LINES
    },
    // The order is how `repr(C)` lays the fields out, how they are dropped and
    // how `derive(PartialOrd)` compares.
    ListOf {
        within: &["field_declaration_list"],
        items: &["field_declaration"],
        separator: Some(','),
        ..ListOf::LINES
    },
    // The values are worked out in this order.
    ListOf {
        within: &["field_initializer_list"],
        items: &["field_initializer", "shorthand_field_initializer", "base_field_initializer"],
        separator: Some(','),
        ..ListOf::LINES
    },
    // The first arm that fits counts.
    ListOf { within: &["match_block"], items: &["match_arm"], ..ListOf::LINES },
];

/// The path in `use path;`, and in `use path::{names};`.
fn imported_path(import: &Node<'_>) -> Range<usize> {
    let argument = import.child_by_field_name("argument");
    let path = argument
        .filter(|argument| argument.kind() == "scoped_use_list")
        .and_then(|argument| argument.child_by_field_name("path"));
    path.or(argument).unwrap_or(*import).byte_range()
}

/// The start of an `impl`, up to its type or its conditions.
fn before_the_body(node: &Node<'_>) -> Option<Range<usize>> {
    let mut cursor = node.walk();
    let conditions = node.children(&mut cursor).find(|part| part.kind() == "where_clause");
    let last = conditions.or_else(|| node.child_by_field_name("type"))?;
    Some(node.start_byte()..last.end_byte())
}

/// Whether the path in `use path;` may be one of another crate: it does not
/// start with `crate`, `self` or `super`.
fn is_from_elsewhere(import: &Node<'_>) -> bool {
    let mut first = import.child_by_field_name("argument");
    while let Some(part) = first.and_then(|part| part.child(0)) {
        first = Some(part);
    }
    first.is_some_and(|first| !matches!(first.kind(), "crate" | "self" | "super" | "{"))
}

/// A name that a pattern gives to what it finds. By the grammar alone it may
/// also be the name of a constant, which begins with a capital letter.
const fn bound(part: &'static str) -> DefinedBy {
    directly(part, "identifier", How::Small)
}

pub(super) const NAMES: NamesOf = NamesOf {
    names: &["identifier", "type_identifier", "field_identifier"],
    defined: &[
        once("function_item", "name"),
        once("function_signature_item", "name"),
        once("struct_item", "name"),
        once("enum_item", "name"),
        once("union_item", "name"),
        once("trait_item", "name"),
        once("type_item", "name"),
        once("associated_type", "name"),
        once("const_item", "name"),
        once("static_item", "name"),
        once("mod_item", "name"),
        once("enum_variant", "name"),
        once("field_declaration", "name"),
        once("use_as_clause", "alias"),
        once("extern_crate_declaration", "alias"),
        // One may take the place of another of the same name.
        often("macro_definition", "name"),
        often("type_parameter", "name"),
        often("const_parameter", "name"),
        often("parameter", "pattern"),
        often("let_declaration", "pattern"),
        often("for_expression", "pattern"),
        directly("closure_parameters", "identifier", How::Often),
        // `Some` of `Some(name)`.
        DefinedBy { how: How::Small, ..often("tuple_struct_pattern", "type") },
        DefinedBy { how: How::Small, ..often("let_condition", "pattern") },
        DefinedBy { how: How::Small, ..often("field_pattern", "pattern") },
        bound("match_pattern"),
        bound("or_pattern"),
        bound("tuple_pattern"),
        bound("tuple_struct_pattern"),
        bound("slice_pattern"),
        bound("ref_pattern"),
        bound("mut_pattern"),
        bound("reference_pattern"),
        bound("captured_pattern"),
        // `{ name }` is the field and what it is called here.
        directly("field_pattern", "shorthand_field_identifier", How::AndUsed),
    ],
    owners: &[
        ("mod_item", |node| field(node, "name")),
        ("struct_item", |node| field(node, "name")),
        ("union_item", |node| field(node, "name")),
        ("enum_item", |node| field(node, "name")),
        ("trait_item", |node| field(node, "name")),
        // All that stands before its body, as a field and a method may have one
        // name, and so may methods of two traits or under two conditions.
        ("impl_item", before_the_body),
    ],
    inner: &["function_item", "function_signature_item", "enum_variant", "block", "type_item"],
    brought: Some(("use_declaration", is_from_elsewhere)),
    condition: Some(("attribute_item", "cfg")),
    starts: "",
};
