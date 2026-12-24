// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet that gives several files their names at once. Which name
//! comes from which is in `rules`, what the sheet shows in `view`; here is
//! what it holds and what is done in it. The new names are one act of docd,
//! so one Undo takes all of it back.

mod rules;
#[cfg(test)]
mod tests;
mod view;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use dukui::prelude::*;
use file_kit::list::Item;
use file_kit::names as kit_names;
use file_work::join;
use file_work::names::Names;
use file_work::plan::{Act, Item as Planned};

use self::rules::{Entry, Preview, Recipe, RenameSide, RenameWay};
use crate::choosing::OnChoosing;
use crate::commands::AtlasCommand;
use crate::window::{Atlas, Sheet};

/// Up to this many files the new names are worked out between two key
/// presses. For more it happens beside the window, which goes on taking
/// keys.
const AT_ONCE: usize = 2000;

/// How many rows the list shows without being scrolled.
const SHOWN: usize = 6;

/// Gives each sheet and each working out of names a number of its own, so
/// that an answer that comes late is not taken for another's.
static NUMBERS: AtomicU64 = AtomicU64::new(1);

fn next_number() -> u64 {
    NUMBERS.fetch_add(1, Ordering::Relaxed)
}

/// The sheet while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct RenameMany {
    items: Arc<Vec<Arc<Item>>>,
    recipe: Recipe,
    /// The folder the files are in.
    folder: String,
    /// The names its drive takes.
    drive: Names,
    entries: Arc<Vec<Entry>>,
    /// Every name in the folder.
    there: Arc<HashSet<String>>,
    preview: Arc<Preview>,
    /// The entries in the order the list shows them.
    order: Arc<Vec<usize>>,
    /// The number of this sheet.
    sheet: u64,
    /// The number of what was typed last, and of what the preview shows.
    typed: u64,
    shown: u64,
}

/// A field of the sheet that takes words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The words that give way.
    Find,
    /// What comes in their place.
    With,
    /// The words that are added.
    Added,
    /// The pattern of the numbered names.
    Pattern,
}

/// What was found in the folder of the files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Around {
    /// Every name in it.
    names: Vec<String>,
    /// When each of the chosen files was changed.
    changed: HashMap<String, SystemTime>,
}

/// What is said in the sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum OnNames {
    /// Another of the three ways is wanted.
    Way(RenameWay),
    /// Added words are to go before or after.
    Side(RenameSide),
    /// This was typed in a field.
    Typed(Field, String),
    /// The number of the first file.
    Start(u32),
    /// This stands for something in a numbered name, and is to be in it.
    Insert(&'static str),
    /// The folder of the sheet with this number was read.
    Read(u64, Arc<Around>),
    /// The names are worked out for what was typed with this number.
    Made(u64, Arc<Preview>),
    /// Enter, or the button that renames this many files.
    Done(usize),
    /// Escape, or Cancel.
    Leave,
}

impl OnNames {
    /// The words of the button or the field that says it.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        Some(match self {
            OnNames::Way(_) => t!("atlas-names-way"),
            OnNames::Side(_) => t!("atlas-names-side"),
            OnNames::Typed(Field::Find, _) => t!("atlas-names-find"),
            OnNames::Typed(Field::With, _) => t!("atlas-names-with"),
            OnNames::Typed(Field::Added, _) => t!("atlas-names-added"),
            OnNames::Typed(Field::Pattern, _) => t!("atlas-names-pattern"),
            OnNames::Start(_) => t!("atlas-names-start"),
            OnNames::Insert(rules::NUMBER) => t!("atlas-names-insert-number"),
            OnNames::Insert(rules::DAY) => t!("atlas-names-insert-day"),
            OnNames::Insert(_) => t!("atlas-names-insert-old"),
            OnNames::Done(count) => t!("atlas-names-rename", count = *count),
            OnNames::Leave => t!("atlas-reply-cancel"),
            OnNames::Read(..) | OnNames::Made(..) => return None,
        })
    }
}

impl SetsValue<RenameWay> for AtlasCommand {
    fn with_value(self, way: RenameWay) -> AtlasCommand {
        match self {
            AtlasCommand::Names(OnNames::Way(_)) => AtlasCommand::Names(OnNames::Way(way)),
            other => other,
        }
    }
}

