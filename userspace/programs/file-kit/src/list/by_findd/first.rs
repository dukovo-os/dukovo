// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The first files that some words find, asked for once: for a list that has
//! room for a few and is made anew with each letter, as the Super menu's is,
//! and for an AI client, which shows none.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_work::split;
use finding::ask::{Answer, Ask, Done, Find, Inside, LINES_MOST, Row as File};
use finding::client::{Answers, Asks, connect};
use finding::lines::Line;
use finding::order::{Rank, Why};
use finding::question::Question;
use sysapi::poll::wait_readable;

use crate::Language;
use crate::list::item::{Found, FoundIn, Item};
use crate::list::looking::{self, Eye, Folders};
use crate::names::Name;
use crate::search::Finder;

/// How long findd(8) has to answer. It knows the names by heart, and what
/// takes longer than this comes after them.
const PATIENCE: Duration = Duration::from_secs(3);
/// How long it has where it may have to walk through a folder. Whoever asked
/// has what was found by then.
const WALKS: Duration = Duration::from_secs(7);

/// What was found in a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Firsts {
    /// The files, the best first.
    pub rows: Vec<Arc<Item>>,
    /// Whether all of the folder was looked at: there was the time for it,
    /// and findd read each folder and file that it had to.
    pub whole: bool,
}

impl Finder {
    /// The files of the index that `typed` finds, the best first and no more
    /// than `most`, each with what the disk says of it now. One that is gone
    /// from the disk is left out. It waits for findd and the disk, but takes
    /// what there is once that took long, and ends with none as soon as
    /// `goes_on` is no longer so.
    ///
    /// # Errors
    ///
    /// When there is no findd, or it does not answer.
    pub fn first(&self, typed: &str, most: u32, goes_on: impl Fn() -> bool) -> io::Result<Firsts> {
        let question = Question::read(typed);
        if question.is_empty() {
            return Ok(Firsts { rows: Vec::new(), whole: true });
        }
        let (inside, asks) = (Inside::Index, question.clone());
        let find = Find { question: asks, folders: Vec::new(), inside, hidden: false, most };
        let mut asked = Asked::new(self, PATIENCE)?;
        let found = asked.files(find, &goes_on)?;
        if found.files.is_empty() && found.end.is_none() && goes_on() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let whole = found.end.as_ref().is_some_and(|done| !done.has_missed());
        Ok(Firsts { rows: rows(&question, found, &[], &goes_on), whole })
    }

    /// The files in `folder`, however deep, that `typed` finds, the best
    /// first and no more than `most`, each with the line of it that has the
    /// words, if they are inside. Nothing hidden is among them. It waits for
    /// findd and the disk, some seconds in a folder that is in no index.
    ///
    /// # Errors
    ///
    /// When there is no findd, or it does not answer.
    pub fn first_in(&self, folder: &str, typed: &str, most: u32) -> io::Result<Firsts> {
        let question = Question::read(typed);
        if question.is_empty() {
            return Ok(Firsts { rows: Vec::new(), whole: true });
        }
        let folders = vec![folder.to_owned()];
        let find = Find {
            question: question.clone(),
            folders: folders.clone(),
            inside: Inside::Index,
            hidden: false,
            most,
        };
        let mut asked = Asked::new(self, WALKS)?;
        let found = asked.files(find, &|| true)?;
        let (whole, has_time) = (found.is_whole(), found.end.is_some());
        let mut rows = rows(&question, found, &folders, &|| true);
        let inside = |row: &&mut Arc<Item>| {
            row.found.as_ref().is_some_and(|found| found.at == FoundIn::Inside)
        };
        let mut read: Vec<&mut Arc<Item>> =
            rows.iter_mut().filter(inside).take(LINES_MOST).collect();
        if has_time && !read.is_empty() {
            let paths = read.iter().map(|row| row.key.to_string()).collect();
            // A file whose line is not known was found all the same.
            let lines = asked.lines(question, paths).unwrap_or_default();
            for (row, line) in read.iter_mut().zip(lines) {
                let row = Arc::make_mut(row);
                row.found =
                    row.found.as_ref().map(|found| Arc::new(Found { line, ..Found::clone(found) }));
            }
        }
        Ok(Firsts { rows, whole })
    }
}

