// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a job is asked to do, and the steps by which it is undone.
//!
//! A job reads its [`Plan`] as the first line, then its items or steps and
//! [`Word::Begin`], and after that what the person says while it runs.
//! Paths are absolute, and a job goes along them one part at a time and
//! never through a link. A person may have come to a folder by one, so the
//! links on the way to it are followed before the work begins, unless the plan
//! says that there are none ([`Plan::through_none`]). The last part is the
//! thing itself, a link too.

use std::collections::BTreeMap;
#[cfg(unix)]
use std::fs::Metadata;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

use serde::{Deserialize, Serialize};

use crate::archive::{Pack, Password, Unpack};
use crate::is_in;
use crate::said::Answer;

/// The version of these words, in each plan. A job that reads another ends.
pub const VERSION: u32 = 1;

/// A moment, in seconds from 1970 and nanoseconds past them.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Moment(pub i64, pub u32);

/// What tells a file from another one with its name, and the file as it was
/// from the file with something else in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Seen {
    /// The filesystem it is on.
    pub dev: u64,
    /// Its number there, which a drive may give to another file once this
    /// one is gone.
    pub ino: u64,
    /// Whether it is a folder.
    pub folder: bool,
    /// Its size.
    pub size: u64,
    /// When its content was changed last, as anyone may set it.
    pub modified: Moment,
    /// When anything of it was changed last, as only the kernel sets it.
    /// FAT and exFAT keep no such time, and give `modified`.
    pub changed: Moment,
}

// DukUI needs the plans on every system that previews an app, and no system
// but these has such numbers.
#[cfg(unix)]
impl From<&Metadata> for Seen {
    fn from(of: &Metadata) -> Seen {
        let moment =
            |seconds, nanoseconds| Moment(seconds, u32::try_from(nanoseconds).unwrap_or(0));
        Seen {
            dev: of.dev(),
            ino: of.ino(),
            folder: of.is_dir(),
            size: of.len(),
            modified: moment(of.mtime(), of.mtime_nsec()),
            changed: moment(of.ctime(), of.ctime_nsec()),
        }
    }
}

impl Seen {
    /// Whether both are of one file, whatever is in it now.
    #[must_use]
    pub fn same_file(&self, other: &Seen) -> bool {
        (self.dev, self.ino, self.folder) == (other.dev, other.ino, other.folder)
    }

    /// Whether both are of one file with the same content. A second name
    /// that comes or goes, new rights and a new place do not count.
    #[must_use]
    pub fn same_content(&self, other: &Seen) -> bool {
        self.same_file(other) && (self.size, self.modified) == (other.size, other.modified)
    }
}

/// What is done with each item of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Act {
    /// Copies the item to its `to`.
    Copy,
    /// Moves it there.
    Move,
    /// Moves it to a new name in its own folder. The new name of one item
    /// may be the old one of another.
    Rename,
    /// Makes a link to it at `to`.
    Link,
    /// Has it, a link, lead to this path from now on, in the words that
    /// stand in the link: it need not be there, nor be absolute.
    Point(String),
    /// Puts it in the Trash.
    Trash,
    /// Takes it, a path in the `files` of a Trash, back to where it was, or
    /// to its `to`.
    PutBack,
    /// Deletes it for good.
    Delete,
    /// Deletes for good what is in the Trash of the drive that is attached
    /// at the item, or, without items, of each drive of this computer.
    Empty,
    /// Makes the folder `to`.
    MakeFolder,
    /// Makes the file `to`: a copy of the item, or empty for an item whose
    /// path is empty.
    MakeFile,
    /// Changes who may use it.
    Rights(Rights),
    /// Shares a folder: it and those above it, which let its people through,
    /// each get the rights that stand under their path here. What is in one
    /// whose rights are for everything inside gets the same.
    Share(BTreeMap<String, Rights>),
    /// Undoes the steps of another job.
    Undo,
    /// Says what is in the folder, and in those beneath it that
    /// [`Word::Look`] names, for [`LOOK_SECONDS`]: names, sizes and dates,
    /// for a person whom an administrator let look.
    Look,
    /// Packs the items into an archive.
    Pack(Pack),
    /// Unpacks the item, an archive.
    Unpack(Unpack),
}

impl Act {
    /// The rights that the item at `path` gets, if it is given some.
    #[must_use]
    pub fn rights(&self, path: &str) -> Option<&Rights> {
        match self {
            Act::Rights(rights) => Some(rights),
            Act::Share(each) => each.get(path).or_else(|| {
                let above = each.iter().filter(|(folder, _)| is_in(path, folder));
                let above = above.filter(|(_, rights)| rights.inside);
                above.max_by_key(|(folder, _)| folder.len()).map(|(_, rights)| rights)
            }),
            _ => None,
        }
    }
}

