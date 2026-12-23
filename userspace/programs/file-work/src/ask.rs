// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What programs ask docd(8), the file service of one person, and what it
//! answers (ADR 1220).
//!
//! Each line is one [`Asked`] or one [`Answered`], and carries the number
//! its asker gave the request, so that several can be open at once. The
//! first line either way is a [`Hello`]. A mistake is answered with
//! [`Answer::Refused`] and the connection stays; three in a row end it.

use serde::{Deserialize, Serialize};

use crate::plan::{Act, Item, Moment};
use crate::said::{Answer as Choices, Clash, Ended, Left, Limits, Progress, Why};

/// The version of these words.
pub const VERSION: u32 = 1;

/// The most requests one connection has open.
pub const OPEN_MAX: usize = 64;

/// The most items one job has, whatever is in each.
pub const ITEMS_MAX: usize = 1_000_000;

/// The first line each side writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// [`VERSION`]. docd ends a connection of another.
    pub version: u32,
}

/// A line to docd.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// The number the answers carry. One that is open is no new request:
    /// only [`Ask::Items`] and [`Ask::Close`] name it again.
    pub id: u32,
    /// What is asked.
    pub ask: Ask,
}

/// What can be asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// Work on files. What takes a call for each item is done at once and
    /// answered with [`Answer::Ended`]; the rest is a job, answered with
    /// [`Answer::Job`] and, when it ends, [`Answer::Ended`].
    Do(Work),
    /// More of the items of the work asked for under this number.
    Items(Items),
    /// Something to a job, answered with [`Answer::Ok`].
    Say(Say),
    /// Every job there is, and each change to one from then on: first an
    /// [`Answer::Jobs`], then an [`Answer::Row`] or [`Answer::NoRow`] at a
    /// time, at most ten a second for one job.
    Jobs,
    /// The names that were taken in a job, answered with
    /// [`Answer::Clashes`] groups.
    Clashes {
        /// The job.
        job: u64,
    },
    /// What a job left out, answered with [`Answer::Left`] groups.
    Left {
        /// The job.
        job: u64,
    },
    /// Takes back what was done last, a job or a quick act: answered as
    /// [`Ask::Do`] is.
    Undo {
        /// The number of the act that is to be undone, as
        /// [`Answer::Back`] gave it: docd refuses if another was done last
        /// since the person looked.
        act: u64,
    },
    /// Does again what was taken back last, likewise.
    Redo {
        /// The number of the act.
        act: u64,
    },
    /// What undo and redo would do now, and each change to that: an
    /// [`Answer::Back`] at once and at each.
    Back,
    /// What is in the Trash of each drive, answered with
    /// [`Answer::Trashed`] groups.
    Trash,
    /// Deletes what is in the Trash for good, answered as [`Ask::Do`] is.
    Empty {
        /// Only of the drive attached here; of each without.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drive: Option<String>,
    },
    /// What is in a folder the person may not look into, after the trusted
    /// prompt: [`Answer::Folder`] groups, for this folder and, without
    /// another prompt, those beneath it that are asked for within five
    /// minutes.
    Look {
        /// The folder.
        folder: String,
    },
    /// The request with this number is over: a job goes on without it.
    Close,
}

/// Work on files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// What is done. [`Act::Undo`] is refused: see [`Ask::Undo`].
    #[serde(rename = "do")]
    pub act: Act,
    /// The items, or the first of them.
    #[serde(flatten)]
    pub items: Items,
    /// Whether each copy is read back from the drive and compared.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check: bool,
}

/// Items of a work, as many as a line holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Items {
    /// These.
    pub items: Vec<Item>,
    /// Whether more follow in lines of their own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// Something said to a job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Say {
    /// The job.
    pub job: u64,
    /// What.
    pub say: Saying,
}

/// What can be said to a job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Saying {
    /// Hold still.
    Pause,
    /// Go on: after a pause, after trouble, and past its limits.
    Go,
    /// End, and keep what is whole.
    Stop,
    /// Go ahead of the others that wait for the same drive.
    First,
    /// What to do where names were taken.
    Answer(Choices),
    /// Read each further copy back, or do not.
    Check(bool),
    /// Do what was left out again: once more, or as an administrator, which
    /// opens the trusted prompt. That is a job of its own.
    Again {
        /// Whether as an administrator.
        administrator: bool,
    },
    /// Its row is no longer needed: it ended, and the person saw how.
    Seen,
}

/// A line from docd.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    /// The number of the request.
    pub id: u32,
    /// The answer.
    pub answer: Answer,
}

/// What docd answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// It was done.
    Ok,
    /// It cannot be asked so. The request is over.
    Refused(Refusal),
    /// The work became the job with this number.
    Job(u64),
    /// The work ended. The request is over.
    Ended(Box<End>),
    /// The jobs there are, the oldest first.
    Jobs(Vec<Row>),
    /// A job that is new, or as it is now.
    Row(Box<Row>),
    /// A job that is off the list.
    NoRow(u64),
    /// Names that were taken.
    Clashes(Group<Clash>),
    /// What was left out.
    Left(Group<Left>),
    /// What undo and redo would do now.
    Back(Box<Back>),
    /// What is in the Trash.
    Trashed(Group<Trashed>),
    /// What is in a folder.
    Folder(Group<Entry>),
}

