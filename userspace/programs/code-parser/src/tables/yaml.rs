// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! YAML.

use super::{How, ListOf, NamesOf, Order, directly, field, field_key, once, one_document};

pub(super) const LISTS: &[ListOf] = &[
    // YAML 1.2, 3.2.2.1: the order of keys is no part of what a mapping says.
    // But a name for a value, `&name`, has to come before its use, `*name`.
    ListOf {
        within: &["block_mapping"],
        items: &["block_mapping_pair"],
        key: field_key,
        order: Order::FreeWithout("alias"),
        ..ListOf::LINES
    },
    ListOf {
        within: &["flow_mapping"],
        items: &["flow_pair"],
        separator: Some(','),
        key: field_key,
        order: Order::FreeWithout("alias"),
        ..ListOf::LINES
    },
    // A sequence is one: steps that are taken, as a rule.
    ListOf { within: &["block_sequence"], items: &["block_sequence_item"], ..ListOf::LINES },
    ListOf {
        within: &["flow_sequence"],
        items: &["flow_node"],
        separator: Some(','),
        ..ListOf::LINES
    },
];

pub(super) const NAMES: NamesOf = NamesOf {
    names: &["alias_name"],
    defined: &[
        // A key twice in a mapping is an error.
        once("block_mapping_pair", "key"),
        once("flow_pair", "key"),
        directly("anchor", "anchor_name", How::Often),
    ],
    owners: &[("stream", one_document), ("block_mapping_pair", |pair| field(pair, "key"))],
    inner: &["block_sequence", "flow_sequence", "flow_mapping"],
    ..NamesOf::NONE
};
