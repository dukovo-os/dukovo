// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One file that is written as an administrator (ADR 1351): a new text over
//! the file that a person read and may not change, such as one of the
//! system's settings.
//!
//! docd(8) sends authd(8) a [`Write`], and beside it the text, in a memory
//! file, and the descriptor that [`Wrote`] is said to. Both read the text
//! into memory of their own before they look at it: whoever made a memory
//! file can still have it mapped to write after it was sealed.
//!
//! What an app asks of docd in this is in [`crate::apps`], and here is what
//! it hears: how it may save a file at all ([`Saving`]), why that did not
//! come to be ([`NoSave`]), and what the program that reads a file finds
//! wrong with a text before it is there ([`Check`]).

use serde::{Deserialize, Serialize};

use crate::places::Keeper;
use crate::plan::Seen;
use crate::said::Why;

/// The most bytes that such a file has, before and after: far more than a
/// file that somebody writes by hand, and little enough to be compared and
/// kept in memory for the way back.
pub const TEXT_MAX: u64 = 20 << 20;

/// The SHA-256 of what a file holds.
pub type Hash = [u8; 32];

/// Which file gets the text, as docd found it with its person's own rights.
/// authd takes none of it for true: what it finds itself has to be the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    /// The file, by a path with no link on the way.
    pub path: String,
    /// Which file it is and as it was.
    pub seen: Seen,
    /// What it held.
    pub hash: Hash,
    /// Whether the text is what the file held before an earlier such write.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub back: bool,
}

/// How it ended: the one line that is said once an administrator said yes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wrote {
    /// The text is on the drive in the old file's place, and is this file.
    Done(Seen),
    /// Nothing was changed.
    Not(NotWritten),
}

/// Why a file was not written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotWritten {
    /// It is no longer the file that was read, or holds something else.
    Changed,
    /// The new file could not have the old one's owner, rights, access list
    /// or attributes.
    NotKept,
    /// The drive has no room for it.
    Full,
    /// Something else.
    Failed(Why),
}

/// How the text of a file in an app's hands can be saved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Saving {
    /// As any other file: the person may write to it.
    #[default]
    Freely,
    /// By an administrator's yes, and the person can give one.
    AsAdministrator,
    /// By an administrator's yes, and the person is none.
    NotAdministrator,
    /// By nobody.
    Never(Never),
}

/// The bits of a mode by which a program runs as its owner or its group.
pub const AS_OWNER: u32 = 0o6000;

/// Why nobody writes a text into a file, an administrator neither.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Never {
    /// Dukovo itself or an app looks after it (ADR 1235).
    Kept(Keeper),
    /// It is a link, which leads to this path.
    Link(String),
    /// It has more names than one, and the others would keep the old text.
    Names,
    /// It is no regular file, or a program that runs as its owner whoever
    /// starts it.
    Special,
    /// It is longer than [`TEXT_MAX`].
    TooLarge,
}

/// Why a save as an administrator did not come to be. The file is as it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoSave {
    /// It holds something else than the app read, or changed while the
    /// person was asked.
    Changed,
    /// The person said no, or did not answer.
    Canceled,
    /// The person is no administrator. Nobody was asked.
    NotAdministrator,
    /// There is no screen to ask them on.
    NoScreen,
    /// They are being asked already, or said no too often just now.
    Busy,
    /// Nobody writes to it by hand.
    Never(Never),
    /// The new file could not have all that the old one has: whose it is, who
    /// may use it, or its attributes.
    NotKept,
    /// The drive has no room.
    Full,
    /// Something else.
    Failed(Why),
}

impl From<NotWritten> for NoSave {
    fn from(why: NotWritten) -> NoSave {
        match why {
            NotWritten::Changed => NoSave::Changed,
            NotWritten::NotKept => NoSave::NotKept,
            NotWritten::Full => NoSave::Full,
            NotWritten::Failed(why) => NoSave::Failed(why),
        }
    }
}

/// A program that reads a file, and can say what is wrong with a text before
/// it is there. These are all there are: an app names one, and never a
/// command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Check {
    /// `service check`: the text is the service file of the service of this
    /// name.
    Service(String),
    /// `sshd -t`: the text is sshd_config.
    Sshd,
}

/// One mistake that a check found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mistake {
    /// The line it is on, from 1, if it is on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Which character of the line it begins at, from 1, if that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    /// What is wrong, in the program's own words.
    pub words: String,
}

#[cfg(test)]
mod tests {
    use super::{NotWritten, Write, Wrote};
    use crate::plan::{Moment, Seen};

    #[test]
    fn the_words_are_these() {
        let then = Moment(4, 5);
        let seen = Seen { dev: 1, ino: 2, folder: false, size: 3, modified: then, changed: then };
        let write = Write { path: "/a".into(), seen, hash: [0; 32], back: false };
        let line = serde_json::to_string(&write).unwrap();
        assert!(line.starts_with(r#"{"path":"/a","seen":{"dev":1,"#), "{line}");
        assert!(!line.contains("back"));
        assert_eq!(serde_json::from_str::<Write>(&line).unwrap(), write);
        let not = Wrote::Not(NotWritten::NotKept);
        assert_eq!(serde_json::to_string(&not).unwrap(), r#"{"not":"not-kept"}"#);
    }
}
