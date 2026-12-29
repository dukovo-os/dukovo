// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Apps' folder names (ADR 0930). A bundle's folders are named by the
//! last part of its ID, its short name: `/applications/meander` and
//! `~/app-data/meander` for `org.dukovo.meander`, and `node@24` for the
//! line 24 of `org.nodejs.node`. bundled(8) gives each ID its name at its
//! first install on the machine, `SHORT-2` and on when another ID has it,
//! and keeps it for good, as it keeps the key an ID is bound to.
//!
//! Each reader finds an app's folder by its ID first, then by its name:
//! the ID names the folder on a machine that has not moved to names yet,
//! and where a move left a folder as it was. A release reads every older
//! layout (ADR 0454), so the rule is for good too.
//!
//! The release in the other slot must read the folders as well, as it is
//! where an update goes back to (ADR 0450). So bundled makes new folders
//! by their names, and moves the folders named by IDs, only when that
//! release is this one or newer: it ships [`MARK`].

use std::io;
use std::path::Path;

use dkv::develop::FromFolder;

use super::folder::Dir;

/// The names no app's folder may have: `applications/add-ons`,
/// `applications/commands` and `app-data/linux` (ADR 0622) are bundled's
/// own.
pub const RESERVED: [&str; 3] = ["add-ons", "commands", "linux"];
/// The last number a name that is taken is tried with: `SHORT-999`.
pub const LAST_SUFFIX: u32 = 999;
/// The mark, in a slot's system, that its release reads apps' folders by
/// their names.
pub const MARK: &str = "resources/bundled/folder-names";
/// The file in a slot that only a slot holding a system has.
const SYSTEM: &str = "startup/radix";
/// The bundles the system finds, for everyone, by the path of their ID:
/// Podman, which container services run as
/// `/applications/io.podman.podman/bin/podman` and hold in their views
/// (ADR 0641). bundled keeps a link at such an ID to its folder, as a
/// move leaves one at each bundle's ID.
pub const BY_ID: [&str; 1] = ["io.podman.podman"];

/// The most bytes of a label.
const LABEL_MAX: usize = 63;

/// The short name of the ID `base_id`: its last label, as `meander` of
/// `org.dukovo.meander`. An app that runs from its developer's folder (ADR
/// 1244) has the one of its manifest's ID with its ending behind it, as
/// `meander-dev` of `org.dukovo.meander.dev`, both together no longer than a
/// label.
#[must_use]
pub fn short(base_id: &str) -> String {
    let last = |id: &str| id.rsplit('.').next().unwrap_or(id).to_string();
    let Some((released, what)) = FromFolder::split(base_id) else { return last(base_id) };
    let ending = what.ending().replace('.', "-");
    let mut label = last(released);
    // A label is ASCII, and one that is cut may end in a `-`.
    label.truncate(LABEL_MAX - ending.len());
    format!("{}{ending}", label.trim_end_matches('-'))
}

/// Checks an app's name: a lowercase letter or digit, then letters,
/// digits and `-`, not ending in `-`, not one of [`RESERVED`]: the name of
/// an ID's last label, with a number after it. It never holds a `.`, so
/// it is never an ID nor one of bundled's own names, which start with
/// one.
///
/// # Errors
///
/// When `text` is not such a name.
pub fn check_name(text: &str) -> Result<(), String> {
    let plain = text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !text.starts_with('-')
        && !text.ends_with('-');
    // A label's 63, and `-999`.
    if !plain || text.is_empty() || text.len() > 67 {
        return Err(format!("{text:?} is not an app's name"));
    }
    if RESERVED.contains(&text) {
        return Err(format!("{text} is a name bundled keeps for itself"));
    }
    Ok(())
}

/// Checks an app's folder name: a name, perhaps with `@` and a line.
///
/// # Errors
///
/// When `text` is not such a name.
pub fn check_folder(text: &str) -> Result<(), String> {
    let (name, line) = text.split_once('@').map_or((text, None), |(n, l)| (n, Some(l)));
    check_name(name)?;
    line.map_or(Ok(()), manifest::bundle::check_version_line)
}

/// The names the ID `base_id` may have, in the order they are tried: its
/// short name, then `SHORT-2` to `SHORT-999`.
pub fn candidates(base_id: &str) -> impl Iterator<Item = String> {
    let short = short(base_id);
    std::iter::once(short.clone())
        .chain((2..=LAST_SUFFIX).map(move |number| format!("{short}-{number}")))
}

/// The folder name of the full ID `full_id`, whose ID has the name
/// `name`: the name, with `@LINE` for a line.
#[must_use]
pub fn folder(name: &str, full_id: &str) -> String {
    match full_id.split_once('@') {
        Some((_, line)) => format!("{name}@{line}"),
        None => name.into(),
    }
}

