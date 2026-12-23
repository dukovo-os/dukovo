// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a drop of files on a folder does.
//!
//! Within a drive files move, and between two they are copied, as
//! everybody expects of a drag. Ctrl copies, Shift moves, and both together
//! make links; a drag with the other button asks. What it will be is said at
//! the pointer before the files are let go, and what cannot be is refused
//! there with its reason.

use dukui::drag::DropOperation;
use dukui::{Text, t};
use file_work::places::{closed, keeper};
use file_work::{is_in, split};

use crate::places::Places;
use crate::work::words;

/// What is being dragged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dragged {
    /// The paths of the files and folders.
    pub paths: Vec<String>,
    /// Whether the person may take them out of the folder they are in.
    pub may_leave: bool,
}

/// What they are held over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target<'a> {
    /// The folder with this path.
    Folder(&'a str),
    /// The Trash.
    Trash,
}

/// What the person holds down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Ctrl.
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// The other button, instead of the first.
    pub other_button: bool,
}

/// What a drop does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Does {
    /// Moves the files there.
    Move,
    /// Copies them there.
    Copy,
    /// Makes links to them there.
    Link,
    /// Opens a menu with these and "Never mind".
    Ask,
}

impl Does {
    /// The same for DukUI, which draws the pointer by it; what is asked
    /// about looks like a copy.
    #[must_use]
    pub fn operation(self) -> DropOperation {
        match self {
            Does::Move => DropOperation::Move,
            Does::Copy | Does::Ask => DropOperation::Copy,
            Does::Link => DropOperation::Link,
        }
    }
}

/// What a drop of `dragged` on `target` does, or why it can do nothing
/// there. A drop where nothing would change has no reason: it is none.
///
/// # Errors
///
/// The reason to say at the pointer, or none.
pub fn on_drop(
    dragged: &Dragged,
    target: Target<'_>,
    held: Held,
    places: &Places,
) -> Result<Does, Option<Text>> {
    let stays = dragged.paths.iter().find_map(|path| keeper(path, places.home()));
    let folder = match target {
        Target::Folder(folder) => folder,
        Target::Trash => return stays.map_or(Ok(Does::Move), |who| Err(Some(words::kept(who)))),
    };
    if let Some(who) = closed(folder, places.home()) {
        return Err(Some(words::kept(who)));
    }
    if held.other_button {
        return Ok(Does::Ask);
    }
    let is_there = |path: &String| split(path).is_some_and(|(parent, _)| parent == folder);
    let all_there = dragged.paths.iter().all(is_there);
    let into_itself = dragged.paths.iter().any(|path| is_in(folder, path));
    let does = match (held.ctrl, held.shift) {
        (true, true) => Does::Link,
        (true, false) => Does::Copy,
        (false, true) => Does::Move,
        (false, false) if all_there => return Err(None),
        // What cannot leave its place can still be copied from it.
        (false, false) if stays.is_some() || !dragged.may_leave => Does::Copy,
        (false, false) => {
            let near = |path: &String| places.same_drive(path, folder);
            if dragged.paths.iter().all(near) { Does::Move } else { Does::Copy }
        }
    };
    match does {
        Does::Move if all_there => Err(None),
        Does::Move | Does::Copy if into_itself => Err(Some(t!("file-kit-drop-into-itself"))),
        Does::Move => stays.map_or(Ok(does), |who| Err(Some(words::kept(who)))),
        _ => Ok(does),
    }
}

/// What is said at the pointer: "Copy to Documents", "Move to Trash".
#[must_use]
pub fn words(does: Does, target: Target<'_>, places: &Places) -> Text {
    let Target::Folder(folder) = target else { return t!("file-kit-drop-trash") };
    let to = places.words(folder);
    match does {
        Does::Move => t!("file-kit-drop-move", to = to),
        Does::Copy => t!("file-kit-drop-copy", to = to),
        Does::Link => t!("file-kit-drop-link", to = to),
        Does::Ask => t!("file-kit-drop-ask", to = to),
    }
}
