// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's stored files in a test (section 23.2 of the design): each
//! `TestApp` has a data folder of its own, empty when it is made and
//! removed when it ends, so a test never touches the person's files.

use std::path::PathBuf;
use std::time::Duration;

use super::TestApp;
use crate::stored::disk::Disk;
use crate::stored::encode::Tree;
use crate::{FileErrorKind, StoredFile};

/// Longer than the longest a change waits to be written.
const LONG: Duration = Duration::from_secs(10);

impl TestApp {
    /// The app's data folder, which `app::data_folder()` gives the app. A
    /// test may put files in it before the app starts.
    #[must_use]
    pub fn data_folder(&self) -> PathBuf {
        self.data.path().to_path_buf()
    }

    /// Stores `value` as the app's model of its type, before the app
    /// starts: the app finds it as it finds what an earlier run left.
    ///
    /// # Panics
    ///
    /// Once the app runs, or when the value cannot be stored.
    #[expect(clippy::needless_pass_by_value, reason = "a test writes the value out in the call")]
    pub fn set_stored<T: StoredFile>(&mut self, value: T) {
        assert!(self.engine.is_none(), "`set_stored` comes before the app starts");
        let tree = Tree::that_reads_back(&value)
            .unwrap_or_else(|why| panic!("{} is not stored: {why}", T::NAME));
        let written = self.disk::<T>().write(tree, &[]);
        written.unwrap_or_else(|why| panic!("{} is not stored: {why}", T::NAME));
    }

    /// What the file of the app's stored model of type `T` holds, once the
    /// changes made so far are written; the type's default without a file.
    ///
    /// # Panics
    ///
    /// When the file cannot be read as a `T`.
    pub fn stored<T: StoredFile>(&mut self) -> T {
        self.settle_work();
        self.advance_stored(LONG);
        self.settle_work();
        let disk = self.disk::<T>();
        let loaded = disk.load(|value: &T| Tree::of(value).unwrap_or(Tree::List(Vec::new())));
        assert!(
            loaded.set_aside.is_none() && !disk.is_left_alone(),
            "{}.toml cannot be read as a {}",
            T::NAME,
            std::any::type_name::<T>()
        );
        loaded.value.unwrap_or_default()
    }

    /// Has every write of a stored file fail as `kind`, or succeed again.
    pub fn fail_stored_writes(&mut self, kind: impl Into<Option<FileErrorKind>>) {
        self.start();
        self.engine_mut().host.runtime_mut().store().refuse(kind.into());
    }

    /// Moves the waits of the stored files and of the windows' saves on,
    /// as the time a test's clock moves.
    pub(super) fn advance_stored(&mut self, by: Duration) {
        if let Some(engine) = &mut self.engine {
            engine.host.runtime_mut().store().elapse(by);
            engine.host.elapse_saving(by);
            engine.host.elapse_away(by);
            engine.host.elapse_leaving(by);
        }
    }

    fn disk<T: StoredFile>(&self) -> Disk {
        Disk::new(self.data.path().join(format!("{}.toml", T::NAME)))
    }
}
