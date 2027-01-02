// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who the desktop is for, and where it finds and keeps their things.

use std::fs;
use std::path::PathBuf;

use accounts::guest;
use file_kit::opening;
use file_work::apps::Start;

use crate::startup::Started;
use crate::super_menu;

/// The person whose session it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    /// Their account's number.
    pub uid: u32,
    /// How the Super menu shows them.
    pub shown: super_menu::Person,
    /// Whether they are an administrator.
    pub administrator: bool,
    /// Whether they are a guest, whose changes go with them.
    pub guest: bool,
}

impl Person {
    /// The person this program runs as, with the folder that is their home.
    ///
    /// # Errors
    ///
    /// Why their account cannot be read, in words for the system log.
    pub fn mine() -> Result<(Person, PathBuf), String> {
        let read = |path: &str| fs::read_to_string(path).map_err(|why| format!("{path}: {why}"));
        let picture = |uid| Some(accounts::picture_of(uid)).filter(|path| path.is_file());
        let uid = sysapi::process::uid();
        Person::of(uid, &read(accounts::PASSWD)?, &read(accounts::GROUP)?, picture)
    }

    /// The person number `uid` of the accounts in `passwd` and the groups
    /// in `group`, with the picture that `picture` finds.
    fn of(
        uid: u32,
        passwd: &str,
        group: &str,
        picture: impl Fn(u32) -> Option<PathBuf>,
    ) -> Result<(Person, PathBuf), String> {
        let users = accounts::users(passwd);
        let user = users
            .entries()
            .find(|user| user.uid == uid)
            .ok_or_else(|| format!("{}: no account has the number {uid}", accounts::PASSWD))?;
        let name = if user.full_name.is_empty() { &user.name } else { &user.full_name };
        let person = Person {
            uid,
            shown: super_menu::Person { name: name.clone(), picture: picture(uid) },
            administrator: accounts::is_admin(user, &accounts::groups(group)),
            guest: guest::BLOCK.contains(&uid),
        };
        Ok((person, PathBuf::from(&user.home)))
    }
}

/// The files, folders and sockets that the desktop reads and asks, and how it
/// starts an app.
#[derive(Clone, Debug)]
pub struct Places {
    /// The person's home folder.
    pub home: PathBuf,
    /// The system's desktop.json.
    pub settings: PathBuf,
    /// The system's windowd.json.
    pub windows: PathBuf,
    /// The system's launchers.
    pub launchers: PathBuf,
    /// The list of the pages of Settings, for the search.
    pub pages: PathBuf,
    /// The system's wallpapers.
    pub wallpapers: PathBuf,
    /// bundled's socket.
    pub bundled: PathBuf,
    /// sessiond's socket.
    pub sessiond: PathBuf,
    /// The socket of a notifyd that the desktop goes to itself. The system
    /// has none: there the window server hands the connection over.
    pub notifyd: Option<PathBuf>,
    /// The socket of a docd that is not the person's own.
    pub docd: Option<PathBuf>,
    /// The socket of a findd that is not the person's own.
    pub findd: Option<PathBuf>,
    /// volumed's list of the drives.
    pub drives: PathBuf,
    /// What updated(8) told of last: the updates that wait.
    pub updates: PathBuf,
    /// The folders of the programs that a name alone starts, in the order
    /// they are looked in.
    pub programs: Vec<PathBuf>,
    /// The one of them that has the system's commands.
    pub commands: PathBuf,
    /// The person's runtime folder, if the session has one.
    pub runtime: Option<PathBuf>,
    /// Which start of the desktop this is.
    pub started: Started,
    /// Starts an app that docd named, by the activation token if the window
    /// server gave one. Says why if that failed.
    pub start_app: fn(&Start, Option<&str>) -> Result<(), String>,
}

impl Places {
    /// The system's, for the person whose home folder is `home`.
    #[must_use]
    pub fn of_the_system(home: PathBuf) -> Places {
        Places {
            home,
            settings: settings_file::desktop::SYSTEM.into(),
            windows: settings_file::windows::SYSTEM.into(),
            launchers: launchers::DIR.into(),
            pages: crate::settings_pages::FILE.into(),
            wallpapers: crate::wallpaper::DIR.into(),
            bundled: crate::apps::SOCKET.into(),
            sessiond: crate::session::SOCKET.into(),
            notifyd: None,
            docd: None,
            findd: None,
            drives: file_work::drives::PATH.into(),
            updates: "/system/state/sysupdate/updates-told".into(),
            // The session's own, as the programs that it starts have it.
            programs: std::env::var_os("PATH")
                .map_or_else(Vec::new, |path| std::env::split_paths(&path).collect()),
            commands: "/system/commands".into(),
            runtime: std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
            started: Started::of(
                std::env::var("XDG_SESSION_ID").ok().as_deref(),
                std::os::unix::process::parent_id(),
            ),
            start_app: |start, token| match token {
                Some(token) => opening::start_for(start, token),
                None => opening::start(start),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/users/root:/system/commands/nukesh\n\
                          alex:x:1000:1000:Alex Reed:/users/alex:/system/commands/nukesh\n\
                          sam:x:1001:1001::/users/sam:/system/commands/nukesh\n\
                          guest:x:59000:59000:Guest:/users/guest:/system/commands/nukesh\n";
    const GROUP: &str = "root:x:0:\nadmins:x:10:alex\nalex:x:1000:\nsam:x:1001:\n";

    fn person(uid: u32) -> Result<(Person, PathBuf), String> {
        Person::of(uid, PASSWD, GROUP, |uid| (uid == 1000).then(|| "/pictures/1000".into()))
    }

    #[test]
    fn a_person_is_shown_by_their_full_name_and_their_picture() {
        let (alex, home) = person(1000).unwrap();
        assert_eq!(alex.shown.name, "Alex Reed");
        assert_eq!(alex.shown.picture, Some("/pictures/1000".into()));
        assert_eq!(home, PathBuf::from("/users/alex"));
        assert!(alex.administrator && !alex.guest);
    }

    #[test]
    fn one_without_a_full_name_is_shown_by_the_name_they_sign_in_with() {
        let (sam, _) = person(1001).unwrap();
        assert_eq!((sam.shown.name.as_str(), sam.shown.picture), ("sam", None));
        assert!(!sam.administrator);
    }

    #[test]
    fn a_guest_is_known_by_their_number() {
        assert!(person(59000).unwrap().0.guest);
    }

    #[test]
    fn a_number_that_no_account_has_is_said() {
        assert!(person(7).unwrap_err().ends_with("no account has the number 7"));
    }
}
