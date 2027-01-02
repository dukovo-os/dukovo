// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The other names of what a box does not have, and nor does an app that works
//! in a folder in place (`super::super::in_place`).
//!
//! A file may have several names (hard links), as in a copy of the home that
//! shares its files (`cp -al`). The box's view hides `~/.ssh/id_ed25519`, and
//! holds `~/.nukeshrc` to be read alone, by those names. A folder that the
//! person picked and that has another name of such a file would hand it over
//! all the same. A box with such a folder does not start, and the person is
//! told both names: only they know which of the two is to go.
//!
//! A link in a guarded folder is the other half of this. `~/.config/git/config`
//! may lead to `~/dotfiles/git/config`, which the view holds under neither name:
//! a box that may write `~/dotfiles` would choose what git runs outside. The
//! places themselves may be links, which the view follows
//! ([`super::super::guarded`]).
//!
//! The folders are looked through only if a guarded file has a second name at
//! all, which is rare. The places that the desktop runs or goes by get files of
//! their own instead ([`super::super::guarded::leave_one_name`]): their other
//! name keeps the old one.

use std::collections::BTreeMap;
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use actions::boxes::{Folder, HIDDEN, STARTS, shortened};

/// The most names that are looked at, in the guarded places and again in the
/// folders: a second of work. Past it the box does not start, as nobody knows
/// what else is there.
pub(in crate::bundles) const NAMES_MOST: usize = 400_000;

/// After how many names it is asked whether to go on: a second of work on a
/// slow disk, where each name is a read of its own.
const LOOKS_EVERY: usize = 100;

/// How many links are followed one after the other, as the kernel does.
const LINKS_MOST: usize = 40;

/// Where the boxes are, each with its record and its own home.
const BOXES: &str = ".local/state/actions/boxes";

/// Whether `path` is the home of one of the boxes in `boxes`. It holds what
/// programs in that box made, of which nothing is kept from another box but by
/// its place.
fn is_box_home(path: &Path, boxes: &Path) -> bool {
    path.ends_with("home") && path.parent().and_then(Path::parent) == Some(boxes)
}

/// What tells a file from every other one.
fn identity(found: &Metadata) -> (u64, u64) {
    (found.dev(), found.ino())
}

/// A link in a guarded place.
struct Lead {
    link: PathBuf,
    /// A link on its way, or what is at its end.
    to: PathBuf,
    /// Whether no box may even read it.
    hidden: bool,
}

/// Each step on the way of `link`: as its text says, and by its real folder.
fn steps(link: &Path) -> Vec<PathBuf> {
    let mut steps = Vec::new();
    let mut at = link.to_owned();
    for _ in 0..LINKS_MOST {
        let Ok(target) = fs::read_link(&at) else { break };
        let Some(to) = at.parent().map(|folder| folder.join(target)) else { break };
        // What a link leads to need not be there: a box could make it.
        let real = match (to.parent().map(fs::canonicalize), to.file_name()) {
            (Some(Ok(folder)), Some(name)) => folder.join(name),
            _ => break,
        };
        at.clone_from(&real);
        steps.extend([to, real]);
    }
    steps
}

/// Has `each` told of every file and link below `top`, and `top` itself, with no
/// link followed but at `top`, and nothing told of a folder that `skips`, or
/// that the person may not look into.
///
/// # Errors
///
/// When there are more names than `most` has left, or it ends.
fn walk(
    top: &Path,
    most: &mut Most<'_>,
    skips: impl Fn(&Path) -> bool,
    each: &mut impl FnMut(&Path, &Metadata),
) -> Result<(), ()> {
    let Ok(top) = fs::canonicalize(top) else { return Ok(()) };
    let mut waits: Vec<PathBuf> = vec![top];
    while let Some(path) = waits.pop() {
        most.names = most.names.checked_sub(1).ok_or(())?;
        if most.names.is_multiple_of(LOOKS_EVERY) && !(most.goes_on)() {
            return Err(());
        }
        let Ok(found) = fs::symlink_metadata(&path) else { continue };
        if found.is_file() || found.is_symlink() {
            each(&path, &found);
        }
        if !found.is_dir() || skips(&path) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&path) else { continue };
        waits.extend(entries.flatten().map(|entry| entry.path()));
    }
    Ok(())
}

/// How far is looked.
#[derive(Clone, Copy)]
pub(in crate::bundles) struct Most<'a> {
    /// The most names, in the guarded places and again in the folders.
    pub names: usize,
    /// Whether it goes on, which is asked every [`LOOKS_EVERY`] names.
    pub goes_on: &'a dyn Fn() -> bool,
}

impl Most<'_> {
    /// As far as a start goes, which waits for it.
    pub(in crate::bundles) const OF_A_START: Most<'static> =
        Most { names: NAMES_MOST, goes_on: &|| true };
}

