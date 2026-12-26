// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a project's files hold, and which of them hold something else than
//! at the last look.
//!
//! A look walks the followed folders anew. The system's notices only say
//! that a look is worth it, so nothing hangs on what each system tells of a
//! file that is moved, replaced or written in place. A file is read again
//! where its size or time differ, and has changed if its content did: a
//! file that is saved as it was is no change.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use app_build::{Context, Error, Result};
use ignore::WalkBuilder;
use sha2::{Digest, Sha256};

/// The most files and folders followed: ten times what the largest
/// projects with an app of one developer hold.
const ENTRIES_MOST: usize = 100_000;
/// A file above this size is told by its size and time alone. Code is far
/// below it, and what is above is pictures and sound, of which a project may
/// hold more than can be read before each build.
const READ_MOST: u64 = 1 << 20;
/// The coarsest clock files get their times from, which is FAT's. A file
/// written this shortly before a look may be written again with the same
/// time.
const CLOCK_TICK: Duration = Duration::from_secs(2);
/// How far the clock of the other systems' files is behind at most: each
/// counts at the beat of its timer, which is 15.6 ms on Windows.
pub(crate) const FINE_TICK: Duration = Duration::from_millis(20);
/// What is saved within this time of the last file is one change with it: an
/// editor that saves all its files, or a tool that writes several. A file
/// that changed this shortly before it was read may be half saved, as most
/// programs empty a file and then write it.
pub(crate) const QUIET: Duration = Duration::from_millis(50);

/// What a file holds, as far as telling it from what it held before goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Content {
    /// The SHA-256 of all of it.
    Sum([u8; 32]),
    /// The size and time of a file above [`READ_MOST`], or of one that
    /// cannot be read.
    Unread(u64, Option<SystemTime>),
}

/// A file as the last look found it.
#[derive(Clone, Copy, Debug)]
struct Held {
    size: u64,
    written: Option<SystemTime>,
    content: Content,
}

/// A file that holds something else than at the last look. None is a file
/// that is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) path: PathBuf,
    pub(crate) before: Option<Content>,
    pub(crate) after: Option<Content>,
    /// When it was saved.
    pub(crate) saved: SystemTime,
}

/// What is followed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Followed {
    /// Folders with all that is in them, but for what Git ignores. The
    /// first has the project, which there is none without; the others may go
    /// away, as a crate does that is moved.
    pub(crate) folders: Vec<PathBuf>,
    /// Files outside of those folders.
    pub(crate) files: Vec<PathBuf>,
    /// Folders in [`Self::folders`] that are passed over: those builds
    /// write to.
    pub(crate) not: Vec<PathBuf>,
}

/// What a walk met.
#[derive(Debug, Default)]
struct Walked {
    files: BTreeSet<PathBuf>,
    /// Those of them that are in none of the folders, or that Git ignores.
    named: BTreeSet<PathBuf>,
    folders: BTreeSet<PathBuf>,
    /// Whether one of the followed folders is not there.
    lacks_one: bool,
}

/// What a look found, which is the last one once it is kept
/// ([`Files::keep`]).
#[derive(Debug)]
pub(crate) struct Found {
    changes: Vec<Change>,
    held: BTreeMap<PathBuf, Held>,
    /// Those that are held only since [`Followed::files`] names them.
    named: BTreeSet<PathBuf>,
    folders: BTreeSet<PathBuf>,
    lacks_a_folder: bool,
    looked: SystemTime,
    /// Whether a file changed less than [`QUIET`] before it was read, so
    /// that who saves it may be halfway.
    pub(crate) is_being_saved: bool,
}

/// The followed files as they were at the last look.
#[derive(Debug)]
pub(crate) struct Files {
    followed: Followed,
    last: Found,
}

impl Files {
    /// The files of `followed` as they are.
    pub(crate) fn new(followed: Followed) -> Result<Files> {
        let none = Found {
            changes: Vec::new(),
            held: BTreeMap::new(),
            named: BTreeSet::new(),
            folders: BTreeSet::new(),
            lacks_a_folder: false,
            looked: SystemTime::now(),
            is_being_saved: false,
        };
        let mut files = Files { followed, last: none };
        files.look()?;
        Ok(files)
    }

