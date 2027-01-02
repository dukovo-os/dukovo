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
///
/// The command that `on_open` makes runs with the [`Origin`](crate::Origin)
/// of who had it opened. It is the person's when they opened it from the
/// desktop, a terminal or by a press in another app; a client's when an AI
/// client had another app open it; and `Origin::App` when another app opened
/// it by itself. An app that takes links from nobody but the person looks at
/// [`Cx::origin`](crate::Cx::origin).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opened {
    pub(crate) files: Vec<FileRef>,
    pub(crate) links: Vec<Url>,
    /// Whether the app's first window was opened to hear of it.
    pub(crate) has_new_window: bool,
    /// The ID of the app that sent the link.
    pub(crate) sender: Option<String>,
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

    /// Whether the window this comes to was opened for it: the app's first
    /// window, which the person has done nothing in yet. Show what is opened
    /// in it then, and not beside what it began with.
    #[must_use]
    pub fn has_new_window(&self) -> bool {
        self.has_new_window
    }

    /// The ID of the app that sent the link, as "org.example.notes". The file
    /// service says it, so the app cannot name another. None for files, for
    /// a link that the person opened from the desktop or a terminal, and for
    /// one from a program outside a sandbox.
    #[must_use]
    pub fn sender(&self) -> Option<&str> {
        self.sender.as_deref()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty() && self.links.is_empty()
    }
}

crate::recording::kept::own_record!(Opened { files, links; value has_new_window, sender });
