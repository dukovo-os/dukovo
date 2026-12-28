// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What programs ask findd(8), which finds the files of one person, and
//! what it answers (ADR 1230).
//!
//! The first line either way is a [`Hello`]; each other is one [`Asked`]
//! or one [`Answered`], which carries the number its asker gave. A newer
//! [`Ask::Find`] on a connection ends the older one, of which nothing more
//! is said: a person who types asks again with each letter.

use serde::{Deserialize, Serialize};

use crate::class::Class;
use crate::lines::Line;
use crate::order::{Rank, Why};
use crate::question::Question;

/// The version of these words. A connection between two versions ends.
pub const VERSION: u32 = 1;

/// How many files one question can ask for.
pub const MOST: u32 = 10_000;

/// How many files' lines one [`Ask::Lines`] can ask for.
pub const LINES_MOST: usize = 200;

/// The first line either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// [`VERSION`].
    pub version: u32,
}

/// A line to findd.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// The asker's number for it.
    pub id: u32,
    /// What is asked.
    pub ask: Ask,
}

/// What is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// For files. Answered with [`Answer::Found`] and [`Answer::Looking`],
    /// several times, and [`Answer::Done`].
    Find(Find),
    /// For the lines of files in which the words are, for those rows that a
    /// person sees: the files are read for them. Answered with one
    /// [`Answer::Lines`]; one that is asked for before the last was
    /// answered takes its place.
    Lines {
        /// The question the files were found with.
        question: Question,
        /// Their paths, [`LINES_MOST`] at the most.
        paths: Vec<String>,
    },
    /// How the index is. Answered with [`Answer::Status`], at once and
    /// whenever that changed, at most once a second, until the connection
    /// ends.
    Status,
    /// To look at this folder of the index again, with all that is in it;
    /// with none, to throw the index away and build it again. Answered with
    /// [`Answer::Done`] once what was known is gone, or [`Answer::Refused`]
    /// for a folder that is not in the index, or when the index cannot be
    /// thrown away.
    Again {
        /// The folder.
        folder: Option<String>,
    },
}

/// A question for files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Find {
    /// Which files.
    pub question: Question,
    /// The folders to look in, with all that is in them. One that is not in
    /// the index is walked through, but for what in it is, and with
    /// [`Inside::All`] so is one that the index has only the names of. With
    /// none, all of the index.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    /// Whether to look inside files.
    #[serde(default)]
    pub inside: Inside,
    /// Whether to look at what is hidden, too: at hidden files, and through
    /// hidden folders, which are in no index.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// How many files to answer with at the most: the first of them all.
    pub most: u32,
}

/// Where to look for words inside files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Inside {
    /// Nowhere: names only.
    No,
    /// In the index, which knows them.
    #[default]
    Index,
    /// In the folders that are walked through, too, which means to read
    /// every file there.
    All,
}

/// A line from findd.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    /// The asker's number.
    pub id: u32,
    /// The answer.
    pub answer: Answer,
}

/// What findd says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// Files that were found, names first and then what is inside. Each
    /// comes once. [`Row::rank`] says which stands before which.
    Found(Vec<Row>),
    /// A folder that is in no index is walked through.
    Looking {
        /// The folder that was asked for.
        folder: String,
        /// How many files and folders were looked at.
        seen: u64,
    },
    /// That was all.
    Done(Done),
    /// The lines, one for each path that was asked for, in that order.
    Lines(Vec<Option<Line>>),
    /// How the index is.
    Status(Box<Status>),
    /// What was asked makes no sense: a path that is none, or too many.
    Refused,
}

/// A file that was found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// Its path.
    pub path: String,
    /// What it is for.
    pub class: Class,
    /// Its size in bytes; 0 for a folder.
    pub size: u64,
    /// When it was changed, in seconds from 1970.
    pub changed: i64,
    /// Why it was found.
    pub why: Why,
    /// How lately and often it was opened, as
    /// [`crate::order::Opened::worth`] counts it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub opened: u32,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
fn is_zero(number: &u32) -> bool {
    *number == 0
}

impl Row {
    /// Whether it is in one of `folders` itself, and not below.
    #[must_use]
    pub fn is_here(&self, folders: &[String]) -> bool {
        let folder = file_work::split(&self.path).map(|(folder, _)| folder);
        folder.is_some_and(|folder| folders.iter().any(|one| one == folder))
    }

    /// Where it stands among the files that `question` found in `folders`.
    #[must_use]
    pub fn rank(&self, question: &Question, folders: &[String]) -> Rank {
        Rank::new(self.is_here(folders), self.why, self.opened, self.changed)
            .for_size(question, self.size)
    }

    /// How many bytes it takes in a line, about.
    #[must_use]
    pub fn bytes(&self) -> usize {
        120 + self.path.len()
    }
}

