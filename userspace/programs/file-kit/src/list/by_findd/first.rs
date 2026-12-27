// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The first files that some words find, asked for once: for a list that has
//! room for a few and is made anew with each letter, as the Super menu's is.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_work::split;
use finding::ask::{Answer, Ask, Find, Inside, Row as File};
use finding::client::connect;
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
    pub fn first(
        &self,
        typed: &str,
        most: u32,
        goes_on: impl Fn() -> bool,
    ) -> io::Result<Vec<Arc<Item>>> {
        let question = Question::read(typed);
        if question.is_empty() {
            return Ok(Vec::new());
        }
        let (inside, asked) = (Inside::Index, question.clone());
        let find = Find { question: asked, folders: Vec::new(), inside, hidden: false, most };
        let ranked = |file: File| (file.rank(&question, &[]), file);
        let mut files: Vec<_> = self.ask(find, &goes_on)?.into_iter().map(ranked).collect();
        files.sort_by_key(|&(rank, _)| rank);
        let mut eye = Eye::new(Language::of_person());
        eye.look_around("/");
        let mut folders = Folders::default();
        let rows = files.iter().take_while(|_| goes_on());
        let shown = |(rank, file): &(Rank, File)| row(&mut eye, &mut folders, file, *rank);
        Ok(rows.filter_map(shown).map(Arc::new).collect())
    }

    /// What findd answers to `find`.
    fn ask(&self, find: Find, goes_on: &impl Fn() -> bool) -> io::Result<Vec<File>> {
        let until = Instant::now() + PATIENCE;
        let (mut asks, mut answers) = connect(&self.socket)?;
        asks.ask(Ask::Find(find))?;
        let mut files = Vec::new();
        while goes_on() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || !answers.has_more() && !wait_readable(&answers, left)? {
                let is_silent = files.is_empty();
                return if is_silent { Err(io::ErrorKind::TimedOut.into()) } else { Ok(files) };
            }
            match answers.next().ok_or(io::ErrorKind::UnexpectedEof)??.answer {
                Answer::Found(found) => files.extend(found),
                Answer::Done(_) => return Ok(files),
                Answer::Refused => return Err(io::ErrorKind::InvalidInput.into()),
                Answer::Looking { .. } | Answer::Lines(_) | Answer::Status(_) => {}
            }
        }
        Ok(Vec::new())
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
        let first = finder.first("tax", 5, || true).unwrap();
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
    fn nothing_is_asked_for_no_words_or_once_nobody_waits_and_no_findd_is_an_error() {
        let folder = Scratch::new();
        let nobody = Finder::at(folder.path(".none"), folder.path(""));
        assert_eq!(nobody.first("  ", 5, || true).unwrap(), Vec::new());
        assert!(nobody.first("tax", 5, || true).is_err());
        let top = folder.path("");
        let slow = finder(&folder, move |_| {
            vec![(60_000, Answer::Found(vec![row(&top, "a", Why::Same)]))]
        });
        assert_eq!(slow.first("tax", 5, || false).unwrap(), Vec::new());
    }

    #[test]
    fn what_is_there_counts_when_the_rest_takes_too_long() {
        let folder = Scratch::new();
        folder.write("tax.txt", "1234");
        let top = folder.path("").trim_end_matches('/').to_owned();
        let half = finder(&folder, move |_| {
            vec![(0, Answer::Found(vec![row(&top, "tax.txt", Why::Same)])), (60_000, done(1).1)]
        });
        assert_eq!(half.first("tax", 5, || true).unwrap().len(), 1);
    }
}
