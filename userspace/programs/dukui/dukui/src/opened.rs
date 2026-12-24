// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app was opened with: [`Opened`] (section 7.7 of the design).

use crate::{FileRef, Url};

/// The files and links of one request to open something with the app: the
/// app's first launch, or a later one, which reaches the app that runs.
/// [`App::on_open`](crate::App::on_open) makes a command of it.
///
/// A link asks and does not act: any page or message can hold one. Show
/// what it names, check it as you check a client's arguments, and never
/// delete, send or pay because of one without asking the person first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opened {
    pub(crate) files: Vec<FileRef>,
    pub(crate) links: Vec<Url>,
}

impl Opened {
    /// The files and folders, in the order they were given.
    #[must_use]
    pub fn files(&self) -> &[FileRef] {
        &self.files
    }

    /// The links, in the order they were given.
    #[must_use]
    pub fn links(&self) -> &[Url] {
        &self.links
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty() && self.links.is_empty()
    }
}

crate::recording::kept::own_record!(Opened { files, links });
