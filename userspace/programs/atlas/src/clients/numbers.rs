// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The numbers by which AI clients name files.
//!
//! A client never says a path to have something done: it says a number that
//! Atlas gave it for a file. With the number goes what tells the file from
//! another, so that a number never comes to mean another file. The numbers
//! last until the person signs out, also past the end of Atlas, which ends
//! a while after a client's last call: a file in the session's own folder
//! has them. Else the number 7 that a client was told would be the first
//! file that the next Atlas lists as its seventh.

use std::collections::{BTreeMap, HashMap};
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use dukui::CommandArg;
use file_work::plan::{Moment, Seen};
use file_work::{is_in, split};
use serde::{Deserialize, Serialize};

/// How many files have a number at the most.
const MOST: usize = 20_000;
/// How many lose theirs at once when there are more: those that were asked
/// for longest ago.
const GO: usize = 2_000;
/// How many lines the file has at the most before it is written anew.
const LINES: usize = 3 * MOST;
/// How far the numbers go on, at the next start, past the last one that was
/// written down when no more could be: more than anyone was told since.
const PAST: u32 = 1_000_000;

/// The number of a file or folder, which Atlas gave out in an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, CommandArg)]
pub struct FileId(pub(super) u32);

/// A file that has a number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    /// Its path, as far as Atlas knows.
    pub path: String,
    /// What tells it from another file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
    /// When it was made, if its drive says so: some give the number of a file
    /// that is gone to the next that is made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<Moment>,
    /// Where it was, for one in the Trash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thrown: Option<Thrown>,
}

/// What is known of a file in the Trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thrown {
    /// Its path before.
    pub from: String,
}

impl Known {
    /// The file at `path` with what tells it from another.
    #[must_use]
    pub fn at(path: impl Into<String>, seen: Option<Seen>) -> Known {
        Known { path: path.into(), seen, made: None, thrown: None }
    }

    /// The path at which a person knows it: for one in the Trash the one that
    /// it had before.
    #[must_use]
    pub fn place(&self) -> &str {
        self.thrown.as_ref().map_or(&self.path, |thrown| &thrown.from)
    }

    /// Its name there.
    #[must_use]
    pub fn name(&self) -> &str {
        split(self.place()).map_or(self.place(), |(_, name)| name)
    }

    /// Whether `now`, which is at the same path, is this very file, whatever
    /// is in it by now. One in the Trash stays as it is, and a name there is
    /// free for another file once the Trash was emptied.
    #[must_use]
    pub fn is(&self, now: &Known) -> bool {
        let (Some(was), Some(is)) = (&self.seen, &now.seen) else { return false };
        let same = if self.thrown.is_some() { was == is } else { was.same_file(is) };
        let made_apart = self.made.zip(now.made).is_some_and(|(was, is)| was != is);
        same && !made_apart && self.thrown == now.thrown
    }
}

/// A line of the file: what has the number from then on, or that nothing
/// has it any more.
#[derive(Serialize, Deserialize)]
struct Line {
    id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<Known>,
}

struct Entry {
    file: Known,
    /// When it was last asked for or told, as [`Numbers::uses`] counts.
    used: u64,
}

/// The files that have a number.
#[derive(Default)]
pub struct Numbers {
    files: BTreeMap<u32, Entry>,
    of_path: HashMap<String, u32>,
    /// The last number that was given.
    last: u32,
    uses: u64,
    kept: Option<Kept>,
}

/// The file with the numbers, open.
struct Kept {
    path: PathBuf,
    file: File,
    lines: usize,
}

impl Numbers {
    /// The numbers that are kept in the file at `path`, and are from now on.
    #[must_use]
    pub fn kept_at(path: &Path) -> Numbers {
        let mut numbers = Numbers::default();
        match File::open(path) {
            Ok(file) => numbers.read(file),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => eprintln!("atlas: reading {}: {error}", path.display()),
        }
        numbers.make_room();
        numbers.write_all(path);
        numbers
    }

