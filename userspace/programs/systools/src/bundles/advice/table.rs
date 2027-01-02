// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each permission opens, so that a refused call can be traced back
//! to the permission that would have allowed it.
//!
//! The table is worked out, not written down: each permission of
//! `permissions::LIST` is given alone and whole, with [`run::give`], as a
//! manifest that asks for it is given it, and what a sandbox then has more
//! than one without it is the permission's: the places
//! `reach::attached` names, and the rights, sockets and memory that
//! `Given` stands for. A permission that comes to the list, or a place
//! that comes to the sandbox, is in the table without a line here.
//!
//! What is written down is where a call does not show it: why a refusal
//! says nothing of a permission ([`unseen`]), and why a run does not tell
//! whether it was used ([`counted`]), which then counts as used. A test
//! holds that every permission has a row or such a reason.

use manifest::bundle::permissions::{LIST, PERSONAL_FOLDERS, Permission, Takes, Tier};
use manifest::bundle::{Need, Request};
use manifest::service::Ports;
use radix_abi::capability::Rights;

use crate::bundles::desktop;
use crate::bundles::run::{self, Given};
use crate::notifyd;
use crate::reach::{self, Home};

/// The permission to show notifications, whose way the sandbox of an app
/// under development has only with it.
pub(crate) const NOTIFICATIONS: &str = "notifications";

/// The app whose sandbox is worked out. No app has this ID, and it is not
/// the empty one, which stands for every app in [`whole`].
const NOBODY: &str = "-";

/// Something a permission opens, as a system call shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Opens {
    /// The files at and beneath this path, or for serial ports those whose
    /// path begins with it, as `reach::holds` has it.
    Place(String),
    /// The socket in this folder of the sandbox's view, which is there
    /// while this folder is outside.
    Socket { at: &'static str, outside: &'static str },
    /// This right on the network.
    Network(Rights),
    /// Memory that is writable and executable at once.
    Code,
}

/// What the table says of a permission.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub(super) permission: &'static str,
    /// What a call is refused without it: nothing where a refusal shows
    /// nothing ([`unseen`]).
    pub(super) refused: Vec<Opens>,
    /// What a call that goes through shows it by; none where nothing does,
    /// and the permission counts as used ([`counted`]).
    pub(super) used: Option<Vec<Opens>>,
}

/// The table for a person whose home is `home`, with a row for each
/// permission that this Dukovo defines.
pub(super) fn table(home: &Home<'_>) -> Vec<Row> {
    LIST.iter()
        .map(|permission| {
            let opens = opens(permission, home);
            Row {
                permission: permission.name,
                refused: if unseen(permission).is_some() { Vec::new() } else { opens.clone() },
                used: counted(permission).is_none().then_some(opens),
            }
        })
        .collect()
}

/// What a sandbox has more with `permission`, asked for whole.
fn opens(permission: &Permission, home: &Home<'_>) -> Vec<Opens> {
    let mut given = Given::default();
    let (request, words) = whole(permission);
    run::give(&mut given, permission.name, &request, &words);
    let places = |given: &Given| -> Vec<String> {
        reach::attached(given, home, NOBODY, "").into_iter().map(|attached| attached.path).collect()
    };
    let always = places(&Given::default());
    let more = places(&given).into_iter().filter(|path| !always.contains(path));
    // The resolver's own files, which the C library reads on its way to
    // the network: the call after says what the app wanted.
    let more = more.filter(|path| !run::NETWORK.contains(&path.as_str()));
    let mut opens: Vec<Opens> = more.map(Opens::Place).collect();
    if given.outbound {
        opens.push(Opens::Network(Rights::SEND));
    }
    if given.local {
        opens.push(Opens::Network(Rights::LOCAL));
    }
    if !given.listen.is_empty() {
        opens.push(Opens::Network(Rights::RECEIVE));
    }
    if given.jit.is_some() {
        opens.push(Opens::Code);
    }
    if given.display {
        opens.push(Opens::Socket { at: desktop::AT, outside: "/" });
    }
    if given.names.iter().any(|name| name == NOTIFICATIONS) {
        opens.push(Opens::Socket { at: notifyd::APPS_AT, outside: notifyd::APPS_FOLDER });
    }
    opens
}

/// `permission` as a manifest asks for all there is of it, and the words
/// it is then given with. A folder or an app with no name stands for every
/// one, as its path is that of the folder they are all in.
fn whole(permission: &Permission) -> (Request, Vec<String>) {
    let mut request = Request {
        need: Need::Optional,
        why: None,
        folders: Vec::new(),
        ports: Vec::new(),
        apps: Vec::new(),
    };
    let words = match permission.takes {
        Takes::Nothing => Vec::new(),
        Takes::PersonalFolders => {
            PERSONAL_FOLDERS.iter().map(|folder| format!("{folder}=read-write")).collect()
        }
        Takes::SharedFolders => vec!["=read-write".into()],
        Takes::Ports => {
            request.ports.push(Ports { first: 1, last: u16::MAX });
            Vec::new()
        }
        Takes::Apps => vec![String::new()],
    };
    (request, words)
}

