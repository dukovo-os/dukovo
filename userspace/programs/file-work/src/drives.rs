// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The drives a person sees, and what they may have done with one (ADR
//! 1223).
//!
//! volumed(8) knows every drive: it writes the [`List`] of them to [`PATH`]
//! at each change, in place of the one before, and Atlas watches the file.
//! How full a drive is, is not in it, since that changes all the time:
//! statvfs(3) of its place says it.
//!
//! What is done with a drive is done by authd(8) as root. An [`Ask`] is one
//! `drives` request on authd's own socket, a line of JSON, which it answers
//! with `ok`, or with `no` and a [`Refused`]. authd takes one only from the
//! person whose session is in front, and opens the trusted prompt itself
//! where one is needed: nobody's password goes through the program that
//! asks. An answer to [`Ask::Eject`] comes once all is written, which can
//! take minutes on a slow stick, so it is nothing for a thread that draws.

use serde::{Deserialize, Serialize};

/// The file that has the list.
pub const PATH: &str = "/system/live/disk/drives.json";

/// The most drives listed, far more than a machine has sockets for.
pub const MOST: usize = 64;

/// The most characters a drive's new name may have. Its format can allow
/// fewer.
pub const NAME_MAX: usize = 255;

/// The drives, the system's first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Each of them.
    pub drives: Vec<Drive>,
}

impl List {
    /// The list in `text`, the file's: at most [`MOST`] drives.
    ///
    /// # Errors
    ///
    /// When it is no such list.
    pub fn read(text: &str) -> serde_json::Result<List> {
        let mut list: List = serde_json::from_str(text)?;
        list.drives.truncate(MOST);
        Ok(list)
    }

    /// The file's text.
    #[must_use]
    pub fn write(&self) -> String {
        // Texts, numbers and flags always have a JSON form.
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// The drive that `path` is on, if it is on one that is open.
    #[must_use]
    pub fn of(&self, path: &str) -> Option<&Drive> {
        let on = self
            .drives
            .iter()
            .filter(|drive| drive.place.as_deref().is_some_and(|place| crate::is_in(path, place)));
        on.max_by_key(|drive| drive.place.as_ref().map(String::len))
    }

    /// The drives that a person carries, those that are open: each is at its
    /// name in `/volumes`, and can be ejected by it.
    pub fn carried(&self) -> impl Iterator<Item = &Drive> {
        self.drives.iter().filter(|drive| drive.place.is_some() && drive.can_be_ejected())
    }
}

/// A drive: a filesystem that can be opened, or a disk or a part of one
/// that cannot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drive {
    /// What it is called here, which no other drive is at the same time:
    /// its label, with a number behind it if two have the same, or the name
    /// of its device if it has none. None for the system's, which has no
    /// name of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its name in `/devices`, such as `sdb1`.
    pub device: String,
    /// Where it is mounted, if it is: `/` for the system's, whose folders
    /// make up the whole tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// What it is.
    pub kind: Kind,
    /// Whether it can be used.
    pub state: State,
    /// Its filesystem by its usual name, such as `exFAT`; of a locked drive,
    /// what locked it, `BitLocker` or `LUKS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// How many bytes the drive has in all.
    pub size: u64,
    /// Who made it and what they call it, as it says itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
    /// Its own number, which stays the same wherever it is plugged in. A
    /// drive without one cannot be made [everyone's](Ask::Everyone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    /// Whose it is.
    pub whose: Whose,
}

impl Drive {
    /// Its [name](Drive::name), and the system's device for want of one.
    #[must_use]
    pub fn called(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.device)
    }

    /// Whether it can be ejected: whatever a person carries can.
    #[must_use]
    pub fn can_be_ejected(&self) -> bool {
        matches!(self.kind, Kind::Usb | Kind::Card | Kind::Disc)
    }
}

/// What a drive is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// The one Dukovo is on.
    System,
    /// Another one inside the machine.
    Inside,
    /// A stick, or a disk on a cable.
    Usb,
    /// A memory card.
    Card,
    /// A disc in an optical drive.
    Disc,
}

/// Whether a drive can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// It can.
    Open,
    /// It can be read only: a disc, or one whose switch says so.
    ReadOnly,
    /// It can be read only, because Windows left it asleep.
    Asleep,
    /// BitLocker or LUKS locked it: [`Ask::Unlock`] opens it.
    Locked,
    /// It has nothing Dukovo can read.
    Unreadable,
}

/// Whose a drive is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Whose {
    /// Of the account with this number, who had it plugged in: no other
    /// account can open it.
    Person(u32),
    /// Everyone's here, by an administrator's word.
    Everyone,
    /// Its files say themselves who may use them.
    Files,
}