/// What undo and redo would do now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Back {
    /// What was done last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<Doing>,
    /// What was taken back last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redo: Option<Doing>,
}

/// Rows, as many as a line holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group<T> {
    /// These.
    pub rows: Vec<T>,
    /// Whether more follow. The request is over with the last group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// Why something could not be asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refusal {
    /// The line is none of these words, or names a path that is not whole.
    Words,
    /// The connection has [`OPEN_MAX`] requests open.
    TooMany,
    /// More than [`ITEMS_MAX`] items.
    TooLong,
    /// There is no such job, or none that this can be said to now.
    NoJob,
    /// Another act was done last, or none: what was asked to be undone or
    /// done again is not what the person saw.
    NotLast,
    /// It belongs to the system or is an installed app ([`crate::places`]):
    /// this is the first such item.
    Kept(String),
    /// The administrator said no, or nobody answered.
    NotAllowed,
    /// The service that would do it does not answer.
    NoService,
}

/// How a work ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    /// The number to undo it by, if it did anything that can be undone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub act: Option<u64>,
    /// What it did.
    pub ended: Ended,
    /// The first things that were left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Left>,
    /// The paths of the first things it made or moved, as they are named
    /// now, for the window to choose them: not what is in them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
}

impl End {
    /// How many rows [`End::left`] and [`End::made`] have at most.
    pub const SHOWN: usize = 1_000;
}

/// What a work is about, in short: the program that shows it has the words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    /// The number of the act or job.
    pub id: u64,
    /// What it does.
    #[serde(rename = "do")]
    pub act: Act,
    /// How many items it has.
    pub count: u64,
    /// The first of them; the new name of a rename is in [`Doing::to`].
    pub first: String,
    /// The folder they were in, if it was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The folder they go to, or what the one item becomes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// A job as the list of running work shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// What it does. For the undo of another, what that did.
    pub doing: Doing,
    /// Whether it takes something back, or does it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub back: bool,
    /// Whether an administrator allowed it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub administrator: bool,
    /// Whether each copy is read back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check: bool,
    /// When it began.
    pub began: Moment,
    /// How it is.
    pub state: State,
    /// How far it is, once it began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// How many things it left out so far.
    #[serde(default)]
    pub left: u64,
}

/// How a job is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// It waits for another that has the drive.
    Waiting,
    /// It runs.
    Running,
    /// Somebody paused it.
    Paused,
    /// It waits for a yes to what it cannot do.
    Before(Box<Limits>),
    /// Names were taken, so many, and it waits for the answer
    /// ([`Ask::Clashes`]).
    Clashes(u64),
    /// It holds still until what is in its way is gone.
    Held {
        /// What it is.
        why: Why,
        /// The file it was at.
        path: String,
        /// Whether it tries again by itself.
        by_itself: bool,
    },
    /// The trusted prompt is open for it.
    Asking,
    /// It ended.
    Ended(Box<End>),
    /// A crash or a power cut ended it, in this session or the last one:
    /// [`Saying::Go`] goes on with it, and [`Saying::Seen`] leaves it.
    CutOff,
}

/// Something in the Trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trashed {
    /// Its path there.
    pub at: String,
    /// Where it was, if the Trash says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// When it was put there, in the words of the Trash,
    /// `2026-12-23T17:04:09`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// When it goes for good, in seconds from 1970, if it does by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// Whether it is a folder.
    pub folder: bool,
    /// Its size, of a file.
    pub size: u64,
    /// Where the drive is attached that it is on.
    pub drive: String,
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

#[cfg(test)]
mod tests {
    use super::{Answer, Answered, Ask, Asked, Items, Refusal, Saying, Work};
    use crate::plan::{Act, Item};

    #[test]
    fn the_words_are_these() {
        let line = |ask: Ask| serde_json::to_string(&Asked { id: 7, ask }).unwrap();
        let items = Items { items: vec![Item::going("/a", "/b")], more: false };
        let work = Work { act: Act::Copy, items, check: false };
        let said = r#"{"id":7,"ask":{"do":{"do":"copy","items":[{"path":"/a","to":"/b"}]}}}"#;
        assert_eq!(line(Ask::Do(work.clone())), said);
        let asked: Asked = serde_json::from_str(said).unwrap();
        assert_eq!(asked.ask, Ask::Do(work));
        assert_eq!(line(Ask::Jobs), r#"{"id":7,"ask":"jobs"}"#);
        assert_eq!(
            line(Ask::Say(super::Say { job: 3, say: Saying::Again { administrator: true } })),
            r#"{"id":7,"ask":{"say":{"job":3,"say":{"again":{"administrator":true}}}}}"#
        );
        let answer = |answer| serde_json::to_string(&Answered { id: 7, answer }).unwrap();
        assert_eq!(answer(Answer::Job(3)), r#"{"id":7,"answer":{"job":3}}"#);
        assert_eq!(
            answer(Answer::Refused(Refusal::Kept("/system".into()))),
            r#"{"id":7,"answer":{"refused":{"kept":"/system"}}}"#
        );
    }
}
