// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The documents the person opened last (section 21.4 of the design), which
//! File > Open recent and a start page list. An app with documents keeps
//! them in a model of DukUI's own, in a file beside those of its windows.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::place;
use crate::command::Attributes;
use crate::cx::ModelCx;
use crate::stored::StoredFile;
use crate::{
    Commands, DateTime, FileRef, FileToken, Model, ModelCommands, Shared, Stored, Text, context,
};

/// How many are kept: what was opened before is found in Atlas.
const MOST: usize = 20;

/// A document the person opened, as [`recent_documents`] lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct RecentDocument {
    file: FileToken,
    /// The path of its folder, as the person knows it.
    folder: PathBuf,
    opened: DateTime,
}

impl RecentDocument {
    /// The file's name when it was opened. Reads nothing.
    #[must_use]
    pub fn name(&self) -> String {
        self.file.name()
    }

    /// The folder the file is in, in words for the person: "Documents", or
    /// "Code › site". Reads nothing.
    #[must_use]
    pub fn folder(&self) -> Text {
        place::words(&self.folder)
    }

    /// When the person opened it last.
    #[must_use]
    pub fn opened(&self) -> DateTime {
        self.opened
    }

    /// The file, for [`Cx::open_document`](crate::Cx::open_document).
    #[must_use]
    pub fn file(&self) -> FileToken {
        self.file.clone()
    }
}

/// The documents the person opened last in this app, the last one first, but
/// for those of `.private()` windows. A view that lists them is built again
/// as they change.
///
/// # Panics
///
/// In an app that has no [`App::documents`](crate::App::documents).
#[must_use]
pub fn recent_documents() -> Vec<RecentDocument> {
    assert!(context::desk().is_some(), "the app has no documents: add `.documents(..)` in main");
    Shared::<Recent>::of_app().get().files.clone()
}

/// The list, as it is kept.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub(crate) struct Recent {
    files: Vec<RecentDocument>,
}

impl StoredFile for Recent {
    const NAME: &'static str = ".dukui/recent";
}

impl Recent {
    pub(super) fn files(&self) -> &[RecentDocument] {
        &self.files
    }
}

/// Tells the list that `file` was opened.
pub(super) fn opened(file: &FileRef) -> RecentCmd {
    let folder = file.place().parent().map_or_else(PathBuf::new, Path::to_path_buf);
    RecentCmd::Opened(file.keep(), folder)
}

/// What changes the list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RecentCmd {
    /// The person opened the file, or saved a document as it, in this folder.
    Opened(FileToken, PathBuf),
    /// The file was there no more.
    Gone(FileToken),
    Clear,
}

impl Commands for RecentCmd {
    fn id(&self) -> &'static str {
        match self {
            RecentCmd::Opened(..) => "dukui-recent.opened",
            RecentCmd::Gone(_) => "dukui-recent.gone",
            RecentCmd::Clear => "dukui-recent.clear",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for RecentCmd {
    type Model = Recent;
}

impl Model for Recent {
    type Command = RecentCmd;

    fn run(&mut self, command: RecentCmd, cx: &mut ModelCx<Recent>) {
        match command {
            RecentCmd::Opened(file, folder) => {
                self.files.retain(|had| had.file != file);
                self.files.insert(0, RecentDocument { file, folder, opened: cx.now() });
                self.files.truncate(MOST);
            }
            RecentCmd::Gone(file) => self.files.retain(|had| had.file != file),
            RecentCmd::Clear => self.files.clear(),
        }
    }
}