impl SetsValue<RenameSide> for AtlasCommand {
    fn with_value(self, side: RenameSide) -> AtlasCommand {
        match self {
            AtlasCommand::Names(OnNames::Side(_)) => AtlasCommand::Names(OnNames::Side(side)),
            other => other,
        }
    }
}

impl SetsValue<u32> for AtlasCommand {
    fn with_value(self, value: u32) -> AtlasCommand {
        match self {
            AtlasCommand::Names(OnNames::Start(_)) => AtlasCommand::Names(OnNames::Start(value)),
            AtlasCommand::Choosing(OnChoosing::Kind(_)) => {
                AtlasCommand::Choosing(OnChoosing::Kind(value))
            }
            AtlasCommand::Choosing(OnChoosing::Shows(_)) => {
                AtlasCommand::Choosing(OnChoosing::Shows(value))
            }
            other => other,
        }
    }
}

/// The day of `changed` where the person is, as it stands in a name.
fn day(changed: DateTime) -> String {
    let date = changed.date();
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

impl RenameMany {
    /// The name of the first field of each way, for the focus.
    pub const FIELD: &'static str = "atlas.rename-many";

    /// The sheet for `items`, which are in the order of the list.
    #[must_use]
    pub fn new(items: &[Arc<Item>]) -> RenameMany {
        let entry = |item: &Arc<Item>| Entry {
            name: item.name.to_string(),
            folder: item.is_folder(),
            day: item.facts.as_ref().map(|facts| day(kit_names::instant(facts.modified))),
        };
        let entries: Vec<Entry> = items.iter().map(entry).collect();
        let there = entries.iter().map(|entry| entry.name.clone()).collect();
        let mut sheet = RenameMany {
            items: Arc::new(items.to_vec()),
            recipe: Recipe::default(),
            folder: "/".to_owned(),
            drive: Names::Any,
            entries: Arc::new(entries),
            there: Arc::new(there),
            preview: Arc::default(),
            order: Arc::default(),
            sheet: next_number(),
            typed: 0,
            shown: 0,
        };
        sheet.show(Arc::new(sheet.work_out()));
        sheet
    }

    /// The same for files of `folder`, which holds `names`, on a drive with
    /// these rules.
    fn of_folder(mut self, folder: &str, names: HashSet<String>, drive: Names) -> RenameMany {
        folder.clone_into(&mut self.folder);
        Arc::make_mut(&mut self.there).extend(names);
        self.drive = drive;
        self.show(Arc::new(self.work_out()));
        self
    }

    /// Whether the files can be given the names that are shown.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.shown == self.typed && self.preview.wrong == 0 && self.preview.changed > 0
    }

    fn work_out(&self) -> Preview {
        rules::preview(&self.recipe, &self.entries, &self.there, self.drive)
    }

    /// Shows `preview`, which is of what was typed last. Names that cannot
    /// be given come first in a list that has to be scrolled.
    fn show(&mut self, preview: Arc<Preview>) {
        let mut order: Vec<usize> = (0..preview.given.len()).collect();
        if order.len() > SHOWN {
            order.sort_by_key(|&at| preview.given[at].wrong.is_none());
        }
        self.order = Arc::new(order);
        self.preview = preview;
        self.shown = self.typed;
    }

    /// Works the names out again, after something of them changed.
    fn again(&mut self, cx: &mut Cx<Atlas>) {
        self.typed = next_number();
        if self.entries.len() <= AT_ONCE {
            self.show(Arc::new(self.work_out()));
            return;
        }
        let number = self.typed;
        let (recipe, drive) = (self.recipe.clone(), self.drive);
        let (entries, there) = (Arc::clone(&self.entries), Arc::clone(&self.there));
        cx.spawn_blocking(
            move || Arc::new(rules::preview(&recipe, &entries, &there, drive)),
            move |preview| AtlasCommand::Names(OnNames::Made(number, preview)),
        );
    }

    /// Takes in what was found in the folder: names that the window does
    /// not show, and the days of files it has not looked at.
    fn found(&mut self, around: &Around, cx: &mut Cx<Atlas>) {
        Arc::make_mut(&mut self.there).extend(around.names.iter().cloned());
        for entry in Arc::make_mut(&mut self.entries) {
            if let Some(&changed) = around.changed.get(&entry.name) {
                entry.day = Some(day(DateTime::from(changed)));
            }
        }
        self.again(cx);
    }

    /// The files that get another name, as docd is asked for them.
    fn planned(&self) -> Vec<Planned> {
        let given = self.items.iter().zip(&self.preview.given);
        given
            .filter(|(item, given)| *item.name != given.name)
            .map(|(item, given)| item.planned(&self.folder, Some(join(&self.folder, &given.name))))
            .collect()
    }
}

