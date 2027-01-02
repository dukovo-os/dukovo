// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One thing in a folder, and what is known of it.
//!
//! The folder itself gives the names and what each is; that is there at
//! once, for 100,000 files too. The size and the date take a call for each
//! file and come after, as [`Facts`]; what the person may do with it takes
//! a few more, and is asked only of what is on the screen, as [`Access`].

use std::sync::Arc;

use file_work::plan::{Item as Planned, Moment, Seen};
use finding::lines::Line;
use finding::order::Why;

use crate::kinds::{self, Kind};
use crate::names::Name;

/// What a folder says that a name in it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A link to a file or a folder: [`Facts::leads`] says to which.
    Link,
    /// A socket, a pipe or a device, which holds nothing that could be
    /// copied.
    Special,
}

/// What the person may do with a file or a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct May {
    /// Whether they may open it, or look into a folder.
    pub open: bool,
    /// Whether they may change what is in it.
    pub change: bool,
}

/// What takes more calls to find out, and is there for rows that have been on
/// the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// What the person may do with it.
    pub may: May,
    /// Whether an access list lets others at it whom its rights do not
    /// name. One who may only come through a folder is not one of them.
    pub shared: bool,
    /// Whether it came from elsewhere and is a program or a script, about
    /// which somebody is asked before it first runs (ADR 1228).
    pub downloaded: bool,
}

/// What is where a link leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum There {
    /// This.
    Is(What),
    /// Nothing.
    Nothing,
    /// It was not asked, so as not to wait for it, since it is on another
    /// computer; or the person may not look there.
    NotAsked,
}

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leads {
    /// The path the link holds, as it was written.
    pub to: String,
    /// What is there.
    pub there: There,
}

/// What is known of a file once it was asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    /// The size of a file, and 0 of anything else. What a folder holds is
    /// [`Item::inside`].
    pub size: u64,
    /// What it takes on the drive.
    pub on_drive: u64,
    /// When its content was changed last.
    pub modified: Moment,
    /// When it was made, once the row was on the screen or the list is
    /// sorted by it. Some drives keep no such time.
    pub made: Option<Moment>,
    /// The type and the rights, as stat(2) gives them.
    pub mode: u32,
    /// The numbers of its owner and its group.
    pub owner: (u32, u32),
    /// What its owner is called, or the number of one who has no account
    /// here.
    pub owner_name: Arc<str>,
    /// Where a link leads.
    pub leads: Option<Leads>,
    /// What tells it from another file with its name, for work on it to
    /// find the one that was meant. None in a folder that an administrator
    /// let the person look at.
    pub seen: Option<Seen>,
    /// What the person may do with it, once the row was on the screen.
    pub access: Option<Access>,
}

/// What a folder holds, with everything beneath it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inside {
    /// The bytes of its files.
    pub bytes: u64,
    /// How many files.
    pub files: u64,
    /// How many folders.
    pub folders: u64,
    /// How many folders could not be looked into.
    pub closed: u64,
    /// Whether that is all, or what was counted so far.
    pub whole: bool,
}

/// What the Trash knows of something in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InTrash {
    /// Its path before, if the Trash says so.
    pub from: Option<String>,
    /// When it was put there.
    pub deleted: Option<Moment>,
    /// When it goes for good, if it does by itself.
    pub goes: Option<Moment>,
    /// The folder where its drive is attached, if it is not on the disk the
    /// home is on.
    pub drive: Option<String>,
    /// The size docd gave for it, of a file.
    pub size: u64,
}

/// Where a search found something, in the order in which that is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FoundIn {
    /// By its name, in the very folder that is looked in.
    Here,
    /// By its name, in a folder below that.
    Below,
    /// By its name, where no folder is nearer than another.
    Names,
    /// By what is inside it.
    Inside,
    /// By a name that has one other letter, where nothing else fits.
    Near,
}

/// Why something is among what a search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Where it was found.
    pub at: FoundIn,
    /// Its place among the others that were found there.
    pub(crate) rank: finding::order::Rank,
    /// The line of the file with the words, once the row was on the screen.
    pub line: Option<Line>,
}

impl Found {
    /// Whether its name, or a word in it, begins with what was looked for.
    #[must_use]
    pub fn begins(&self) -> bool {
        self.rank.why() <= Why::Word
    }
}