/// Whether what `mark` marks is in force when the system's slots are at
/// `slots`, the running one's and the other's, or it has none, as the live
/// system has not: when the other holds no system, or holds a release that
/// ships the mark, as [`MARK`], and so finds what this one writes. What
/// cannot be read keeps things as they are: a slot that cannot be
/// searched, and a running slot whose own system is not seen there, which
/// says the slots are not where they are looked for.
#[must_use]
pub fn in_force_at(slots: Option<(&Path, &Path)>, mark: &str) -> bool {
    let Some((running, other)) = slots else { return true };
    if !running.join(SYSTEM).try_exists().unwrap_or(false) {
        return false;
    }
    match other.join(SYSTEM).try_exists() {
        Ok(false) => true,
        Ok(true) => other.join(mark).try_exists().unwrap_or(false),
        Err(_) => false,
    }
}

/// Whether what `mark` marks is in force on this system
/// ([`in_force_at`]): with no record of the root Spark started from, as on
/// the live system, it is; with one that cannot be read, it is not.
#[must_use]
pub fn in_force(mark: &str) -> bool {
    match std::fs::symlink_metadata(spark_api::root::PATH) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return in_force_at(None, mark),
        Err(_) => return false,
        Ok(_) => {}
    }
    crate::sysupdate::place::root().is_ok_and(|root| {
        in_force_at(Some((&root.slot(root.running), &root.slot(root.running.other()))), mark)
    })
}

/// Whether `st` is a folder's own, not a link's.
fn is_folder(st: &libc::stat) -> bool {
    st.st_mode & libc::S_IFMT == libc::S_IFDIR
}

/// The name of the folder of the full ID `full_id` in `dir`: the ID when a
/// folder has it, never through a link, else `folder`, its folder name.
///
/// # Errors
///
/// When `dir` cannot be searched.
pub fn entry(dir: &Dir, full_id: &str, folder: &str) -> io::Result<String> {
    Ok(match dir.stat_at(full_id)? {
        Some(st) if is_folder(&st) => full_id.into(),
        _ => folder.into(),
    })
}

/// The name of the folder of the full ID `full_id` in the folder at
/// `parent`, by the rule of [`entry`]: for a reader that has a path, not
/// a descriptor.
#[must_use]
pub fn entry_at(parent: &str, full_id: &str, folder: &str) -> String {
    let by_id = std::fs::symlink_metadata(format!("{parent}/{full_id}"));
    if by_id.is_ok_and(|st| st.is_dir()) { full_id.into() } else { folder.into() }
}

/// Leaves a link at `id` in `place`, a place for everyone, that leads to
/// `folder`, the bundle's folder, when `id` is one of [`BY_ID`], its
/// folder is not named by it, and nothing has that name.
///
/// # Errors
///
/// When `place` cannot be searched, or the link cannot be made.
pub fn link_by_id(place: &Dir, id: &str, folder: &str) -> io::Result<()> {
    if id == folder || !BY_ID.contains(&id) || place.stat_at(id)?.is_some() {
        return Ok(());
    }
    place.symlink(folder, id)
}

/// What a move did with a folder named by an ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moved {
    /// It is at `to` now.
    To { from: String, to: String },
    /// It stays at `from`, as something is at `to`.
    Left { from: String, to: String },
}

/// Renames the folder `from` in `dir` to `to`, and with `link` leaves a
/// link at `from` that leads to it: none when `from` is no folder, and a
/// folder left as it is when something has the name `to`.
fn move_one(dir: &Dir, from: &str, to: &str, link: bool) -> io::Result<Option<Moved>> {
    if from == to || !dir.stat_at(from)?.is_some_and(|st| is_folder(&st)) {
        return Ok(None);
    }
    let (from, to) = (from.to_string(), to.to_string());
    if dir.stat_at(&to)?.is_some() {
        return Ok(Some(Moved::Left { from, to }));
    }
    dir.rename(&from, &to)?;
    if link {
        dir.symlink(&to, &from)?;
    }
    Ok(Some(Moved::To { from, to }))
}

/// Moves the bundles `bundles` installed in the place `place`, each by its
/// full ID and the folder name it moves to, with a link by the ID, and the
/// versions kept beside them (`.previous-ID`), with none. What moved and
/// what was left.
///
/// # Errors
///
/// The first rename or link that fails; what moved before stays moved.
pub fn move_place(place: &Dir, bundles: &[(String, String)]) -> io::Result<Vec<Moved>> {
    let mut moved = Vec::new();
    for (id, folder) in bundles {
        moved.extend(move_one(place, id, folder, true)?);
        let kept = (format!(".previous-{id}"), format!(".previous-{folder}"));
        moved.extend(move_one(place, &kept.0, &kept.1, false)?);
    }
    Ok(moved)
}

