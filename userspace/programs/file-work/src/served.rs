// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders that a program serves in the view of one person alone, as
//! `/network` is, and what authd(8) and that program say to each other
//! (ADR 1231).
//!
//! authd makes such a folder with a person's first session, and it stands
//! in the root of every program that authd starts as them. It is a FUSE
//! filesystem whose connection authd holds. The program behind it, its
//! server, is started at the first look into the folder or the first
//! connection to its [`socket`](Folder::socket), and again after it ended
//! when there is something to do. The folder ends with the person's last
//! session.
//!
//! A server runs as the person, in a root that has the system's libraries
//! and settings and no file of theirs. It is started with `--serve N`, N
//! being how many served the folder before it: node numbers start at
//! [`first_node`], so that a file the kernel still holds from an earlier
//! server is never taken for another. It has four descriptors beside the
//! standard ones: [`CONNECTION`], [`LISTENER`] and [`LINK`], and `STATE`
//! in its environment names a folder of its own that lasts.

use serde::{Deserialize, Serialize};

use crate::network::Secret;

/// The descriptor of `/devices/fuse` a server answers through. The kernel's
/// `INIT` has been answered, with [`DATA_MAX`].
pub const CONNECTION: i32 = 3;

/// The descriptor of the socket that listens at the folder's path.
pub const LISTENER: i32 = 4;

/// The descriptor of the stream between a server and authd: one JSON object
/// a line. What authd says is a [`Told`].
pub const LINK: i32 = 5;

/// The most bytes one read or write of a file carries.
pub const DATA_MAX: u32 = 1 << 20;

/// The environment variable that names the folder a server keeps what lasts
/// in.
pub const STATE: &str = "STATE_DIRECTORY";

/// How long a server has to end once authd said [`Told::End`], in seconds.
pub const END_SECONDS: u64 = 10;

/// The first node number of the server that `before` others served the
/// folder before.
#[must_use]
pub fn first_node(before: u64) -> u64 {
    // Each has 2^40 numbers, more than it can give out.
    (before.saturating_add(1)) << 40
}

/// A folder that a program serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Folder {
    /// The folders of other computers.
    Network,
    /// The phones and cameras that are plugged in.
    Phones,
}

impl Folder {
    /// All of them.
    pub const ALL: [Folder; 2] = [Folder::Network, Folder::Phones];

    /// Its name in the root of a person's view.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Folder::Network => "network",
            Folder::Phones => "phones",
        }
    }

    /// The program that serves it.
    #[must_use]
    pub fn server(self) -> &'static str {
        match self {
            Folder::Network => "/system/commands/remote-files",
            Folder::Phones => "/system/commands/phone-files",
        }
    }

    /// Its path.
    #[must_use]
    pub fn path(self) -> String {
        crate::join("/", self.name())
    }

    /// The socket by which the programs of the account `uid` that are in no
    /// sandbox ask its server for what no file operation says.
    #[must_use]
    pub fn socket(self, uid: u32) -> String {
        crate::join(&crate::allow::folder(uid), self.name())
    }
}

/// The first word of the names in a person's keyring that the server of
/// `/network` may read, set and remove: the passwords of other computers, and
/// the passphrases of SSH keys, which ssh(1) keeps there too (ADR 0395).
pub const SECRETS: [&str; 2] = ["network ", "ssh "];

/// What the server of [`Folder::Network`] asks authd, one thing at a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Asked {
    /// The secret of this name in the person's keyring: [`Told::Secret`].
    Secret(String),
    /// Keeping a secret there: [`Told::Done`].
    Keep {
        /// Its name, which begins with one of [`SECRETS`].
        name: String,
        /// The secret.
        secret: Secret,
    },
    /// Removing the secret of this name, if there is one: [`Told::Done`].
    Forget(String),
    /// Starting the reader of the person's SSH keys: [`Told::Done`]. The
    /// descriptor that comes with the line is its end of a connection, its
    /// [`KEYS`].
    Keys,
}

/// The descriptor by which the reader of SSH keys, `remote-files --keys`,
/// is asked.
pub const KEYS: i32 = 3;

/// What authd tells a server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Told {
    /// The secret that was asked for. None if there is none, or the keyring
    /// is closed.
    Secret(Option<Secret>),
    /// What was asked for is done.
    Done,
    /// It was not, for this reason, in words for a log.
    Refused(String),
    /// The person's last session ended. The server writes out what it holds
    /// and ends within [`END_SECONDS`].
    End,
    /// The server of `/phones` has the phone or camera of this number, whose
    /// device is the descriptor that comes with the line. No other had the
    /// number before: one that was unplugged has another when it is back.
    Phone(u32),
    /// It is to let go of the phone of this number once nobody works on its
    /// files: another person is at the screen.
    LetGo(u32),
}

#[cfg(test)]
mod tests {
    use super::{Folder, first_node};

    #[test]
    fn a_folder_and_its_socket_have_one_name() {
        assert_eq!(Folder::Network.path(), "/network");
        assert_eq!(Folder::Network.socket(1000), "/system/live/authd/files/1000/network");
    }

    #[test]
    fn no_two_servers_of_a_folder_give_out_one_number() {
        assert!(first_node(0) > 1, "the root's number is no server's to give");
        assert_eq!(first_node(1) - first_node(0), 1 << 40);
    }
}
