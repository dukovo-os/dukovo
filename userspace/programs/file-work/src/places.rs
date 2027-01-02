// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places that belong to the system, which nobody moves, renames or
//! deletes by hand (ADR 1235). A menu leaves the line out, docd(8) refuses
//! the work, and authd(8) refuses it with the password too: a folder that
//! goes behind the back of the program that looks after it can keep the
//! computer from starting, or leave an app half there.

use serde::{Deserialize, Serialize};

use crate::is_in;
use crate::plan::{Act, Item};

/// Whose a place is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Keeper {
    /// Dukovo itself: by hand it is only looked at and copied from.
    System,
    /// An installed app: it goes by being uninstalled.
    App,
    /// The home folder of a person.
    Home,
    /// One of the folders a home is made with, which apps look for: it can
    /// be renamed, but not deleted or moved away.
    HomeFolder,
    /// Another computer or a phone: a place on it, a share or a storage is
    /// no folder like those in it, and to delete one deletes all it has.
    Device,
}

/// The folders a new home has, as authd makes them.
pub const HOME_FOLDERS: [&str; 8] = [
    "documents",
    "downloads",
    "desktop",
    "development",
    "music",
    "pictures",
    "videos",
    "applications",
];

/// The part of the system's drive with the files that are no single
/// person's, attached apart. Only root makes something at its top.
pub const SHARED: &str = "/shared";
/// The folder in which every person of this computer may put, change and take
/// files, which authd(8) makes (ADR 1234).
pub const EVERYONE: &str = "/shared/everyone";

/// The part of `/system` that an administrator changes, one job at a time.
const SETTINGS: &str = "/system/settings";
/// What is the kernel's and the system's, with all in it.
const SYSTEM: [&str; 6] =
    ["/system", "/kernel", "/processes", "/devices", "/snapshots", "/users/.app-data"];
/// Folders in which each thing is a home, a drive or an app that a program
/// of the system put there.
const LOOKED_AFTER: [&str; 3] = ["/users", "/volumes", "/applications"];
/// The folder with other computers, and the one with phones and cameras.
const NETWORK: &str = "/network";
const PHONES: &str = "/phones";
/// The names in a folder of apps that are bundled(8)'s own.
const BUNDLED: [&str; 3] = ["add-ons", "commands", "linux"];
/// What the path of a home starts with, but for one that somebody chose
/// another place for.
const USERS: &str = "/users/";

/// Whose `path` itself is, for one who would move, rename or delete it;
/// none when it is a file or folder like any other. `home` is the home of
/// the person who asks; those of others in `/users` are known.
#[must_use]
pub fn keeper(path: &str, home: &str) -> Option<Keeper> {
    if path == home {
        return Some(Keeper::Home);
    }
    let home = home_of(path, home);
    if let Some(app) = keeper_in(path, home) {
        return Some(app);
    }
    let (folder, name) = crate::split(path)?;
    if folder == home && HOME_FOLDERS.contains(&name) {
        return Some(Keeper::HomeFolder);
    }
    if is_of_devices(folder) {
        return Some(Keeper::Device);
    }
    // The folders at the top, and what stands in those that are looked
    // after.
    if folder == "/" || LOOKED_AFTER.contains(&folder) || path == EVERYONE {
        return Some(Keeper::System);
    }
    // A home may be anywhere: what it is in stays with it.
    is_in(home, path).then_some(Keeper::Home)
}

/// Whether the folder at `path` is where bundled(8) puts an app, everyone's
/// or that of the person whose home is `home`.
#[must_use]
pub fn is_app(path: &str, home: &str) -> bool {
    let Some((folder, name)) = crate::split(path) else { return false };
    let is_for_apps = folder == "/applications" || folder == crate::join(home, "applications");
    is_for_apps && !name.starts_with('.') && !BUNDLED.contains(&name)
}

/// The names in `folder` whose [`keeper`] is another than that of all else
/// in there, which is one's or nobody's.
#[must_use]
pub fn names_apart<'a>(folder: &str, home: &'a str) -> Vec<&'a str> {
    if folder == home_of(folder, home) {
        return HOME_FOLDERS.to_vec();
    }
    // The home of the person who asks, or what it is in.
    let below = home.strip_prefix(folder).map(|rest| rest.trim_start_matches('/'));
    let next = below.filter(|_| is_in(home, folder)).and_then(|rest| rest.split('/').next());
    let everyones = crate::split(EVERYONE).filter(|&(above, _)| above == folder);
    next.into_iter().chain(everyones.map(|(_, name)| name)).collect()
}