    /// Looks as [`Self::look`] does, and follows `followed` from here on. A
    /// file that was not followed before is no change, but for one that was
    /// written after the time that `since` gives for it, and neither is one
    /// that is not from now on.
    pub(crate) fn follow(
        &mut self,
        followed: Followed,
        since: impl Fn(&Path) -> Option<SystemTime>,
    ) -> Result<Vec<Change>> {
        // What changed of the files followed until now is told, and what
        // the others hold is learned.
        let known: BTreeSet<PathBuf> = self.last.held.keys().cloned().collect();
        let before = std::mem::replace(&mut self.followed, followed);
        let mut changes = self.look()?;
        let now = &self.followed;
        changes.retain(|Change { path, .. }| {
            // One that is named by itself from now on was met by no walk.
            let was_met = before.holds(path) && !now.files.contains(path);
            let written = self.last.held.get(path).and_then(|held| held.written);
            let is_newer =
                written.zip(since(path)).is_some_and(|(at, since)| may_be_since(at, since));
            now.holds(path) && (known.contains(path) || was_met || is_newer)
        });
        Ok(changes)
    }

    /// What is followed.
    pub(crate) fn followed(&self) -> &Followed {
        &self.followed
    }

    /// Whether the last look met `path` in one of the folders. It does not
    /// where a link to a folder is on the way, or where Git ignores it.
    pub(crate) fn met(&self, path: &Path) -> bool {
        self.last.held.contains_key(path) && !self.last.named.contains(path)
    }

    /// The folders the last look went through, whose notices say that the
    /// next one is worth it.
    pub(crate) fn folders(&self) -> &BTreeSet<PathBuf> {
        &self.last.folders
    }

    /// Whether a followed folder was not there at the last look. Nothing gives
    /// notice when it comes back.
    pub(crate) fn lacks_a_folder(&self) -> bool {
        self.last.lacks_a_folder
    }

    /// Whether the sizes and times are not those of the last look, which
    /// stays the last.
    pub(crate) fn differ(&self) -> Result<bool> {
        let walked = self.followed.walk()?.files;
        if walked.len() != self.last.held.len() {
            return Ok(true);
        }
        Ok(walked.iter().any(|path| {
            self.last.held.get(path).is_none_or(|held| {
                std::fs::metadata(path).is_ok_and(|meta| {
                    held.size != meta.len() || held.written != meta.modified().ok()
                })
            })
        }))
    }

    /// The files that hold something else than at the last look, by path.
    pub(crate) fn look(&mut self) -> Result<Vec<Change>> {
        let found = self.found()?;
        Ok(self.keep(found))
    }

    /// Makes the look that `found` is of the last. Gives what changed.
    pub(crate) fn keep(&mut self, mut found: Found) -> Vec<Change> {
        let changes = std::mem::take(&mut found.changes);
        self.last = found;
        changes
    }

    /// Looks, and leaves the last look the last.
    pub(crate) fn found(&self) -> Result<Found> {
        let now = SystemTime::now();
        let walked = self.followed.walk()?;
        let mut held = BTreeMap::new();
        let mut changes = Vec::new();
        let mut is_being_saved = false;
        for path in walked.files {
            let before = self.last.held.get(&path);
            // One that went away since the walk is as one it did not meet.
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let (size, written) = (meta.len(), meta.modified().ok());
            let same = before.filter(|before| {
                // Nothing can be added to the last time there is, which a
                // file may have too.
                let tick = written.and_then(|written| written.checked_add(CLOCK_TICK));
                let settled = tick.is_some_and(|tick| tick < self.last.looked);
                before.size == size && before.written == written && settled
            });
            let content = same.map_or_else(|| read(&path, size, written), |same| same.content);
            if before.is_none_or(|before| before.content != content) {
                is_being_saved |= was_just_written(&path);
                changes.push(Change {
                    path: path.clone(),
                    before: before.map(|before| before.content),
                    after: Some(content),
                    saved: self.saved(written, now),
                });
            }
            held.insert(path, Held { size, written, content });
        }
        for (path, before) in &self.last.held {
            if !held.contains_key(path) {
                // Some editors move the file aside and write another.
                is_being_saved |= path.parent().is_some_and(was_just_written);
                let (before, after) = (Some(before.content), None);
                changes.push(Change { path: path.clone(), before, after, saved: now });
            }
        }
        if !changes.is_empty() {
            // One that goes away during a look takes its files with it, and
            // that is no change of them.
            self.followed.project_is_there()?;
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Found {
            changes,
            held,
            named: walked.named,
            folders: walked.folders,
            lacks_a_folder: walked.lacks_one,
            looked: now,
            is_being_saved,
        })
    }