/// Reads every name in `folder`, and when each of `chosen` was changed. A
/// folder that cannot be read leaves what the window knows of it.
fn read(folder: &str, chosen: &HashSet<String>) -> Around {
    let mut around = Around { names: Vec::new(), changed: HashMap::new() };
    let Ok(entries) = std::fs::read_dir(folder) else { return around };
    for entry in entries.flatten() {
        // No file is chosen or typed by a name that is not UTF-8.
        let Ok(name) = entry.file_name().into_string() else { continue };
        if chosen.contains(&name)
            && let Ok(changed) = entry.metadata().and_then(|metadata| metadata.modified())
        {
            around.changed.insert(name.clone(), changed);
        }
        around.names.push(name);
    }
    around
}

impl Atlas {
    /// Opens the sheet for the names of `chosen`, in the folder in use.
    pub(crate) fn rename_several(&mut self, chosen: &[Arc<Item>], cx: &mut Cx<Atlas>) {
        let pane = self.used();
        // Files that were found in several folders have no names in common.
        let first = chosen.first().and_then(|item| pane.own().folder_of(item));
        let Some(folder) = first.map(str::to_owned) else { return };
        let drive = self.common.get().names_at(&folder);
        let listed = pane.keys().iter().map(ToString::to_string).collect();
        let sheet = RenameMany::new(chosen).of_folder(&folder, listed, drive);
        let number = sheet.sheet;
        let chosen: HashSet<String> = chosen.iter().map(|item| item.name.to_string()).collect();
        cx.spawn_blocking(
            move || Arc::new(read(&folder, &chosen)),
            move |around| AtlasCommand::Names(OnNames::Read(number, around)),
        );
        self.sheet = Some(Sheet::Rename(sheet));
        cx.focus(RenameMany::FIELD);
    }

    /// Something was done in the sheet for the names of several files.
    pub(crate) fn in_names(&mut self, said: OnNames, cx: &mut Cx<Atlas>) {
        let Some(Sheet::Rename(mut sheet)) = self.sheet.take() else { return };
        match said {
            OnNames::Way(way) => sheet.recipe.way = way,
            OnNames::Side(side) => sheet.recipe.side = side,
            OnNames::Typed(Field::Find, text) => sheet.recipe.find = text,
            OnNames::Typed(Field::With, text) => sheet.recipe.with = text,
            OnNames::Typed(Field::Added, text) => sheet.recipe.added = text,
            OnNames::Typed(Field::Pattern, text) => sheet.recipe.pattern = text,
            OnNames::Start(start) => sheet.recipe.start = start,
            OnNames::Insert(token) => {
                sheet.recipe.pattern.push_str(token);
                cx.focus(RenameMany::FIELD);
            }
            OnNames::Read(number, around) => {
                if number == sheet.sheet {
                    sheet.found(&around, cx);
                }
                self.sheet = Some(Sheet::Rename(sheet));
                return;
            }
            OnNames::Made(number, preview) => {
                if number == sheet.typed {
                    sheet.show(preview);
                }
                self.sheet = Some(Sheet::Rename(sheet));
                return;
            }
            OnNames::Done(_) => {
                if sheet.is_ready() {
                    self.ask(&Act::Rename, sheet.planned(), cx);
                } else {
                    self.sheet = Some(Sheet::Rename(sheet));
                }
                return;
            }
            OnNames::Leave => return,
        }
        sheet.again(cx);
        self.sheet = Some(Sheet::Rename(sheet));
    }
}
