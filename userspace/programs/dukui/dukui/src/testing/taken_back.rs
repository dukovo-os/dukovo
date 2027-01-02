// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person takes back from a test's app, and what the app lets go of:
//! a token of it opens nothing from then on, as on a Dukovo.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::TestApp;

/// The files that a test's app has no more. That of an app that runs for a
/// person has none, and is passed over.
#[derive(Default)]
pub(crate) struct BackDouble(Mutex<State>);

#[derive(Default)]
struct State {
    /// Whether this is a test's, which never asks docd.
    stands_in: bool,
    back: HashSet<PathBuf>,
}

impl BackDouble {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn stand_in(&self) {
        self.lock().stands_in = true;
    }

    pub(crate) fn stands_in(&self) -> bool {
        self.lock().stands_in
    }

    /// The app has the file at `path` no more.
    pub(crate) fn takes(&self, path: PathBuf) {
        self.lock().back.insert(path);
    }

    pub(crate) fn has(&self, path: &Path) -> bool {
        self.lock().back.contains(path)
    }
}

impl TestApp {
    /// Plays the person who takes the file or folder at `path` back in
    /// Settings: the [`FileToken`](crate::FileToken) of it opens nothing from
    /// then on, in a task of the app's. A Dukovo closes an app that works in
    /// the folder, so a test makes the app again with what it keeps and calls
    /// this first.
    ///
    /// ```
    /// # use dukui::testing::TestApp;
    /// # fn test(app: &mut TestApp) {
    /// let folder = app.test_folder();
    /// app.take_back(folder.path());
    /// # }
    /// ```
    pub fn take_back(&mut self, path: impl AsRef<Path>) {
        let path = path.as_ref().to_path_buf();
        if self.waiting.is_some() {
            // Before its windows open what they keep.
            self.taken_back.push(path);
        } else {
            self.engine_mut().host.runtime_mut().back_double().takes(path);
        }
    }

    /// Whether the app gave the file or folder at `path` back
    /// ([`Cx::give_back`](crate::Cx::give_back)), or the person took it.
    #[must_use]
    pub fn has_given_back(&mut self, path: impl AsRef<Path>) -> bool {
        self.start();
        self.engine_mut().host.runtime_mut().back_double().has(path.as_ref())
    }
}