    /// Where the numbers of this session are kept, if it has a folder of its
    /// own.
    #[must_use]
    pub fn of_the_session() -> Option<PathBuf> {
        let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)?;
        folder.is_absolute().then(|| folder.join("atlas/numbers"))
    }

    fn read(&mut self, file: File) {
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            // One that was cut off as the disk was full says nothing.
            let Ok(Line { id, file }) = serde_json::from_str(&line) else { continue };
            self.last = self.last.max(id);
            match file {
                Some(file) => self.put(id, file),
                None => {
                    self.drop(id);
                }
            }
        }
    }

    /// The number of `file`: the one that it has, or a new one.
    pub fn give(&mut self, file: Known) -> FileId {
        self.uses += 1;
        if let Some(&id) = self.of_path.get(&file.path) {
            let uses = self.uses;
            if let Some(entry) = self.files.get_mut(&id).filter(|entry| entry.file.is(&file)) {
                entry.used = uses;
                return FileId(id);
            }
            self.drop(id);
            self.keep(id);
        }
        self.last += 1;
        let id = self.last;
        self.put(id, file);
        self.keep(id);
        self.make_room();
        FileId(id)
    }

    /// The file with the number `id`.
    pub fn find(&mut self, id: FileId) -> Option<Known> {
        self.uses += 1;
        let entry = self.files.get_mut(&id.0)?;
        entry.used = self.uses;
        Some(entry.file.clone())
    }

    /// The same, for who only says what it is called.
    #[must_use]
    pub fn peek(&self, id: FileId) -> Option<&Known> {
        self.files.get(&id.0).map(|entry| &entry.file)
    }

    /// The file with the number `id` is what `now` says from now on, and
    /// what is in a folder is where the folder is. In the Trash only what was
    /// put there has a number.
    pub fn moved(&mut self, id: FileId, now: Known) {
        let Some(was) = self.peek(id).cloned() else { return };
        let beneath: Vec<u32> = self
            .files
            .iter()
            .filter(|(_, entry)| entry.file.path != was.path && is_in(&entry.file.path, &was.path))
            .map(|(&id, _)| id)
            .collect();
        for inside in beneath {
            let Some(mut file) = self.drop(inside) else { continue };
            if now.thrown.is_none() && was.thrown.is_none() {
                file.path.replace_range(..was.path.len(), &now.path);
                self.put(inside, file);
            }
            self.keep(inside);
        }
        // Something may have had a number at the place it goes to.
        if let Some(&there) = self.of_path.get(&now.path).filter(|there| **there != id.0) {
            self.drop(there);
            self.keep(there);
        }
        self.drop(id.0);
        self.put(id.0, now);
        self.keep(id.0);
    }

    fn put(&mut self, id: u32, file: Known) {
        self.of_path.insert(file.path.clone(), id);
        self.uses += 1;
        self.files.insert(id, Entry { file, used: self.uses });
    }

    fn drop(&mut self, id: u32) -> Option<Known> {
        let file = self.files.remove(&id)?.file;
        if self.of_path.get(&file.path) == Some(&id) {
            self.of_path.remove(&file.path);
        }
        Some(file)
    }

    /// Takes the numbers that were not asked for longest, once there are too
    /// many.
    fn make_room(&mut self) {
        if self.files.len() <= MOST {
            return;
        }
        let mut used: Vec<(u64, u32)> =
            self.files.iter().map(|(&id, entry)| (entry.used, id)).collect();
        used.sort_unstable();
        let go = self.files.len() - MOST + GO;
        for (_, id) in used.into_iter().take(go) {
            self.drop(id);
            self.keep(id);
        }
    }

    /// Writes down what has the number `id` now.
    fn keep(&mut self, id: u32) {
        let line = Line { id, file: self.files.get(&id).map(|entry| entry.file.clone()) };
        let Some(kept) = &mut self.kept else { return };
        if kept.lines >= LINES {
            let path = kept.path.clone();
            return self.write_all(&path);
        }
        kept.lines += 1;
        if let Err(error) = write(&mut kept.file, [line]) {
            let path = kept.path.clone();
            self.lose(&path, &error);
        }
    }

    /// Writes the file with what there is now.
    fn write_all(&mut self, path: &Path) {
        // The last number stays the last, whatever has it.
        let none = (!self.files.contains_key(&self.last) && self.last > 0)
            .then_some(Line { id: self.last, file: None });
        let mut entries: Vec<(&u32, &Entry)> = self.files.iter().collect();
        entries.sort_unstable_by_key(|(_, entry)| entry.used);
        let lines =
            entries.into_iter().map(|(&id, entry)| Line { id, file: Some(entry.file.clone()) });
        let written = open_anew(path).and_then(|(new, mut file)| {
            write(&mut file, lines.chain(none))?;
            std::fs::rename(new, path)?;
            Ok(file)
        });
        match written {
            Ok(file) => {
                let lines = self.files.len();
                self.kept = Some(Kept { path: path.to_owned(), file, lines });
            }
            Err(error) => self.lose(path, &error),
        }
    }

    /// The numbers last until Atlas ends, since they cannot be written to
    /// `path` for `error`. What is there would give the next Atlas numbers
    /// that a client has for other files by then, so it says only where to
    /// go on, for which a full disk has the room that the rest leaves.
    fn lose(&mut self, path: &Path, error: &io::Error) {
        eprintln!("atlas: the numbers that AI clients have of files are not kept: {error}");
        self.kept = None;
        let _ = std::fs::remove_file(path.with_extension("new"));
        let line = Line { id: self.last.saturating_add(PAST), file: None };
        let written = File::create(path).and_then(|mut file| write(&mut file, [line]));
        if let Err(error) = written {
            eprintln!("atlas: writing {}: {error}", path.display());
        }
    }
}