/// How long a job goes on looking into folders.
pub const LOOK_SECONDS: u64 = 5 * 60;

/// Whether a link can lead to `path`: the kernel keeps it as it is, with no
/// NUL and in no more than 4,095 bytes.
#[must_use]
pub fn can_lead(path: &str) -> bool {
    !path.is_empty() && path.len() < 4096 && !path.contains('\0')
}

/// One thing a plan is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// The file or folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// Where it goes, with its name there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Whether the next free name is taken when `to` is in use, rather than
    /// the person asked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    /// Of a folder that is copied: that it alone is made, with its own
    /// rights, and nothing that is in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alone: bool,
    /// The file as it was when the person asked: one that is another file
    /// now, or was changed since, is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
    /// The number of the filesystem and the folder `to` is in, likewise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<(u64, u64)>,
    /// What the plan's [`ledger`](Plan::ledger) says once the item, a file
    /// or a link, is at `to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// What an earlier run that packed it said of it as it went in, by
    /// [`Named`](crate::said::Report::Named): one with another sum by now is
    /// not thrown away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sum: Option<u64>,
}

impl Item {
    /// An item that is only a path.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Item {
        let (path, to, free) = (path.into(), None, false);
        Item { path, to, free, alone: false, seen: None, into: None, entry: None, sum: None }
    }

    /// An item that goes to `to`.
    #[must_use]
    pub fn going(path: impl Into<String>, to: impl Into<String>) -> Item {
        Item { to: Some(to.into()), ..Item::new(path) }
    }
}

/// Whom a right is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Whom {
    /// The file's owner.
    Owner,
    /// The file's group.
    Group,
    /// Everyone else.
    Others,
    /// The person with this number, by the file's access list.
    Person(u32),
    /// The people of the group with this number, likewise.
    People(u32),
}

/// What somebody may do with a file, in the words of its properties, the
/// least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum May {
    /// Nothing at all.
    Nothing,
    /// Go through a folder to what is in it that they may use, without
    /// seeing what else is there. Nothing, for a file.
    Pass,
    /// Read a file, or look into a folder.
    Read,
    /// Change it too.
    Change,
}

/// A change to who may use a file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rights {
    /// Its new owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<u32>,
    /// Its new group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<u32>,
    /// All twelve bits of its mode, from the detailed rights.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
    /// What each of these may do from now on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub may: Vec<(Whom, May)>,
    /// Who no longer is in its access list.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub out: Vec<Whom>,
    /// Whether it may be run as a program, by all who may read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<bool>,
    /// Whether everything in a folder changes too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub inside: bool,
    /// Whether what lies in a folder, and what is made there later, is closed
    /// to all who are named in none of its own lists: those who are let
    /// through the folder then find nothing else in it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub closes: bool,
}

/// Who the work is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// Their number, which names their Trash on a drive.
    pub uid: u32,
    /// Their home, which holds their own Trash.
    pub home: String,
}

/// The first line a job reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// [`VERSION`].
    pub version: u32,
    /// What it does.
    #[serde(rename = "do")]
    pub act: Act,
    /// For whom.
    pub person: Person,
    /// Whether an earlier run of it was cut off or, for an undo, stopped.
    /// What then has its name already and holds the same is done and not
    /// asked about, and what was left half copied goes.
    #[serde(default)]
    pub going_on: bool,
    /// Whether nothing is done but to take away what an earlier run had only
    /// half copied when it was cut off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clearing: bool,
    /// Whether each copy is read back from the drive and compared.
    #[serde(default)]
    pub check: bool,
    /// Any number that no other job at work has: what is only half copied
    /// bears it in its name ([`crate::names::part`]), so that the job finds
    /// its own again and leaves those of others.
    #[serde(default)]
    pub mark: u32,
    /// When the person said yes, for a plan done as root: what was changed
    /// later is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<Moment>,
    /// The path of the [`ledger`](crate::ledger) that the items' entries are
    /// added to. A plan done as root has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger: Option<String>,
    /// Whether the paths go through no link, as those that an app names do:
    /// where a folder on the way is a link by the time that the work is done,
    /// nothing is done there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub through_none: bool,
}

impl Plan {
    /// A plan of these words' version to do `act` for `person`.
    #[must_use]
    pub fn new(act: Act, person: Person) -> Plan {
        Plan {
            version: VERSION,
            act,
            person,
            going_on: false,
            clearing: false,
            check: false,
            mark: 0,
            as_of: None,
            ledger: None,
            through_none: false,
        }
    }
}

