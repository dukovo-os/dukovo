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
    /// Folders with all that is in them, but for what Git ignores.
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
    folders: BTreeSet<PathBuf>,
}

/// The followed files as they were at the last look.
#[derive(Debug)]
pub(crate) struct Files {
    followed: Followed,
    held: BTreeMap<PathBuf, Held>,
    folders: BTreeSet<PathBuf>,
    looked: SystemTime,
}

impl Files {
    /// The files of `followed` as they are.
    pub(crate) fn new(followed: Followed) -> Result<Files> {
        let (held, folders, looked) = (BTreeMap::new(), BTreeSet::new(), SystemTime::now());
        let mut files = Files { followed, held, folders, looked };
        files.look()?;
        Ok(files)
    }

    /// Looks as [`Self::look`] does, and follows `followed` from here on. A
    /// file that was not followed before is no change.
    pub(crate) fn follow(&mut self, followed: Followed) -> Result<Vec<Change>> {
        // What changed of the files followed until now is told, and what
        // the others hold is learned.
        let known: BTreeSet<PathBuf> = self.held.keys().cloned().collect();
        let before = std::mem::replace(&mut self.followed, followed);
        let mut changes = self.look()?;
        changes.retain(|change| known.contains(&change.path) || before.holds(&change.path));
        Ok(changes)
    }

    /// What is followed.
    pub(crate) fn followed(&self) -> &Followed {
        &self.followed
    }

    /// The folders the last look went through, whose notices say that the
    /// next one is worth it.
    pub(crate) fn folders(&self) -> &BTreeSet<PathBuf> {
        &self.folders
    }

    /// Whether the sizes and times are not those of the last look, which
    /// stays the last.
    pub(crate) fn differ(&self) -> Result<bool> {
        let walked = self.followed.walk()?.files;
        if walked.len() != self.held.len() {
            return Ok(true);
        }
        Ok(walked.iter().any(|path| {
            self.held.get(path).is_none_or(|held| {
                std::fs::metadata(path).is_ok_and(|meta| {
                    held.size != meta.len() || held.written != meta.modified().ok()
                })
            })
        }))
    }

    /// The files that hold something else than at the last look, by path.
    pub(crate) fn look(&mut self) -> Result<Vec<Change>> {
        let now = SystemTime::now();
        let walked = self.followed.walk()?;
        let mut held = BTreeMap::new();
        let mut changes = Vec::new();
        for path in walked.files {
            let before = self.held.get(&path);
            // One that went away since the walk is as one it did not meet.
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let (size, written) = (meta.len(), meta.modified().ok());
            let same = before.filter(|before| {
                let settled = written.is_some_and(|written| written + CLOCK_TICK < self.looked);
                before.size == size && before.written == written && settled
            });
            let content = same.map_or_else(|| read(&path, size, written), |same| same.content);
            if before.is_none_or(|before| before.content != content) {
                changes.push(Change {
                    path: path.clone(),
                    before: before.map(|before| before.content),
                    after: Some(content),
                    saved: self.saved(written, now),
                });
            }
            held.insert(path, Held { size, written, content });
        }
        for (path, before) in &self.held {
            if !held.contains_key(path) {
                let (before, after) = (Some(before.content), None);
                changes.push(Change { path: path.clone(), before, after, saved: now });
            }
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        self.held = held;
        self.folders = walked.folders;
        self.looked = now;
        Ok(changes)
    }

    /// When a file whose time is `written` was saved, for a look at `now`.
    /// A file that was moved here brings the time it was written at, which
    /// may be long ago, and a clock elsewhere may be ahead.
    fn saved(&self, written: Option<SystemTime>, now: SystemTime) -> SystemTime {
        written.filter(|written| (self.looked..=now).contains(written)).unwrap_or(now)
    }
}

impl Followed {
    /// Whether `path` is one of the files, or below one of the folders.
    pub(crate) fn holds(&self, path: &Path) -> bool {
        self.files.iter().any(|file| file == path)
            || self.folders.iter().any(|folder| path.starts_with(folder))
    }

    /// The files and folders there are.
    fn walk(&self) -> Result<Walked> {
        let mut walked = Walked::default();
        for folder in &self.folders {
            self.walk_in(folder, &mut walked)?;
        }
        for file in &self.files {
            walked.folders.extend(file.parent().filter(|folder| folder.is_dir()).map(Into::into));
            if file.is_file() {
                walked.files.insert(file.clone());
            }
        }
        Ok(walked)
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
                std::fs::read_dir(folder).context(|| format!("reading {}", folder.display()))?;
                continue;
            };
            let Some(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                walked.folders.insert(entry.into_path());
            } else if kind.is_file() || entry.path().is_file() {
                walked.files.insert(entry.into_path());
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
            let held: Vec<_> = files.held.keys().map(|path| path.file_name().unwrap()).collect();
            assert_eq!(held, [".gitignore", "config.toml", ".gitignore", "kept.rs"]);
        }
    }

    #[test]
    fn outside_a_repository_the_folders_above_ignore_nothing() {
        let folder = Scratch::new("files-above");
        folder.write(".gitignore", "*\n");
        folder.write("app/main.rs", "");
        let above = Followed { folders: vec![folder.path().join("app")], ..Followed::default() };
        assert_eq!(Files::new(above.clone()).unwrap().held.len(), 1);
        folder.write(".git/index", "");
        assert_eq!(Files::new(above).unwrap().held.len(), 0, "the repository's own does");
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
        let changes = files.follow(more).unwrap();
        assert_eq!(names(&folder, &changes), ["app/main.rs", "app/more.rs"]);
        folder.write("part/lib.rs", "two");
        folder.write("Cargo.toml", "two");
        assert_eq!(names(&folder, &files.look().unwrap()), ["Cargo.toml", "part/lib.rs"]);
        assert!(files.folders().contains(folder.path()), "for the file in it");
    }

    #[test]
    fn a_file_is_saved_at_its_time_unless_that_was_before_the_last_look() {
        let folder = Scratch::new("files-saved");
        let files = Files::new(followed(&folder)).unwrap();
        let now = files.looked + Duration::from_secs(10);
        let after = |seconds| files.looked + Duration::from_secs(seconds);
        assert_eq!(files.saved(Some(after(4)), now), after(4));
        assert_eq!(files.saved(Some(after(11)), now), now, "a clock that is ahead");
        assert_eq!(files.saved(Some(files.looked - CLOCK_TICK), now), now, "moved here");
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
