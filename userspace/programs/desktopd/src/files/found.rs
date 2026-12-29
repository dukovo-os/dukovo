// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that the Super menu finds. findd(8) has them in its index, by
//! their names and by what is inside them, and is asked a moment after the
//! last letter ([`look`]): the apps show at once, and the files with them
//! before the person looks up.
//!
//! Between one answer and the next those files stay that still fit what is
//! typed ([`FoundFiles::typed`]), so that the list does not empty and fill
//! again with each letter. So does the row that leads to Atlas while nobody
//! answers.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use file_kit::list::{Firsts, FoundIn, Item};
use file_kit::names;
use file_kit::search::Finder;
use finding::hits::hits;
use finding::order::is_in_name;
use finding::question::Question;

use crate::search::{Hit, Kind, Results, Target};

/// How long the person types nothing before the files are looked for.
const QUIET: Duration = Duration::from_millis(30);

/// The most files that are asked for, more than the menu shows without
/// scrolling.
const MOST: u32 = 30;

/// How far the search for the files is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    /// Nothing is looked for.
    #[default]
    Rests,
    /// They are looked for.
    Looks,
    /// They are there, or nobody could say which there are.
    Done,
}

/// The files that were found for what is typed.
#[derive(Clone, Debug, Default)]
pub struct FoundFiles {
    files: Vec<Arc<Item>>,
    /// What was typed as they were found.
    typed: String,
    stage: Stage,
    /// Whether nobody could say which there are when they were last asked.
    is_unknown: bool,
    /// Whether something that may fit was not looked at.
    is_partial: bool,
}

/// Asks `finder` for the files that `typed` finds, unless `goes_on` is no
/// longer so once the typing rests. None if nobody can say which there are.
/// It waits, so it is for a thread that may.
#[must_use]
pub fn look(finder: &Finder, typed: &str, goes_on: impl Fn() -> bool) -> Option<Firsts> {
    thread::sleep(QUIET);
    if !goes_on() {
        return Some(Firsts { rows: Vec::new(), whole: true });
    }
    finder.first(typed, MOST, goes_on).ok()
}

impl FoundFiles {
    /// Goes by what is typed now, `typed`, until [`FoundFiles::came`]. Says
    /// whether there is something to look for.
    pub fn typed(&mut self, typed: &str) -> bool {
        let question = Question::read(typed);
        if question.is_empty() {
            *self = FoundFiles::default();
            return false;
        }
        // One that was found by what is inside it still has that, which is
        // what its row says.
        let all_fit = question.fits(0).all();
        let still = |item: &Arc<Item>| is_inside(item) || is_in_name(&item.name, &question);
        self.files.retain(|item| all_fit && still(item));
        self.stage = Stage::Looks;
        true
    }

    /// Takes what [`look`] gave for `typed`. Says whether [`among`] may give
    /// others now than before it.
    ///
    /// [`among`]: FoundFiles::among
    pub fn came(&mut self, typed: &str, found: Option<Firsts>) -> bool {
        let was = (self.is_unknown, self.is_partial);
        let was_empty = self.files.is_empty();
        self.stage = Stage::Done;
        self.is_unknown = found.is_none();
        self.is_partial = found.as_ref().is_some_and(|found| !found.whole);
        self.files = found.map_or_default(|found| found.rows);
        typed.clone_into(&mut self.typed);
        !was_empty || !self.files.is_empty() || was != (self.is_unknown, self.is_partial)
    }

    /// Whether something that may fit what is typed was not looked at, which
    /// Atlas says more of.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.is_partial
    }

    /// Whether files may still come, so that nobody can say yet that nothing
    /// was found.
    #[must_use]
    pub fn are_coming(&self) -> bool {
        self.stage == Stage::Looks
    }

    /// The file at `path`.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Arc<Item>> {
        self.files.iter().find(|item| *item.key == *path)
    }

    /// Takes out the file at `path`, which is no longer there.
    pub fn take_out(&mut self, path: &str) {
        self.files.retain(|item| *item.key != *path);
    }

    /// The words that `item` has inside, if that is why it was found.
    #[must_use]
    pub fn words_inside(&self, item: &Item) -> Option<String> {
        let question = Question::read(&self.typed);
        let words: Vec<&str> = question.wanted().map(|word| word.text.as_str()).collect();
        is_inside(item).then(|| words.join(" "))
    }

    /// `results` of what is typed, `typed`, with the files among them, whose
    /// names have their endings if `endings`.
    #[must_use]
    pub fn among(&self, results: Results, typed: &str, endings: bool) -> Results {
        let question = Question::read(typed);
        let hit = |item: &Arc<Item>| {
            let name = names::in_row(item, endings).into_owned();
            let kind = match item.found.as_deref() {
                Some(found) if matches!(found.at, FoundIn::Inside | FoundIn::Near) => Kind::Near,
                Some(found) if found.begins() => Kind::Start,
                _ => Kind::Inside,
            };
            let matched = hits(&name, &question);
            Hit { target: Target::File(item.key.to_string()), name, kind, matched }
        };
        let files: Vec<Hit> = self.files.iter().map(hit).collect();
        // Atlas also says why nothing could be looked for, and what was not.
        let in_atlas = !files.is_empty() || self.is_unknown || self.is_partial;
        results.with_files(files, in_atlas.then_some(typed))
    }
}

