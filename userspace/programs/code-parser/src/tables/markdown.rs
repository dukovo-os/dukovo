// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Markdown.

use super::ListOf;

pub(super) const LISTS: &[ListOf] = &[
    // A person wrote them in this order.
    ListOf { within: &["list"], items: &["list_item"], ..ListOf::LINES },
];
