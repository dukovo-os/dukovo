// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The people of this computer and the folders that they share with each
//! other, followed for as long as a window shows them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dukui::Commands;
use dukui::subscription::{self, Subscription};
use file_work::shared::{self, List, Off};
use tokio::sync::mpsc::UnboundedSender;

use crate::bell::Bell;
use crate::following::{Following, Watching, Woken};
use crate::people::People;

/// Where it is read who is here and what they share.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Files {
    /// The accounts: passwd(5).
    pub passwd: PathBuf,
    /// The groups: group(5).
    pub group: PathBuf,
    /// What authd(8) says to the person of the folders.
    pub shared: PathBuf,
}

impl Files {
    /// Those of this computer, for the person with the number `uid`.
    #[must_use]
    pub fn of(uid: u32) -> Files {
        Files {
            passwd: accounts::PASSWD.into(),
            group: accounts::GROUP.into(),
            shared: shared::file(uid).into(),
        }
    }

    fn all(&self) -> [&Path; 3] {
        [&self.passwd, &self.group, &self.shared]
    }
}

/// The people here, and what is shared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Household {
    /// Who is here.
    pub people: People,
    /// What the person shares, and what is shared with them.
    pub shares: List,
}

impl Household {
    /// Reads it. What cannot be read is as if it were not there.
    #[must_use]
    pub fn read(files: &Files) -> Household {
        let shares = fs::read(&files.shared).ok().and_then(|bytes| List::parse(&bytes).ok());
        Household {
            people: People::read(&files.passwd, &files.group),
            shares: shares.unwrap_or_default(),
        }
    }

    /// Whether the folder for everyone is of use: there is somebody else.
    #[must_use]
    pub fn is_shared(&self) -> bool {
        self.people.persons() > 1
    }

    /// Whether the person's managers keep them from `what`.
    #[must_use]
    pub fn is_off(&self, what: Off) -> bool {
        self.shares.off.contains(&what)
    }

    /// Whether the person shares the folder at `path` with somebody here.
    #[must_use]
    pub fn shares(&self, path: &str) -> bool {
        self.shares.by_me.iter().any(|folder| folder.path == path)
    }
}

/// Tells who is here and what they share, at first and whenever that
/// changes.
#[must_use]
pub fn news<C: Commands>(
    files: &Files,
    make: impl Fn(Arc<Household>) -> C + 'static,
) -> Subscription<C> {
    let files = files.clone();
    subscription::stream(("file-kit.household", files.clone()), move || {
        let files = files.clone();
        Following::start("household", move |bell, to| follow(&files, bell, to))
    })
    .map(make)
}

fn follow(files: &Files, bell: &Bell, to: &UnboundedSender<Arc<Household>>) {
    let mut watching = Watching::new(files.all());
    let mut told = None;
    loop {
        let now = Household::read(files);
        if told.as_deref() != Some(&now) {
            let now = Arc::new(now);
            told = Some(Arc::clone(&now));
            if to.send(now).is_err() {
                return;
            }
        }
        if watching.wait(bell, to, None) == Woken::Alone {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn who_is_here_and_what_they_share_is_read_and_may_be_missing() {
        let folder = Scratch::new();
        let at = |name: &str| PathBuf::from(folder.path(name));
        let files = Files { passwd: at("passwd"), group: at("group"), shared: at("shared.json") };
        assert_eq!(Household::read(&files), Household::default());
        folder.write("passwd", "alex:x:1000:1000::/users/alex:/s\ndana:x:1001:1001::/d:/s\n");
        folder.write("group", "alex:x:1000:\n");
        let shared = r#"{"by_me":[{"path":"/users/alex/Lake","with":[1001]}],"off":["sharing"]}"#;
        folder.write("shared.json", shared);
        let household = Household::read(&files);
        assert!(household.is_shared() && household.shares("/users/alex/Lake"));
        assert!(!household.shares("/users/alex"));
        assert!(household.is_off(Off::Sharing) && !household.is_off(Off::Connecting));
    }
}