/// One row of a folder. It is shared, never changed: a change to the file
/// makes a new one.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// What the row is known by, in the list, the selection and commands:
    /// its name, or its path where the list gathers files of many folders:
    /// in the Trash, in a search, among the recent files and among the
    /// folders of others.
    pub key: Name,
    /// Its name. [`format::file_name`](crate::format::file_name) makes it safe to
    /// show.
    pub name: Name,
    /// What it is.
    pub what: What,
    /// Its kind, as far as its name and [`Facts::mode`] tell.
    pub kind: Kind,
    /// Whether it is hidden: its name begins with a dot, or the folder's
    /// `.hidden` file lists it.
    pub hidden: bool,
    /// The rest, once it was asked for. In a box, since most rows of a
    /// folder of 100,000 files are never on the screen and have none.
    pub facts: Option<Box<Facts>>,
    /// What a folder holds, once somebody began to count.
    pub inside: Option<Box<Inside>>,
    /// What the Trash knows of it, in the Trash.
    pub trashed: Option<Arc<InTrash>>,
    /// Why a search found it, among what it found.
    pub found: Option<Arc<Found>>,
    /// When it was opened or saved last, among the recent files. In a box,
    /// so that a row has the size that `tests` holds it to.
    pub opened: Option<Box<Moment>>,
    /// The place of the name in the person's language.
    pub(crate) sort_key: Arc<[u8]>,
}

impl Item {
    /// Whether it is a folder or a link to one: what opens in the window.
    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.what == What::Folder || self.there() == Some(There::Is(What::Folder))
    }

    /// What is where a link leads.
    #[must_use]
    pub fn there(&self) -> Option<There> {
        Some(self.facts.as_ref()?.leads.as_ref()?.there)
    }

    /// Whether it is a program or a script that may be run, so that a press
    /// runs it. A picture on a stick has the right to be run too, and is
    /// none.
    #[must_use]
    pub fn runs(&self) -> bool {
        let may = self.facts.as_ref().is_some_and(|facts| facts.mode & kinds::RUNS != 0);
        self.what == What::File && may && self.kind.is_run()
    }

    /// Whether it is an app's package, whose press shows what would be
    /// installed.
    #[must_use]
    pub fn installs(&self) -> bool {
        self.what == What::File && self.kind.is_package()
    }

    /// Whether it is a row among files of many folders, each at the path
    /// that is its key. No name has a slash.
    #[must_use]
    pub fn is_gathered(&self) -> bool {
        self.trashed.is_none() && self.key.starts_with('/')
    }

    /// The number of the file on its drive, once its facts are known.
    #[must_use]
    pub fn inode(&self) -> Option<u64> {
        Some(self.facts.as_ref()?.seen?.ino)
    }

    /// Its path in `folder`.
    #[must_use]
    pub fn path(&self, folder: &str) -> String {
        if self.trashed.is_some() || self.is_gathered() {
            return self.key.to_string();
        }
        file_work::join(folder, &self.name)
    }

    /// The item of a plan for it, a row of `folder`, with where it goes for
    /// work that makes something.
    #[must_use]
    pub fn planned(&self, folder: &str, to: Option<String>) -> Planned {
        let seen = self.facts.as_ref().and_then(|facts| facts.seen);
        Planned { to, seen, ..Planned::new(self.path(folder)) }
    }

    /// The size a row says: that of a file, or what a folder holds once it
    /// was counted.
    #[must_use]
    pub fn size(&self) -> Option<u64> {
        match self.what {
            What::Folder => {
                self.inside.as_ref().filter(|inside| inside.whole).map(|inside| inside.bytes)
            }
            // docd knows the size of one in the Trash that cannot be looked
            // at from here.
            What::File => match (&self.facts, &self.trashed) {
                (Some(facts), _) => Some(facts.size),
                (None, trashed) => trashed.as_ref().map(|trashed| trashed.size),
            },
            What::Link | What::Special => None,
        }
    }

    /// What the person may do with it, once that is known.
    #[must_use]
    pub fn access(&self) -> Option<Access> {
        self.facts.as_ref()?.access
    }

    /// The same with `facts`, and the kind that goes with them.
    pub(crate) fn with_facts(&self, facts: Facts) -> Item {
        let kind = kinds::of(&self.name, self.what, Some(&facts));
        Item { kind, facts: Some(Box::new(facts)), ..self.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The C library's blocks are of 128, 256 and so on. A row shares a
    /// block with the two counts of its `Arc`, and a folder of 100,000
    /// files would take 12 MiB more with rows of one word more.
    #[test]
    fn a_row_fits_into_a_block_of_128_bytes() {
        assert!(size_of::<Item>() + 2 * size_of::<usize>() <= 128);
    }
}