/// The rows of what was `found` in `folders` for `question`, the best first.
fn rows(
    question: &Question,
    found: Files,
    folders: &[String],
    goes_on: &impl Fn() -> bool,
) -> Vec<Arc<Item>> {
    let ranked = |file: File| (file.rank(question, folders), file);
    let mut files: Vec<(Rank, File)> = found.files.into_iter().map(ranked).collect();
    files.sort_by_key(|&(rank, _)| rank);
    let mut eye = Eye::new(Language::of_person());
    eye.look_around("/");
    let mut opened = Folders::default();
    let files = files.iter().take_while(|_| goes_on());
    let shown = |(rank, file): &(Rank, File)| row(&mut eye, &mut opened, file, *rank);
    files.filter_map(shown).map(Arc::new).collect()
}

/// What findd found.
#[derive(Default)]
struct Files {
    files: Vec<File>,
    /// What it said at the end; none if the time was over before.
    end: Option<Done>,
}

impl Files {
    /// Whether findd looked at all that it was asked for, from the inside too.
    /// A folder that it walked through is whole all the same.
    fn is_whole(&self) -> bool {
        self.end.as_ref().is_some_and(|done| {
            !done.half && done.unread == 0 && done.by_name.is_empty() && !done.has_missed()
        })
    }
}

/// A connection to findd that asks one thing after the other until its time
/// is over.
struct Asked {
    asks: Asks,
    answers: Answers,
    until: Instant,
}

impl Asked {
    fn new(finder: &Finder, patience: Duration) -> io::Result<Asked> {
        let (asks, answers) = connect(&finder.socket)?;
        Ok(Asked { asks, answers, until: Instant::now() + patience })
    }

    /// The next answer, or none once the time is over.
    fn next(&mut self) -> io::Result<Option<Answer>> {
        let left = self.until.saturating_duration_since(Instant::now());
        if !self.answers.has_more() && !wait_readable(&self.answers, left)? {
            return Ok(None);
        }
        Ok(Some(self.answers.next().ok_or(io::ErrorKind::UnexpectedEof)??.answer))
    }

    /// The files of `find` that findd names while there is time and
    /// `goes_on` says so.
    fn files(&mut self, find: Find, goes_on: &impl Fn() -> bool) -> io::Result<Files> {
        self.asks.ask(Ask::Find(find))?;
        let mut found = Files::default();
        while goes_on() {
            let Some(answer) = self.next()? else { return Ok(found) };
            match answer {
                Answer::Found(files) => found.files.extend(files),
                Answer::Done(done) => return Ok(Files { end: Some(done), ..found }),
                Answer::Refused => return Err(io::ErrorKind::InvalidInput.into()),
                Answer::Looking { .. } | Answer::Lines(_) | Answer::Status(_) => {}
            }
        }
        Ok(Files::default())
    }

