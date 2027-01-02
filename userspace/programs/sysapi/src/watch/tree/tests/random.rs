// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Random changes by two threads at once, held against an app that reads
//! again only what it is told. A plain listing of the folder is the judge.
//! `TREE_ROUNDS=20000 TREE_SEED=7` makes another and longer run.

use std::ffi::OsString;
use std::fs::File;
use std::os::unix::ffi::OsStringExt;
use std::thread;

use super::*;

/// The changes of one run while nothing else is asked for.
const ROUNDS: u64 = 600;
/// The changes of one thread between two looks at whether all was told.
const AT_ONCE: u64 = 100;
/// The deepest folder that a thread goes into.
const DEEPEST: usize = 7;

/// What is found at a path: a folder, or what a file or a link holds.
type Found = BTreeMap<PathBuf, Option<Vec<u8>>>;

/// A rule that depends on where a folder lies, and not on its name alone.
fn is_left_out(path: &Path) -> bool {
    path.ends_with("a/d")
}

/// Adds what is at `path` of `root` and below it, as far as it is there.
fn look(root: &Path, path: &Path, found: &mut Found) {
    if is_left_out(path) {
        return;
    }
    let full = root.join(path);
    let Ok(facts) = fs::symlink_metadata(&full) else { return };
    if !facts.is_dir() {
        let holds = if facts.is_symlink() {
            fs::read_link(&full).map(|to| to.into_os_string().into_vec())
        } else {
            fs::read(&full)
        };
        found.extend(holds.ok().map(|holds| (path.to_owned(), Some(holds))));
        return;
    }
    found.insert(path.to_owned(), None);
    for entry in fs::read_dir(full).into_iter().flatten().flatten() {
        look(root, &path.join(entry.file_name()), found);
    }
}

/// An app that shows a folder.
struct App {
    root: PathBuf,
    shown: Found,
    /// The folders it was told are not watched.
    unwatched: BTreeSet<PathBuf>,
}

impl App {
    fn new(root: &Path) -> App {
        let mut app = App { root: root.into(), shown: Found::new(), unwatched: BTreeSet::new() };
        app.read(Path::new(""));
        app
    }

    fn read(&mut self, path: &Path) {
        self.shown.retain(|shown, _| !shown.starts_with(path));
        // A path may lead through a link by the time it is read.
        let is_folder = |above: &Path| {
            fs::symlink_metadata(self.root.join(above)).is_ok_and(|found| found.is_dir())
        };
        if path.ancestors().skip(1).all(|above| is_folder(above) && !is_left_out(above)) {
            look(&self.root, path, &mut self.shown);
        }
    }

    fn hear(&mut self, changes: Vec<TreeChange>) {
        for change in changes {
            match change {
                TreeChange::Path(path) => self.read(&path),
                TreeChange::Again(path) => {
                    self.unwatched.retain(|unwatched| !unwatched.starts_with(&path));
                    self.read(&path);
                }
                TreeChange::Unwatched(path) => {
                    self.read(&path);
                    self.unwatched.insert(path);
                }
                TreeChange::Gone => panic!("the folder is there"),
            }
        }
    }

    /// Holds what it shows against the folder, once it read again what is
    /// not watched.
    fn judge(&mut self, when: &str) {
        for path in self.unwatched.clone() {
            self.read(&path);
        }
        let mut there = Found::new();
        look(&self.root, Path::new(""), &mut there);
        let paths: BTreeSet<&PathBuf> = there.keys().chain(self.shown.keys()).collect();
        let differs: Vec<_> =
            paths.into_iter().filter(|path| there.get(*path) != self.shown.get(*path)).collect();
        let extra = differs.iter().filter(|path| !there.contains_key(**path)).count();
        assert!(differs.is_empty(), "{when}: {extra} shown and gone, of {differs:?}");
    }
}

/// A program that changes files, by chance.
struct Program {
    root: PathBuf,
    outside: PathBuf,
    state: u64,
    /// Files that it keeps open.
    open: Vec<File>,
}

impl Program {
    fn below(&mut self, end: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        usize::try_from(self.state % end as u64).unwrap()
    }

    fn name(&mut self) -> OsString {
        match self.below(6) {
            // No UTF-8.
            5 => OsString::from_vec(vec![b'n', 0xff]),
            at => ["a", "b", "c", "d", "e"][at].into(),
        }
    }