/// Whether `item` was found by what is inside it.
fn is_inside(item: &Item) -> bool {
    item.found.as_ref().is_some_and(|found| found.at == FoundIn::Inside)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;

    use finding::ask::{Answer, Done};
    use finding::order::Why;
    use finding::testing::{done, findd, row};

    use super::*;
    use crate::scratch;

    /// A folder with files, which a findd finds for whatever is typed.
    fn finder(name: &str) -> Finder {
        let home = scratch::folder(name);
        for name in ["tax 2025.txt", "tax 2026.txt", "property tax.pdf", "notes.txt"] {
            fs::write(home.join(name), "").unwrap();
        }
        let top = home.to_str().unwrap().to_owned();
        let socket = home.join("findd");
        findd(&socket, move |_| {
            let row = |name: &str, why| row(&top, name, why);
            let rows = vec![
                row("tax 2025.txt", Why::Begins),
                row("property tax.pdf", Why::Holds),
                row("notes.txt", Why::Inside),
            ];
            vec![(0, Answer::Found(rows)), done(3)]
        });
        Finder::at(socket, home.to_str().unwrap())
    }

    fn names(found: &FoundFiles, typed: &str) -> Vec<(String, Kind)> {
        let results = found.among(Results::default(), typed, false);
        let hits = results.best.into_iter().chain(results.files);
        hits.map(|hit| (hit.name, hit.kind)).collect()
    }

    #[test]
    fn files_stay_from_one_letter_to_the_next_while_they_fit() {
        let finder = finder("found-files");
        let mut found = FoundFiles::default();
        assert!(found.typed("tax") && found.are_coming());
        assert!(found.came("tax", look(&finder, "tax", || true)));
        let said = |name: &str, kind| (name.to_owned(), kind);
        let [begins, holds, inside] = [
            said("tax 2025", Kind::Start),
            said("property tax", Kind::Inside),
            said("notes", Kind::Near),
        ];
        assert_eq!(names(&found, "tax"), [begins.clone(), holds, inside.clone()]);
        assert!(!found.are_coming());
        let notes = found.files[2].clone();
        assert_eq!(found.words_inside(&notes).as_deref(), Some("tax"));

        // It still has the word that its row says, until there is an answer.
        assert!(found.typed("tax 2"));
        assert_eq!(names(&found, "tax 2"), [begins, inside]);
        assert_eq!(found.words_inside(&notes).as_deref(), Some("tax"));
        // Whether these are videos is findd's to say.
        assert!(found.typed("tax 2 kind:video"));
        assert_eq!(names(&found, "tax 2 kind:video"), []);
        assert!(!found.typed("  ") && !found.are_coming());
    }

    #[test]
    fn what_was_not_looked_at_leads_to_atlas_also_where_nothing_was_found() {
        let home = scratch::folder("found-files-missed");
        let socket = home.join("findd");
        findd(&socket, |_| vec![(0, Answer::Done(Done { unproved: 2, ..Done::default() }))]);
        let finder = Finder::at(socket, home.to_str().unwrap());
        let mut found = FoundFiles::default();
        found.typed("\"tax\"");
        assert!(found.came("\"tax\"", look(&finder, "\"tax\"", || true)));
        let results = found.among(Results::default(), "\"tax\"", true);
        assert!(results.all_files.is_some());
    }

    #[test]
    fn nothing_is_asked_while_the_typing_goes_on_and_atlas_says_why_nobody_answers() {
        let finder = finder("found-files-quick");
        let asked = Cell::new(0);
        let files = look(&finder, "tax", || {
            asked.set(asked.get() + 1);
            false
        });
        assert_eq!((files.map(|found| found.rows), asked.get()), (Some(Vec::new()), 1));

        let nobody = Finder::at("/nowhere/findd", "/users/dana");
        let mut found = FoundFiles::default();
        let in_atlas = |found: &FoundFiles, typed: &str| {
            let results = found.among(Results::default(), typed, true);
            assert_eq!((results.best, results.files), (None, Vec::new()));
            results.all_files.map(|hit| hit.name)
        };
        found.typed("tax");
        assert_eq!(in_atlas(&found, "tax"), None);
        assert!(found.came("tax", look(&nobody, "tax", || true)));
        assert_eq!(in_atlas(&found, "tax").as_deref(), Some("tax"));
        // The row stays with the next letter, and no answer changes nothing.
        found.typed("taxi");
        assert_eq!(in_atlas(&found, "taxi").as_deref(), Some("taxi"));
        assert!(!found.came("taxi", None));
        found.typed("taxis");
        let none = || Some(Firsts { rows: Vec::new(), whole: true });
        assert!(found.came("taxis", none()));
        assert_eq!(in_atlas(&found, "taxis"), None);
        found.typed("taxi");
        assert!(!found.came("taxi", none()));
    }
}
