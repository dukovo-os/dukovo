// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kinds that the page has the permissions of manifest.json(5) by, and
//! what each permission is called on the page of an app. A kind is in the list
//! also where no app has it: what nobody has is worth knowing too.

use dukui::prelude::*;
use launchers::permitted::Permission;

/// Permissions that a person thinks of as one.
#[derive(Debug)]
pub(super) struct Kind {
    /// What the window's place names it by.
    pub(super) id: &'static str,
    /// Its picture in the list.
    pub(super) icon: &'static str,
    pub(super) called: fn() -> Text,
    /// What an app with it may do, and what of that is in bold.
    pub(super) says: fn() -> Text,
    /// What stands under its apps: what a no does, or what no yes changes.
    pub(super) after: fn() -> Text,
    /// The permissions that it is, by their names.
    pub(super) names: &'static [&'static str],
    /// Whether only parts of the system have it so far.
    pub(super) is_system_only: bool,
}

/// A kind that an app is given as it starts, as most are.
const PLAIN: Kind = Kind {
    id: "",
    icon: "preferences-system",
    called: || Text::verbatim(""),
    says: || Text::verbatim(""),
    after: || t!("permissions-closes-first"),
    names: &[],
    is_system_only: false,
};

/// The kind whose lines are the keys that apps ask for: these are kept with the
/// keys of the desktop and not by bundled.
pub(super) const KEYS: &str = "keys-from-anywhere";

/// The kinds, in the order of the list: first what a person asks about most.
pub(super) const KINDS: &[Kind] = &[
    Kind {
        id: "files",
        icon: "folder",
        called: || t!("kind-files"),
        says: || t!("kind-files-says"),
        names: &[
            "files.folder",
            "files.volumes",
            "files.shared",
            "files.home",
            "files.in-place",
            "files.app-data",
        ],
        ..PLAIN
    },
    Kind {
        id: "screen",
        icon: "screenshot",
        called: || t!("kind-screen"),
        says: || t!("kind-screen-says", pick = t!("kind-screen-pick")),
        after: || t!("kind-screen-never"),
        names: &["screen.capture"],
        ..PLAIN
    },
    Kind {
        id: "mouse-and-keys",
        icon: "input-keyboard",
        called: || t!("kind-input"),
        says: || t!("kind-input-says", ask = t!("kind-input-ask")),
        after: || t!("kind-input-never"),
        names: &["input.control"],
        ..PLAIN
    },
    Kind {
        id: "git-settings",
        icon: "text-x-generic",
        called: || t!("kind-git"),
        says: || t!("kind-git-says"),
        after: || t!("kind-git-after"),
        names: &["git.settings"],
        ..PLAIN
    },
    Kind {
        id: "terminal",
        icon: "utilities-terminal",
        called: || t!("kind-terminal"),
        says: || t!("kind-terminal-says"),
        after: || t!("kind-terminal-after"),
        names: &["terminal"],
        ..PLAIN
    },
    Kind {
        id: "internet",
        icon: "web-browser",
        called: || t!("kind-internet"),
        says: || t!("kind-internet-says"),
        names: &["network.outbound", "network.listen"],
        ..PLAIN
    },
    Kind {
        id: "home-network",
        icon: "network-workgroup",
        called: || t!("kind-home-network"),
        says: || t!("kind-home-network-says"),
        names: &["network.local"],
        ..PLAIN
    },
    Kind {
        id: "notifications",
        icon: "notifications",
        called: || t!("kind-notifications"),
        says: || t!("kind-notifications-says"),
        names: &["notifications", "notifications.critical"],
        ..PLAIN
    },
    Kind {
        id: "fonts",
        icon: "font-x-generic",
        called: || t!("kind-fonts"),
        says: || t!("kind-fonts-says"),
        names: &["fonts"],
        ..PLAIN
    },
    Kind {
        id: KEYS,
        icon: "input-keyboard",
        called: || t!("kind-shortcuts"),
        says: || t!("kind-shortcuts-says"),
        after: || t!("kind-shortcuts-after"),
        names: &["shortcuts.global"],
        ..PLAIN
    },
    Kind {
        id: "serial-devices",
        icon: "drive-removable-media-usb",
        called: || t!("kind-serial"),
        says: || t!("kind-serial-says"),
        names: &["devices.serial"],
        ..PLAIN
    },
    Kind {
        id: "other-programs",
        icon: "utilities-system-monitor",
        called: || t!("kind-programs"),
        says: || t!("kind-programs-says"),
        names: &["processes.debug"],
        is_system_only: true,
        ..PLAIN
    },
    Kind {
        id: "clipboard",
        icon: "edit-paste",
        called: || t!("kind-clipboard"),
        says: || t!("kind-clipboard-says"),
        names: &["clipboard.read"],
        ..PLAIN
    },
    Kind {
        id: "keyring",
        icon: "application-pgp-keys",
        called: || t!("kind-keyring"),
        says: || t!("kind-keyring-says"),
        names: &["keyring.shared"],
        ..PLAIN
    },
    Kind {
        id: "sign-in",
        icon: "media-playback-start",
        called: || t!("kind-sign-in"),
        says: || t!("kind-sign-in-says"),
        names: &["start-at-login"],
        ..PLAIN
    },
    Kind {
        id: "without-sandbox",
        icon: "dialog-warning",
        called: || t!("kind-your-access"),
        says: || t!("kind-your-access-says"),
        names: &[manifest::bundle::permissions::YOUR_ACCESS, "memory.jit"],
        ..PLAIN
    },
    Kind {
        id: "windows",
        icon: "user-desktop",
        called: || t!("kind-windows"),
        says: || t!("kind-windows-says"),
        names: &["display"],
        ..PLAIN
    },
];