/// What there is to say at the end.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Done {
    /// How many files fit, also those that were not answered with.
    pub found: u64,
    /// Of the folders that were asked for, those that were walked through:
    /// they are in no index, or it has less of them than was asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub walked: Vec<String>,
    /// Those whose files were looked at by their names alone though words
    /// were looked for in the index, which has no more of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub by_name: Vec<String>,
    /// How many files of the index wait for their inside to be read, and
    /// were looked at by their names only.
    pub unread: u64,
    /// Whether the index does not have all names yet.
    pub half: bool,
    /// How many folders that were walked through could not be read, or not
    /// to their end.
    #[serde(skip_serializing_if = "is_none_of")]
    pub unlisted: u64,
    /// The path of the first of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_unlisted: Option<String>,
    /// How many files that may have the words in quotes were not read to
    /// see whether they do.
    #[serde(skip_serializing_if = "is_none_of")]
    pub unproved: u64,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
fn is_none_of(count: &u64) -> bool {
    *count == 0
}

impl Done {
    /// Whether something that may fit was not looked at: a folder, or a file
    /// for the words in quotes.
    #[must_use]
    pub fn has_missed(&self) -> bool {
        self.unlisted > 0 || self.unproved > 0
    }
}

/// How the index is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// What findd does.
    pub does: Does,
    /// How many files and folders it knows by name.
    pub names: u64,
    /// How many files it knows from the inside.
    pub read: u64,
    /// How many more it will read.
    pub unread: u64,
    /// How many bytes the index has on the drive.
    pub bytes: u64,
    /// The folders that are in the index, with all in them but `left_out`.
    pub folders: Vec<String>,
    /// The folders in those that the person left out.
    pub left_out: Vec<String>,
    /// How many folders are not watched, since there are too many: they
    /// are looked at every 15 minutes.
    pub unwatched: u64,
    /// When the index was thrown away because it was broken, in seconds
    /// from 1970, until it is whole again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<i64>,
}

/// What findd does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Does {
    /// It keeps no index: the person turned it off, or is a guest.
    #[default]
    Nothing,
    /// It collects names.
    Names,
    /// It reads what is inside files.
    Inside,
    /// It waits with that, on account of this.
    Waits(Waits),
    /// All is in the index, and it hears of changes.
    Keeps,
}

/// Why reading waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Waits {
    /// The computer runs on a battery, which is below 40 percent or is not
    /// to be used for this.
    Battery,
    /// It saves power.
    Saving,
    /// The drive is full.
    Full,
    /// The index has the size it may have.
    Large,
    /// The index could not be written, for another reason, and is tried
    /// again.
    Drive,
}

#[cfg(test)]
mod tests {
    use super::{Answer, Answered, Ask, Asked, Done, Find, Inside, Row};
    use crate::class::Class;
    use crate::order::Why;
    use crate::question::Question;

    #[test]
    fn the_words_are_these() {
        let find = Find {
            question: Question::read("tax -old kind:document size:>1kb changed:week"),
            folders: vec!["/users/dana".into()],
            inside: Inside::All,
            hidden: false,
            most: 100,
        };
        let asked = Asked { id: 3, ask: Ask::Find(find) };
        let line = serde_json::to_string(&asked).unwrap();
        assert_eq!(
            line,
            concat!(
                r#"{"id":3,"ask":{"find":{"question":{"words":[{"text":"tax"},"#,
                r#"{"text":"old","not":true}],"kinds":[{"class":"document"}],"not_kinds":[],"#,
                r#""changed":"week","size":{"least":1001,"most":18446744073709551615}},"#,
                r#""folders":["/users/dana"],"inside":"all","most":100}}}"#,
            )
        );
        assert_eq!(serde_json::from_str::<Asked>(&line).unwrap(), asked);

        let row = row("/users/dana/tax.ods", Why::Begins);
        let found = Answered { id: 3, answer: Answer::Found(vec![row]) };
        let line = serde_json::to_string(&found).unwrap();
        assert_eq!(
            line,
            concat!(
                r#"{"id":3,"answer":{"found":[{"path":"/users/dana/tax.ods","#,
                r#""class":"document","size":5,"changed":7,"why":"begins"}]}}"#,
            )
        );
        assert_eq!(serde_json::from_str::<Answered>(&line).unwrap(), found);
        let done = serde_json::to_string(&Answer::Done(Done::default())).unwrap();
        assert_eq!(done, r#"{"done":{"found":0,"unread":0,"half":false}}"#);
    }

    fn row(path: &str, why: Why) -> Row {
        let class = Class::of(path);
        Row { path: path.into(), class, size: 5, changed: 7, why, opened: 0 }
    }

    #[test]
    fn what_is_in_the_folder_itself_stands_before_what_is_below() {
        let folders = ["/a".to_owned(), "/b".to_owned()];
        let here = row("/b/tax", Why::Inside);
        let below = row("/a/c/tax", Why::Same);
        assert!(here.is_here(&folders) && !below.is_here(&folders));
        let question = Question::read("tax");
        assert!(here.rank(&question, &folders) < below.rank(&question, &folders));
        assert!(row("/x", Why::Same).is_here(&["/".to_owned()]));
    }
}
