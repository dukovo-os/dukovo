// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CSS.

use super::{How, ListOf, NamesOf, Order, directly};

pub(super) const LISTS: &[ListOf] = &[
    // A rule is for everything that one of its selectors finds.
    ListOf {
        within: &["selectors"],
        items: &[
            "adjacent_sibling_selector",
            "attribute_selector",
            "child_selector",
            "class_selector",
            "descendant_selector",
            "id_selector",
            "namespace_selector",
            "nesting_selector",
            "pseudo_class_selector",
            "pseudo_element_selector",
            "sibling_selector",
            "tag_name",
            "universal_selector",
        ],
        separator: Some(','),
        order: Order::Free,
        ..ListOf::LINES
    },
    // Of two rules, and of two lines in one, the last wins.
    ListOf { within: &["stylesheet"], items: &["rule_set"], ..ListOf::LINES },
    ListOf { within: &["block"], items: &["declaration"], ..ListOf::LINES },
];

pub(super) const NAMES: NamesOf = NamesOf {
    // `--name`, which is set for a part of the page and used as `var(--name)`.
    // Classes are named in the page.
    names: &["plain_value"],
    defined: &[directly("declaration", "property_name", How::Often)],
    starts: "--",
    ..NamesOf::NONE
};
