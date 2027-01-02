// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's stored models between the runtime and their files (section
//! 21.1 of the design). `stored/store.rs` says when a file is read and
//! written; here a model is made of its file, and takes what another program
//! wrote there while the app runs.
//!
//! When a setting changes by itself, look in the app's log for a file that
//! "is read again".

use std::any::TypeId;
use std::collections::VecDeque;
use std::sync::Arc;

use toml::{Table, Value};

use super::Runtime;
use crate::chain::{Chain, SavedMark};
use crate::ids::ModelId;
use crate::inspector::record::SystemValue;
use crate::key::KeyName;
use crate::model::{Model, Shared};
use crate::stored::disk::{Disk, Loaded, News, merged};
use crate::stored::encode::Tree;
use crate::stored::store::{FileId, Notice, Store};
use crate::stored::{StoredFile, decode};
use crate::{Attributes, Origin, context, log};

/// A model that is kept in a file.
pub(super) struct StoredModel {
    pub(super) file: FileId,
    /// The file's name, without `.toml`.
    name: &'static str,
    /// Has the model hold something else, and returns that as the file would
    /// have it; none when the model holds it already, or cannot.
    take: Box<dyn Fn(Instead) -> Option<Table>>,
}

/// What a stored model is to hold instead of its value.
pub(super) enum Instead {
    /// What another program made of the value that both were `before`,
    /// with what was changed here since.
    Elsewhere { before: Table, theirs: Table },
    /// This, as a recording says.
    Recorded(Table),
}

/// The tree of a stored `value`. A type whose value cannot be encoded says so
/// at its first write.
fn tree_of<M: StoredFile>(value: &M) -> Tree {
    Tree::of(value).unwrap_or(Tree::List(Vec::new()))
}

/// `value` with each setting that is outside its range at its default.
fn within<M: Model>(mut value: M) -> M {
    let _ = value.__hold_to_ranges();
    value
}

/// The tree of a `value` that a file holds, as the app takes it: an older
/// version may have written a setting that is outside its range now, or
/// another program. It counts for what the file held, so that it is no change
/// of the app's.
fn tree_within<M: Model + StoredFile>(value: &M) -> Tree {
    let mut value = value.clone();
    for key in value.__hold_to_ranges() {
        log::info(format_args!("{}.toml: {key} is outside its range, and is its default", M::NAME));
    }
    tree_of(&value)
}

/// Has `model` hold what `instead` says, as [`StoredModel::take`].
fn take<M: Model + StoredFile>(model: &Shared<M>, instead: Instead) -> Option<Table> {
    let ours = tree_of(&model.copy()).into_table()?;
    let (whole, theirs) = match instead {
        Instead::Elsewhere { before, theirs } => {
            (merged(&before, ours.clone(), theirs.clone()), Some(theirs))
        }
        Instead::Recorded(table) => (table, None),
    };
    let read = |table: &Table| decode::read::<M>(Value::Table(table.clone()));
    let (table, value) = match (read(&whole), theirs) {
        (Ok(value), _) => (whole, value),
        // Two changes that are right by themselves need not be together.
        (Err(why), Some(theirs)) => {
            log::info(format_args!("{}.toml is taken as another program wrote it: {why}", M::NAME));
            let value = read(&theirs).ok()?;
            (theirs, value)
        }
        (Err(why), None) => {
            log::info(format_args!("{}.toml is not as the recording says: {why}", M::NAME));
            return None;
        }
    };
    if table == ours {
        return None;
    }
    model.set(value);
    Some(table)
}

impl Runtime {
    /// Reads the app's one model of the type `M` from its file, or makes it
    /// from its default, and keeps the file as the model changes.
    pub(crate) fn add_stored_model<M: Model + StoredFile>(&mut self) {
        self.note_stored::<M>();
        let disk = Arc::new(Disk::of::<M>(self.store.folder()));
        let mut loaded = self.store.load(M::NAME, &disk, tree_within::<M>);
        let model = self.add_app_model(loaded.value.take().map_or_default(within));
        let id = model.id();
        let taking = model.clone();
        let file = self.store.keep(
            disk,
            TypeId::of::<M>(),
            move || {
                let copy = model.copy();
                Box::new(move || Tree::that_reads_back(&copy))
            },
            |disk| disk.look(tree_within::<M>),
        );
        let take = Box::new(move |instead| take(&taking, instead));
        self.stored_models.insert(id, StoredModel { file, name: M::NAME, take });
        self.show_stored_statuses();
        self.came_from_file(id, loaded);
    }

