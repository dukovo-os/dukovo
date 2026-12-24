// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs a watch gives, as files of their own.
//!
//! Cargo writes each build over the last. Windows lets nobody write to a
//! program that runs, and elsewhere the lines of the code that a running
//! program is in would be looked up in the next one. So each build's
//! programs are copied to a folder of their own, and the last two are kept:
//! the program that runs and the one that takes its place. A build that gave
//! the same programs as the last is none of them.

use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use app_build::{Context, Error, Result};

/// The watches of one project at a time: a preview and a run, for each of a
/// few machines.
const WATCHES_MOST: usize = 16;
/// The builds whose programs are kept.
const KEPT: u64 = 2;
/// The file in a watch's folder that is locked while it is there.
const LOCK: &str = "lock";
/// How much of two programs is held against each other at a time.
const PIECE: usize = 64 << 10;
/// How long a copy may be busy after it was written.
const BUSY: Duration = Duration::from_secs(2);
/// How long a busy copy is let be before it is started again.
const PAUSE: Duration = Duration::from_millis(2);

/// The folder of one watch's programs, which goes with it.
#[derive(Debug)]
pub(crate) struct Kept {
    folder: PathBuf,
    count: u64,
    /// The copies of the last build's programs.
    last: Vec<PathBuf>,
    /// Locked for as long as the folder is this watch's.
    _lock: File,
}

impl Kept {
    /// A folder below `folder` that no other watch has.
    pub(crate) fn new(folder: &Path) -> Result<Kept> {
        for number in 0..WATCHES_MOST {
            let folder = folder.join(number.to_string());
            let making = || format!("making {}", folder.display());
            fs::create_dir_all(&folder).context(making)?;
            let lock = File::create(folder.join(LOCK)).context(making)?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(why)) => return Err(why).context(making),
            }
            let kept = Kept { folder, count: 0, last: Vec::new(), _lock: lock };
            // A watch that was killed left its own here.
            kept.empty();
            return Ok(kept);
        }
        Err(Error::new(format!("{WATCHES_MOST} others already follow this project")))
    }

    /// Copies `programs`, and gives the copies. If they are what was copied
    /// last, gives those copies and true. That Cargo had nothing to do would
    /// not tell: another `dukovo` may have built what this watch never gave.
    pub(crate) fn keep(&mut self, programs: &[PathBuf]) -> Result<(Vec<PathBuf>, bool)> {
        let same = |(program, copy): (&PathBuf, &PathBuf)| {
            program.file_name() == copy.file_name() && hold_the_same(program, copy).unwrap_or(false)
        };
        if programs.len() == self.last.len() && programs.iter().zip(&self.last).all(same) {
            return Ok((self.last.clone(), true));
        }
        self.count += 1;
        let folder = self.folder.join(self.count.to_string());
        fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        let copy = |program: &PathBuf| {
            let to = folder.join(program.file_name().unwrap_or_default());
            fs::copy(program, &to).context(|| format!("copying {}", program.display()))?;
            Ok(to)
        };
        let copies = programs.iter().map(copy).collect::<Result<Vec<_>>>()?;
        if let Some(old) = self.count.checked_sub(KEPT) {
            // One that still runs stays on Windows until the watch ends.
            let _ = fs::remove_dir_all(self.folder.join(old.to_string()));
        }
        self.last.clone_from(&copies);
        Ok((copies, false))
    }

    /// Takes away what is in the folder, but for the lock.
    fn empty(&self) {
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            if entry.file_name() != LOCK {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Starts `cmd`, whose program is such a copy. Linux runs no file that is
/// open for writing, and a process that another thread started while the copy
/// was written has it open until it runs a program of its own.
pub(crate) fn start(cmd: &mut Command) -> io::Result<Child> {
    let began = Instant::now();
    loop {
        match cmd.spawn() {
            Err(why) if why.kind() == io::ErrorKind::ExecutableFileBusy => {
                if began.elapsed() > BUSY {
                    return Err(why);
                }
                thread::sleep(PAUSE);
            }
            started => return started,
        }
    }
}

/// Whether the files `one` and `other` hold the same.
fn hold_the_same(one: &Path, other: &Path) -> io::Result<bool> {
    let (one, other) = (File::open(one)?, File::open(other)?);
    if one.metadata()?.len() != other.metadata()?.len() {
        return Ok(false);
    }
    let mut one = BufReader::with_capacity(PIECE, one);
    let mut other = BufReader::with_capacity(PIECE, other);
    loop {
        let (a, b) = (one.fill_buf()?, other.fill_buf()?);
        let count = a.len().min(b.len());
        if a[..count] != b[..count] {
            return Ok(false);
        }
        if count == 0 {
            return Ok(a.len() == b.len());
        }
        one.consume(count);
        other.consume(count);
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        // The locked file stays, so that no two watches lock two files of
        // one name.
        self.empty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;

    #[test]
    fn the_last_two_programs_are_kept_and_none_is_left_at_the_end() {
        let folder = Scratch::new("kept");
        folder.write("notes", "one");
        let program = [folder.at("notes")];
        let mut kept = Kept::new(&folder.at("watch")).unwrap();
        let (first, _) = kept.keep(&program).unwrap();
        folder.write("notes", "two");
        let (second, same) = kept.keep(&program).unwrap();
        assert!(!same);
        let text = |path: &[PathBuf]| fs::read_to_string(&path[0]).ok();
        assert_eq!(text(&first).as_deref(), Some("one"), "it may still run");
        assert_eq!(text(&second).as_deref(), Some("two"));
        for _ in 0..3 {
            assert_eq!(kept.keep(&program).unwrap(), (second.clone(), true));
        }
        assert!(text(&first).is_some(), "no program came after the second");
        folder.write("notes", "six");
        assert!(!kept.keep(&program).unwrap().1, "it is as long as the last");
        assert_eq!(text(&first), None);
        assert!(text(&second).is_some());
        drop(kept);
        assert_eq!(text(&second), None);
    }

    #[test]
    fn two_watches_of_a_project_have_a_folder_each() {
        let folder = Scratch::new("kept-two");
        folder.write("notes", "one");
        let mut one = Kept::new(&folder.at("watch")).unwrap();
        let (first, _) = one.keep(&[folder.at("notes")]).unwrap();
        let two = Kept::new(&folder.at("watch")).unwrap();
        assert!(first[0].is_file(), "the second took nothing of the first's");
        assert_ne!(one.folder, two.folder);
        drop(one);
        let three = Kept::new(&folder.at("watch")).unwrap();
        assert!(three.folder.ends_with("0"), "a folder is taken again");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_copy_that_something_still_holds_open_starts_once_it_is_let_go() {
        let folder = Scratch::new("kept-busy");
        let program = folder.at("echo");
        fs::copy("/bin/echo", &program).unwrap();
        let holds = File::options().append(true).open(&program).unwrap();
        let busy = Command::new(&program).spawn().map(drop).unwrap_err();
        assert_eq!(busy.kind(), io::ErrorKind::ExecutableFileBusy);
        let lets_go = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            drop(holds);
        });
        let mut child = start(&mut Command::new(&program)).unwrap();
        assert!(child.wait().unwrap().success());
        lets_go.join().unwrap();
    }
}
