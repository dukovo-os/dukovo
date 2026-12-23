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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::said;

    const CTRL: Held = Held { ctrl: true, shift: false, other_button: false };
    const SHIFT: Held = Held { ctrl: false, shift: true, other_button: false };
    const BOTH: Held = Held { ctrl: true, shift: true, other_button: false };
    const NOTHING: Held = Held { ctrl: false, shift: false, other_button: false };

    fn drop(paths: &[&str], to: Target<'_>, held: Held) -> Result<Does, Option<String>> {
        let paths = paths.iter().map(|path| (*path).to_owned()).collect();
        let dragged = Dragged { paths, may_leave: true };
        let places = Places::new("/users/dana");
        on_drop(&dragged, to, held, &places).map_err(|why| why.map(|why| said(&why)))
    }

    #[test]
    fn a_drop_moves_on_one_drive_and_copies_to_another() {
        let work = Target::Folder("/users/dana/work");
        let stick = Target::Folder("/volumes/SANDISK/work");
        assert_eq!(drop(&["/users/dana/a"], work, NOTHING), Ok(Does::Move));
        assert_eq!(drop(&["/users/dana/a"], stick, NOTHING), Ok(Does::Copy));
        assert_eq!(drop(&["/volumes/SANDISK/a"], stick, NOTHING), Ok(Does::Move));
        let mixed = ["/users/dana/a", "/volumes/SANDISK/a"];
        assert_eq!(drop(&mixed, stick, NOTHING), Ok(Does::Copy));
        assert_eq!(drop(&["/users/dana/a"], stick, SHIFT), Ok(Does::Move));
        assert_eq!(drop(&["/users/dana/a"], work, CTRL), Ok(Does::Copy));
        assert_eq!(drop(&["/users/dana/a"], work, BOTH), Ok(Does::Link));
        let other = Held { other_button: true, ..NOTHING };
        assert_eq!(drop(&["/users/dana/a"], work, other), Ok(Does::Ask));
    }

    #[test]
    fn a_drop_where_it_came_from_does_nothing_but_a_copy_beside() {
        let home = Target::Folder("/users/dana");
        assert_eq!(drop(&["/users/dana/a"], home, NOTHING), Err(None));
        assert_eq!(drop(&["/users/dana/a"], home, SHIFT), Err(None));
        assert_eq!(drop(&["/users/dana/a"], home, CTRL), Ok(Does::Copy));
    }

    #[test]
    fn a_folder_goes_neither_into_itself_nor_into_what_dukovo_keeps() {
        let into = |to, held| drop(&["/users/dana/work"], Target::Folder(to), held);
        for held in [NOTHING, CTRL, SHIFT] {
            for to in ["/users/dana/work", "/users/dana/work/deep/er"] {
                assert!(matches!(into(to, held), Err(Some(_))), "{to}");
            }
        }
        assert_eq!(into("/users/dana/workshop", NOTHING), Ok(Does::Move));
        assert_eq!(into("/users/dana/work", BOTH), Ok(Does::Link));
        assert!(matches!(into("/system/commands", CTRL), Err(Some(_))));
    }

    #[test]
    fn what_must_stay_is_copied_and_never_moved() {
        let stick = Target::Folder("/volumes/SANDISK");
        let documents = ["/users/dana/documents"];
        assert_eq!(drop(&documents, stick, NOTHING), Ok(Does::Copy));
        assert!(matches!(drop(&documents, stick, SHIFT), Err(Some(_))));
        assert!(matches!(drop(&documents, Target::Trash, NOTHING), Err(Some(_))));
        assert_eq!(drop(&["/users/dana/a"], Target::Trash, NOTHING), Ok(Does::Move));
        // From a folder that is another's, a file is copied too.
        let dragged = Dragged { paths: vec!["/users/eva/a".into()], may_leave: false };
        let places = Places::new("/users/dana");
        let does = on_drop(&dragged, Target::Folder("/users/dana/work"), NOTHING, &places);
        assert_eq!(does, Ok(Does::Copy));
    }

    #[test]
    fn the_pointer_says_what_and_where() {
        let places = Places::new("/users/dana");
        let to = Target::Folder("/users/dana/documents");
        assert_eq!(said(&words(Does::Copy, to, &places)), "Copy to Documents");
        assert_eq!(said(&words(Does::Move, Target::Trash, &places)), "Move to the Trash");
        assert_eq!(Does::Ask.operation(), DropOperation::Copy);
    }
}