    /// When a file whose time is `written` was saved, for a look at `now`.
    /// A file that was moved here brings the time it was written at, which
    /// may be long ago, and a clock elsewhere may be ahead.
    fn saved(&self, written: Option<SystemTime>, now: SystemTime) -> SystemTime {
        written.filter(|written| (self.last.looked..=now).contains(written)).unwrap_or(now)
    }
}

impl Walked {
    /// Takes in the file `path`, which a link may be on the way to: what
    /// changes behind one gives notice in the real folder of the file.
    fn meet(&mut self, path: PathBuf) {
        if path.ancestors().any(Path::is_symlink) {
            let real = path.canonicalize().ok();
            self.folders.extend(real.and_then(|real| real.parent().map(Into::into)));
        }
        self.files.insert(path);
    }
}

impl Followed {
    /// Whether `path` is one of the files, or below one of the folders and
    /// not passed over.
    pub(crate) fn holds(&self, path: &Path) -> bool {
        let is_in = |folders: &[PathBuf]| folders.iter().any(|folder| path.starts_with(folder));
        self.files.iter().any(|file| file == path) || (is_in(&self.folders) && !is_in(&self.not))
    }

    /// The files and folders there are.
    fn walk(&self) -> Result<Walked> {
        let mut walked = Walked::default();
        for (number, folder) in self.folders.iter().enumerate() {
            if number > 0 && !folder.is_dir() {
                walked.lacks_one = true;
                continue;
            }
            self.walk_in(folder, &mut walked)?;
        }
        for file in &self.files {
            walked.folders.extend(file.parent().filter(|folder| folder.is_dir()).map(Into::into));
            if file.is_file() && !walked.files.contains(file) {
                walked.named.insert(file.clone());
                walked.meet(file.clone());
            }
        }
        Ok(walked)
    }

    /// That the project's folder can be read.
    fn project_is_there(&self) -> Result<()> {
        self.folders.first().map_or(Ok(()), |folder| is_there(folder))
    }

    fn walk_in(&self, folder: &Path, walked: &mut Walked) -> Result<()> {
        // Outside a repository the project's own `.gitignore` counts, and
        // none of the folders above it: one in a home folder is about
        // something else.
        let in_repository = folder.ancestors().any(|above| above.join(".git").exists());
        let not = self.not.clone();
        let entries = WalkBuilder::new(folder)
            .hidden(false)
            .ignore(false)
            .parents(in_repository)
            .require_git(in_repository)
            .filter_entry(move |entry| {
                entry.file_name() != ".git" && !not.iter().any(|not| not == entry.path())
            })
            .build();
        for entry in entries {
            // A folder that cannot be read, or went away, has nothing to
            // follow. Without the project's own there is no project.
            let Ok(entry) = entry else {
                is_there(folder)?;
                continue;
            };
            let Some(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                walked.folders.insert(entry.into_path());
            } else if kind.is_file() {
                walked.files.insert(entry.into_path());
            } else if entry.path().is_file() {
                walked.meet(entry.into_path());
            }
            if walked.files.len() + walked.folders.len() > ENTRIES_MOST {
                return Err(Error::new(format!(
                    "{} holds more than {ENTRIES_MOST} files",
                    folder.display()
                ))
                .hint("Name in `.gitignore` what is not the app's own, and it is passed over."));
            }
        }
        Ok(())
    }
}

