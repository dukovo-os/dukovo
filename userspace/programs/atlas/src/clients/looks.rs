// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Atlas tells AI clients of files.
//!
//! Each answer is of what the disk has as it is asked, and gives a number
//! with each file ([`FileId`]). The name of a file may come from anybody: it
//! is [`Quoted`], as is all else that Atlas has no words of its own for.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dukui::DateTime;
use dukui::prelude::*;
use file_kit::kinds::Kind;
use file_kit::list::{self, Item, What, in_full, local_time};
use file_kit::names::instant;
use file_kit::places::Places;
use file_kit::reach::{Beyond, Reach};
use file_kit::search::Finder;
use file_kit::work::words;
use file_types::marks;
use file_work::ask::Trashed;
use file_work::places::EVERYONE;
use file_work::plan::{Moment, Seen};
use file_work::{join, split};
use sysapi::fs::Link;

use super::numbers::{FileId, Known, Numbers, Thrown};

/// How many rows an answer has at the most.
pub const ROWS: usize = 200;
/// How many files a search finds at the most.
const FOUND: u32 = 100;
/// The folders of the home that have words of their own, by their words in
/// the settings of files.
const PLACES: [&str; 9] = [
    "home",
    "documents",
    "downloads",
    "desktop",
    "development",
    "music",
    "pictures",
    "videos",
    "applications",
];
/// How long docd has to say what is in the Trash.
pub const PATIENCE: Duration = Duration::from_secs(8);

/// A place that every person has.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientPlace {
    /// Its number.
    pub folder: FileId,
    /// What Atlas calls it.
    pub name: String,
}

/// The places there are.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientPlaces {
    /// The home and the folders in it that every home has, and the folder for
    /// everyone.
    pub places: Vec<ClientPlace>,
    /// How many drives there are.
    pub drives: u32,
}

/// A drive.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientDrive {
    /// The number of the folder with what is on it; none for the main disk
    /// and for one that is not open.
    pub folder: Option<FileId>,
    /// What it is called.
    pub name: Quoted,
    /// What it is, such as "USB drive".
    pub kind: String,
    /// How many bytes it holds, once that is known.
    pub size: Option<u64>,
    /// How many of them are free.
    pub free: Option<u64>,
}

/// A file or a folder.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientFile {
    /// Its number, by which the other actions know it.
    pub file: FileId,
    /// Its name.
    pub name: Quoted,
    /// What it is, such as "Folder" or "PDF document".
    pub kind: String,
    /// Its size in bytes; none for a folder.
    pub size: Option<u64>,
    /// When its content was changed last.
    pub changed: Option<DateTime>,
}

/// Rows of a folder.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientFolder {
    /// The files and folders in it, folders first, in the order of their
    /// names.
    pub files: Vec<ClientFile>,
    /// How many there are in all.
    pub of: u32,
    /// What to give as `from` for the ones after these; none at the end.
    pub next: Option<u32>,
}

/// All that is known of a file.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientDetails {
    /// Its name.
    pub name: Quoted,
    /// The path of the folder it is in.
    pub folder: Quoted,
    /// What it is.
    pub kind: String,
    /// Its size in bytes; none for a folder.
    pub size: Option<u64>,
    /// When its content was changed last.
    pub changed: Option<DateTime>,
    /// When it was made, if the drive says so.
    pub made: Option<DateTime>,
    /// Whose it is.
    pub owner: Quoted,
    /// Whether the person may open it.
    pub may_open: bool,
    /// Whether they may change it.
    pub may_change: bool,
    /// The site that it was downloaded from.
    pub came_from: Option<Quoted>,
    /// The path that it leads to, if it is a link and an AI client reaches
    /// that place.
    pub leads_to: Option<Quoted>,
}

