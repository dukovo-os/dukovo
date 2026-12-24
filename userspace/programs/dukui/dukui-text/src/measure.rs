// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a measuring build counts of text's work, since the program started.

use std::sync::atomic::{AtomicU64, Ordering};

static SHAPED: AtomicU64 = AtomicU64::new(0);

/// The paragraphs shaped. A layout the cache keeps is not shaped again.
#[must_use]
pub fn paragraphs_shaped() -> u64 {
    SHAPED.load(Ordering::Relaxed)
}

pub(crate) fn shaped(text: &str) {
    let paragraphs = text.split(['\n', '\u{2029}']).count();
    SHAPED.fetch_add(paragraphs as u64, Ordering::Relaxed);
}