/// Whose `folder` is, for one who would put something in it, or change all
/// that is in it; none when whoever has the right may.
#[must_use]
pub fn closed(folder: &str, home: &str) -> Option<Keeper> {
    if folder == SETTINGS {
        return None;
    }
    if folder == "/" || LOOKED_AFTER.contains(&folder) {
        return Some(Keeper::System);
    }
    if is_of_devices(folder) {
        return Some(Keeper::Device);
    }
    if folder == crate::join(home_of(folder, home), "applications") {
        return Some(Keeper::App);
    }
    keeper_in(folder, home)
}

/// Whether each thing in `folder` is a computer or a phone, or all of a
/// share or a storage of one. What is in `/network/nas:`, which is reached
/// with SSH or NFS, is files and folders like others.
fn is_of_devices(folder: &str) -> bool {
    [NETWORK, PHONES].contains(&folder)
        || crate::split(folder).is_some_and(|(above, name)| {
            above == PHONES || above == NETWORK && !name.ends_with(':')
        })
}

/// Whether what is at `path` is on another computer or a phone, so that each
/// look at it may take long.
#[must_use]
pub fn is_away(path: &str) -> bool {
    [NETWORK, PHONES].iter().any(|away| is_in(path, away))
}

/// Whose place stands in the way of writing another text into the file at
/// `path`; none when an administrator may.
#[must_use]
pub fn unwritable(path: &str, home: &str) -> Option<Keeper> {
    keeper_in(path, home)
}

/// Whether `folder` is where the system's settings are, or in there. A
/// program that can change a file in it can change the system.
#[must_use]
pub fn is_of_settings(folder: &str) -> bool {
    is_in(folder, SETTINGS)
}

/// The home that `path` is in: `home`, or that of somebody else.
pub(crate) fn home_of<'a>(path: &'a str, home: &'a str) -> &'a str {
    if is_in(path, home) {
        return home;
    }
    let of = |rest: &'a str| {
        let name = rest.split('/').next().unwrap_or_default();
        // What starts with a dot is the system's.
        let is_home = !name.is_empty() && !name.starts_with('.');
        is_home.then(|| &path[..USERS.len() + name.len()])
    };
    path.strip_prefix(USERS).and_then(of).unwrap_or(home)
}

/// Whose all of the place is that `path` is in.
fn keeper_in(path: &str, home: &str) -> Option<Keeper> {
    if path != SETTINGS && is_in(path, SETTINGS) {
        return None;
    }
    if SYSTEM.iter().any(|place| is_in(path, place)) {
        return Some(Keeper::System);
    }
    let home = home_of(path, home);
    let of_app = |apps: &str| path != apps && is_in(path, apps);
    (of_app("/applications") || of_app(&crate::join(home, "applications"))).then_some(Keeper::App)
}

/// Whose place stands in the way of doing `act` with `item`; none when it
/// is no such place's.
#[must_use]
pub fn in_the_way(act: &Act, item: &Item, home: &str) -> Option<Keeper> {
    let away = match act {
        Act::Pack(pack) if pack.throw => keeper(&item.path, home),
        Act::Copy
        | Act::Pack(_)
        | Act::Unpack(_)
        | Act::Link
        | Act::MakeFolder
        | Act::MakeFile
        | Act::Empty
        | Act::Undo
        | Act::Look => None,
        Act::Rename => keeper(&item.path, home).filter(|&keeper| keeper != Keeper::HomeFolder),
        Act::Rights(_) | Act::Share(_) | Act::Point(_) => {
            let is_whole = act.rights(&item.path).is_some_and(|rights| rights.inside);
            let inside = is_whole.then(|| closed(&item.path, home)).flatten();
            unwritable(&item.path, home).or(inside)
        }
        Act::Move | Act::Trash | Act::PutBack | Act::Delete => keeper(&item.path, home),
    };
    away.or_else(|| {
        let (folder, _) = crate::split(item.to.as_deref()?)?;
        closed(folder, home)
    })
}

