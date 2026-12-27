// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders that the people of this computer share with each other.
//!
//! A folder is shared by its access list, which is all that the kernel goes
//! by. Nobody it names hears of it, though, so authd(8) keeps a list beside
//! it: a person's docd(8) says which folders of theirs name somebody
//! ([`News`]), and authd gives each person the part that is about them, at
//! [`file`].
//!
//! The list is there to find folders by. It gives nobody a right, and a
//! folder in it may be gone, or closed to them on the way.

use serde::{Deserialize, Serialize};

use crate::allow;

/// The most folders of one person in the list.
pub const FOLDERS_MAX: usize = 256;

/// The most people that one folder is shared with in the list.
pub const PEOPLE_MAX: usize = 64;

/// The most bytes a path in the list has.
pub const PATH_MAX: usize = 4096;

/// A folder of the person's own that others may use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mine {
    /// Where it is.
    pub path: String,
    /// The numbers of the accounts that its access list names, in order.
    pub with: Vec<u32>,
}

/// A folder of somebody else's that the person may use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theirs {
    /// The number of the account that shares it.
    pub owner: u32,
    /// Where it is.
    pub path: String,
}

/// What the list says to one person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    /// What they share, by its path.
    pub by_me: Vec<Mine>,
    /// What others share with them, by its owner and path.
    pub with_me: Vec<Theirs>,
    /// What the person's managers keep them from (ADR 1110); nothing for
    /// an account that is not managed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<Off>,
}

/// A thing that a managed account's rules keep its person from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Off {
    /// Connecting to other computers: the folder /network.
    Connecting,
    /// Sharing folders with other people here.
    Sharing,
}

impl List {
    /// The list in the bytes of [`file`].
    ///
    /// # Errors
    ///
    /// Why they are none.
    pub fn parse(bytes: &[u8]) -> Result<List, String> {
        serde_json::from_slice(bytes).map_err(|err| err.to_string())
    }
}

/// What docd says of one folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    /// Where it is.
    pub path: String,
    /// Where it was, if it was moved since docd said so last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// Whom its access list names; nobody once it is not shared any more.
    pub with: Vec<u32>,
}

impl News {
    /// Whether they are about `folder`, under the name it has or had.
    pub fn is_of(&self, folder: &Mine) -> bool {
        folder.path == self.path || self.was.as_ref() == Some(&folder.path)
    }

    /// Why the list does not take it, if it does not.
    ///
    /// # Errors
    ///
    /// The reason, for the log.
    pub fn check(&self) -> Result<(), String> {
        for path in self.was.iter().chain([&self.path]) {
            if !crate::is_plain(path) || path.len() > PATH_MAX {
                return Err("a shared folder has no such path".into());
            }
        }
        if self.with.len() > PEOPLE_MAX {
            return Err(format!("a folder is shared with {PEOPLE_MAX} people at most"));
        }
        Ok(())
    }
}

/// Where the list for the account `uid` is, while they are signed in. authd
/// puts a new file in its place each time, and nobody else can read it.
#[must_use]
pub fn file(uid: u32) -> String {
    crate::join(&allow::folder(uid), "shared.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_these() {
        let list = List {
            by_me: vec![Mine { path: "/users/dana/lake".into(), with: vec![1001] }],
            with_me: vec![Theirs { owner: 1001, path: "/users/erin/songs".into() }],
            off: Vec::new(),
        };
        let text = r#"{"by_me":[{"path":"/users/dana/lake","with":[1001]}],"with_me":[{"owner":1001,"path":"/users/erin/songs"}]}"#;
        assert_eq!(serde_json::to_string(&list).unwrap(), text);
        assert_eq!(List::parse(text.as_bytes()).unwrap(), list);
        assert_eq!(List::parse(b"{}").unwrap(), List::default());
        let kept = List { off: vec![Off::Connecting, Off::Sharing], ..List::default() };
        let text = r#"{"by_me":[],"with_me":[],"off":["connecting","sharing"]}"#;
        assert_eq!(serde_json::to_string(&kept).unwrap(), text);
        assert_eq!(List::parse(text.as_bytes()).unwrap(), kept);
        assert_eq!(file(1000), "/system/live/authd/files/1000/shared.json");
    }

    #[test]
    fn only_a_plain_path_and_so_many_people_are_taken() {
        let news = |path: &str, was: Option<&str>, people| News {
            path: path.into(),
            was: was.map(String::from),
            with: (0..people).collect(),
        };
        assert_eq!(news("/a", Some("/b"), 64).check(), Ok(()));
        let long = format!("/{}", "a".repeat(PATH_MAX));
        for wrong in [
            news("a", None, 1),
            news("/a/../b", None, 1),
            news("/a", Some("/b/"), 1),
            news(&long, None, 1),
            news("/a", None, 65),
        ] {
            assert!(wrong.check().is_err(), "{wrong:?}");
        }
    }
}