/// Why no refused call shows that a program lacks `permission`, if none
/// does.
pub(super) fn unseen(permission: &Permission) -> Option<&'static str> {
    if permission.reserved_until.is_some() {
        return Some("no program is given it yet");
    }
    Some(match permission.name {
        "keyring.shared" => {
            "without it every name an app asks its keyring for is one of its own entries', so \
             another's is only not there"
        }
        "display" => "without it the environment names no desktop, so a program asks for none",
        "notifications.critical" => {
            "without it an urgent notification shows as a normal one, and nothing is refused"
        }
        "clipboard.read" => {
            "without it the window server does not offer to watch the clipboard, so a program \
             has nothing to ask"
        }
        "files.app-data" => {
            "an app's data is out of the person's sight too, so that data which is there cannot be \
             told from data which is not"
        }
        "network.raw" => "the C library refuses a raw socket itself, whoever asks",
        "start-at-login" => "the session starts the app, which asks for nothing as it runs",
        "files.in-place" => "docd says no to the chooser, and the sandbox refuses nothing for it",
        "runs-with-your-access" => "a command has it instead of a sandbox",
        "processes.debug" => "a sandbox gives it to no program",
        name if name.starts_with("admin.") => "a sandbox gives it to no program",
        _ if permission.tier == Tier::AtUse => {
            "it is asked for while the app runs, and the sandbox has no part in it"
        }
        _ => return None,
    })
}

/// Why a run does not tell whether an app that has `permission` used it,
/// if it does not: it then counts as used, so that nobody is told to
/// remove what an app needs.
pub(super) fn counted(permission: &Permission) -> Option<&'static str> {
    if let Some(why) = unseen(permission).filter(|_| permission.name != "display") {
        return Some(why);
    }
    match permission.name {
        "memory.jit" => Some("memory that is mapped is not told of"),
        // The trace tells of sockets and addresses alone: telling of each
        // file an app opens would cost it more than following may.
        name if name.starts_with("files.") => Some("files that are opened are not told of"),
        name if name.starts_with("devices.") => Some("devices that are opened are not told of"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundles::guarded::Guarded;

    const HOME: Home<'static> =
        Home { uid: 1000, path: "/users/alex", names: &[], guarded: &Guarded::NONE };

    fn row(name: &str) -> Row {
        table(&HOME).into_iter().find(|row| row.permission == name).unwrap()
    }

    #[test]
    fn each_permission_has_a_row_or_a_reason_why_not() {
        for permission in LIST {
            let opens = opens(permission, &HOME);
            let (unseen, counted) = (unseen(permission), counted(permission));
            assert!(!opens.is_empty() || unseen.is_some(), "{}: no row", permission.name);
            assert!(!opens.is_empty() || counted.is_some(), "{}: no use", permission.name);
        }
    }

    #[test]
    fn a_permission_opens_what_the_sandbox_attaches_for_it() {
        let place = |path: &str| Opens::Place(path.into());
        let folders = row("files.folder").refused;
        assert_eq!(folders.len(), PERSONAL_FOLDERS.len());
        assert!(folders.contains(&place("/users/alex/pictures")));
        assert_eq!(row("files.home").refused, [place("/users/alex")]);
        assert_eq!(row("files.volumes").refused, [place(run::VOLUMES)]);
        assert_eq!(row("files.shared").refused, [place("/shared/")]);
        let data = LIST.iter().find(|permission| permission.name == "files.app-data").unwrap();
        assert_eq!(
            opens(data, &HOME),
            [place("/users/.app-data/1000/"), place("/users/alex/app-data/")]
        );
        assert_eq!(
            row("devices.serial").refused,
            [place("/devices/ttyACM"), place("/devices/ttyUSB")]
        );
        assert_eq!(row("memory.jit").refused, [Opens::Code]);
        assert_eq!(row("network.outbound").refused, [Opens::Network(Rights::SEND)]);
        assert_eq!(row("network.listen").refused, [Opens::Network(Rights::RECEIVE)]);
        assert_eq!(
            row("network.local").refused,
            [place(run::DISCOVERY), Opens::Network(Rights::LOCAL)]
        );
    }

    #[test]
    fn what_a_run_cannot_tell_counts_as_used() {
        assert!(row("network.outbound").used.is_some() && row("notifications").used.is_some());
        assert!(row("display").used.is_some() && row("display").refused.is_empty());
        for name in ["files.folder", "clipboard.read", "memory.jit", "start-at-login"] {
            assert!(row(name).used.is_none(), "{name}");
        }
    }
}
