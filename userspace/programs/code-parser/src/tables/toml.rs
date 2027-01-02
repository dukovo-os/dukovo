// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TOML.

use super::{How, ListOf, NamesOf, Order, Place, UP_MAX, directly, first, word};

pub(super) const LISTS: &[ListOf] = &[
    // TOML 1.0: "Key/value pairs within tables are not guaranteed to be in any
    // specific order."
    ListOf {
        within: &["document", "table", "table_array_element"],
        items: &["pair"],
        key: |pair| first(pair).unwrap_or(pair.byte_range()),
        order: Order::Free,
        ..ListOf::LINES
    },
    ListOf {
        within: &["inline_table"],
        items: &["pair"],
        separator: Some(','),
        key: |pair| first(pair).unwrap_or(pair.byte_range()),
        order: Order::Free,
        ..ListOf::LINES
    },
    // An array has an order. That of these is known to have no meaning: Cargo
    // reads them as sets.
    ListOf {
        within: &["array"],
        items: &[
            "string",
            "integer",
            "float",
            "boolean",
            "array",
            "inline_table",
            "offset_date_time",
            "local_date_time",
            "local_date",
            "local_time",
        ],
        separator: Some(','),
        order: Order::FreeIf(is_set_of_cargo),
        ..ListOf::LINES
    },
];

/// Whether an array has the members of a workspace, or features: what one
/// turns on, or those of a dependency.
fn is_set_of_cargo(place: &Place<'_, '_>) -> bool {
    if place.around.len() > UP_MAX {
        return false;
    }
    let parts = place.around.iter().filter(|part| matches!(part.kind(), "table" | "pair"));
    let keys = parts.map(|part| first(part).and_then(|key| word(place.text, key)));
    let Some(keys) = keys.collect::<Option<Vec<_>>>() else { return false };
    let keys = keys.join(".");
    let keys: Vec<&str> = keys.split('.').map(str::trim).collect();
    let of_features =
        |table: &str| matches!(table, "dependencies" | "dev-dependencies" | "build-dependencies");
    match keys[..] {
        ["workspace", "members" | "default-members" | "exclude"] | ["features", _] => true,
        ["target", .., table, _, "features"] | ["workspace", table, _, "features"] => {
            of_features(table)
        }
        [table, _, "features"] => of_features(table),
        _ => false,
    }
}

pub(super) const NAMES: NamesOf = NamesOf {
    // A key twice in a table is an error.
    defined: &[
        directly("pair", "bare_key", How::Once),
        directly("pair", "quoted_key", How::Once),
        directly("pair", "dotted_key", How::Once),
        directly("table", "bare_key", How::Once),
        directly("table", "quoted_key", How::Once),
        directly("table", "dotted_key", How::Once),
    ],
    owners: &[("table", first)],
    inner: &["table_array_element", "inline_table"],
    ..NamesOf::NONE
};
