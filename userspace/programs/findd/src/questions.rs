// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Answering a question for files: from the index, names first and then
//! what is inside files, and by walking through the folders that are not
//! in it.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::Path;

use file_work::{is_in, is_plain, join};
use finding::ask::{Answer, Find, Inside, MOST, Row};
use finding::class::Class;
use finding::lines::{Line, Sought as SoughtInside, Wanted};
use finding::order::Why;
use finding::question::Question;
use finding::walk::{self, Inside as ReadsInside, Look, say_rows};

use crate::inside::{ForWalk, Reads};
use crate::rules::{Enters, Rules};
use crate::shelf::{Bits, Found, Insides, Shelf, Sought};
use crate::store::{Id, Result, Store};
use crate::take::is_behind_link;

/// How many files are read again at the most to see whether words in quotes
/// follow each other in them.
const PROVED_MOST: usize = 500;

/// Where the answers go. It breaks once nobody waits for them any more.
pub type Say<'a> = dyn FnMut(Answer) -> ControlFlow<()> + 'a;

/// What is asked for one program.
pub struct Asker<'a> {
    /// Which folders are in the index.
    pub rules: &'a Rules,
    /// Reads the text of files.
    pub reads: &'a dyn Reads,
    /// The index, if there is one.
    pub index: Option<Index<'a>>,
}

/// Where to look for one question.
#[derive(Default)]
struct Places {
    /// The folders whose names the index has, with all that is in them.
    known: Vec<Id>,
    /// Those of them that were asked for themselves.
    here: Vec<Id>,
    /// Those whose names alone it has, though more was asked for.
    by_name: Vec<String>,
    /// The folders to look through, each with those in it that the index
    /// has.
    unknown: Vec<(String, Vec<String>)>,
}

/// Has what it is given ask the names of the index.
pub type AsksShelf<'a> = dyn Fn(&mut dyn FnMut(&Shelf)) -> Result<()> + 'a;

/// The index, as one program asks it.
pub struct Index<'a> {
    /// On the drive.
    pub store: &'a Store,
    /// Its names.
    pub shelf: &'a AsksShelf<'a>,
    /// The words that were looked for last.
    pub known: &'a mut Known,
    /// How many files wait to be read.
    pub unread: u64,
    /// Whether names are still collected.
    pub half: bool,
}

/// Which files have the words of the last question, so that the next one,
/// which has a letter more, only looks for the word that changed.
#[derive(Debug, Default)]
pub struct Known {
    files: HashMap<(Vec<String>, bool), Bits>,
    /// The count of the changes to the words of the index that this is
    /// true for.
    changes: u64,
}

impl Known {
    /// Forgets all, if the words of the index changed since: `changes`
    /// counts how often they did.
    pub fn follow(&mut self, changes: u64) {
        if self.changes != changes {
            *self = Known { files: HashMap::new(), changes };
        }
    }

    /// Looks up the words of `question` that are not known yet, and forgets
    /// those that are not in it.
    fn learn(&mut self, store: &Store, wanted: &Wanted) -> Result<()> {
        let mut files = HashMap::new();
        for word in wanted.wanted.iter().chain(&wanted.unwanted) {
            let key = (word.parts.clone(), word.goes_on);
            if word.parts.is_empty() || files.contains_key(&key) {
                continue;
            }
            let known = self.files.remove(&key);
            let bits = known.map_or_else(|| with(store, word), Ok)?;
            files.insert(key, bits);
        }
        self.files = files;
        Ok(())
    }

    fn of(&self, words: &[SoughtInside]) -> Vec<&Bits> {
        const NONE: &Bits = &Bits::EMPTY;
        let of = |word: &SoughtInside| self.files.get(&(word.parts.clone(), word.goes_on));
        words.iter().map(|word| of(word).unwrap_or(NONE)).collect()
    }
}

/// The files that have the parts of `word`.
fn with(store: &Store, word: &SoughtInside) -> Result<Bits> {
    let mut files = Bits::default();
    store.with_words(&word.parts, word.goes_on, |id| files.add(id))?;
    Ok(files)
}

