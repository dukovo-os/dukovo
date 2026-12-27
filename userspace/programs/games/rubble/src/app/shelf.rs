// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's own walls, as the pages and AI clients know them: the app's
//! model [`Shelf`] over the files of [`kept::shelf`].
//!
//! Each change of a wall is written at once by a task with the wall's own
//! key: of two that wait the later is done, and the app ends after the last.
//! A client gives a wall as the text of a file, which is read as a stranger's
//! file is, and leaves the one alone that the person has in the builder.
//!
//! [`kept::shelf`]: crate::kept::shelf

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Weak};

use dukui::prelude::*;
use dukui::text::safe_name;
use dukui::{FileError, Origin};

use super::book::{Book, BookCommand};
use super::words;
use crate::kept::shelf::{self as kept, MOST};
use crate::walls::{NAME_LETTERS, Wall, WallError, faults, read};

/// The walls.
pub(crate) struct Shelf {
    book: Shared<Book>,
    /// The app's folder; none for a preview.
    path: Option<PathBuf>,
    is_read: bool,
    walls: BTreeMap<String, Arc<Wall>>,
    /// The files in the folder that are no walls, and why.
    pub(crate) broken: Vec<(String, WallError)>,
    /// The names of the files beyond those that are read.
    beyond: Vec<String>,
    /// The walls that were put here since the folder was read last, or since
    /// that began: what is read of them may be older.
    newer: BTreeSet<String>,
    /// The walls that were taken out, which undoing may bring back.
    taken_out: BTreeSet<String>,
    /// The wall in the builder, for as long as that is there.
    built: Option<(String, Weak<()>)>,
    /// Whether the folder is another window's to write.
    is_elsewhere: bool,
}

impl Shelf {
    /// The walls in the app's folder at `path`, which are read once the app
    /// runs.
    pub(crate) fn of(path: PathBuf) -> Shelf {
        Shelf { path: Some(path), is_read: false, ..Shelf::with([]) }
    }

    /// Walls that are kept nowhere.
    pub(crate) fn with(walls: impl IntoIterator<Item = (String, Wall)>) -> Shelf {
        Shelf {
            book: Shared::of_app(),
            path: None,
            is_read: true,
            walls: walls.into_iter().map(|(id, wall)| (id, Arc::new(wall))).collect(),
            broken: Vec::new(),
            beyond: Vec::new(),
            newer: BTreeSet::new(),
            taken_out: BTreeSet::new(),
            built: None,
            is_elsewhere: false,
        }
    }

    /// The wall `id`.
    pub(crate) fn get(&self, id: &str) -> Option<&Arc<Wall>> {
        self.walls.get(id)
    }

    /// All walls by their names, each with its ID.
    pub(crate) fn sorted(&self) -> Vec<(&String, &Arc<Wall>)> {
        let mut walls: Vec<_> = self.walls.iter().collect();
        walls.sort_by_cached_key(|(id, wall)| (wall.name().to_lowercase(), (*id).clone()));
        walls
    }

    /// The file of the wall `id`; none for a preview.
    pub(crate) fn file(&self, id: &str) -> Option<FileRef> {
        let path = self.path.as_deref()?;
        self.walls.contains_key(id).then(|| FileRef::at(kept::file(path, id)))
    }

    /// Whether `file` is where one of the walls is kept.
    pub(crate) fn keeps(&self, file: &FileRef) -> bool {
        let Some(path) = self.path.as_deref() else { return false };
        let at = file.path();
        self.walls.keys().any(|id| kept::file(path, id) == at)
    }

    /// Whether the folder was read, and is this window's.
    pub(crate) fn is_here(&self) -> bool {
        self.is_read && !self.is_elsewhere && self.book.get().is_here()
    }

    /// How many walls there is room for. What else lies in the folder takes
    /// a place too, since only so many files are read.
    pub(crate) fn room(&self) -> usize {
        MOST.saturating_sub(self.walls.len() + self.broken.len() + self.beyond.len())
    }

    /// Whether there is no room for another wall.
    pub(crate) fn is_full(&self) -> bool {
        self.room() == 0
    }

    /// An ID for a new wall called `name`, and none of those that were
    /// `given` to walls which are still on their way here. It is new to the
    /// results and to undoing too: a wall that was taken out keeps its best
    /// score and its place.
    pub(crate) fn free_id(&self, name: &str, given: &[String]) -> String {
        let book = self.book.get();
        kept::id_for(name, |id| {
            self.walls.contains_key(id)
                || self.taken_out.contains(id)
                || self.broken.iter().any(|(other, _)| other == id)
                || self.beyond.iter().chain(given).any(|other| other == id)
                || book.results.wall(id).is_some()
        })
    }

