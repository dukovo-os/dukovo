// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Answering DukUI's file and folder choosers (section 20.6 of the
//! design) without using the dialog, and giving the chooser a home folder
//! of the test's own.

use std::path::{Path, PathBuf};

use super::TestApp;
use crate::file::FileRef;

impl TestApp {
    /// Answers the open chooser with the files or the folder at `paths`,
    /// as the person's choice of them would; no path cancels it.
    ///
    /// # Panics
    ///
    /// When no chooser is open in the window.
    pub fn answer_file_chooser<P: AsRef<Path>>(&mut self, paths: impl IntoIterator<Item = P>) {
        let files = paths.into_iter().map(|path| FileRef::chosen(path.as_ref().into())).collect();
        self.answer_chooser(files);
    }

    /// Cancels the open chooser, as the person's Escape does.
    ///
    /// # Panics
    ///
    /// When no chooser is open in the window.
    pub fn cancel_file_chooser(&mut self) {
        self.answer_chooser(Vec::new());
    }

    fn answer_chooser(&mut self, files: Vec<FileRef>) {
        self.start();
        assert!(
            self.engine_mut().host.answer_chooser(files),
            "no chooser is open: `cx.choose_file`, `cx.save_file` or `cx.choose_folder` opens one"
        );
        self.show();
    }

    /// Takes `home` for the person's home folder, which the chooser opens
    /// in and lists beside the folders.
    pub fn set_home(&mut self, home: impl Into<PathBuf>) {
        self.start();
        self.engine_mut().host.set_chooser_home(home.into());
    }
}
