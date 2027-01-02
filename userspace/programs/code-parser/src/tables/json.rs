// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JSON, and JSON with comments.

use super::{ListOf, NamesOf, Order, Place, UP_MAX, field, field_key, once, one_document, word};

pub(super) const LISTS: &[ListOf] = &[
    // RFC 8259: "An object is an unordered collection of zero or more
    // name/value pairs."
    ListOf {
        within: &["object"],
        items: &["pair"],
        separator: Some(','),
        key: field_key,
        order: Order::FreeIf(|place| !has_conditions(place)),
        ..ListOf::LINES
    },
    // "An array is an ordered sequence."
    ListOf {
        within: &["array"],
        items: &["object", "array", "string", "number", "true", "false", "null"],
        separator: Some(','),
        ..ListOf::LINES
    },
];

/// Whether an object is in one whose keys are tried from the first on, for all
/// that the RFC says: those of a package of Node.js, who it is made for, and
/// what Jest puts in the place of a module.
fn has_conditions(place: &Place<'_, '_>) -> bool {
    let is_ordered = |key: Option<String>| {
        let key = key.as_deref().map(|key| key.trim_matches('"'));
        key.is_none_or(|key| {
            matches!(
                key,
                "exports" | "imports" | "typesVersions" | "moduleNameMapper" | "transform"
            )
        })
    };
    place.around.len() > UP_MAX
        || place
            .around
            .iter()
            .filter(|part| part.kind() == "pair")
            .any(|pair| is_ordered(word(place.text, field_key(pair))))
}

pub(super) const NAMES: NamesOf = NamesOf {
    // Of a name that is there twice, most readers take the last without a
    // word.
    defined: &[once("pair", "key")],
    owners: &[("document", one_document), ("pair", |pair| field(pair, "key"))],
    inner: &["array"],
    ..NamesOf::NONE
};