    /// The lines of the files at `paths` that have the words of `question`.
    fn lines(&mut self, question: Question, paths: Vec<String>) -> io::Result<Vec<Option<Line>>> {
        self.asks.ask(Ask::Lines { question, paths })?;
        while let Some(answer) = self.next()? {
            match answer {
                Answer::Lines(lines) => return Ok(lines),
                Answer::Refused => return Err(io::ErrorKind::InvalidInput.into()),
                _ => {}
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}

/// The row of `file`, which stands at `rank`, unless it is not there.
fn row(eye: &mut Eye, folders: &mut Folders, file: &File, rank: Rank) -> Option<Item> {
    let (folder, name) = split(&file.path)?;
    let at = folders.at(folder)?;
    let (what, mut facts) = eye.facts(at, name).ok()??;
    facts.access = Some(looking::access(at, name, what, &facts));
    let found = Found { at: found_in(file), rank, line: None };
    let item = eye.item(Name::from(file.path.as_str()), name.into(), what, false);
    Some(Item { hidden: false, found: Some(Arc::new(found)), ..item.with_facts(facts) })
}

/// Where `file` was found, where no folder is nearer than another.
fn found_in(file: &File) -> FoundIn {
    match file.why {
        Why::Near => FoundIn::Near,
        Why::Inside => FoundIn::Inside,
        _ => FoundIn::Names,
    }
}

#[cfg(test)]
mod tests {
    use finding::testing::{Says, done, findd, row};

    use super::*;
    use crate::list::What;
    use crate::scratch::Scratch;

    fn finder(folder: &Scratch, says: impl Fn(&Ask) -> Says + Send + Sync + 'static) -> Finder {
        let socket = folder.path(".find");
        findd(&socket, says);
        Finder::at(socket, folder.path(""))
    }

    #[test]
    fn the_first_files_come_in_their_order_with_what_the_disk_says_of_them() {
        let folder = Scratch::new();
        folder.write("notes.txt", "pay the tax");
        folder.folder("Taxes 2026");
        folder.write("tax.txt", "1234");
        let top = folder.path("");
        let top = top.trim_end_matches('/').to_owned();
        let finder = finder(&folder, move |ask| {
            let Ask::Find(find) = ask else { panic!("{ask:?}") };
            assert_eq!((find.most, &*find.folders, find.inside), (5, &[][..], Inside::Index));
            let names = vec![row(&top, "Taxes 2026", Why::Begins), row(&top, "gone", Why::Begins)];
            let inside = vec![row(&top, "notes.txt", Why::Inside), row(&top, "tax.txt", Why::Same)];
            vec![(0, Answer::Found(names)), (0, Answer::Found(inside)), done(9)]
        });
        let first = finder.first("tax", 5, || true).unwrap().rows;
        let said: Vec<_> = first
            .iter()
            .map(|item| (&*item.name, item.what, item.found.as_ref().unwrap().at, item.size()))
            .collect();
        let expected = [
            ("tax.txt", What::File, FoundIn::Names, Some(4)),
            ("Taxes 2026", What::Folder, FoundIn::Names, None),
            ("notes.txt", What::File, FoundIn::Inside, Some(11)),
        ];
        assert_eq!(said, expected);
        assert!(first.iter().all(|item| item.access().is_some_and(|access| access.may.change)));
    }

    #[test]
    fn the_first_files_of_a_folder_have_the_line_with_the_words() {
        let folder = Scratch::new();
        folder.write("notes.txt", "pay the tax");
        folder.write("tax.txt", "1234");
        let top = folder.path("");
        let top = top.trim_end_matches('/').to_owned();
        let within = top.clone();
        let finder = finder(&folder, move |ask| match ask {
            Ask::Find(find) => {
                assert_eq!(find.folders, [&*top]);
                let files =
                    vec![row(&top, "notes.txt", Why::Inside), row(&top, "tax.txt", Why::Same)];
                vec![(0, Answer::Found(files)), done(2)]
            }
            Ask::Lines { paths, .. } => {
                assert_eq!(*paths, [format!("{top}/notes.txt")]);
                let line = Line { text: "pay the tax".into(), hits: Vec::new() };
                vec![(0, Answer::Lines(vec![Some(line)]))]
            }
            _ => panic!("{ask:?}"),
        });
        let first = finder.first_in(&within, "tax", 5).unwrap();
        let line = |item: &Arc<Item>| {
            let line = item.found.as_ref()?.line.as_ref()?;
            Some(line.text.clone())
        };
        let said: Vec<_> = first.rows.iter().map(|item| (&*item.name, line(item))).collect();
        assert_eq!(said, [("tax.txt", None), ("notes.txt", Some("pay the tax".into()))]);
        assert!(first.whole);
        assert_eq!(finder.first_in(&within, " ", 5).unwrap().rows, Vec::new());
    }

    #[test]
    fn a_folder_is_whole_once_all_in_it_was_looked_at() {
        let is_whole = |end| Files { files: Vec::new(), end }.is_whole();
        let walked = Done { found: 3, walked: vec!["/a".into()], ..Done::default() };
        assert!(is_whole(Some(Done::default())) && is_whole(Some(walked)));
        assert!(!is_whole(None));
        for done in [
            Done { half: true, ..Done::default() },
            Done { unread: 1, ..Done::default() },
            Done { by_name: vec!["/a".into()], ..Done::default() },
        ] {
            assert!(!is_whole(Some(done.clone())), "{done:?}");
        }
    }

    #[test]
    fn nothing_is_asked_for_no_words_or_once_nobody_waits_and_no_findd_is_an_error() {
        let folder = Scratch::new();
        let nobody = Finder::at(folder.path(".none"), folder.path(""));
        assert_eq!(nobody.first("  ", 5, || true).unwrap().rows, Vec::new());
        assert!(nobody.first("tax", 5, || true).is_err());
        let top = folder.path("");
        let slow = finder(&folder, move |_| {
            vec![(60_000, Answer::Found(vec![row(&top, "a", Why::Same)]))]
        });
        assert_eq!(slow.first("tax", 5, || false).unwrap().rows, Vec::new());
    }

    #[test]
    fn what_is_there_counts_when_the_rest_takes_too_long() {
        let folder = Scratch::new();
        folder.write("tax.txt", "1234");
        let top = folder.path("").trim_end_matches('/').to_owned();
        let half = finder(&folder, move |_| {
            vec![(0, Answer::Found(vec![row(&top, "tax.txt", Why::Same)])), (60_000, done(1).1)]
        });
        assert_eq!(half.first("tax", 5, || true).unwrap().rows.len(), 1);
    }
}