    /// Whether the person has the wall `id` in the builder.
    fn is_built(&self, id: &str) -> bool {
        self.built.as_ref().is_some_and(|(built, by)| built == id && by.strong_count() > 0)
    }

    /// Puts `wall` in the place of `id` and has it written.
    fn put(&mut self, id: String, wall: Option<Arc<Wall>>, cx: &mut ModelCx<Shelf>) {
        if let Some(wall) = &wall {
            self.walls.insert(id.clone(), Arc::clone(wall));
        } else {
            self.walls.remove(&id);
            self.taken_out.insert(id.clone());
        }
        self.newer.insert(id.clone());
        let Some(path) = self.path.clone() else { return };
        let key = id.clone();
        let work = move || match wall {
            Some(wall) => kept::write(&path, &id, &wall),
            None => kept::remove(&path, &id),
        };
        cx.spawn_blocking(work, ShelfCommand::Written).latest(key);
    }

    fn read_all(&self, cx: &mut ModelCx<Shelf>) {
        if let Some(path) = self.path.clone() {
            cx.spawn_blocking(move || kept::read(&path), ShelfCommand::WereRead).latest("read");
        }
    }

    /// The wall that a client's `text` is, or a refusal with the line.
    fn from_client(text: &str, cx: &mut ModelCx<Shelf>) -> Option<Arc<Wall>> {
        match read(text.as_bytes()) {
            Ok(wall) => Some(Arc::new(wall)),
            Err(why) => {
                cx.fail(words::wrong(why));
                None
            }
        }
    }
}

/// What changes the walls.
#[derive(Commands)]
#[commands(model = Shelf, prefix = "walls", uses(BookCommand))]
pub(crate) enum ShelfCommand {
    /// The book changed: the games may be in another window now, or here
    /// again.
    #[command(internal)]
    BookChanged,
    /// The person has this wall in the builder, for as long as `by` is there.
    #[command(internal)]
    Built {
        /// The name of its file.
        id: String,
        /// What goes with the builder.
        by: Carried<Weak<()>>,
    },
    /// The folder was read.
    #[command(internal)]
    WereRead(Carried<kept::Shelf>),
    /// A file was written, or could not be and why.
    #[command(internal)]
    Written(Result<(), FileError>),
    /// Puts a wall in the place of this ID, or takes it away.
    #[command(internal)]
    Put {
        /// The name of its file.
        id: String,
        /// The wall.
        wall: Option<Arc<Wall>>,
    },
    /// Makes a wall from the text of a `.rubble` file: "rubble 1", "name: "
    /// and the name, "place: " and Quarry, Old Town, Glassworks or Summit,
    /// an empty line, and up to 14 rows of 16 letters from the top down: c
    /// for clay, s sandstone, t stone, m mossy stone, g glass, i iron and a
    /// dot for no brick. A line that is wrong comes back by its number. The
    /// query `wall` says what else keeps it from being played.
    MakeWall {
        /// The text.
        text: String,
    },
    /// Gives a wall another text, as `make-wall` takes it.
    ChangeWall {
        /// The wall's ID, as the query `walls` gives it.
        wall: String,
        /// The text.
        text: String,
    },
    /// Takes a wall out. Undo brings it back.
    #[command(destructive, always_ask)]
    RemoveWall(String),
    /// Puts a wall back that was taken out or changed.
    #[command(internal)]
    PutBack {
        /// The name of its file.
        id: String,
        /// The wall as it was.
        wall: Option<Arc<Wall>>,
    },
}

impl Model for Shelf {
    type Command = ShelfCommand;

    fn declare(d: &mut Declare<Shelf>) {
        d.queries();
    }

    fn start(&self, cx: &mut ModelCx<Shelf>) {
        self.read_all(cx);
    }

    fn ready(&self) -> bool {
        self.is_read
    }

    fn subscriptions(&self) -> Subscriptions<ShelfCommand> {
        subscriptions![changes(&self.book, ShelfCommand::BookChanged)]
    }

