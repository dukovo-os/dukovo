// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What reaches the page "Bring in photos": what a person chooses on it,
//! and what the phone, the disk and the window tell it.

use std::sync::Arc;

use dukui::{SelectionChange, Text, Visible, t};
use file_kit::names::Name;
use file_kit::phones::Look;
use file_kit::photos::{self, Before, Folders};

use super::goal::Size;

/// What reaches the page.
#[derive(Clone, Debug, PartialEq)]
pub enum PhotosCommand {
    /// All photos that show are chosen, or none.
    ChooseAll(bool),
    /// Other photos were chosen.
    Select(SelectionChange<Name>),
    /// The photos that came in before show too, or not.
    ShowAll(bool),
    /// These photos are on the screen now.
    Seen(Visible<Name>),
    /// The photos are to be this large.
    Sized(Size),
    /// The wheel was turned with Ctrl held, by so many steps.
    Zoomed(i32),
    /// Which folder the photos go to was chosen from the list, or that it
    /// is another one, which is asked for next.
    To(Option<String>),
    /// This folder was chosen for them, or none.
    Folder(Option<String>),
    /// They go into folders of this kind, or the folder has none.
    InFolders(Folders, bool),
    /// Each is to go from the phone once it was read back here, or not.
    DeleteAfter(bool),
    /// The person wants to go back to where they came from.
    Cancel,
    /// So many photos are to be brought in.
    BringIn(usize),
    /// The folders were made, and docd is to be asked for this work; or why
    /// they were not.
    Ready(Result<Arc<photos::BringIn>, String>),
    /// The folder with this path is to be shown.
    Open(String),
    /// The photos are looked for once more.
    LookAgain,
    /// The list of what came in was read.
    Before(Arc<Before>),
    /// The phone told something of its photos.
    Look(Look),
}

impl PhotosCommand {
    /// Whether a person did it: the page is the one they use then.
    #[must_use]
    pub fn is_persons(&self) -> bool {
        !matches!(self, Self::Seen(_) | Self::Ready(_) | Self::Before(_) | Self::Look(_))
    }

    /// Its words, for what is pressed.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        Some(match self {
            Self::ChooseAll(true) => t!("atlas-photos-choose-all"),
            Self::ChooseAll(false) => t!("atlas-photos-choose-none"),
            Self::ShowAll(false) => t!("atlas-photos-new-ones"),
            Self::ShowAll(true) => t!("atlas-photos-all"),
            Self::Sized(size) => size.words(),
            Self::To(_) => t!("atlas-photos-to"),
            Self::InFolders(Folders::Day, _) => t!("atlas-photos-by-day"),
            Self::InFolders(..) => t!("atlas-photos-by-month"),
            Self::DeleteAfter(_) => t!("atlas-photos-delete-after"),
            Self::Cancel => t!("atlas-photos-cancel"),
            Self::BringIn(count) => t!("atlas-photos-bring-in", count = count),
            Self::Open(_) => t!("atlas-photos-open"),
            Self::LookAgain => t!("atlas-photos-look-again"),
            _ => return None,
        })
    }

    /// The same with `value`, for a box that is ticked or not.
    #[must_use]
    pub fn with_tick(self, value: bool) -> PhotosCommand {
        match self {
            Self::InFolders(folders, _) => Self::InFolders(folders, value),
            Self::DeleteAfter(_) => Self::DeleteAfter(value),
            other => other,
        }
    }
}
