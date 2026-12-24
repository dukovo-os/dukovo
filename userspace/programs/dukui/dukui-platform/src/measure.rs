// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a measuring build counts of the platform's work, since the program
//! started.

use std::sync::atomic::{AtomicU64, Ordering};

static COPIED: AtomicU64 = AtomicU64::new(0);

/// The bytes copied into windows' buffers and between them.
#[must_use]
pub fn bytes_copied() -> u64 {
    COPIED.load(Ordering::Relaxed)
}

pub(crate) fn copied(bytes: usize) {
    COPIED.fetch_add(bytes as u64, Ordering::Relaxed);
}