/// The kind that the window's place names `id`.
pub(super) fn named(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.id == id)
}

/// The kind that the permission `name` is of.
pub(super) fn kind_of(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.names.contains(&name))
}

/// A folder of `files.folder`, as Atlas calls it.
fn folder(name: &str) -> Text {
    match name {
        "documents" => t!("folder-documents"),
        "downloads" => t!("folder-downloads"),
        "desktop" => t!("folder-desktop"),
        "development" => t!("folder-development"),
        "music" => t!("folder-music"),
        "pictures" => t!("folder-pictures"),
        "videos" => t!("folder-videos"),
        other => Text::data(other),
    }
}

/// The folders of `permission`, as `Music and Pictures`, and whether the app
/// may only read in all of them.
fn folders(permission: &Permission) -> Option<(Text, bool)> {
    let named = permission.words.iter().filter_map(|word| word.split_once('='));
    let (names, reads): (Vec<String>, Vec<bool>) =
        named.map(|(name, access)| (folder(name).in_english(), access == "read")).unzip();
    let only_reads = reads.iter().all(|reads| *reads);
    (!names.is_empty()).then(|| (dukui::format::list(names), only_reads))
}

/// What the app may use with `permission`, on the app's own page: the very
/// folders, or what the permission is of its kind.
pub(super) fn what(permission: &Permission) -> Text {
    let of = |folders: Option<(Text, bool)>, all: Text| match folders {
        Some((names, true)) => t!("may-use-read", folders = names),
        Some((names, false)) => t!("may-use-folders", folders = names),
        None => all,
    };
    match &*permission.name {
        "files.folder" => of(folders(permission), t!("may-use-your-folders")),
        "files.shared" => of(folders(permission), t!("may-use-shared")),
        "files.volumes" => t!("may-use-volumes"),
        "files.home" => t!("may-use-home"),
        "files.in-place" => t!("may-use-in-place"),
        "files.app-data" => t!("may-use-app-data"),
        "screen.capture" => t!("may-use-screen"),
        "input.control" => t!("may-use-input"),
        "git.settings" => t!("may-use-git"),
        "terminal" => t!("may-use-terminal"),
        "network.outbound" => t!("may-use-internet"),
        "network.listen" => t!("may-use-listen"),
        "network.local" => t!("may-use-home-network"),
        "notifications" => t!("may-use-notifications"),
        "notifications.critical" => t!("may-use-critical"),
        "clipboard.read" => t!("may-use-clipboard"),
        "keyring.shared" => t!("may-use-keyring"),
        "devices.serial" => t!("may-use-serial"),
        "start-at-login" => t!("may-use-sign-in"),
        "memory.jit" => t!("may-use-jit"),
        "display" => t!("may-use-windows"),
        "processes.debug" => t!("may-use-programs"),
        manifest::bundle::permissions::YOUR_ACCESS => t!("may-use-your-access"),
        // One that this page has no words of its own for says the system's.
        other => match manifest::bundle::permissions::find(other) {
            Some(known) => Text::data(known.lets),
            None => Text::data(other),
        },
    }
}

/// The least of `permission` that tells it from the others of its kind, for a
/// line that has the app's name: the folders by themselves.
pub(super) fn which(permission: &Permission) -> Option<Text> {
    let kind = kind_of(&permission.name)?;
    match &*permission.name {
        "files.folder" | "files.shared" => Some(match folders(permission)? {
            (names, true) => t!("may-use-read", folders = names),
            (names, false) => names,
        }),
        _ => (kind.names.len() > 1).then(|| what(permission)),
    }
}

#[cfg(test)]
mod tests {
    use manifest::bundle::permissions::{LIST, Tier};

    use super::*;

    /// A permission that an app can ask the person for and that is in no kind
    /// would be one that nobody can take back here.
    #[test]
    fn every_permission_that_a_person_gives_is_of_one_kind_of_the_list() {
        for its in LIST.iter().filter(|its| its.tier != Tier::Admin) {
            let kinds = KINDS.iter().filter(|kind| kind.names.contains(&its.name)).count();
            let is_later = its.reserved_until.is_some();
            assert!(kinds == 1 || (kinds == 0 && is_later), "{} is of {kinds} kinds", its.name);
        }
        for name in KINDS.iter().flat_map(|kind| kind.names) {
            assert!(manifest::bundle::permissions::find(name).is_some(), "{name}");
        }
    }

    #[test]
    fn folders_are_named_as_atlas_has_them_and_say_where_an_app_only_reads() {
        let its = |words: &[&str]| Permission {
            name: "files.folder".into(),
            stands: launchers::permitted::Stands::Allowed,
            words: words.iter().map(|word| (*word).to_owned()).collect(),
            why: None,
            since: None,
            used: None,
            closes: false,
            keeps: false,
            fixed: None,
        };
        // Each folder stands by itself, between marks for the direction.
        let plain = |text: Text| text.in_english().replace(['\u{2068}', '\u{2069}'], "");
        let says = |words: &[&str]| plain(what(&its(words)));
        assert_eq!(says(&["pictures=read-write"]), "Pictures and what is in it");
        assert_eq!(says(&["music=read"]), "Music, only to read");
        assert_eq!(plain(which(&its(&["music=read-write"])).unwrap()), "Music");
    }
}
