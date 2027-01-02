// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shell.

use super::{ListOf, NamesOf, often, once};

pub(super) const LISTS: &[ListOf] = &[
    // The first pattern that fits counts.
    ListOf { within: &["case_statement"], items: &["case_item"], ..ListOf::LINES },
    // An array is one, and `"${all[@]}"` are a command's words in their order.
    ListOf {
        within: &["array"],
        items: &[
            "word",
            "string",
            "raw_string",
            "number",
            "concatenation",
            "simple_expansion",
            "expansion",
            "command_substitution",
        ],
        ..ListOf::LINES
    },
];

pub(super) const NAMES: NamesOf = NamesOf {
    names: &["variable_name", "command_name"],
    defined: &[
        once("function_definition", "name"),
        often("variable_assignment", "name"),
        often("for_statement", "variable"),
    ],
    inner: &["compound_statement", "if_statement", "case_statement", "subshell"],
    ..NamesOf::NONE
};