/// Why folders are none that a program in a sandbox may have, each in words.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::bundles) enum Not {
    /// One has another name of what is kept from it.
    OtherName(String),
    /// More is there than could be looked through.
    TooMany(String),
}

impl Not {
    /// The words.
    pub(in crate::bundles) fn words(self) -> String {
        match self {
            Not::OtherName(words) | Not::TooMany(words) => words,
        }
    }
}

/// Refuses `folders` where one of them has another name of a file in `home`
/// that no program in a sandbox has, or that decides what starts outside, and
/// where that takes more than `most`. `says` tells the person why it takes a
/// while: on a slow disk that is minutes.
pub(in crate::bundles) fn check(
    folders: &[Folder],
    home: &str,
    most: Most<'_>,
    says: impl FnOnce(String),
) -> Result<(), Not> {
    // The names in the guarded places of each file there that has several.
    let mut shared: BTreeMap<(u64, u64), Vec<PathBuf>> = BTreeMap::new();
    let (mut leads, mut held) = (Vec::new(), Vec::new());
    let boxes = Path::new(home).join(BOXES);
    let mut left = most;
    for place in HIDDEN.into_iter().chain(STARTS).chain([super::super::guarded::DEVELOPER]) {
        let hidden = !STARTS.contains(&place);
        let mut keep = |path: &Path, found: &Metadata| {
            if found.is_symlink() {
                let steps = steps(path).into_iter();
                leads.extend(steps.map(|to| Lead { link: path.to_owned(), to, hidden }));
            } else if found.nlink() > 1 {
                shared.entry(identity(found)).or_default().push(path.to_owned());
            }
        };
        let top = Path::new(home).join(place);
        walk(&top, &mut left, |path| is_box_home(path, &boxes), &mut keep).map_err(|()| {
            Not::TooMany(format!("~/{place} has more files than can be looked at"))
        })?;
        held.extend(fs::canonicalize(top));
    }
    let short = |path: &Path| shortened(&path.to_string_lossy(), home);
    // What lies in a guarded place is in the box's view as it is to be.
    leads.retain(|lead| !held.iter().any(|top| lead.to.starts_with(top)));
    for folder in folders {
        let its = Path::new(&folder.path);
        let reaches = |lead: &&Lead| {
            (lead.hidden || folder.write) && (lead.to.starts_with(its) || its.starts_with(&lead.to))
        };
        if let Some(Lead { link, to, .. }) = leads.iter().find(reaches) {
            return Err(Not::OtherName(format!(
                "{} is a link to {}, which nothing in a sandbox may have or change: put the file \
                 itself there, or pick another folder",
                short(link),
                short(to)
            )));
        }
    }
    let Some(first) = shared.values().flatten().next() else { return Ok(()) };
    says(format!(
        "{} has another name: each folder given is looked through for it, which can take a while",
        short(first)
    ));
    let mut left = most;
    for folder in folders {
        let mut other = None;
        let mut look = |path: &Path, found: &Metadata| {
            // Its guarded names are in the box's view as they are to be.
            if let Some(names) = shared.get(&identity(found))
                && !names.iter().any(|name| name == path)
            {
                other = Some((path.to_owned(), names[0].clone()));
            }
        };
        let looked = walk(Path::new(&folder.path), &mut left, |_| false, &mut look);
        if let Some((path, kept)) = other {
            return Err(Not::OtherName(format!(
                "{} is another name of {}, which nothing in a sandbox may have or change: delete \
                 one of the two names, or pick another folder",
                short(&path),
                short(&kept)
            )));
        }
        looked.map_err(|()| {
            Not::TooMany(format!(
                "{} has another name, and {} has more files than can be looked at for it: pick a \
                 smaller folder",
                short(first),
                shortened(&folder.path, home)
            ))
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::super::tests::{Home, boxed};
    use super::*;

    /// [`super::check`] of a box with `folders`, as its start does it.
    fn check(folders: &[(&str, bool)], home: &Home) -> Result<(), String> {
        let boxed = boxed(folders, false);
        let home = home.0.to_str().unwrap();
        super::check(&boxed.folders, home, Most::OF_A_START, drop).map_err(Not::words)
    }

    fn checked(home: &Home, folder: &str) -> Result<(), String> {
        check(&[(folder, false)], home)
    }

    #[test]
    fn a_folder_with_another_name_of_a_key_is_no_folder_of_a_box() {
        let home = Home::new("other-names");
        let key = home.file(".ssh/id_ed25519");
        let work = home.folder("work/old");
        home.file("work/plan");
        fs::hard_link(home.at("work/plan"), home.at("work/copy")).unwrap();
        assert_eq!(checked(&home, &home.at("work")), Ok(()), "its own files may share");
        fs::hard_link(&key, format!("{work}/key")).unwrap();
        let why = checked(&home, &home.at("work")).unwrap_err();
        assert!(why.starts_with("~/work/old/key is another name of ~/.ssh/id_ed25519"), "{why}");
        assert_eq!(checked(&home, &home.folder("mail")), Ok(()), "it is not in that one");
    }

    #[test]
    fn neither_is_one_with_another_name_of_what_a_shell_reads_as_it_starts() {
        let home = Home::new("other-start");
        let start = home.file(".nukeshrc");
        home.folder("dotfiles");
        fs::hard_link(start, home.at("dotfiles/nukeshrc")).unwrap();
        assert!(checked(&home, &home.at("dotfiles")).is_err());
        // Two guarded names of one file are guarded both.
        fs::hard_link(home.file(".config/git/config"), home.at(".config/nukesh")).unwrap();
        fs::remove_file(home.at("dotfiles/nukeshrc")).unwrap();
        assert_eq!(checked(&home, &home.at(".config")), Ok(()));
    }

    #[test]
    fn the_record_of_a_box_is_looked_for_and_not_what_programs_made_in_its_home() {
        let home = Home::new("other-records");
        let record = home.file(".local/state/actions/boxes/mail/box.json");
        let made = home.file(".local/state/actions/boxes/mail/home/made");
        home.folder("work");
        fs::hard_link(made, home.at("work/made")).unwrap();
        assert_eq!(checked(&home, &home.at("work")), Ok(()));
        fs::hard_link(record, home.at("work/box.json")).unwrap();
        assert!(checked(&home, &home.at("work")).is_err());
    }

    #[test]
    fn what_a_link_in_a_guarded_folder_leads_to_is_in_no_box_that_could_use_it() {
        let home = Home::new("other-links");
        let of = |name: &str| home.at(name);
        let checked = |folder: &str, write| check(&[(folder, write)], &home);
        home.file("dotfiles/git/config");
        home.folder(".config/git");
        symlink("../../dotfiles/git/config", of(".config/git/config")).unwrap();
        let why = checked(&of("dotfiles"), true).unwrap_err();
        assert!(why.starts_with("~/.config/git/config is a link to ~/"), "{why}");
        assert_eq!(checked(&of("dotfiles"), false), Ok(()), "it may read what git goes by");
        assert_eq!(checked(&home.folder("work"), true), Ok(()));
        // A key is not to be read either, and a link on the way counts.
        home.file("keys/id");
        home.folder(".ssh");
        symlink(of("keys/id"), of("work/id")).unwrap();
        symlink(of("work/id"), of(".ssh/id")).unwrap();
        for folder in ["keys", "work"] {
            assert!(checked(&of(folder), false).is_err(), "{folder}");
        }
        // What is not there yet could be made.
        home.folder("later");
        symlink(of("later/env.nu"), home.folder(".config/nukesh") + "/env.nu").unwrap();
        assert!(checked(&of("later"), true).is_err());
        // One that stays in a guarded place is held there.
        fs::remove_file(of(".config/nukesh/env.nu")).unwrap();
        fs::remove_file(of(".config/git/config")).unwrap();
        symlink("attributes", of(".config/git/config")).unwrap();
        assert_eq!(checked(&of(".config"), true), Ok(()));
    }

    #[test]
    fn what_cannot_be_looked_through_is_refused_only_if_a_guarded_file_has_two_names() {
        let home = Home::new("other-many");
        let key = home.file(".netrc");
        for name in ["work/a", "work/b", "work/c"] {
            home.file(name);
        }
        let work = home.at("work");
        let mut said = Vec::new();
        let mut within = |names| {
            let boxed = boxed(&[(&work, true)], false);
            let (home, most) = (home.0.to_str().unwrap(), Most { names, goes_on: &|| true });
            super::check(&boxed.folders, home, most, |why| said.push(why)).map_err(Not::words)
        };
        assert_eq!(within(3), Ok(()));
        fs::hard_link(key, home.at("elsewhere")).unwrap();
        let why = within(3).unwrap_err();
        assert!(why.contains("more files than"), "{why}");
        assert_eq!(within(4), Ok(()));
        assert!(said.len() == 2 && said[0].starts_with("~/.netrc has another name"), "{said:?}");
        let boxed = boxed(&[(&work, true)], false);
        let most = Most { names: LOOKS_EVERY + 1, goes_on: &|| false };
        let over = super::check(&boxed.folders, home.0.to_str().unwrap(), most, drop);
        assert!(matches!(over, Err(Not::TooMany(_))), "nobody waits any more: {over:?}");
    }
}
