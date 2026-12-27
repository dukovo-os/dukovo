// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a drop of files on a folder does.
//!
//! Within a drive files move, and between two they are copied, as
//! everybody expects of a drag. Ctrl copies, Shift moves, and both together
//! make links; a drag with the other button asks. What it will be is said at
//! the pointer before the files are let go, and what cannot be is refused
//! there with its reason.

use dukui::drag::{DataKind, DropOffer, DropOperation};
use dukui::{Text, t};
use file_work::places::{Keeper, closed, keeper};
use file_work::{is_in, split};

use crate::places::{Places, Where};
use crate::work::words;

/// What is being dragged, and what is the same for every place it is held
/// over: that is found out once, since the pointer goes over many while a
/// hundred thousand files hang on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dragged {
    paths: Vec<String>,
    /// Whether the person may take them out of the folder they are in.
    may_leave: bool,
    /// Whose place one of them is, if one is anybody's.
    keeper: Option<Keeper>,
    /// The folder that all of them are in, if it is one.
    folder: Option<String>,
    /// Whether all of them are on one drive.
    on_one_drive: bool,
}

impl Dragged {
    /// The files and folders `paths`, which the person may take out of
    /// where they are if `may_leave` says so.
    #[must_use]
    pub fn new(paths: Vec<String>, may_leave: bool, places: &Places) -> Dragged {
        let folder_of = |path: &String| split(path).map(|(folder, _)| folder.to_owned());
        let folder = paths.first().and_then(folder_of);
        let is_there = |path: &String| split(path).map(|(folder, _)| folder) == folder.as_deref();
        let is_one = paths.iter().all(is_there);
        let on_one_drive =
            is_one || paths.windows(2).all(|pair| places.same_drive(&pair[0], &pair[1]));
        Dragged {
            keeper: paths.iter().find_map(|path| keeper(path, places.home())),
            folder: folder.filter(|_| is_one),
            on_one_drive,
            may_leave,
            paths,
        }
    }

    /// Their paths, in the order they were given.
    #[must_use]
    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    /// Whether all of them are on the main disk.
    #[must_use]
    pub fn is_on_main_disk(&self, places: &Places) -> bool {
        self.on_one_drive && self.paths.first().is_some_and(|path| places.same_drive(path, "/"))
    }
}

/// What they are held over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target<'a> {
    /// The folder with this path.
    Folder(&'a str),
    /// The Trash.
    Trash,
}

impl Target<'_> {
    /// The place `at`, if it takes files.
    #[must_use]
    pub fn of(at: &Where) -> Option<Target<'_>> {
        match at {
            Where::Folder(path) => Some(Target::Folder(path)),
            Where::Trash => Some(Target::Trash),
            Where::Administrator(_)
            | Where::Computer
            | Where::Recent
            | Where::Shared
            | Where::Network
            | Where::Search(_)
            | Where::Earlier(_)
            | Where::Photos(_) => None,
        }
    }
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

impl Held {
    /// The keys that are held while `offer` is made.
    #[must_use]
    pub fn of(offer: &DropOffer) -> Held {
        let keys = offer.modifiers();
        Held { ctrl: keys.control, shift: keys.shift, other_button: offer.asks() }
    }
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
    let stays = dragged.keeper;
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
    let all_there = dragged.folder.as_deref() == Some(folder);
    let into_itself = dragged.paths.iter().any(|path| is_in(folder, path));
    let does = match (held.ctrl, held.shift) {
        (true, true) => Does::Link,
        (true, false) => Does::Copy,
        (false, true) => Does::Move,
        (false, false) if all_there => return Err(None),
        // What cannot leave its place can still be copied from it.
        (false, false) if stays.is_some() || !dragged.may_leave => Does::Copy,
        (false, false) => {
            let first = dragged.paths.first();
            let is_near = first.is_some_and(|path| places.same_drive(path, folder));
            if is_near && dragged.on_one_drive { Does::Move } else { Does::Copy }
        }
    };
    match does {
        Does::Move if all_there => Err(None),
        Does::Move | Does::Copy if into_itself => Err(Some(t!("file-kit-drop-into-itself"))),
        Does::Move => stays.map_or(Ok(does), |who| Err(Some(words::kept(who)))),
        _ => Ok(does),
    }
}