    fn command_state(&self, command: &ShelfCommand) -> CommandState {
        let (can, reason) = match command {
            ShelfCommand::MakeWall { .. }
            | ShelfCommand::ChangeWall { .. }
            | ShelfCommand::RemoveWall(_)
            | ShelfCommand::PutBack { .. }
                if self.is_elsewhere =>
            {
                (false, t!("elsewhere"))
            }
            ShelfCommand::MakeWall { .. } => (!self.is_full(), t!("shelf-full", most = MOST)),
            ShelfCommand::ChangeWall { wall, .. } | ShelfCommand::RemoveWall(wall)
                if self.walls.contains_key(wall) =>
            {
                (!self.is_built(wall), t!("is-built"))
            }
            ShelfCommand::ChangeWall { .. } | ShelfCommand::RemoveWall(_) => {
                (false, t!("no-such-wall"))
            }
            _ => return CommandState::available(),
        };
        if can { CommandState::available() } else { CommandState::unavailable(reason) }
    }

    fn run(&mut self, command: ShelfCommand, cx: &mut ModelCx<Shelf>) {
        match command {
            ShelfCommand::BookChanged => {
                let elsewhere = self.book.get().is_elsewhere().is_some();
                if std::mem::replace(&mut self.is_elsewhere, elsewhere) && !elsewhere {
                    // The other window may have built meanwhile. Whatever this
                    // one wrote was written before it gave the games away.
                    self.is_read = false;
                    self.newer.clear();
                    self.read_all(cx);
                }
            }
            ShelfCommand::Built { id, by } => {
                self.built = Some((id, by.into_inner()));
            }
            ShelfCommand::WereRead(shelf) => {
                let shelf = shelf.into_inner();
                self.walls.retain(|id, _| self.newer.contains(id));
                let read = shelf.walls.into_iter().filter(|(id, _)| !self.newer.contains(id));
                self.walls.extend(read.map(|(id, wall)| (id, Arc::new(wall))));
                (self.broken, self.beyond) = (shelf.broken, shelf.beyond);
                self.is_read = true;
            }
            ShelfCommand::Written(Ok(())) => {}
            ShelfCommand::Written(Err(why)) => {
                cx.send(&self.book, BookCommand::NotKept(why));
            }
            ShelfCommand::Put { id, wall } => self.put(id, wall, cx),
            ShelfCommand::MakeWall { text } => {
                let Some(wall) = Shelf::from_client(&text, cx) else { return };
                let id = self.free_id(wall.name(), &[]);
                let maker = match cx.origin() {
                    Origin::Client(name) => safe_name(name.name(), NAME_LETTERS),
                    _ => None,
                };
                cx.send(&self.book, BookCommand::MadeBy { id: id.clone(), maker });
                cx.undo(ShelfCommand::PutBack { id: id.clone(), wall: None });
                self.put(id, Some(wall), cx);
            }
            ShelfCommand::ChangeWall { wall: id, text } => {
                let Some(wall) = Shelf::from_client(&text, cx) else { return };
                let before = self.walls.get(&id).cloned();
                cx.undo(ShelfCommand::PutBack { id: id.clone(), wall: before });
                self.put(id, Some(wall), cx);
            }
            ShelfCommand::RemoveWall(id) => {
                let before = self.walls.get(&id).cloned();
                cx.undo(ShelfCommand::PutBack { id: id.clone(), wall: before });
                self.put(id, None, cx);
            }
            ShelfCommand::PutBack { id, wall } => {
                let before = self.walls.get(&id).cloned();
                cx.undo(ShelfCommand::PutBack { id: id.clone(), wall: before });
                self.put(id, wall, cx);
            }
        }
    }
}

/// A wall in the list of all, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct WallRow {
    /// The ID that names it.
    pub(crate) wall: String,
    /// Its name.
    pub(crate) name: String,
    /// Whether it can be played: nothing is wrong with it.
    pub(crate) playable: bool,
}

/// One wall, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct WallText {
    /// The text of its file.
    pub(crate) text: String,
    /// What keeps it from being played, each with the lines of its bricks.
    pub(crate) faults: Vec<String>,
}

#[queries]
impl Shelf {
    /// The person's own walls.
    fn walls(&self) -> Vec<WallRow> {
        let row = |(id, wall): (&String, &Arc<Wall>)| WallRow {
            wall: id.clone(),
            name: wall.name().to_owned(),
            playable: faults(wall).is_empty(),
        };
        self.sorted().into_iter().map(row).collect()
    }

    /// The wall of this ID as the text of its file, and what is wrong with
    /// it.
    fn wall(&self, wall: String) -> Option<WallText> {
        let wall = self.get(&wall)?;
        let said = |fault| words::said(&words::fault_by_line(fault));
        let faults = faults(wall).iter().map(said).collect();
        Some(WallText { text: wall.text(), faults })
    }
}