impl Asker<'_> {
    /// Answers `find`, whose time is `now`, in seconds from 1970, with all
    /// but the last answer, which it returns.
    ///
    /// # Errors
    ///
    /// What reading the index fails with.
    pub fn find(&mut self, find: &Find, now: i64, say: &mut Say<'_>) -> Result<Answer> {
        if !find.folders.iter().all(|folder| is_plain(folder)) || find.most > MOST {
            return Ok(Answer::Refused);
        }
        let mut found = walk::Found::default();
        if find.question.is_empty() {
            return Ok(Answer::Done(found.done));
        }
        let places = self.places(find)?;
        let everywhere = find.folders.is_empty() && places.unknown.is_empty();
        let sought = Sought {
            question: &find.question,
            folders: if everywhere { None } else { Some(places.known.as_slice()) },
            here: &places.here,
            hidden: find.hidden,
            now,
        };
        let mut through = Vec::new();
        if everywhere || !places.known.is_empty() {
            if self.ask_index(find, &sought, &mut found, say)?.is_break() {
                return Ok(Answer::Done(found.done));
            }
            if find.hidden {
                through.extend(self.hidden_in(&sought)?.into_iter().map(|path| (path, Vec::new())));
            }
        }
        found.done.by_name = places.by_name;
        found.done.walked = places.unknown.iter().map(|(folder, _)| folder.clone()).collect();
        through.extend(places.unknown);
        for (folder, without) in &through {
            let (question, hidden) = (&find.question, find.hidden);
            let look = Look { folder, without, hidden, question, now };
            if found.walk(&look, find, &mut ForWalk(self.reads), say).is_break() {
                return Ok(Answer::Done(found.done));
            }
        }
        if found.done.found == 0 {
            found.near.extend(self.near(find, &sought)?);
            // Whether anybody still waits is asked before the last answer.
            let _ = found.say_near(say);
        }
        Ok(Answer::Done(found.done))
    }

    /// Where the index has the folders of `find`, and what of them it does
    /// not have.
    fn places(&self, find: &Find) -> Result<Places> {
        let mut places = Places::default();
        let has_words = find.question.wanted().next().is_some();
        let reads = has_words && find.inside == Inside::All;
        let known = |folder: &str| -> Result<Option<Id>> {
            if reads && self.is_by_name(folder) { Ok(None) } else { self.in_index(folder) }
        };
        let everywhere = find.folders.is_empty();
        let folders = if everywhere { self.rules.tops() } else { find.folders.clone() };
        for folder in &folders {
            if let Some(id) = known(folder)? {
                places.known.push(id);
                if !everywhere {
                    places.here.push(id);
                }
                if has_words && find.inside == Inside::Index && self.is_by_name(folder) {
                    places.by_name.push(folder.clone());
                }
                continue;
            }
            // One that was added to the index may be gone.
            if everywhere && !Path::new(folder).is_dir() {
                continue;
            }
            // A folder around the home is looked through, but not the home.
            let mut without = Vec::new();
            for top in self.rules.tops().into_iter().filter(|top| is_in(top, folder)) {
                if let Some(id) = known(&top)? {
                    places.known.push(id);
                    without.push(top);
                }
            }
            places.unknown.push((folder.clone(), without));
        }
        Ok(places)
    }

    /// Whether the index has only the names of what is in `folder`, of all
    /// that it has.
    fn is_by_name(&self, folder: &str) -> bool {
        !self.rules.inside || self.rules.enters(folder) == Enters::Names
    }

    /// The hidden folders in those that are looked in, which the index has
    /// by their names alone.
    fn hidden_in(&self, sought: &Sought<'_>) -> Result<Vec<String>> {
        let Some(index) = &self.index else { return Ok(Vec::new()) };
        let mut ids = Vec::new();
        (index.shelf)(&mut |shelf| ids = shelf.hidden_folders(sought))?;
        let mut rows = Rows::new(index.store);
        let mut paths = Vec::new();
        for id in ids {
            paths.extend(rows.row(id, Why::Holds, 0)?.map(|row| row.path));
        }
        // What is behind a link is found where it is.
        let is_folder =
            |path: &String| std::fs::symlink_metadata(path).is_ok_and(|about| about.is_dir());
        paths.retain(|path| !self.rules.without.contains(path) && is_folder(path));
        Ok(paths)
    }

    /// The files of the index whose names nearly fit.
    fn near(&self, find: &Find, sought: &Sought<'_>) -> Result<Vec<Row>> {
        let looks = sought.folders.is_none_or(|folders| !folders.is_empty());
        let Some(index) = self.index.as_ref().filter(|_| looks) else { return Ok(Vec::new()) };
        let mut near = Found::default();
        (index.shelf)(&mut |shelf| near = shelf.near(sought, find.most as usize))?;
        Rows::new(index.store).of(&near)
    }

    /// The number of the folder at `path`, if all in it is in the index.
    fn in_index(&self, path: &str) -> Result<Option<Id>> {
        let Some(index) = &self.index else { return Ok(None) };
        // The index has nothing behind a link: it is walked through.
        if self.rules.enters(path) == Enters::Not || is_behind_link(self.rules, path) {
            return Ok(None);
        }
        let folder = index.store.at(path)?.filter(|thing| thing.seen.class == Class::Folder);
        Ok(folder.map(|folder| folder.id))
    }

    fn ask_index(
        &mut self,
        find: &Find,
        sought: &Sought<'_>,
        answered: &mut walk::Found,
        say: &mut Say<'_>,
    ) -> Result<ControlFlow<()>> {
        let Some(index) = &mut self.index else { return Ok(ControlFlow::Continue(())) };
        let done = &mut answered.done;
        (done.unread, done.half) = (index.unread, index.half);
        let most = find.most as usize;
        let wanted = Wanted::new(sought.question);
        let in_quotes = |word: &SoughtInside| word.exact && word.parts.len() > 1;
        let has_parts = |words: &[SoughtInside]| words.iter().any(|word| !word.parts.is_empty());
        let mut looks_inside =
            find.inside != Inside::No && (has_parts(&wanted.wanted) || has_parts(&wanted.unwanted));
        // The names are found all the same if the words cannot be.
        let learned = if looks_inside { index.known.learn(index.store, &wanted) } else { Ok(()) };
        looks_inside &= learned.is_ok();
        let mut insides = Insides::default();
        // The index knows only that a file has all words of a phrase.
        let (phrases, words): (Vec<_>, Vec<_>) =
            wanted.unwanted.iter().cloned().partition(in_quotes);
        let mut may_have = Vec::new();
        if looks_inside {
            insides.wanted = index.known.of(&wanted.wanted);
            insides.unwanted = index.known.of(&words);
            may_have = index.known.of(&phrases).into_iter().cloned().collect();
        }
        let mut found = [Found::default(), Found::default()];
        // More than are asked for where some may prove to be none.
        let proves = looks_inside && wanted.wanted.iter().chain(&wanted.unwanted).any(in_quotes);
        let looked = if proves { most.max(PROVED_MOST) } else { most };
        (index.shelf)(&mut |shelf| found = shelf.find(sought, looked, &insides))?;
        let [by_name, by_inside] = found;
        let mut rows = Rows::new(index.store);
        let without =
            self.without(&may_have, &wanted, by_name, most, &mut done.unproved, &mut rows, say)?;
        let Some(by_name) = without else { return Ok(ControlFlow::Break(())) };
        done.found += by_name.count;
        if say_rows(rows.of(&by_name)?, say).is_break() {
            return Ok(ControlFlow::Break(()));
        }
        learned?;
        if by_inside.count > 0 && !proves {
            done.found += by_inside.count;
            return Ok(say_rows(rows.of(&by_inside)?, say));
        }
        if proves {
            done.unproved += by_inside.count.saturating_sub(PROVED_MOST as u64);
        }
        let mut proved = 0;
        for one in by_inside.first.iter().take(PROVED_MOST) {
            let row = rows.of(&Found { first: vec![*one], count: 1 })?;
            let row: Vec<Row> =
                row.into_iter().filter(|row| self.proves(row, sought.question, &wanted)).collect();
            proved += row.len();
            // An empty answer, too, tells whether anybody still waits.
            if say(Answer::Found(row)).is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if proved >= most {
                break;
            }
        }
        done.found += proved as u64;
        Ok(ControlFlow::Continue(()))
    }

    /// The `most` first files of `found` by their names, but those that have
    /// a phrase inside that must not be there. Only what has all words of
    /// one, as the files of `may_have` do, is read for it, and not more than
    /// [`PROVED_MOST`] are: those past that are kept, and counted in
    /// `unproved`. None once nobody waits any more.
    #[expect(clippy::too_many_arguments, reason = "each is what one step of `ask_index` has")]
    fn without(
        &self,
        may_have: &[Bits],
        wanted: &Wanted,
        found: Found,
        most: usize,
        unproved: &mut u64,
        rows: &mut Rows<'_>,
        say: &mut Say<'_>,
    ) -> Result<Option<Found>> {
        let mut kept = Found { first: Vec::new(), count: found.count };
        let mut read = 0;
        for one in found.first {
            if kept.first.len() == most {
                break;
            }
            if may_have.iter().any(|files| files.has(one.0)) {
                if read == PROVED_MOST {
                    *unproved += 1;
                    kept.first.push(one);
                    continue;
                }
                read += 1;
                // An empty answer tells whether anybody still waits.
                if say(Answer::Found(Vec::new())).is_break() {
                    return Ok(None);
                }
                let row = rows.of(&Found { first: vec![one], count: 1 })?;
                let text = row.first().and_then(|row| self.text(row));
                if text.is_some_and(|text| wanted.held(&text).is_none()) {
                    kept.count -= 1;
                    continue;
                }
            }
            kept.first.push(one);
        }
        Ok(Some(kept))
    }

    /// Whether the file of `row` has the words that its name lacks, read
    /// from the file itself.
    fn proves(&self, row: &Row, question: &Question, wanted: &Wanted) -> bool {
        let Some(text) = self.text(row) else { return false };
        let missing = finding::order::missing_in(name_of(row), question);
        wanted.held(&text).is_some_and(|held| held & missing == missing)
    }

    /// The text inside the file of `row`.
    fn text(&self, row: &Row) -> Option<String> {
        ReadsInside::text(&mut ForWalk(self.reads), Path::new(&row.path), name_of(row))
    }

    /// The line of the file at `path` that has the `wanted` words.
    #[must_use]
    pub fn line(&self, wanted: &Wanted, path: &Path) -> Option<Line> {
        let name = path.file_name()?.to_str()?;
        let text = ReadsInside::text(&mut ForWalk(self.reads), path, name)?;
        wanted.line(&text)
    }
}

