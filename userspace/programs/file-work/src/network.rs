// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person's programs ask the server of `/network`
//! (remote-files(8), ADR 1231) by its
//! [`socket`](crate::served::Folder::socket), for what no file operation
//! says: connecting to another computer, signing in to it, and which places
//! are kept.
//!
//! Each line is one [`Ask`] or one [`Say`], and each question has one
//! answer, but for [`Ask::Places`]. A connection asks one thing at a time.
//! What takes long is given up once the connection is closed.
//!
//! A password is said here and nowhere else: in no address, no path and no
//! file.

mod address;
mod computers;
mod kept;

pub use address::{Address, Kind, Typed};
pub use computers::{Computer, Computers, WATCH};
pub use kept::{KEPT, Kept, KeptList};

use std::fmt;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

/// What nobody is to read in a log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(secret)")
    }
}

/// What is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// The places there are, now and after every change, each time all of
    /// them: [`Say::Places`], until the connection ends.
    Places,
    /// What the computer that `to` leads to shares: [`Say::Shares`], or what
    /// [`Ask::Connect`] may say in place of `Connected`. Each is in
    /// [`Address::computer`] from then on, and is no place among those of
    /// [`Ask::Places`] before somebody looked into it.
    Shares(Connect),
    /// Connecting to a folder of another computer: [`Say::Connected`], or
    /// one of [`Say::SignIn`], [`Say::Passphrase`] and [`Say::HostKey`],
    /// after which it is asked again with the answer.
    Connect(Connect),
    /// Leaving the place at this path. What is kept of it stays.
    Disconnect(String),
    /// Leaving the place at this path, and forgetting it with its password.
    Forget(String),
    /// Keeping the place at `path`, so that it is there again after the next
    /// sign-in, shown by `name` if that is not its own.
    Keep {
        /// The place's path.
        path: String,
        /// Its name.
        #[serde(default)]
        name: Option<String>,
    },
}

/// Where to connect to, and how.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connect {
    /// The folder.
    pub to: Address,
    /// Where the computer said it is, if it was found and not typed. It is
    /// gone by when its name leads nowhere.
    #[serde(default)]
    pub at: Option<IpAddr>,
    /// How to sign in, once the person was asked.
    #[serde(default)]
    pub sign_in: Option<SignIn>,
    /// The fingerprint of the key that the person said is the computer's.
    #[serde(default)]
    pub host_key: Option<String>,
    /// Whether the place is to be kept.
    #[serde(default)]
    pub keep: bool,
}

/// How to sign in to a computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignIn {
    /// As nobody in particular. Nothing that is sent is protected.
    Guest,
    /// By name and password.
    Name {
        /// The name there, for a Windows domain as `DOMAIN\name`.
        name: String,
        /// The password.
        password: Secret,
        /// Whether the password goes into the person's keyring. Until they
        /// sign out it is known in any case.
        keep: bool,
    },
    /// By an SSH key that is sealed.
    Key {
        /// The key's file, as [`Say::Passphrase`] named it.
        key: String,
        /// Its passphrase.
        passphrase: Secret,
        /// Whether the passphrase goes into the person's keyring.
        keep: bool,
    },
}

/// What is answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Say {
    /// The places there are.
    Places(Vec<Place>),
    /// What a computer shares.
    Shares(Vec<Share>),
    /// The folder is at this path from here on.
    Connected(String),
    /// The computer asks who the person is.
    SignIn {
        /// The name to begin with.
        name: String,
        /// Whether the computer did not take the last answer.
        is_wrong: bool,
        /// Whether it lets guests in.
        guests: bool,
    },
    /// A key of the person's is sealed, and the computer takes it.
    Passphrase {
        /// The key's file.
        key: String,
        /// Whether the last passphrase did not open it.
        is_wrong: bool,
    },
    /// The person has not met this computer before, or not by this key.
    HostKey {
        /// The fingerprint of its key: `SHA256:q7Xv...`.
        fingerprint: String,
        /// The key's kind, such as `ED25519`.
        kind: String,
        /// Whether another key of the computer is known, of a kind that
        /// nothing here can check: the person has met it, or somebody stands
        /// in between now.
        has_another: bool,
    },
    /// It is done.
    Done,
    /// It was not done.
    Failed(Why),
}

/// Why something was not done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// No computer has this name.
    NoComputer,
    /// The computer does not answer.
    NoAnswer,
    /// It answers, and does not offer files this way.
    NotOffered,
    /// It has no such folder.
    NoFolder,
    /// It does not let the person in there.
    Refused,
    /// It takes only what an administrator mounts: a server of NFS that
    /// wants a port below 1024.
    OnlyAdministrators,
    /// It speaks only an old version, which protects nothing.
    TooOld,
    /// Its key is not the one it had: it may be another computer.
    OtherHostKey {
        /// The fingerprint of the key it has now.
        fingerprint: String,
        /// The file with the one it had.
        file: String,
        /// The line there.
        line: u32,
    },
    /// There is no such place.
    NoPlace,
    /// An administrator turned this off for the person's account.
    TurnedOff,
    /// Something else, in words for a log.
    Other(String),
}

/// How a place stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Kept, and not reached for yet: the first look into it connects.
    Waiting,
    /// Connected.
    Connected,
    /// The computer did not answer when it was last asked.
    Unreachable,
    /// The computer asks who the person is: [`Ask::Connect`] goes on.
    AsksWho,
}

/// A place on another computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// Its folder: `/network/nas/media`.
    pub path: String,
    /// Where it leads.
    pub address: Address,
    /// The name the person gave it.
    #[serde(default)]
    pub name: Option<String>,
    /// Whether it is kept: it is there again after the next sign-in.
    pub is_kept: bool,
    /// How it stands.
    pub state: State,
    /// How it is reached, while it is: `SMB 3.1.1`.
    #[serde(default)]
    pub protocol: Option<String>,
    /// Whether what is sent is encrypted, so that nobody on the way reads
    /// it.
    #[serde(default)]
    pub is_encrypted: bool,
}

/// A folder that a computer shares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    /// Where it is.
    pub address: Address,
    /// Its name.
    pub name: String,
    /// What the computer says of it.
    #[serde(default)]
    pub note: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_in_no_log() {
        let sign_in = SignIn::Name {
            name: "dana".into(),
            password: Secret("correct horse".into()),
            keep: true,
        };
        assert!(!format!("{sign_in:?}").contains("horse"));
        let line = serde_json::to_string(&sign_in).unwrap();
        assert!(line.contains("correct horse"));
        assert_eq!(serde_json::from_str::<SignIn>(&line).unwrap(), sign_in);
    }

    #[test]
    fn a_question_is_one_line_with_an_address_in_parts() {
        let Typed::Folder(to) = Typed::read(r"\\nas\media") else { panic!("not read") };
        let ask = Ask::Connect(Connect { to, at: None, sign_in: None, host_key: None, keep: true });
        let line = serde_json::to_string(&ask).unwrap();
        assert!(line.contains(r#""to":{"kind":"smb","host":"nas","folder":["media"]}"#), "{line}");
        assert_eq!(serde_json::from_str::<Ask>(&line).unwrap(), ask);
    }
}