/// That `folder` can be read.
fn is_there(folder: &Path) -> Result<()> {
    std::fs::read_dir(folder).context(|| format!("reading {}", folder.display())).map(drop)
}

/// Whether the file or folder at `path` changed less than [`QUIET`] ago. One
/// whose clock is ahead of this computer's did not.
fn was_just_written(path: &Path) -> bool {
    let written = std::fs::metadata(path).and_then(|meta| meta.modified());
    let age = written.ok().and_then(|written| SystemTime::now().duration_since(written).ok());
    age.is_some_and(|age| age < QUIET)
}

/// The time by the clock that gives the files in `folder` theirs. For a folder
/// that is shared it is that of another computer.
pub(crate) fn now_in(folder: &Path) -> SystemTime {
    let file = folder.join(format!("dukovo-clock.{}", std::process::id()));
    // It alone: the folder of a project that went away is not made again.
    let _ = std::fs::create_dir(folder);
    let written = std::fs::write(&file, []).and_then(|()| std::fs::metadata(&file)?.modified());
    let _ = std::fs::remove_file(&file);
    written.unwrap_or_else(|_| SystemTime::now())
}

/// Whether a file with the time `written` may have been written `since` that
/// time, by a clock that may be behind.
fn may_be_since(written: SystemTime, since: SystemTime) -> bool {
    let after = written.duration_since(SystemTime::UNIX_EPOCH);
    let counts_seconds = after.is_ok_and(|after| after.subsec_nanos() == 0);
    let tick = if counts_seconds { CLOCK_TICK } else { FINE_TICK };
    written.checked_add(tick).is_none_or(|last| last > since)
}

