// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a job says while it runs and at its end, and what the person
//! answers where a name was taken.

use serde::{Deserialize, Serialize};

use crate::plan::{Moment, Step};

/// What stood in a job's way. The program that shows it has the words.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// The person may not: an administrator could.
    Denied,
    /// It is not there, or no longer.
    Missing,
    /// The drive could not read or write it.
    Unreadable,
    /// The drive is full, or the person's share of it.
    Full,
    /// The drive can only be read.
    ReadOnly,
    /// The drive refuses the name.
    Name,
    /// The drive holds no file of that size.
    TooLarge,
    /// A program is using it.
    InUse,
    /// It was changed since the person asked, or while it was copied.
    Changed,
    /// Another file has the name.
    Taken,
    /// It is a socket, a pipe or a device, which has nothing to copy.
    Special,
    /// Another drive is attached there.
    OtherDrive,
    /// It would go into itself.
    IntoItself,
    /// It is a link, and the drive holds none.
    NoLinks,
    /// There is no Trash there: it could only be deleted for good.
    NoTrash,
    /// It is nested too deep.
    TooDeep,
    /// The copy, read back from the drive, is not what was written.
    Differs,
    /// The drive was taken out.
    DriveGone,
    /// The computer that has the folder does not answer.
    ServerGone,
    /// None of these: the system's own words.
    Other(String),
}

/// Something that was left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    /// The file or folder.
    pub path: String,
    /// Where it was to go, so that it can be tried again by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Why.
    pub why: Why,
}

/// How far a job is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// How many files and folders are done.
    pub done: u64,
    /// Of how many.
    pub of: u64,
    /// How many bytes are done: written out, on a drive that can be taken
    /// out.
    pub bytes: u64,
    /// Of how many.
    pub bytes_of: u64,
    /// The file it is at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
    /// In about how many seconds it ends, once that can be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_s: Option<u64>,
}

/// What a job cannot do, known before it starts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// How many bytes it needs, and how many the drive has free, when that
    /// is too little.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<(u64, u64)>,
    /// The first files that are larger than the drive can hold, with their
    /// sizes: they are left out.
    pub too_large: Vec<(String, u64)>,
    /// How many there are.
    pub too_large_of: u64,
    /// The first names the drive refuses, each with the name used instead.
    pub renamed: Vec<(String, String)>,
    /// How many there are.
    pub renamed_of: u64,
}

impl Limits {
    /// How many names [`Limits::too_large`] and [`Limits::renamed`] hold.
    pub const SHOWN: usize = 100;

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.room.is_none() && self.too_large_of == 0 && self.renamed_of == 0
    }
}

/// One of the two files with one name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    /// Its path.
    pub path: String,
    /// Whether it is a folder.
    pub folder: bool,
    /// Its size.
    pub size: u64,
    /// When it was changed.
    pub modified: Moment,
}

/// A name that was taken.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clash {
    /// The number the answer names it by.
    pub id: u32,
    /// The file that is to go there.
    pub from: Side,
    /// The file that is there.
    pub to: Side,
    /// Whether the file that is there would go to the Trash: replaced for
    /// good otherwise.
    pub trash: bool,
}

impl Clash {
    /// About how many bytes a line has of it.
    #[must_use]
    pub fn size(&self) -> usize {
        200 + self.from.path.len() + self.to.path.len()
    }
}

/// What to do where a name was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Choice {
    /// The file that is there goes to the Trash.
    Replace,
    /// The new one gets the next free name.
    KeepBoth,
    /// The new one stays where it is.
    LeaveOut,
    /// The newer one of the two is there in the end.
    ReplaceOlder,
}

/// The answer to all clashes at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// What was chosen for single ones, by their numbers.
    #[serde(default)]
    pub rows: Vec<(u32, Choice)>,
    /// What to do with all others.
    pub others: Choice,
    /// Whether those that hold the same are left out first.
    #[serde(default)]
    pub leave_same: bool,
}

/// What the drive a job wrote to could not keep of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotKept {
    /// When it was changed.
    Times,
    /// Who may use it.
    Rights,
    /// What programs noted with it, such as where it was downloaded.
    Notes,
    /// That several names were of one file: it was copied for each.
    Names,
}

/// How a job ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    /// With everything it could do.
    Done,
    /// Because it was told to.
    Stopped,
}

/// The last line of a job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    /// How.
    pub how: How,
    /// How many files and folders it did.
    pub done: u64,
    /// Of how many.
    pub of: u64,
    /// How many bytes it wrote or moved.
    pub bytes: u64,
    /// How many stayed where they are because the name was taken: by the
    /// same, or because the person chose so.
    pub stayed: u64,
    /// How many were left out, for the reasons [`Report::Left`] gave.
    pub left: u64,
    /// What the drive could not keep.
    pub not_kept: Vec<NotKept>,
    /// Whether each copy was read back and compared.
    pub checked: bool,
}

/// Rows, as many as a line holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group<T> {
    /// These.
    pub rows: Vec<T>,
    /// Whether more follow in lines of their own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// Something in a folder that an administrator let the person look into.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its name.
    pub name: String,
    /// The type and the rights, as stat(2) gives them.
    pub mode: u32,
    /// Its size.
    pub size: u64,
    /// When it was changed.
    pub modified: Moment,
    /// Its owner and group.
    pub owner: (u32, u32),
}

/// Each line a job writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Report {
    /// What it cannot do, before it starts: it waits for
    /// [`Go`](crate::plan::Word::Go) or [`Stop`](crate::plan::Word::Stop).
    Before(Limits),
    /// How far it is.
    Progress(Progress),
    /// Names that were taken, once there is nothing else left to do. After
    /// the last group it waits for an [`Answer`].
    Clashes {
        /// These.
        rows: Vec<Clash>,
        /// Whether another group follows.
        more: bool,
    },
    /// It holds still until what is in its way is gone and somebody says
    /// [`Go`](crate::plan::Word::Go).
    Held {
        /// What it is.
        why: Why,
        /// The file it was at.
        path: String,
        /// Whether it tries again by itself.
        by_itself: bool,
    },
    /// It goes on after it held still.
    Going,
    /// What it did, for the undo.
    Steps(Vec<Step>),
    /// What it left out.
    Left(Vec<Left>),
    /// What is in a folder it was to look into.
    Folder {
        /// The folder.
        path: String,
        /// What is in it.
        rows: Group<Entry>,
    },
    /// A folder it could not look into.
    NoFolder {
        /// The folder.
        path: String,
        /// Why.
        why: Why,
    },
    /// It ended.
    Ended(Ended),
}

#[cfg(test)]
mod tests {
    use super::{Answer, Choice, Left, Limits, Report, Why};

    #[test]
    fn the_words_are_these() {
        let line = |report: &Report| serde_json::to_string(report).unwrap();
        assert_eq!(line(&Report::Going), r#""going""#);
        let left = |why| Report::Left(vec![Left { path: "/a".into(), to: None, why }]);
        assert_eq!(line(&left(Why::NoTrash)), r#"{"left":[{"path":"/a","why":"no-trash"}]}"#);
        assert_eq!(
            line(&left(Why::Other("odd".into()))),
            r#"{"left":[{"path":"/a","why":{"other":"odd"}}]}"#
        );
        let answer: Answer =
            serde_json::from_str(r#"{"rows":[[3,"replace"]],"others":"leave-out"}"#).unwrap();
        assert_eq!(answer.rows, [(3, Choice::Replace)]);
        assert_eq!((answer.others, answer.leave_same), (Choice::LeaveOut, false));
        assert!(Limits::default().is_empty());
    }
}