/// Each further line a job reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Word {
    /// More of what the plan is about.
    Items(Vec<Item>),
    /// More steps to undo, in the order they were taken.
    Steps(Vec<Step>),
    /// That is all of it: the job begins.
    Begin,
    /// Hold still between two pieces.
    Pause,
    /// Go on: after a pause, after trouble, and past the limits a job says
    /// before it starts.
    Go,
    /// End: keep what is whole, and take away what is not.
    Stop,
    /// What to do where a name was taken.
    Answer(Answer),
    /// Read each further copy back and compare it, or do not.
    Check(bool),
    /// Look into this folder too.
    Look(String),
    /// The password that was asked for.
    Password(Password),
}

/// One thing a job did, so that it can be undone. The steps of a job are
/// undone last to first, each by a step of its own, and undoing those does
/// the job again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// It made `path`, with all that is in it. Undone by the Trash; a file
    /// that was changed since stays.
    Made {
        /// What it made.
        path: String,
        /// The file or folder as it was then.
        seen: Seen,
    },
    /// It made an empty file or folder. Undone by taking it away, if it is
    /// still empty.
    New {
        /// What it made.
        path: String,
        /// The file or folder as it was then.
        seen: Seen,
    },
    /// It took away an empty file or folder. Undone by making it again.
    Gone {
        /// What was there.
        path: String,
        /// Whether it was a folder.
        folder: bool,
        /// Its permissions.
        mode: u32,
    },
    /// It moved `from` to `to`, with all that is in it. Undone by moving it
    /// back.
    Moved {
        /// Where it was.
        from: String,
        /// Where it is.
        to: String,
        /// The file or folder as it was at `to`.
        seen: Seen,
    },
    /// It found the same as `from` at `to` already, and took `from` away.
    /// Undone by a copy back: `to` was there before.
    Found {
        /// Where it was.
        from: String,
        /// Where the same is.
        to: String,
        /// The file as it was at `to`.
        seen: Seen,
    },
    /// It put `from` in the Trash as `at`. Undone by putting it back.
    Trashed {
        /// Where it was.
        from: String,
        /// Its path in the Trash.
        at: String,
        /// The file or folder as it was there.
        seen: Seen,
    },
    /// It took `path` out of the Trash. Undone by the Trash.
    Back {
        /// Its path in the Trash; none in notes of before it was kept.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        at: String,
        /// Where it is again.
        path: String,
        /// The file or folder as it was then.
        seen: Seen,
    },
    /// It had the link `path` lead elsewhere. Undone by having it lead back.
    Pointed {
        /// The link.
        path: String,
        /// Where it led.
        to: String,
        /// The link as it was then.
        seen: Seen,
    },
    /// It changed who may use `path`, which had these rights.
    Rights {
        /// The file or folder.
        path: String,
        /// The file or folder as it was then.
        seen: Seen,
        /// Its owner before.
        owner: u32,
        /// Its group before.
        group: u32,
        /// Its mode before.
        mode: u32,
        /// Its access list before, as the attribute holds it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        access: Option<Vec<u8>>,
        /// The list for what is made in it, likewise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        inherited: Option<Vec<u8>>,
    },
}

impl Step {
    /// The path of what it left, and the one that has been moved, if one
    /// has. What it took away is where it was.
    #[must_use]
    pub fn paths(&self) -> (&str, Option<&str>) {
        match self {
            Step::Made { path, .. }
            | Step::New { path, .. }
            | Step::Gone { path, .. }
            | Step::Back { path, .. }
            | Step::Pointed { path, .. }
            | Step::Rights { path, .. } => (path, None),
            Step::Moved { from, to, .. } | Step::Found { from, to, .. } => (to, Some(from)),
            Step::Trashed { from, at, .. } => (at, Some(from)),
        }
    }

    /// The file it left as it was then, if it left one.
    #[must_use]
    pub fn seen(&self) -> Option<&Seen> {
        match self {
            Step::Made { seen, .. }
            | Step::New { seen, .. }
            | Step::Moved { seen, .. }
            | Step::Found { seen, .. }
            | Step::Trashed { seen, .. }
            | Step::Back { seen, .. }
            | Step::Pointed { seen, .. }
            | Step::Rights { seen, .. } => Some(seen),
            Step::Gone { .. } => None,
        }
    }