/// A file that was found.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientMatch {
    /// Its number.
    pub file: FileId,
    /// Its name.
    pub name: Quoted,
    /// The path of the folder it is in.
    pub folder: Quoted,
    /// What it is.
    pub kind: String,
    /// Its size in bytes; none for a folder.
    pub size: Option<u64>,
    /// When its content was changed last.
    pub changed: Option<DateTime>,
    /// The line of it with the words, where they are inside it.
    pub line: Option<Quoted>,
}

/// What a search found.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientMatches {
    /// The files, the best first, 100 at the most.
    pub files: Vec<ClientMatch>,
    /// Whether all was looked at: there was the time, and what is in the files
    /// is known.
    pub whole: bool,
}

/// Something in the Trash.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientTrashed {
    /// Its number, by which it can be put back.
    pub file: FileId,
    /// The name it had.
    pub name: Quoted,
    /// The path of the folder it was in.
    pub from: Quoted,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// Its size in bytes; none for a folder.
    pub size: Option<u64>,
    /// When it was put there.
    pub thrown: Option<DateTime>,
}

/// What is in the Trash.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientTrash {
    /// The files and folders, the last one that was put there first, 200 at
    /// the most.
    pub files: Vec<ClientTrashed>,
    /// How many there are in all.
    pub of: u32,
}

/// What the answers are made with, on a thread that may wait.
#[derive(Clone)]
pub struct Desk {
    /// What clients reach.
    pub reach: Reach,
    /// The numbers of files.
    pub numbers: Arc<Mutex<Numbers>>,
}

/// A drive as Atlas's windows know it, before it is looked at.
pub struct Plugged {
    /// Where it is attached, if it is open.
    pub path: Option<String>,
    /// The rest.
    pub drive: ClientDrive,
}

/// How many there are, as an answer says it.
pub fn count(of: usize) -> u32 {
    u32::try_from(of).unwrap_or(u32::MAX)
}

fn quoted(text: &str) -> Quoted {
    Quoted::new(text)
}

fn when(moment: Moment) -> DateTime {
    instant(moment)
}

/// Why a client does not reach a file, in words for the client.
pub fn beyond(why: &Beyond) -> Text {
    match why {
        Beyond::Hidden => t!("atlas-client-hidden"),
        Beyond::Far => t!("atlas-client-far"),
        Beyond::Outside => t!("atlas-client-outside"),
        Beyond::Elsewhere => t!("atlas-client-elsewhere"),
        Beyond::Fails(error) if error.kind() == io::ErrorKind::NotADirectory => {
            t!("atlas-client-no-folder")
        }
        Beyond::Fails(error) => words::error(error),
    }
}

/// What `item` is, in words that are Atlas's own: an ending that nobody
/// knows is part of its name.
fn kind(item: &Item) -> String {
    let kind = if let Kind::Ending(_) = item.kind { Kind::File } else { item.kind };
    kind.words().in_english()
}

fn size(item: &Item) -> Option<u64> {
    if item.is_folder() { None } else { item.size() }
}

fn changed(item: &Item) -> Option<DateTime> {
    item.facts.as_ref().map(|facts| when(facts.modified))
}

/// What tells `item` from another file.
pub fn seen(item: &Item) -> Option<Seen> {
    item.facts.as_ref()?.seen
}

/// The file at `path`, which is `item`, as its number has it.
pub fn known(path: String, item: Option<&Item>) -> Known {
    let made = item.and_then(|item| item.facts.as_ref()?.made);
    Known { made, ..Known::at(path, item.and_then(seen)) }
}

impl Desk {
    /// The numbers, for as long as one answer takes them.
    pub fn numbers(&self) -> MutexGuard<'_, Numbers> {
        self.numbers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number of `item`, which is at `path`.
    pub fn give(&self, path: String, item: &Item) -> FileId {
        self.numbers().give(known(path, Some(item)))
    }