#[cfg(test)]
mod tests {
    use super::{HOME_FOLDERS, Keeper, closed, in_the_way, is_app, keeper, names_apart};
    use crate::plan::{Act, Item, Rights};

    const HOME: &str = "/users/dana";

    #[test]
    fn places_that_somebody_looks_after_have_a_keeper() {
        for (path, whose) in [
            ("/system", Some(Keeper::System)),
            ("/system/commands/ls", Some(Keeper::System)),
            ("/system/settings", Some(Keeper::System)),
            ("/system/settings/smbd/smbd.toml", None),
            ("/kernel/block", Some(Keeper::System)),
            ("/users", Some(Keeper::System)),
            ("/users/sam", Some(Keeper::System)),
            ("/users/sam/notes.txt", None),
            ("/users/sam/documents", Some(Keeper::HomeFolder)),
            ("/users/sam/applications/game", Some(Keeper::App)),
            ("/users/.app-data/1000/meander", Some(Keeper::System)),
            ("/users/dana", Some(Keeper::Home)),
            ("/users/dana/documents", Some(Keeper::HomeFolder)),
            ("/users/dana/documents/a", None),
            ("/users/dana/other", None),
            ("/users/dana/applications", Some(Keeper::HomeFolder)),
            ("/users/dana/applications/game", Some(Keeper::App)),
            ("/users/dana/applications/game/data", Some(Keeper::App)),
            ("/applications/meander", Some(Keeper::App)),
            ("/volumes/SANDISK", Some(Keeper::System)),
            ("/volumes/SANDISK/a", None),
            ("/network", Some(Keeper::System)),
            ("/network/nas", Some(Keeper::Device)),
            ("/network/nas/media", Some(Keeper::Device)),
            ("/network/nas/media/Films", None),
            ("/network/nas:", Some(Keeper::Device)),
            ("/network/nas:/srv", None),
            ("/phones/Pixel 9", Some(Keeper::Device)),
            ("/phones/Pixel 9/Internal shared storage", Some(Keeper::Device)),
            ("/phones/Pixel 9/Internal shared storage/DCIM", None),
            ("/shared", Some(Keeper::System)),
            ("/shared/plans", None),
            ("/shared/everyone", Some(Keeper::System)),
            ("/shared/everyone/plans", None),
            ("/tmp", Some(Keeper::System)),
            ("/tmp/a", None),
            ("/systems", Some(Keeper::System)),
        ] {
            assert_eq!(keeper(path, HOME), whose, "{path}");
        }
    }

    #[test]
    fn an_app_is_what_bundled_puts_right_in_a_folder_of_apps() {
        for path in ["/applications/notes", "/users/dana/applications/python@3.15"] {
            assert!(is_app(path, HOME), "{path}");
        }
        for path in [
            "/applications",
            "/applications/notes/bin",
            "/applications/commands",
            "/users/dana/applications/add-ons",
            "/users/dana/applications/.previous-notes",
            "/users/sam/applications/game",
        ] {
            assert!(!is_app(path, HOME), "{path}");
        }
    }

    #[test]
    fn nothing_is_put_where_a_program_of_the_system_makes_what_is_there() {
        for (folder, whose) in [
            ("/", Some(Keeper::System)),
            ("/users", Some(Keeper::System)),
            ("/volumes", Some(Keeper::System)),
            ("/applications", Some(Keeper::System)),
            ("/applications/meander", Some(Keeper::App)),
            ("/users/dana/applications", Some(Keeper::App)),
            ("/users/sam/applications", Some(Keeper::App)),
            ("/users/sam", None),
            ("/system/commands", Some(Keeper::System)),
            ("/system/settings", None),
            ("/system/settings/smbd", None),
            ("/shared", None),
            ("/shared/everyone", None),
            ("/users/dana", None),
            ("/volumes/SANDISK", None),
            ("/network", Some(Keeper::Device)),
            ("/network/nas", Some(Keeper::Device)),
            ("/network/nas/media", None),
            ("/network/nas:", None),
            ("/phones", Some(Keeper::Device)),
            ("/phones/Pixel 9", Some(Keeper::Device)),
            ("/phones/Pixel 9/Internal shared storage", None),
        ] {
            assert_eq!(closed(folder, HOME), whose, "{folder}");
        }
    }