    /// A folder that is there, or was a moment ago.
    fn folder(&mut self) -> PathBuf {
        let mut at = self.root.clone();
        for _ in 0..self.below(DEEPEST) {
            let below = at.join(self.name());
            if fs::symlink_metadata(&below).is_ok_and(|found| found.is_dir()) {
                at = below;
            }
        }
        at
    }

    fn path(&mut self) -> PathBuf {
        self.folder().join(self.name())
    }

    fn outside(&mut self) -> PathBuf {
        let name = self.name();
        self.outside.join(name)
    }

    /// Makes one change. Any may fail, as the other thread changes the same
    /// files.
    fn change(&mut self) {
        let path = self.path();
        let _ = match self.below(14) {
            0 => fs::create_dir(path),
            1 | 2 => File::options()
                .append(true)
                .create(true)
                .open(path)
                .and_then(|mut file| file.write_all(b"more")),
            3 | 4 => fs::rename(self.path(), path),
            5 => fs::remove_file(&path).or_else(|_| fs::remove_dir_all(&path)),
            6 => fs::create_dir_all(path.join("a/b/c")),
            // None leads out of the folder, where a change through it would
            // be one to somebody's files.
            7 => symlink([".", "a", "b/c"][self.below(3)], path),
            8 => fs::rename(path, self.outside()),
            9 => fs::rename(self.outside(), path),
            10 => self.unpack(&path),
            11 => File::create(path).map(|file| self.open.push(file)),
            12 => self.open.last_mut().map_or(Ok(()), |file| file.write_all(b"held")),
            _ => {
                if self.open.len() > 3 {
                    self.open.remove(0);
                }
                Ok(())
            }
        };
    }

    /// Makes a small tree, and gives its top another name half way.
    fn unpack(&mut self, top: &Path) -> io::Result<()> {
        fs::create_dir_all(top.join("b"))?;
        fs::write(top.join("b/c"), "one")?;
        let other = self.path();
        let top = if fs::rename(top, &other).is_ok() { other } else { top.into() };
        fs::create_dir_all(top.join("b/e/a"))?;
        fs::write(top.join("b/e/a/b"), "two")
    }
}

/// Runs `rounds` changes by chance from `seed` on, where at most `most`
/// folders are watched.
fn run(seed: u64, rounds: u64, most: usize) {
    let folder = Folder::new(&format!("chance-{seed}-{most}"));
    let outside = Folder::new(&format!("chance-other-{seed}-{most}"));
    folder.make("a/b");
    let mut tree = WatchTree::at_most(&folder.0, is_left_out, most).unwrap();
    let mut app = App::new(&folder.0);
    let mut programs = [1, 2].map(|one| Program {
        root: folder.0.clone(),
        outside: outside.0.clone(),
        state: (seed * 2 + one).wrapping_mul(0x9e37_79b9_7f4a_7c15),
        open: Vec::new(),
    });
    for part in 0..rounds.div_ceil(2 * AT_ONCE) {
        thread::scope(|scope| {
            let at_work = programs
                .each_mut()
                .map(|program| scope.spawn(move || (0..AT_ONCE).for_each(|_| program.change())));
            while !at_work.iter().all(thread::ScopedJoinHandle::is_finished) {
                app.hear(tree.changes().unwrap());
                if part % 5 == 4 {
                    // As when the kernel had no room for more events.
                    let lost = tree.watch.changes().unwrap();
                    if !lost.is_empty() {
                        tree.take(Changed::Any);
                    }
                }
                sleep(Duration::from_micros((seed + part) % 7 * 300));
            }
        });
        app.hear(heard(&mut tree));
        app.judge(&format!("seed {seed}, part {part}, {most} watches"));
        if most == usize::MAX {
            let folders =
                app.shown.iter().filter(|(_, holds)| holds.is_none()).map(|(path, _)| path);
            assert!(
                tree.folders.keys().eq(folders),
                "seed {seed}, part {part}: {:?} are watched, {:?} are not",
                tree.folders.keys(),
                tree.unwatched
            );
        }
    }
}

#[test]
fn an_app_that_reads_what_it_is_told_shows_what_is_there() {
    let number = |name| std::env::var(name).ok().and_then(|number| number.parse().ok());
    let rounds = number("TREE_ROUNDS").unwrap_or(ROUNDS);
    let seed = number("TREE_SEED").unwrap_or(1);
    for most in [usize::MAX, 6] {
        run(seed, rounds, most);
    }
}