/// What the file at `path` holds, whose size and time are as given.
fn read(path: &Path, size: u64, written: Option<SystemTime>) -> Content {
    let sum = || -> io::Result<Content> {
        let mut file = File::open(path)?.take(READ_MOST);
        let mut sum = Sha256::new();
        let mut piece = [0; 16 << 10];
        loop {
            match file.read(&mut piece) {
                Ok(0) => return Ok(Content::Sum(sum.finalize().into())),
                Ok(count) => sum.update(&piece[..count]),
                Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
                Err(why) => return Err(why),
            }
        }
    };
    if size > READ_MOST {
        return Content::Unread(size, written);
    }
    sum().unwrap_or(Content::Unread(size, written))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::Scratch;

    fn followed(folder: &Scratch) -> Followed {
        Followed { folders: vec![folder.path().into()], ..Followed::default() }
    }

    fn names(folder: &Scratch, changes: &[Change]) -> Vec<String> {
        let below = |change: &Change| {
            let path = change.path.strip_prefix(folder.path()).unwrap();
            path.display().to_string().replace('\\', "/")
        };
        changes.iter().map(below).collect()
    }

    #[test]
    fn a_file_that_is_written_made_moved_or_taken_away_is_a_change() {
        let folder = Scratch::new("files-changes");
        folder.write("src/main.rs", "fn main() {}");
        folder.write("src/a.rs", "");
        let mut files = Files::new(followed(&folder)).unwrap();
        assert_eq!(files.look().unwrap(), []);
        folder.write("src/main.rs", "fn main() { }");
        folder.write("src/b/c.rs", "");
        fs::remove_file(folder.path().join("src/a.rs")).unwrap();
        let changes = files.look().unwrap();
        assert_eq!(names(&folder, &changes), ["src/a.rs", "src/b/c.rs", "src/main.rs"]);
        assert_eq!((changes[0].after, changes[1].before), (None, None));
        assert!(changes[2].before.is_some() && changes[2].after.is_some());
        fs::rename(folder.path().join("src/b"), folder.path().join("src/d")).unwrap();
        assert_eq!(names(&folder, &files.look().unwrap()), ["src/b/c.rs", "src/d/c.rs"]);
        assert_eq!(files.look().unwrap(), []);
    }

    #[test]
    fn a_look_says_whether_a_file_is_being_saved_and_is_the_last_once_it_is_kept() {
        let folder = Scratch::new("files-saving");
        folder.write("src/main.rs", "one");
        folder.write("src/a.rs", "one");
        let mut files = Files::new(followed(&folder)).unwrap();
        std::thread::sleep(2 * QUIET);
        assert!(!files.found().unwrap().is_being_saved, "nothing changed");
        let mut being_written = File::create(folder.at("src/main.rs")).unwrap();
        let found = files.found().unwrap();
        assert!(found.is_being_saved && found.changes.len() == 1);
        std::io::Write::write_all(&mut being_written, b"two").unwrap();
        std::thread::sleep(2 * QUIET);
        let found = files.found().unwrap();
        assert!(!found.is_being_saved, "it is saved by now");
        assert_eq!(names(&folder, &files.keep(found)), ["src/main.rs"]);
        assert_eq!(files.look().unwrap(), [], "the look that was kept is the last");
        fs::rename(folder.at("src/a.rs"), folder.path().join("a.rs~")).unwrap();
        assert!(files.found().unwrap().is_being_saved, "it is moved aside");
    }

    /// A file that is open keeps its folder from being moved on Windows.
    #[cfg(unix)]
    #[test]
    fn a_project_that_goes_away_during_a_look_is_gone_and_not_changed() {
        let folder = Scratch::new("files-going");
        (0..50).for_each(|number| folder.write(&format!("src/{number}.rs"), "one"));
        let aside = folder.path().with_extension("aside");
        let mut files = Files::new(followed(&folder)).unwrap();
        // Each at another moment of the look, which takes about as long as
        // the last of them waits.
        for wait in (0..2000).step_by(10).map(Duration::from_micros) {
            let changes = std::thread::scope(|scope| {
                let look = scope.spawn(|| files.look());
                std::thread::sleep(wait);
                fs::rename(folder.path(), &aside).unwrap();
                look.join().unwrap()
            });
            assert!(changes.is_err() || changes.is_ok_and(|changes| changes.is_empty()));
            fs::rename(&aside, folder.path()).unwrap();
        }
        assert_eq!(files.look().unwrap(), []);
    }

    #[test]
    fn a_file_that_is_saved_as_it_was_is_no_change() {
        let folder = Scratch::new("files-same");
        folder.write("main.rs", "fn main() {}");
        let mut files = Files::new(followed(&folder)).unwrap();
        let old = SystemTime::now() - Duration::from_secs(600);
        File::options()
            .write(true)
            .open(folder.path().join("main.rs"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(files.differ().unwrap(), "its time is another");
        assert_eq!(files.look().unwrap(), []);
        assert!(!files.differ().unwrap());
    }

    #[test]
    fn two_saves_in_one_tick_of_the_files_clock_are_told_apart() {
        let folder = Scratch::new("files-tick");
        let path = folder.path().join("main.rs");
        let at = SystemTime::now();
        let save = |text: &str| {
            fs::write(&path, text).unwrap();
            File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
        };
        save("one");
        let mut files = Files::new(followed(&folder)).unwrap();
        save("two");
        assert_eq!(files.look().unwrap().len(), 1);
    }

    #[test]
    fn what_git_ignores_and_builds_write_is_passed_over() {
        let folder = Scratch::new("files-ignored");
        for path in [".git/index", "target/debug/a.o", "notes.log", "deep/notes.log", "kept.rs"] {
            folder.write(path, "");
        }
        folder.write(".gitignore", "*.log\n");
        folder.write("deep/.gitignore", "secret.rs\n");
        folder.write("deep/secret.rs", "");
        folder.write("deep/.cargo/config.toml", "");
        let not = vec![folder.path().join("target")];
        for repository in [true, false] {
            if !repository {
                fs::remove_dir_all(folder.path().join(".git")).unwrap();
            }
            let followed = Followed { not: not.clone(), ..followed(&folder) };
            let files = Files::new(followed).unwrap();
            let held: Vec<_> =
                files.last.held.keys().map(|path| path.file_name().unwrap()).collect();
            assert_eq!(held, [".gitignore", "config.toml", ".gitignore", "kept.rs"]);
        }
    }

    #[test]
    fn outside_a_repository_the_folders_above_ignore_nothing() {
        let folder = Scratch::new("files-above");
        folder.write(".gitignore", "*\n");
        folder.write("app/main.rs", "");
        let above = Followed { folders: vec![folder.path().join("app")], ..Followed::default() };
        assert_eq!(Files::new(above.clone()).unwrap().last.held.len(), 1);
        folder.write(".git/index", "");
        assert_eq!(Files::new(above).unwrap().last.held.len(), 0, "the repository's own does");
    }

    #[test]
    fn what_is_followed_from_now_on_is_no_change_and_what_was_is_told() {
        let folder = Scratch::new("files-follow");
        folder.write("app/main.rs", "one");
        folder.write("part/lib.rs", "one");
        folder.write("Cargo.toml", "one");
        let app = vec![folder.path().join("app")];
        let mut files =
            Files::new(Followed { folders: app.clone(), ..Followed::default() }).unwrap();
        folder.write("app/main.rs", "two");
        folder.write("app/more.rs", "two");
        let more = Followed {
            folders: vec![app[0].clone(), folder.path().join("part")],
            files: vec![folder.path().join("Cargo.toml")],
            not: Vec::new(),
        };
        let changes = files.follow(more, |_| None).unwrap();
        assert_eq!(names(&folder, &changes), ["app/main.rs", "app/more.rs"]);
        folder.write("part/lib.rs", "two");
        folder.write("Cargo.toml", "two");
        assert_eq!(names(&folder, &files.look().unwrap()), ["Cargo.toml", "part/lib.rs"]);
        assert!(files.folders().contains(folder.path()), "for the file in it");
    }

    #[test]
    fn what_was_written_since_a_time_is_a_change_though_it_was_not_followed() {
        let folder = Scratch::new("files-since");
        folder.write("app/main.rs", "one");
        let since = SystemTime::now();
        let write = |file: &str, written: SystemTime| {
            folder.write(file, "one");
            let file = File::options().write(true).open(folder.at(file)).unwrap();
            file.set_modified(written).unwrap();
        };
        write("old", since - Duration::from_secs(1));
        write("new", since + Duration::from_secs(1));
        let mut files =
            Files::new(Followed { folders: vec![folder.at("app")], ..Followed::default() })
                .unwrap();
        let named = vec![folder.at("old"), folder.at("new")];
        let named = Followed { files: named, ..files.followed().clone() };
        let changes = files.follow(named, |_| Some(since)).unwrap();
        assert_eq!(names(&folder, &changes), ["new"]);
        assert!(changes[0].before.is_none() && changes[0].after.is_some());
    }

    #[test]
    fn a_files_clock_may_be_behind_by_as_much_as_it_counts_in() {
        let at = |millis| SystemTime::UNIX_EPOCH + Duration::from_millis(millis);
        assert!(may_be_since(at(10_250), at(10_260)) && !may_be_since(at(10_250), at(10_280)));
        assert!(may_be_since(at(10_000), at(11_900)) && !may_be_since(at(10_000), at(12_100)));
        assert!(may_be_since(at(10_250), at(9_000)));
    }

    #[test]
    fn what_is_followed_no_more_is_no_change() {
        let folder = Scratch::new("files-less");
        folder.write("app/main.rs", "one");
        folder.write("app/other/main.rs", "one");
        folder.write("part/lib.rs", "one");
        let folders = vec![folder.at("app"), folder.at("part")];
        let mut files = Files::new(Followed { folders, ..Followed::default() }).unwrap();
        folder.write("app/main.rs", "two");
        fs::remove_file(folder.at("part/lib.rs")).unwrap();
        let less = Followed {
            folders: vec![folder.at("app")],
            files: Vec::new(),
            not: vec![folder.at("app/other")],
        };
        assert_eq!(names(&folder, &files.follow(less, |_| None).unwrap()), ["app/main.rs"]);
    }

    #[test]
    fn a_crates_folder_may_go_away_and_the_projects_own_may_not() {
        let folder = Scratch::new("files-lack");
        folder.write("app/main.rs", "one");
        folder.write("part/lib.rs", "one");
        let folders = vec![folder.at("app"), folder.at("part")];
        let mut files = Files::new(Followed { folders, ..Followed::default() }).unwrap();
        assert!(!files.lacks_a_folder());
        fs::remove_dir_all(folder.at("part")).unwrap();
        assert_eq!(names(&folder, &files.look().unwrap()), ["part/lib.rs"]);
        assert!(files.lacks_a_folder());
        fs::remove_dir_all(folder.at("app")).unwrap();
        assert!(files.look().unwrap_err().message.starts_with("reading "));
    }

    #[cfg(unix)]
    #[test]
    fn a_walk_goes_through_no_link_and_a_linked_file_has_its_own_folder_followed() {
        let folder = Scratch::new("files-links");
        folder.write("app/main.rs", "");
        folder.write("a/file.rs", "");
        folder.write("b/more.rs", "");
        std::os::unix::fs::symlink(folder.at("a/file.rs"), folder.at("app/file.rs")).unwrap();
        std::os::unix::fs::symlink(folder.at("b"), folder.at("app/b")).unwrap();
        let app = Followed { folders: vec![folder.at("app")], ..Followed::default() };
        let mut files = Files::new(app.clone()).unwrap();
        for (name, met) in [
            ("app/main.rs", true),
            ("app/file.rs", true),
            ("app/b/more.rs", false),
            ("a/file.rs", false),
        ] {
            assert_eq!(files.met(&folder.at(name)), met, "{name}");
        }
        assert_eq!(*files.folders(), [folder.at("a"), folder.at("app")].into());
        let named = Followed { files: vec![folder.at("app/b/more.rs")], ..app };
        assert_eq!(files.follow(named, |_| None).unwrap(), [], "it is no new file");
        assert!(files.folders().contains(&folder.at("b")));
        assert!(!files.met(&folder.at("app/b/more.rs")), "it is followed by its name");
        folder.write("b/more.rs", "two");
        assert_eq!(names(&folder, &files.look().unwrap()), ["app/b/more.rs"]);
    }

    #[test]
    fn a_file_may_have_the_last_time_there_is() {
        let folder = Scratch::new("files-time");
        folder.write("main.rs", "one");
        // Each system has its own, and most file systems a nearer one.
        let last = (0..64).rev().fold(SystemTime::UNIX_EPOCH, |last, bit| {
            last.checked_add(Duration::from_secs(1 << bit)).unwrap_or(last)
        });
        assert_eq!(last.checked_add(CLOCK_TICK), None);
        let _ = File::options().write(true).open(folder.at("main.rs")).unwrap().set_modified(last);
        let mut files = Files::new(followed(&folder)).unwrap();
        assert_eq!(files.look().unwrap(), []);
    }

    #[test]
    fn a_file_is_saved_at_its_time_unless_that_was_before_the_last_look() {
        let folder = Scratch::new("files-saved");
        let files = Files::new(followed(&folder)).unwrap();
        let now = files.last.looked + Duration::from_secs(10);
        let after = |seconds| files.last.looked + Duration::from_secs(seconds);
        assert_eq!(files.saved(Some(after(4)), now), after(4));
        assert_eq!(files.saved(Some(after(11)), now), now, "a clock that is ahead");
        assert_eq!(files.saved(Some(files.last.looked - CLOCK_TICK), now), now, "moved here");
        assert_eq!(files.saved(None, now), now);
    }

    #[test]
    fn a_folder_that_is_gone_is_an_error() {
        let folder = Scratch::new("files-gone");
        let mut files = Files::new(followed(&folder)).unwrap();
        fs::remove_dir_all(folder.path()).unwrap();
        assert!(files.look().unwrap_err().message.starts_with("reading "));
    }
}