/// Moves each folder in `dir` named by a full ID that `folder_of` gives a
/// folder name to, with a link at the old name when `link` says: the
/// add-ons of the lines of a place, with links, and a person's apps' data
/// and its copies, without. What moved and what was left.
///
/// # Errors
///
/// When `dir` cannot be read; or the first rename or link that fails,
/// after which what moved before stays moved.
pub fn move_entries(
    dir: &Dir,
    folder_of: impl Fn(&str) -> Option<String>,
    link: bool,
) -> io::Result<Vec<Moved>> {
    let mut names = dir.names()?;
    names.sort();
    let mut moved = Vec::new();
    for name in names {
        if manifest::bundle::check_full_id(&name).is_err() {
            continue;
        }
        if let Some(to) = folder_of(&name) {
            moved.extend(move_one(dir, &name, &to, link)?);
        }
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder of a test, named by `what`.
    fn scratch(what: &str) -> (std::path::PathBuf, Dir) {
        let path = std::env::temp_dir().join(format!("names-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        let dir = Dir::open(path.to_str().unwrap()).unwrap();
        (path, dir)
    }

    #[test]
    fn podman_is_found_by_its_id_where_container_services_look_for_it() {
        assert_eq!(
            format!("{}/{}", crate::bundled::EVERYONE, BY_ID[0]),
            manifest::service::PODMAN_BUNDLE
        );
        let (path, place) = scratch("by-id");
        std::fs::create_dir(path.join("podman")).unwrap();
        std::fs::create_dir(path.join("notes")).unwrap();
        link_by_id(&place, "io.podman.podman", "podman").unwrap();
        link_by_id(&place, "org.example.notes", "notes").unwrap();
        assert_eq!(place.read_link("io.podman.podman").unwrap(), Some("podman".into()));
        assert_eq!(place.stat_at("org.example.notes").unwrap().map(|st| st.st_ino), None);
        // Once there, or with its folder by its ID, it is left as it is.
        link_by_id(&place, "io.podman.podman", "podman").unwrap();
        link_by_id(&place, "io.podman.podman", "io.podman.podman").unwrap();
        assert_eq!(place.read_link("io.podman.podman").unwrap(), Some("podman".into()));
        std::fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn a_short_name_is_the_ids_last_label() {
        assert_eq!(short("org.dukovo.meander"), "meander");
        assert_eq!(short("io.github.burntsushi.ripgrep"), "ripgrep");
        assert_eq!(short("org.dukovo.linux-base"), "linux-base");
    }

    #[test]
    fn the_folders_of_an_app_that_runs_from_a_folder_end_in_dev() {
        let all: Vec<String> = candidates("org.example.notes.dev").collect();
        assert_eq!(all[..2], ["notes-dev", "notes-dev-2"]);
        // A label of 63 and the longest number after it are still a name.
        for label in ["a".repeat(63), format!("{}-bcd", "a".repeat(58))] {
            let id = format!("org.example.{label}.dev");
            assert!(candidates(&id).all(|name| check_name(&name).is_ok()), "{id}");
        }
        assert_eq!(short(&format!("org.example.{}-bcd.dev", "a".repeat(58))).len(), 62);
        assert_eq!(short("org.example.notes.dev-package"), "notes-dev-package");
        let id = format!("org.example.{}.dev-package", "a".repeat(63));
        assert!(candidates(&id).all(|name| check_name(&name).is_ok()), "{id}");
    }

    #[test]
    fn a_taken_name_is_followed_by_numbers_up_to_999() {
        let all: Vec<String> = candidates("org.example.notes").collect();
        assert_eq!(all.len(), 999);
        assert_eq!(all[..3], ["notes", "notes-2", "notes-3"]);
        assert_eq!(all.last().unwrap(), "notes-999");
    }

    #[test]
    fn a_name_is_a_label_with_a_number_and_never_bundleds_own() {
        for good in ["notes", "notes-2", "7zip", "linux-base", &"a".repeat(63), "x-999"] {
            assert_eq!(check_name(good), Ok(()), "{good}");
        }
        let longest = format!("{}-999", "a".repeat(63));
        assert_eq!(check_name(&longest), Ok(()));
        for bad in ["", "Notes", "-notes", "notes-", "no.tes", ".previous-x", "a b", "node@24"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(check_name(&format!("{longest}0")).is_err());
        for reserved in RESERVED {
            assert!(check_name(reserved).is_err(), "{reserved}");
        }
    }

    #[test]
    fn a_lines_folder_is_its_ids_name_and_its_line() {
        assert_eq!(folder("node", "org.nodejs.node@24"), "node@24");
        assert_eq!(folder("python-2", "org.python.python@3.13"), "python-2@3.13");
        assert_eq!(folder("notes", "org.example.notes"), "notes");
        assert_eq!(check_folder("node@24"), Ok(()));
        assert_eq!(check_folder("python@3.13"), Ok(()));
        assert!(check_folder("node@lts").is_err());
        assert!(check_folder("org.nodejs.node@24").is_err());
    }

    #[test]
    fn names_are_in_force_unless_the_other_slot_holds_an_older_release() {
        let (top, _) = scratch("slots");
        let (running, other) = (top.join("@system.a"), top.join("@system.b"));
        let system = |slot: &Path| {
            std::fs::create_dir_all(slot.join("startup")).unwrap();
            std::fs::write(slot.join(SYSTEM), b"").unwrap();
        };
        // The live system has no slots.
        assert!(in_force_at(None, MARK));
        // A running slot not seen where it is looked for tells nothing.
        assert!(!in_force_at(Some((&running, &other)), MARK));
        system(&running);
        // No other slot, or one without a system.
        assert!(in_force_at(Some((&running, &other)), MARK));
        std::fs::create_dir_all(&other).unwrap();
        assert!(in_force_at(Some((&running, &other)), MARK));
        // An older release, then one that ships the mark.
        system(&other);
        assert!(!in_force_at(Some((&running, &other)), MARK));
        std::fs::create_dir_all(other.join("resources/bundled")).unwrap();
        std::fs::write(other.join(MARK), b"").unwrap();
        assert!(in_force_at(Some((&running, &other)), MARK));
        // Each mark is its own.
        assert!(!in_force_at(Some((&running, &other)), "resources/bundled/app-data"));
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn the_ids_folder_is_found_first_and_never_through_a_link() {
        let (path, dir) = scratch("entry");
        let id = "org.example.notes";
        assert_eq!(entry(&dir, id, "notes").unwrap(), "notes");
        dir.make("notes", 0o755).unwrap();
        dir.symlink("notes", id).unwrap();
        assert_eq!(entry(&dir, id, "notes").unwrap(), "notes");
        dir.unlink(id).unwrap();
        dir.make(id, 0o755).unwrap();
        assert_eq!(entry(&dir, id, "notes").unwrap(), id);
        let parent = path.to_str().unwrap();
        assert_eq!(entry_at(parent, id, "notes"), id);
        dir.remove_dir(id).unwrap();
        assert_eq!(entry_at(parent, id, "notes"), "notes");
    }

    #[test]
    fn a_place_moves_to_names_with_a_link_by_each_id() {
        let (_path, dir) = scratch("place");
        for name in ["org.example.notes", ".previous-org.example.notes", "org.nodejs.node@24"] {
            dir.make(name, 0o755).unwrap();
        }
        dir.make("jot", 0o755).unwrap();
        dir.make("org.example.jot", 0o755).unwrap();
        let bundles = [
            ("org.example.notes".to_string(), "notes".to_string()),
            ("org.nodejs.node@24".to_string(), "node@24".to_string()),
            ("org.example.jot".to_string(), "jot".to_string()),
            ("org.example.gone".to_string(), "gone".to_string()),
        ];
        let moved = move_place(&dir, &bundles).unwrap();
        let to = |from: &str, to: &str| Moved::To { from: from.into(), to: to.into() };
        assert_eq!(
            moved,
            [
                to("org.example.notes", "notes"),
                to(".previous-org.example.notes", ".previous-notes"),
                to("org.nodejs.node@24", "node@24"),
                Moved::Left { from: "org.example.jot".into(), to: "jot".into() },
            ]
        );
        assert_eq!(dir.read_link("org.example.notes").unwrap(), Some("notes".into()));
        assert_eq!(dir.read_link("org.nodejs.node@24").unwrap(), Some("node@24".into()));
        assert!(dir.stat_at(".previous-org.example.notes").unwrap().is_none());
        // Moved, it moves no more: the link is not a folder.
        assert_eq!(move_place(&dir, &bundles[..2]).unwrap(), []);
    }

    #[test]
    fn data_moves_to_names_without_links_and_only_ids_with_names() {
        let (_path, dir) = scratch("data");
        for name in ["org.example.notes", "org.nodejs.node@24", "org.example.other", "linux"] {
            dir.make(name, 0o700).unwrap();
        }
        dir.make(".snapshots", 0o700).unwrap();
        let folder_of = |id: &str| match id.split_once('@').map_or(id, |(base, _)| base) {
            "org.example.notes" => Some(folder("notes", id)),
            "org.nodejs.node" => Some(folder("node", id)),
            _ => None,
        };
        let moved = move_entries(&dir, folder_of, false).unwrap();
        assert_eq!(moved.len(), 2);
        let mut names = dir.names().unwrap();
        names.sort();
        assert_eq!(names, [".snapshots", "linux", "node@24", "notes", "org.example.other"]);
    }
}