/// What a person asks to have done with a drive. The name is the
/// [drive's](Drive::name).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// Write out what it still has to get, and let it go, so that it can be
    /// pulled out.
    Eject {
        /// Which.
        name: String,
    },
    /// Open a locked one, after its password or recovery key on the trusted
    /// prompt.
    Unlock {
        /// Which.
        name: String,
    },
    /// Call it something else, on the drive itself. It is away for a moment
    /// meanwhile, and comes back at the place of its new name.
    Rename {
        /// Which.
        name: String,
        /// What to call it.
        to: String,
    },
    /// Let everyone here use it, or only whoever has it plugged in. Needs
    /// an administrator, on the trusted prompt.
    Everyone {
        /// Which.
        name: String,
        /// Everyone may.
        everyone: bool,
    },
}

/// Why it was not done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refused {
    /// These have something open on it. Never empty: where nobody can be
    /// named, it is [`Refused::Failed`].
    InUse(Vec<User>),
    /// No drive has that name, or no longer.
    Gone,
    /// The person is not the one in front, or the drive is not theirs.
    NotAllowed,
    /// The person said no to the prompt, or let it pass.
    Canceled,
    /// The drive's format has no room for the name: this many characters
    /// fit at the most.
    TooLong(usize),
    /// The drive's format has no way to write this character in a name.
    Character(char),
    /// Its files can only be read.
    ReadOnly,
    /// It went wrong, in the system's words for the log and for details.
    Failed(String),
}

/// A program that has something open on a drive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    /// Its app's name, or its own if it is no app.
    pub name: String,
    /// Its number, by which the window server finds its window.
    pub process: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(name: &str, place: Option<&str>, kind: Kind) -> Drive {
        Drive {
            name: Some(name.into()),
            device: "sdb1".into(),
            place: place.map(Into::into),
            kind,
            state: if place.is_some() { State::Open } else { State::Locked },
            format: place.map(|_| "exFAT".into()),
            size: 1 << 35,
            maker: None,
            number: None,
            whose: place.map_or(Whose::Files, |_| Whose::Person(1000)),
        }
    }

    #[test]
    fn a_list_reads_back_as_it_was_written() {
        let system = Drive { name: None, ..drive("", Some("/"), Kind::System) };
        let list = List {
            drives: vec![
                system,
                drive("My \"stick\"", Some("/volumes/My \"stick\""), Kind::Usb),
                drive("sdb1", None, Kind::Inside),
            ],
        };
        assert_eq!(List::read(&list.write()).unwrap(), list);
        assert!(list.write().contains(r#""whose":{"person":1000}"#), "{}", list.write());
        let many = List { drives: vec![drive("a", None, Kind::Usb); MOST + 1] };
        assert_eq!(List::read(&many.write()).unwrap().drives.len(), MOST);
        assert!(List::read("[]").is_err());
    }

    #[test]
    fn a_path_is_on_the_drive_whose_place_holds_it_closest() {
        let list = List {
            drives: vec![
                drive("system", Some("/"), Kind::System),
                drive("A", Some("/volumes/A"), Kind::Usb),
                drive("sdb1", None, Kind::Usb),
            ],
        };
        let on = |path| list.of(path).and_then(|drive| drive.name.as_deref());
        assert_eq!(on("/users/dana/a"), Some("system"));
        assert_eq!(on("/volumes/A"), Some("A"));
        assert_eq!(on("/volumes/A/b"), Some("A"));
        assert_eq!(on("/volumes/AB"), Some("system"));
    }

    #[test]
    fn a_person_carries_what_is_open_and_can_be_pulled_out() {
        let list = List {
            drives: vec![
                drive("system", Some("/"), Kind::System),
                drive("DATA", Some("/volumes/DATA"), Kind::Inside),
                drive("STICK", Some("/volumes/STICK"), Kind::Usb),
                drive("LOCKED", None, Kind::Usb),
                Drive { name: None, ..drive("", Some("/volumes/sdb1"), Kind::Card) },
            ],
        };
        let carried: Vec<&str> = list.carried().map(Drive::called).collect();
        assert_eq!(carried, ["STICK", "sdb1"]);
    }

    #[test]
    fn what_is_asked_is_one_line() {
        let ask = Ask::Rename { name: "A\nB".into(), to: "C".into() };
        let line = serde_json::to_string(&ask).unwrap();
        assert_eq!(line, r#"{"rename":{"name":"A\nB","to":"C"}}"#);
        assert_eq!(serde_json::from_str::<Ask>(&line).unwrap(), ask);
        let users = vec![User { name: "Terminal".into(), process: 40 }];
        let line = serde_json::to_string(&Refused::InUse(users.clone())).unwrap();
        assert_eq!(serde_json::from_str::<Refused>(&line).unwrap(), Refused::InUse(users));
    }
}