    /// Has the stored model `id` carry what its file said beside its value:
    /// the marks, and one of another program that wrote it. The person is
    /// told of a file that was set aside.
    fn came_from_file<T>(&mut self, id: ModelId, loaded: Loaded<T>) {
        let Some(&StoredModel { file, name, .. }) = self.stored_models.get(&id) else { return };
        if let Some(name) = loaded.set_aside {
            self.store.tell(Notice::SetAside { name, yesterday: loaded.yesterday });
        }
        let foreign = loaded.foreign.then(|| SavedMark::of_another_program(name, Some(self.now)));
        let Some(entry) = self.models.get_mut(&id) else { return };
        let numbered = loaded.marks.iter().all(SavedMark::has_number);
        for mark in loaded.marks.into_iter().chain(foreign) {
            let (key, mark) = mark.into_mark();
            match key {
                Some(key) => entry.marks.mark_key(KeyName::of_any_type(key), mark),
                None => entry.marks.mark_whole(mark),
            }
        }
        self.marked.insert(id);
        self.asking.marks_changed();
        if !numbered {
            // The file keeps the numbers they were just given.
            self.store.changed(file);
        }
    }

    /// Another program wrote the file `file` of a stored model, as `news`
    /// says: the model takes what that one changed, and keeps what was
    /// changed here since, which the next write puts in the file.
    pub(super) fn stored_elsewhere(&mut self, file: FileId, news: News) {
        let News { before, mut loaded, by_person } = news;
        self.store.write_after(file);
        let mut models = self.stored_models.iter();
        let Some((&id, _)) = models.find(|(_, stored)| stored.file == file) else { return };
        // A file that was damaged is gone, and one that is left alone gives
        // nothing: the model stays as it is.
        if let Some(theirs) = loaded.value.take()
            && let Some(table) =
                self.take_stored(id, Instead::Elsewhere { before, theirs }, by_person)
        {
            self.note_stored_elsewhere(id, &table, by_person);
        }
        self.came_from_file(id, loaded);
    }

    /// Has the stored model `id` hold what `instead` says and tells who reads
    /// it, as a change of the person's if it is `by_person`, who made it in
    /// Settings. Returns what it holds, if that is another value.
    pub(super) fn take_stored(
        &mut self,
        id: ModelId,
        instead: Instead,
        by_person: bool,
    ) -> Option<Table> {
        let table = (self.stored_models.get(&id)?.take)(instead)?;
        let chain = Arc::new(if by_person {
            Chain::new(Origin::Person, "settings", &Attributes::new().internal())
        } else {
            Chain::of_app("stored")
        });
        let mut heard = VecDeque::new();
        self.model_changed(id, &[], true, &chain, None, false, &mut heard);
        self.input.extend(heard.into_iter().map(|told| vec![told]));
        Some(table)
    }

    /// Starts the writes of stored files whose time has come by `now` on
    /// the frames' clock, and has views read how each went.
    pub(crate) fn turn_stored(&mut self, now: u64) {
        for model in std::mem::take(&mut self.marked) {
            if let Some(stored) = self.stored_models.get(&model)
                && let Some(entry) = self.models.get(&model)
            {
                self.store.set_marks(stored.file, entry.marks.saved());
            }
        }
        if context::take_look_at_stored() {
            self.store.look();
        }
        self.let_turns_go();
        self.store.turn(now);
        self.show_stored_statuses();
    }

    pub(super) fn show_stored_statuses(&mut self) {
        let mut rebuild = false;
        for (model, status) in self.store.statuses() {
            rebuild |= context::set_stored_status(model, status);
        }
        if rebuild {
            self.rebuild_every_view(SystemValue::Stored);
        }
    }

    pub(crate) fn store(&mut self) -> &mut Store {
        &mut self.store
    }
}