    /// The file with the number `id` as it is now.
    ///
    /// # Errors
    ///
    /// Why it cannot be used.
    pub fn find(&self, id: FileId) -> Result<(String, Item), Text> {
        let was = self.known(id)?;
        let path = self.reach.file(&was.path).map_err(|why| beyond(&why))?;
        // Else a folder on the way became a link to another.
        let item = (path == was.path).then(|| in_full(&path)).flatten();
        match item.filter(|item| was.is(&known(path.clone(), Some(item)))) {
            Some(item) => Ok((path, item)),
            None => Err(t!("atlas-client-changed")),
        }
    }

    /// What the number `id` stands for, which is not in the Trash.
    fn known(&self, id: FileId) -> Result<Known, Text> {
        let known = self.numbers().find(id).ok_or_else(|| t!("atlas-client-no-number"))?;
        if known.thrown.is_some() {
            return Err(t!("atlas-client-in-trash"));
        }
        Ok(known)
    }

    /// The same for a file that something is done with: no link, since a
    /// card names the link and not what would be used.
    ///
    /// # Errors
    ///
    /// Why it cannot be used.
    pub fn itself(&self, id: FileId) -> Result<(String, Item), Text> {
        let (path, item) = self.find(id)?;
        if item.what == What::Link {
            return Err(t!("atlas-client-link"));
        }
        Ok((path, item))
    }

    /// The path of the folder with the number `id`, or that a link with it
    /// leads to: for a look at what is in it.
    ///
    /// # Errors
    ///
    /// Why it cannot be used.
    pub fn folder(&self, id: FileId) -> Result<String, Text> {
        let (path, _) = self.find(id)?;
        self.reach.folder(&path).map_err(|why| beyond(&why))
    }

    /// The places of the person that `places` knows, and how many `drives`
    /// there are.
    pub fn places(&self, places: &Places, drives: u32) -> ClientPlaces {
        let of_home = PLACES.iter().filter_map(|word| places.of_word(word));
        let there = of_home.chain([EVERYONE.to_owned()]).filter_map(|path| {
            let folder = self.reach.folder(&path).ok()?;
            let folder = self.give(folder.clone(), &in_full(&folder)?);
            Some(ClientPlace { folder, name: places.words_in_list(&path).in_english() })
        });
        ClientPlaces { places: there.collect(), drives }
    }

    /// The drives, each with a number for what is on it.
    pub fn drives(&self, plugged: Vec<Plugged>) -> Vec<ClientDrive> {
        let numbered = plugged.into_iter().map(|Plugged { path, drive }| {
            let folder = path.and_then(|path| {
                let folder = self.reach.folder(&path).ok()?;
                Some(self.give(folder.clone(), &in_full(&folder)?))
            });
            ClientDrive { folder, ..drive }
        });
        numbered.collect()
    }

    /// The file that the person means with `said`.
    ///
    /// # Errors
    ///
    /// Why a client does not reach it.
    pub fn at(&self, said: &str) -> Result<ClientFile, Text> {
        let path = self.reach.file(&self.reach.meant(said)).map_err(|why| beyond(&why))?;
        let item = in_full(&path).ok_or_else(|| t!("atlas-client-changed"))?;
        Ok(self.row(path, &item))
    }

    fn row(&self, path: String, item: &Item) -> ClientFile {
        ClientFile {
            file: self.give(path, item),
            name: quoted(&item.name),
            kind: kind(item),
            size: size(item),
            changed: changed(item),
        }
    }

    /// The rows of the folder `id` from the one with the number `from` on.
    ///
    /// # Errors
    ///
    /// Why it cannot be read.
    pub fn list(&self, id: FileId, from: u32) -> Result<ClientFolder, Text> {
        let folder = self.folder(id)?;
        let first = usize::try_from(from).unwrap_or(usize::MAX);
        let page = list::page(&folder, first, ROWS).map_err(|error| words::error(&error))?;
        let files = page.rows.iter().map(|item| self.row(item.path(&folder), item)).collect();
        let next = first.saturating_add(ROWS);
        Ok(ClientFolder { files, of: count(page.of), next: (next < page.of).then(|| count(next)) })
    }

