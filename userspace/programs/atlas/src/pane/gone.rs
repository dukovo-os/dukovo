// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder that went while a pane shows it, or was not there when the pane
//! came to it. docd is asked once whether it is in the Trash, so that the
//! person can put it back from where they are.

use file_kit::list::Phase;
use file_kit::places::Where;
use file_kit::work::Thrown;

use super::Pane;

/// What is known of a folder that is gone.
#[derive(Clone, Debug, PartialEq)]
pub enum Gone {
    /// docd was asked whether it is in the Trash.
    Asked,
    /// It is there, or was in what is there.
    InTrash(Thrown),
}

impl Pane {
    /// What the folder that is gone is in the Trash.
    #[must_use]
    pub fn thrown(&self) -> Option<&Thrown> {
        match &self.gone {
            Some(Gone::InTrash(thrown)) => Some(thrown),
            _ => None,
        }
    }

    /// The path that docd is to be asked for now, once for each time that
    /// the folder went.
    pub fn went(&mut self) -> Option<String> {
        if !self.rows().is_some_and(|rows| *rows.phase() == Phase::Gone) {
            self.gone = None;
            return None;
        }
        let Where::Folder(path) = self.history.now() else { return None };
        let path = path.clone();
        self.gone.is_none().then(|| {
            self.gone = Some(Gone::Asked);
            path
        })
    }

    /// The folder at `path` was found in the Trash.
    pub fn found_thrown(&mut self, path: &str, thrown: Thrown) {
        if self.gone.is_some() && self.path() == Some(path) {
            self.gone = Some(Gone::InTrash(thrown));
        }
    }
}
