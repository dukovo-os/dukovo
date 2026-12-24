// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Places with snapshots for the tests of programs that show earlier
//! versions: plain folders, which [`Earlier::of`] finds before it asks the
//! system.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::{Earlier, Snapshot};

static PLACES: Mutex<Vec<(PathBuf, Vec<Snapshot>)>> = Mutex::new(Vec::new());

/// Has the folder `top` be a place with these `snapshots` from now on, in
/// this process.
///
/// # Panics
///
/// If another test panicked as it did the same.
pub fn add_place(top: PathBuf, snapshots: Vec<Snapshot>) {
    PLACES.lock().unwrap().push((top, snapshots));
}

/// The place that `path` is in, if it is one of a test.
pub(crate) fn find(path: &Path) -> Option<Earlier> {
    let places = PLACES.lock().unwrap();
    let (top, snapshots) = places.iter().find(|(top, _)| path.starts_with(top))?;
    let inner = path.strip_prefix(top).ok()?;
    Some(Earlier::new(top.clone(), inner.to_path_buf(), snapshots.clone()))
}