/// A new file beside `path`, and its path.
fn open_anew(path: &Path) -> io::Result<(PathBuf, File)> {
    if let Some(folder) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    let new = path.with_extension("new");
    let mut options = OpenOptions::new();
    let file = options.write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    Ok((new, file))
}

fn write(file: &mut File, lines: impl IntoIterator<Item = Line>) -> io::Result<()> {
    let mut text = Vec::new();
    for line in lines {
        serde_json::to_writer(&mut text, &line)?;
        text.push(b'\n');
    }
    file.write_all(&text)
}

#[cfg(test)]
mod tests {
    use file_work::plan::Moment;

    use super::*;
    use crate::scratch::Scratch;

    fn seen(ino: u64) -> Option<Seen> {
        let at = Moment(1, 0);
        Some(Seen { dev: 1, ino, folder: false, size: 1, modified: at, changed: at })
    }

    fn path_of(numbers: &Numbers, id: FileId) -> Option<&str> {
        numbers.peek(id).map(|file| file.path.as_str())
    }

    #[test]
    fn a_file_keeps_its_number_and_another_in_its_place_gets_a_new_one() {
        let mut numbers = Numbers::default();
        let first = numbers.give(Known::at("/a/plan.txt", seen(7)));
        assert_eq!(numbers.give(Known::at("/a/plan.txt", seen(7))), first);
        let other = numbers.give(Known::at("/a/plan.txt", seen(8)));
        assert_ne!(other, first);
        assert_eq!(numbers.find(first), None);
        assert_eq!(path_of(&numbers, other), Some("/a/plan.txt"));
    }

    #[test]
    fn a_file_that_was_made_at_another_time_is_another() {
        let made = |at: Option<i64>| Known {
            made: at.map(|at| Moment(at, 0)),
            ..Known::at("/a/plan.txt", seen(7))
        };
        assert!(made(Some(1)).is(&made(Some(1))));
        assert!(!made(Some(1)).is(&made(Some(2))));
        // Not every drive says when.
        assert!(made(None).is(&made(Some(2))) && made(Some(1)).is(&made(None)));
    }