fn name_of(row: &Row) -> &str {
    row.path.rsplit('/').next().unwrap_or_default()
}

/// Makes the rows of things that were found.
struct Rows<'a> {
    store: &'a Store,
    /// The paths of the folders they are in.
    folders: HashMap<Id, Option<String>>,
}

impl Rows<'_> {
    fn new(store: &Store) -> Rows<'_> {
        Rows { store, folders: HashMap::new() }
    }

    /// The rows of `found`, without those that are gone meanwhile.
    fn of(&mut self, found: &Found) -> Result<Vec<Row>> {
        let mut rows = Vec::with_capacity(found.first.len());
        for &(id, why, opened) in &found.first {
            rows.extend(self.row(id, why, opened)?);
        }
        Ok(rows)
    }

    fn row(&mut self, id: Id, why: Why, opened: u32) -> Result<Option<Row>> {
        let Some(thing) = self.store.thing(id)? else { return Ok(None) };
        let path = if thing.folder == 0 {
            thing.name.clone()
        } else {
            if !self.folders.contains_key(&thing.folder) {
                let above = self.store.thing(thing.folder)?;
                let above = above.map(|above| self.store.path(&above)).transpose()?.flatten();
                self.folders.insert(thing.folder, above);
            }
            let Some(folder) = &self.folders[&thing.folder] else { return Ok(None) };
            join(folder, &thing.name)
        };
        let seen = thing.seen;
        let changed = seen.changed.div_euclid(1_000_000_000);
        Ok(Some(Row { path, class: seen.class, size: seen.size, changed, why, opened }))
    }
}