    /// See [`Step::seen`].
    pub fn seen_mut(&mut self) -> Option<&mut Seen> {
        match self {
            Step::Made { seen, .. }
            | Step::New { seen, .. }
            | Step::Moved { seen, .. }
            | Step::Found { seen, .. }
            | Step::Trashed { seen, .. }
            | Step::Back { seen, .. }
            | Step::Pointed { seen, .. }
            | Step::Rights { seen, .. } => Some(seen),
            Step::Gone { .. } => None,
        }
    }

    /// About how many bytes a line has of it.
    #[must_use]
    pub fn size(&self) -> usize {
        let (path, other) = self.paths();
        let paths = path.len() + other.map_or(0, str::len);
        let list = |list: &Option<Vec<u8>>| list.as_ref().map_or(0, |list| 4 * list.len());
        let lists = match self {
            Step::Rights { access, inherited, .. } => list(access) + list(inherited),
            Step::Pointed { to, .. } => to.len(),
            Step::Back { at, .. } => at.len(),
            _ => 0,
        };
        200 + paths + lists
    }
}

#[cfg(test)]
mod tests {
    use super::{Act, Item, May, Moment, Person, Plan, Rights, Seen, Step, Whom, Word, can_lead};

    const SEEN: Seen = Seen {
        dev: 1,
        ino: 2,
        folder: false,
        size: 3,
        modified: Moment(4, 5),
        changed: Moment(6, 7),
    };

    fn line(said: &impl serde::Serialize) -> String {
        serde_json::to_string(said).unwrap()
    }

    #[test]
    fn the_words_are_these() {
        let person = Person { uid: 1000, home: "/users/dana".into() };
        assert_eq!(
            line(&Plan::new(Act::PutBack, person)),
            r#"{"version":1,"do":"put-back","person":{"uid":1000,"home":"/users/dana"},"going_on":false,"check":false,"mark":0}"#
        );
        assert_eq!(
            line(&Word::Items(vec![Item::going("/a", "/b"), Item::new("/c")])),
            r#"{"items":[{"path":"/a","to":"/b"},{"path":"/c"}]}"#
        );
        assert_eq!(line(&Word::Begin), r#""begin""#);
        assert_eq!(
            line(&Word::Steps(vec![Step::Made { path: "/a".into(), seen: SEEN }])),
            r#"{"steps":[{"made":{"path":"/a","seen":{"dev":1,"ino":2,"folder":false,"size":3,"modified":[4,5],"changed":[6,7]}}}]}"#
        );
        let rights = Rights {
            may: vec![(Whom::Others, May::Read), (Whom::Person(1001), May::Change)],
            inside: true,
            ..Rights::default()
        };
        assert_eq!(
            line(&Act::Rights(rights)),
            r#"{"rights":{"may":[["others","read"],[{"person":1001},"change"]],"inside":true}}"#
        );
    }

    #[test]
    fn a_share_says_the_rights_of_each_and_of_what_is_in_the_folder() {
        let may = |may, inside| Rights {
            may: vec![(Whom::Person(1001), may)],
            inside,
            ..Rights::default()
        };
        let (shared, passed) = (may(May::Read, true), may(May::Pass, false));
        let each = [("/home/lake", &shared), ("/home", &passed)];
        let act = Act::Share(each.map(|(path, rights)| (path.into(), rights.clone())).into());
        assert_eq!(
            line(&act),
            r#"{"share":{"/home":{"may":[[{"person":1001},"pass"]]},"/home/lake":{"may":[[{"person":1001},"read"]],"inside":true}}}"#
        );
        assert_eq!(act.rights("/home"), Some(&passed));
        assert_eq!(act.rights("/home/lake"), Some(&shared));
        assert_eq!(act.rights("/home/lake/a/b"), Some(&shared));
        assert_eq!(act.rights("/home/lakes"), None);
        assert_eq!(Act::Trash.rights("/home"), None);
    }

    #[test]
    fn a_link_leads_to_what_the_kernel_can_keep() {
        assert!(can_lead("a") && can_lead("../b") && can_lead(&"a".repeat(4095)));
        assert!(!(can_lead("") || can_lead("a\0b") || can_lead(&"a".repeat(4096))));
    }

    #[test]
    fn a_file_is_the_same_whatever_its_name_and_rights() {
        let renamed = Seen { changed: Moment(9, 0), ..SEEN };
        assert!(SEEN.same_file(&renamed) && SEEN.same_content(&renamed));
        let written = Seen { size: 9, ..SEEN };
        assert!(SEEN.same_file(&written) && !SEEN.same_content(&written));
        for another in [Seen { ino: 9, ..SEEN }, Seen { folder: true, ..SEEN }] {
            assert!(!SEEN.same_file(&another) && !SEEN.same_content(&another));
        }
    }
}
