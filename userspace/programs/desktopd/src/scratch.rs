// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders of the tests' own.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The number of a person that no computer has, so that no service of a
/// person's own answers a test.
pub(crate) const NOBODY: u32 = 4_000_000_000;

/// An empty folder that no other test has.
pub(crate) fn folder(name: &str) -> PathBuf {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let folder =
        std::env::temp_dir().join(format!("desktopd-{name}-{}-{call}", std::process::id()));
    // One left by an earlier run of the same process number.
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}