    /// All that is known of the file `id`.
    ///
    /// # Errors
    ///
    /// Why it cannot be used.
    pub fn details(&self, id: FileId) -> Result<ClientDetails, Text> {
        let (path, item) = self.find(id)?;
        let folder = split(&path).map_or("/", |(folder, _)| folder);
        let facts = item.facts.as_ref();
        let leads = facts.and_then(|facts| facts.leads.as_ref()).map(|leads| &*leads.to);
        let leads = leads.map(|to| if to.starts_with('/') { to.into() } else { join(folder, to) });
        // What is anywhere else is not told, nor that there is something.
        let leads = leads.and_then(|to| self.reach.file(&to).ok());
        let may = item.access().unwrap_or_default().may;
        let mark = |name| sysapi::fs::xattr(path.as_ref(), name, Link::Itself).ok();
        let (url, zone) = (mark(marks::URL), mark(marks::ZONE));
        let origin = marks::Origin::of_values(url.as_deref(), zone.as_deref());
        Ok(ClientDetails {
            name: quoted(&item.name),
            folder: quoted(folder),
            kind: kind(&item),
            size: size(&item),
            changed: changed(&item),
            made: facts.and_then(|facts| facts.made).map(when),
            owner: quoted(facts.map_or("", |facts| &facts.owner_name)),
            may_open: may.open,
            may_change: may.change,
            came_from: origin.and_then(|origin| origin.host).as_deref().map(quoted),
            leads_to: leads.as_deref().map(quoted),
        })
    }

    /// The files in the folder `id`, or in the home, that `words` find.
    ///
    /// # Errors
    ///
    /// Why there is no answer.
    pub fn search(
        &self,
        finder: &Finder,
        looks_for: &str,
        id: Option<FileId>,
        home: &str,
    ) -> Result<ClientMatches, Text> {
        let folder = match id {
            Some(id) => self.folder(id)?,
            None => self.reach.folder(home).map_err(|why| beyond(&why))?,
        };
        let found = finder.first_in(&folder, looks_for, FOUND);
        let found = found.map_err(|_| t!("atlas-client-no-search"))?;
        let files = found.rows.iter().filter_map(|item| {
            // The index may have what a folder began to hide just now.
            let path = self.reach.file(&item.key).ok()?;
            let now = in_full(&path)?;
            let line = item.found.as_ref().and_then(|found| found.line.as_ref());
            Some(ClientMatch {
                name: quoted(&item.name),
                folder: quoted(split(&path)?.0),
                kind: kind(item),
                size: size(item),
                changed: changed(item),
                line: line.map(|line| quoted(&line.text)),
                file: self.give(path, &now),
            })
        });
        Ok(ClientMatches { files: files.collect(), whole: found.whole })
    }

    /// What is in the Trash, of all that docd says is there: what a client
    /// could have reached before.
    pub fn trash(&self, mut all: Vec<Trashed>) -> ClientTrash {
        let is_told = |trashed: &Trashed| {
            trashed.from.as_deref().is_some_and(|from| self.reach.reached_before(from))
        };
        all.retain(is_told);
        all.sort_by(|a, b| b.when.cmp(&a.when));
        let of = count(all.len());
        let files = all.into_iter().take(ROWS).map(|trashed| {
            let from = trashed.from.unwrap_or_default();
            let folder = split(&from).map_or("/", |(folder, _)| folder);
            let folder = quoted(folder);
            let item = in_full(&trashed.at);
            let known = Known { thrown: Some(Thrown { from }), ..known(trashed.at, item.as_ref()) };
            ClientTrashed {
                name: quoted(known.name()),
                from: folder,
                is_folder: trashed.folder,
                size: (!trashed.folder).then_some(trashed.size),
                thrown: trashed.when.as_deref().and_then(local_time).map(when),
                file: self.numbers().give(known),
            }
        });
        ClientTrash { files: files.collect(), of }
    }
}