    #[test]
    fn an_act_is_refused_by_either_end_of_it() {
        let item =
            |path: &str, to: Option<&str>| Item { to: to.map(str::to_owned), ..Item::new(path) };
        let refused = |act: &Act, path, to| in_the_way(act, &item(path, to), HOME);
        let documents = "/users/dana/documents";
        assert_eq!(refused(&Act::Rename, documents, Some("/users/dana/papers")), None);
        assert_eq!(refused(&Act::Trash, documents, None), Some(Keeper::HomeFolder));
        assert_eq!(refused(&Act::Copy, "/system/commands/ls", Some("/users/dana/ls")), None);
        assert_eq!(
            refused(&Act::Move, "/system/commands/ls", Some("/users/dana/ls")),
            Some(Keeper::System)
        );
        assert_eq!(
            refused(&Act::Copy, "/users/dana/ls", Some("/system/commands/ls")),
            Some(Keeper::System)
        );
        assert_eq!(refused(&Act::Copy, "/users/dana/a", Some("/system/settings/a")), None);
        assert_eq!(refused(&Act::Trash, "/system/settings/a", None), None);
        assert_eq!(refused(&Act::Trash, "/system/settings", None), Some(Keeper::System));
    }
    #[test]
    fn a_home_may_be_anywhere() {
        let home = "/volumes/BIG/homes/dana";
        let below = |rest: &str| format!("{home}{rest}");
        assert_eq!(keeper(&below(""), home), Some(Keeper::Home));
        assert_eq!(keeper(&below("/documents"), home), Some(Keeper::HomeFolder));
        assert_eq!(keeper(&below("/a"), home), None);
        assert_eq!(closed(&below("/applications"), home), Some(Keeper::App));
        assert_eq!(keeper("/volumes/BIG/homes", home), Some(Keeper::Home));
        assert_eq!(keeper("/volumes/BIG/other", home), None);
        assert_eq!(keeper("/users/sam/documents", home), Some(Keeper::HomeFolder));
    }

    #[test]
    fn one_name_tells_for_all_in_a_folder_but_for_a_few() {
        let homes = [HOME, "/volumes/BIG/homes/dana"];
        let folders = ["/", "/users", "/users/sam", "/users/sam/documents", "/volumes"];
        let more = ["/volumes/BIG", "/volumes/BIG/homes", "/volumes/BI", "/shared", "/system"];
        let more = more.into_iter().chain(["/network", "/network/nas", "/phones/Pixel 9"]);
        for home in homes {
            for folder in folders.into_iter().chain(more.clone()).chain([home]) {
                let apart = names_apart(folder, home);
                let of = |name: &str| keeper(&crate::join(folder, name), home);
                for name in ["documents", "dana", "sam", "homes", "BIG", "users", "volumes"] {
                    if of(name) != of("any") {
                        assert!(apart.contains(&name), "{name} in {folder} for {home}");
                    }
                }
            }
        }
        assert_eq!(names_apart("/users/sam", HOME), HOME_FOLDERS);
        assert_eq!(names_apart("/volumes/BIG", homes[1]), ["homes"]);
        assert_eq!(names_apart("/shared", HOME), ["everyone"]);
    }

    #[test]
    fn rights_reach_into_no_such_place() {
        let refused = |path: &str, inside: bool| {
            let rights = Rights { inside, ..Rights::default() };
            let share = Act::Share([(path.to_owned(), rights.clone())].into());
            let keeper = in_the_way(&Act::Rights(rights), &Item::new(path), HOME);
            assert_eq!(in_the_way(&share, &Item::new(path), HOME), keeper, "{path}");
            keeper
        };
        for (path, whose) in [
            ("/users", Keeper::System),
            ("/applications", Keeper::System),
            ("/volumes", Keeper::System),
            ("/users/dana/applications", Keeper::App),
            ("/users/sam/applications", Keeper::App),
        ] {
            assert_eq!(refused(path, false), None, "{path}");
            assert_eq!(refused(path, true), Some(whose), "{path}");
        }
        for path in ["/users/dana", "/users/dana/documents", "/shared", "/system/settings/smbd"] {
            assert_eq!(refused(path, true), None, "{path}");
        }
        assert_eq!(refused("/users/sam/applications/game", false), Some(Keeper::App));
        assert_eq!(refused("/system/settings", true), Some(Keeper::System));
    }
}