/// The same of what another program drags, of which no more is known until
/// it is dropped than whether all of it `is_on_main_disk`.
///
/// # Errors
///
/// The reason to say at the pointer.
pub fn on_drop_of_others(
    is_on_main_disk: bool,
    target: Target<'_>,
    held: Held,
    places: &Places,
) -> Result<Does, Text> {
    let Target::Folder(folder) = target else { return Ok(Does::Move) };
    if let Some(who) = closed(folder, places.home()) {
        return Err(words::kept(who));
    }
    Ok(match (held.ctrl, held.shift) {
        _ if held.other_button => Does::Ask,
        (true, true) => Does::Link,
        (true, false) => Does::Copy,
        (false, true) => Does::Move,
        (false, false) if is_on_main_disk && places.same_drive(folder, "/") => Does::Move,
        (false, false) => Does::Copy,
    })
}

/// What a drop of `offer` on `target` does: of `own`, which this program
/// drags, or else of what another one does.
///
/// # Errors
///
/// As those of [`on_drop`].
pub fn offered(
    offer: &DropOffer,
    own: Option<&Dragged>,
    target: Target<'_>,
    places: &Places,
) -> Result<Does, Option<Text>> {
    let held = Held::of(offer);
    let Some(own) = own else {
        let is_on_main_disk = offer.kinds().contains(&DataKind::MainDisk);
        return on_drop_of_others(is_on_main_disk, target, held, places).map_err(Some);
    };
    on_drop(own, target, held, places)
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
        let places = Places::new("/users/dana");
        let dragged = Dragged::new(paths, true, &places);
        on_drop(&dragged, to, held, &places).map_err(|why| why.map(|why| said(&why)))
    }

    #[test]
    fn what_another_program_drags_moves_within_the_main_disk_alone() {
        let places = Places::new("/users/dana");
        let work = Target::Folder("/users/dana/work");
        let stick = Target::Folder("/volumes/SANDISK/work");
        let drop = |is_on_main_disk, target, held| {
            on_drop_of_others(is_on_main_disk, target, held, &places).map_err(|why| said(&why))
        };
        assert_eq!(drop(true, work, NOTHING), Ok(Does::Move));
        assert_eq!(drop(true, work, CTRL), Ok(Does::Copy));
        assert_eq!(drop(true, stick, NOTHING), Ok(Does::Copy));
        assert_eq!(drop(false, work, NOTHING), Ok(Does::Copy));
        assert_eq!(drop(false, work, SHIFT), Ok(Does::Move));
        assert_eq!(drop(false, work, BOTH), Ok(Does::Link));
        assert_eq!(drop(false, Target::Trash, NOTHING), Ok(Does::Move));
        assert!(drop(true, Target::Folder("/system"), NOTHING).is_err());
        let dragged = |paths: &[&str]| {
            let paths = paths.iter().map(|path| (*path).to_owned()).collect();
            Dragged::new(paths, true, &places).is_on_main_disk(&places)
        };
        assert!(dragged(&["/users/dana/a", "/shared/b"]));
        assert!(!dragged(&["/users/dana/a", "/volumes/SANDISK/b"]));
        assert!(!dragged(&["/volumes/SANDISK/a"]));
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
        assert_eq!(drop(&mixed, work, NOTHING), Ok(Does::Copy));
        let two = ["/users/dana/a", "/shared/b"];
        assert_eq!(drop(&two, work, NOTHING), Ok(Does::Move), "both on the main disk");
        assert_eq!(
            drop(&two, Target::Folder("/shared"), SHIFT),
            Ok(Does::Move),
            "one is not there"
        );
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
        let places = Places::new("/users/dana");
        let dragged = Dragged::new(vec!["/users/eva/a".into()], false, &places);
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
