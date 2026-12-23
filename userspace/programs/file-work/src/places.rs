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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// The part of `/system` that an administrator changes, one job at a time.
const SETTINGS: &str = "/system/settings";
/// What is the kernel's and the system's, with all in it.
const SYSTEM: [&str; 6] =
    ["/system", "/kernel", "/processes", "/devices", "/snapshots", "/users/.app-data"];
/// Folders in which each thing is a home, a drive or an app that a program
/// of the system put there.
const LOOKED_AFTER: [&str; 3] = ["/users", "/volumes", "/applications"];

/// Whose `path` itself is, for one who would move, rename or delete it;
/// none when it is a file or folder like any other. `home` is the home of
/// the person who asks.
#[must_use]
pub fn keeper(path: &str, home: &str) -> Option<Keeper> {
    if path == home {
        return Some(Keeper::Home);
    }
    if let Some(app) = keeper_in(path, home) {
        return Some(app);
    }
    let (folder, name) = crate::split(path)?;
    if folder == home && HOME_FOLDERS.contains(&name) {
        return Some(Keeper::HomeFolder);
    }
    // The folders at the top, and what stands in those that are looked
    // after.
    (folder == "/" || LOOKED_AFTER.contains(&folder)).then_some(Keeper::System)
}

/// Whose `folder` is, for one who would put something in it; none when
/// whoever has the right may.
#[must_use]
pub fn closed(folder: &str, home: &str) -> Option<Keeper> {
    if folder == "/" || LOOKED_AFTER.contains(&folder) {
        return Some(Keeper::System);
    }
    if is_in(folder, home) && folder[home.len()..].trim_start_matches('/') == "applications" {
        return Some(Keeper::App);
    }
    keeper_in(folder, home)
}

/// Whose all of the place is that `path` is in.
fn keeper_in(path: &str, home: &str) -> Option<Keeper> {
    if path != SETTINGS && is_in(path, SETTINGS) {
        return None;
    }
    if SYSTEM.iter().any(|place| is_in(path, place)) {
        // Files may be put straight into the settings' folder.
        return Some(Keeper::System);
    }
    let of_app = |apps: &str| path != apps && is_in(path, apps);
    (of_app("/applications") || of_app(&crate::join(home, "applications"))).then_some(Keeper::App)
}

/// Whose place stands in the way of doing `act` with `item`; none when it
/// is no such place's.
#[must_use]
pub fn in_the_way(act: &Act, item: &Item, home: &str) -> Option<Keeper> {
    let away = match act {
        Act::Copy
        | Act::Link
        | Act::MakeFolder
        | Act::MakeFile
        | Act::Empty
        | Act::Undo
        | Act::Look => None,
        Act::Rename => keeper(&item.path, home).filter(|&keeper| keeper != Keeper::HomeFolder),
        Act::Rights(_) | Act::Point(_) => keeper_in(&item.path, home),
        Act::Move | Act::Trash | Act::PutBack | Act::Delete => keeper(&item.path, home),
    };
    away.or_else(|| {
        let (folder, _) = crate::split(item.to.as_deref()?)?;
        closed(folder, home).filter(|_| folder != SETTINGS)
    })
}

#[cfg(test)]
mod tests {
    use super::{Keeper, closed, in_the_way, keeper};
    use crate::plan::{Act, Item};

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
            ("/shared", Some(Keeper::System)),
            ("/shared/plans", None),
            ("/tmp", Some(Keeper::System)),
            ("/tmp/a", None),
            ("/systems", Some(Keeper::System)),
        ] {
            assert_eq!(keeper(path, HOME), whose, "{path}");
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
            ("/system/commands", Some(Keeper::System)),
            ("/system/settings/smbd", None),
            ("/shared", None),
            ("/users/dana", None),
            ("/volumes/SANDISK", None),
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
}
