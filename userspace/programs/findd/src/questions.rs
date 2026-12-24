// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Answering a question for files: from the index, names first and then
//! what is inside files, and by walking through the folders that are not
//! in it.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::Path;
use std::time::{Duration, Instant};

use file_work::{is_plain, join, lines};
use finding::ask::{Answer, Done, Find, Inside, MOST, Row};
use finding::class::Class;
use finding::lines::{Line, Sought as SoughtInside, Wanted};
use finding::order::Why;
use finding::question::Question;
use finding::walk::{Inside as ReadsInside, walk};

use crate::inside::{ForWalk, Reads};
use crate::rules::{Enters, Rules};
use crate::shelf::{Bits, Found, Insides, Shelf, Sought};
use crate::store::{Id, Result, Store};

/// How many files are read again at the most to see whether words in quotes
/// follow each other in them.
const PROVED_MOST: usize = 500;

/// How often it is said how far a walk is.
const SAYS_EVERY: Duration = Duration::from_millis(100);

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
        let mut done = Done::default();
        if find.question.is_empty() {
            return Ok(Answer::Done(done));
        }
        let (mut known, mut unknown) = (Vec::new(), Vec::new());
        for folder in &find.folders {
            match self.in_index(folder)? {
                Some(id) => known.push(id),
                None => unknown.push(folder.clone()),
            }
        }
        let everywhere = find.folders.is_empty();
        if everywhere && self.index.is_none() {
            unknown.push(self.rules.home.clone());
        }
        if everywhere || !known.is_empty() {
            let folders = if everywhere { None } else { Some(known.as_slice()) };
            let sought = Sought { question: &find.question, folders, now };
            if self.ask_index(find, &sought, &mut done, say)?.is_break() {
                return Ok(Answer::Done(done));
            }
        }
        for folder in unknown {
            if self.walk(&folder, find, now, &mut done, say).is_break() {
                break;
            }
        }
        Ok(Answer::Done(done))
    }

    /// The number of the folder at `path`, if all in it is in the index.
    fn in_index(&self, path: &str) -> Result<Option<Id>> {
        let Some(index) = &self.index else { return Ok(None) };
        if self.rules.enters(path) == Enters::Not {
            return Ok(None);
        }
        let folder = index.store.at(path)?.filter(|thing| thing.seen.class == Class::Folder);
        Ok(folder.map(|folder| folder.id))
    }

    fn ask_index(
        &mut self,
        find: &Find,
        sought: &Sought<'_>,
        done: &mut Done,
        say: &mut Say<'_>,
    ) -> Result<ControlFlow<()>> {
        let Some(index) = &mut self.index else { return Ok(ControlFlow::Continue(())) };
        (done.unread, done.half) = (index.unread, index.half);
        let most = find.most as usize;
        let wanted = Wanted::new(sought.question);
        let in_quotes = |word: &SoughtInside| word.exact && word.parts.len() > 1;
        let looks_inside =
            find.inside != Inside::No && !wanted.wanted.iter().all(|w| w.parts.is_empty());
        let mut insides = Insides::default();
        if looks_inside {
            index.known.learn(index.store, &wanted)?;
            insides.wanted = index.known.of(&wanted.wanted);
            // The index knows only that a file has all words of these.
            let words: Vec<_> = wanted.unwanted.iter().filter(|w| !in_quotes(w)).cloned().collect();
            insides.unwanted = index.known.of(&words);
        }
        let mut found = [Found::default(), Found::default()];
        // More than are asked for where some may prove to be none.
        let proves = looks_inside && wanted.wanted.iter().chain(&wanted.unwanted).any(in_quotes);
        let looked = if proves { most.max(PROVED_MOST) } else { most };
        (index.shelf)(&mut |shelf| found = shelf.find(sought, looked, &insides))?;
        let [mut by_name, by_inside] = found;
        by_name.first.truncate(most);
        done.found += by_name.count;
        let mut rows = Rows::new(index.store);
        if say_rows(rows.of(&by_name)?, say).is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if by_inside.count > 0 && !proves {
            done.found += by_inside.count;
            return Ok(say_rows(rows.of(&by_inside)?, say));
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
        if done.found == 0 {
            let mut near = Found::default();
            if let Some(index) = &self.index {
                (index.shelf)(&mut |shelf| near = shelf.near(sought, most))?;
            }
            done.found += near.count;
            return Ok(say_rows(rows.of(&near)?, say));
        }
        Ok(ControlFlow::Continue(()))
    }

    /// Whether the file of `row` has the words that its name lacks, read
    /// from the file itself.
    fn proves(&self, row: &Row, question: &Question, wanted: &Wanted) -> bool {
        let name = row.path.rsplit('/').next().unwrap_or_default();
        let Some(text) = ReadsInside::text(&mut ForWalk(self.reads), Path::new(&row.path), name)
        else {
            return false;
        };
        let missing = finding::order::missing_in(name, question);
        wanted.held(&text).is_some_and(|held| held & missing == missing)
    }

    fn walk(
        &self,
        folder: &str,
        find: &Find,
        now: i64,
        done: &mut Done,
        say: &mut Say<'_>,
    ) -> ControlFlow<()> {
        done.walked.push(folder.to_owned());
        let mut said = Instant::now();
        let mut inside = ForWalk(self.reads);
        let inside: Option<&mut dyn ReadsInside> =
            if find.inside == Inside::All { Some(&mut inside) } else { None };
        let mut left = u64::from(find.most);
        let mut found = 0;
        let mut ends = ControlFlow::Continue(());
        let near = walk(folder, &find.question, now, inside, &mut |step| {
            found += step.rows.len() as u64;
            let mut rows = step.rows;
            rows.truncate(usize::try_from(left).unwrap_or(usize::MAX));
            left -= rows.len() as u64;
            if !rows.is_empty() || said.elapsed() >= SAYS_EVERY {
                said = Instant::now();
                ends = say_rows(rows, say);
                if ends.is_continue() {
                    ends = say(Answer::Looking { folder: folder.to_owned(), seen: step.seen });
                }
            }
            ends
        });
        done.found += found;
        ends?;
        // A folder that cannot be read has nothing to find in it.
        let mut near = near.unwrap_or_default();
        if done.found > 0 {
            // What fits was found elsewhere.
            near.clear();
        }
        done.found += near.len() as u64;
        say_rows(near, say)
    }

    /// The line of the file at `path` that has the `wanted` words.
    #[must_use]
    pub fn line(&self, wanted: &Wanted, path: &Path) -> Option<Line> {
        let name = path.file_name()?.to_str()?;
        let text = ReadsInside::text(&mut ForWalk(self.reads), path, name)?;
        wanted.line(&text)
    }
}

/// Says `rows`, in as many answers as they need.
fn say_rows(rows: Vec<Row>, say: &mut Say<'_>) -> ControlFlow<()> {
    lines::grouped(rows, Row::bytes).into_iter().try_for_each(|rows| say(Answer::Found(rows)))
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