    #[test]
    fn numbers_follow_what_is_moved_with_all_that_is_in_it() {
        let mut numbers = Numbers::default();
        let [folder, inside, beside, there] =
            [("/a/letters", 1), ("/a/letters/one", 2), ("/a/letters 2", 3), ("/b/letters", 4)]
                .map(|(path, ino)| numbers.give(Known::at(path, seen(ino))));
        numbers.moved(folder, Known::at("/b/letters", seen(1)));
        assert_eq!(path_of(&numbers, folder), Some("/b/letters"));
        assert_eq!(path_of(&numbers, inside), Some("/b/letters/one"));
        assert_eq!(path_of(&numbers, beside), Some("/a/letters 2"));
        assert_eq!(path_of(&numbers, there), None);

        let thrown = Some(Thrown { from: "/b/letters".into() });
        numbers.moved(folder, Known { thrown, ..Known::at("/t/files/letters.2", None) });
        assert_eq!(numbers.peek(folder).map(Known::name), Some("letters"));
        assert_eq!(numbers.find(inside), None);
    }

    #[test]
    fn numbers_outlive_the_program_and_none_is_given_twice() {
        let scratch = Scratch::new();
        let path = PathBuf::from(scratch.path("own/numbers"));
        let mut numbers = Numbers::kept_at(&path);
        let [kept, gone] =
            ["/a", "/b"].map(|path| numbers.give(Known::at(path, seen(path.len() as u64))));
        numbers.moved(kept, Known::at("/c", seen(2)));
        let last = numbers.give(Known::at("/b", seen(9)));
        drop(numbers);
        // A line that was cut off as the disk was full.
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{\"id\":4,\"fi").unwrap();

        for _ in 0..2 {
            let mut numbers = Numbers::kept_at(&path);
            assert_eq!(path_of(&numbers, kept), Some("/c"));
            assert_eq!(numbers.find(gone), None);
            assert_eq!(path_of(&numbers, last), Some("/b"));
            assert_eq!(numbers.last, last.0);
        }
    }

    #[test]
    fn the_numbers_that_were_not_asked_for_longest_go_first() {
        let mut numbers = Numbers::default();
        let file = |number: usize| Known::at(format!("/{number}"), seen(number as u64));
        let first = numbers.give(file(0));
        let second = numbers.give(file(1));
        for number in 2..MOST {
            numbers.give(file(number));
        }
        assert!(numbers.find(first).is_some());
        let last = numbers.give(file(MOST));
        assert_eq!(numbers.files.len(), MOST - GO);
        assert!(numbers.find(first).is_some() && numbers.find(last).is_some());
        assert_eq!(numbers.find(second), None);
        assert_eq!(numbers.of_path.len(), numbers.files.len());
    }

    #[test]
    fn once_the_disk_is_full_the_next_start_goes_on_far_past_the_last_number() {
        let scratch = Scratch::of_alex();
        let path = PathBuf::from(scratch.path("run/numbers"));
        let mut numbers = Numbers::kept_at(&path);
        let first = numbers.give(Known::at("/a/plan.txt", seen(1)));
        let full = OpenOptions::new().write(true).open("/dev/full").unwrap();
        numbers.kept.as_mut().unwrap().file = full;
        let second = numbers.give(Known::at("/a/list.txt", seen(2)));
        assert_eq!(second, FileId(first.0 + 1));
        assert_eq!(numbers.give(Known::at("/a/more.txt", seen(3))), FileId(first.0 + 2));

        let mut next = Numbers::kept_at(&path);
        assert_eq!(next.find(first), None, "it may be another file by now");
        assert!(next.give(Known::at("/a/new.txt", seen(4))).0 > second.0 + PAST);
    }

    #[test]
    fn a_name_in_the_trash_is_free_for_another_file_once_it_was_emptied() {
        let thrown = |ino, from: &str| Known {
            thrown: Some(Thrown { from: from.into() }),
            ..Known::at("/t/files/plan.txt", seen(ino))
        };
        let mut numbers = Numbers::default();
        let first = numbers.give(thrown(1, "/a/plan.txt"));
        assert_eq!(numbers.give(thrown(1, "/a/plan.txt")), first);
        assert_ne!(numbers.give(thrown(2, "/a/plan.txt")), first);
        assert_eq!(numbers.find(first), None);
    }
}
