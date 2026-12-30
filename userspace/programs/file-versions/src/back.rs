// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work that puts versions back.
//!
//! docd(8) does it, as it does all work on files: it can be stopped and
//! undone, and what is there now goes to the Trash. Nothing is ever taken
//! out of a snapshot; what is put back is a copy.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use file_work::plan::Item;
use file_work::said::{Answer, Choice, Clash};

/// What docd is asked for to put versions back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Back {
    /// The folders that the versions were in and that are gone, each made
    /// [alone](Item::alone) from the one in the snapshot, with its rights.
    /// Often there are none.
    pub folders: Vec<Item>,
    /// The versions.
    pub copies: Vec<Item>,
}

impl Back {
    /// What one job with [`Act::Copy`] is asked for: the folders before what
    /// comes into them.
    ///
    /// [`Act::Copy`]: file_work::plan::Act::Copy
    #[must_use]
    pub fn items(self) -> Vec<Item> {
        let mut items = self.folders;
        items.extend(self.copies);
        items
    }
}

/// The work that puts each version, the first of a pair, back to its place,
/// the second.
///
/// # Errors
///
/// What the system says when it cannot be told which folders are gone, and
/// [`ErrorKind::InvalidFilename`] for a name that is not text.
pub fn put_back(versions: &[(PathBuf, PathBuf)]) -> io::Result<Back> {
    // A folder comes before what is in it, by the order of their paths.
    let mut gone = BTreeMap::new();
    for (was, to) in versions {
        for (was, folder) in was.ancestors().zip(to.ancestors()).skip(1) {
            if gone.contains_key(folder) || is_there(folder)? {
                break;
            }
            gone.insert(folder, was);
        }
    }
    let folders = gone
        .into_iter()
        .map(|(folder, was)| Ok(Item { alone: true, ..Item::going(text(was)?, text(folder)?) }));
    let copies = versions.iter().map(|(was, to)| Ok(Item::going(text(was)?, text(to)?)));
    Ok(Back {
        folders: folders.collect::<io::Result<_>>()?,
        copies: copies.collect::<io::Result<_>>()?,
    })
}

fn is_there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn text(path: &Path) -> io::Result<&str> {
    path.to_str().ok_or_else(|| ErrorKind::InvalidFilename.into())
}

/// The answer to `clashes`, the names that are taken where versions go
/// back to. The person asked for this very thing, so what is there gives way
/// with no more questions, but only to the Trash: `None`, for the person to
/// be asked, if any of it would be gone for good.
#[must_use]
pub fn answer(clashes: &[Clash]) -> Option<Answer> {
    clashes.iter().all(|clash| clash.trash).then(|| Answer {
        rows: Vec::new(),
        unchosen: Vec::new(),
        others: Choice::Replace,
        leave_same: true,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use file_job::engine::Job;
    use file_job::system::System;
    use file_job::talk::Talk;
    use file_work::plan::{Act, Moment, Person, Plan, Step, Word};
    use file_work::said::{How, Report, Side};

    use super::*;
    use crate::scratch::Scratch;

    /// Answers a job as whoever puts something back does.
    #[derive(Default)]
    struct Asker {
        said: Vec<Report>,
        clashes: Vec<Clash>,
        is_asked: bool,
    }

    impl Talk for Asker {
        fn say(&mut self, report: Report) {
            if let Report::Clashes { rows, more } = &report {
                self.clashes.extend(rows.iter().cloned());
                self.is_asked = !more;
            }
            self.said.push(report);
        }

        fn heard(&mut self) -> Option<Word> {
            None
        }

        fn hear(&mut self, _: Option<Duration>) -> Option<Word> {
            assert!(std::mem::take(&mut self.is_asked), "it waits for nothing: {:?}", self.said);
            answer(&self.clashes).map(Word::Answer)
        }

        fn elapsed(&self) -> Duration {
            Duration::ZERO
        }
    }

    /// Has a job do `act` with `items` in the home folder `now`, and gives
    /// its steps, for an undo.
    fn job(scratch: &Scratch, act: Act, items: &[Item], steps: Vec<Step>) -> Vec<Step> {
        let home = scratch.now("").to_str().unwrap().trim_end_matches('/').to_owned();
        let person = Person { uid: sysapi::process::uid(), home };
        let mut asker = Asker::default();
        Job::new(&System, &mut asker, &Plan::new(act, person)).run(items, steps);
        let Some(Report::Ended(end)) = asker.said.last() else { panic!("{:?}", asker.said) };
        assert_eq!((end.how, end.left), (How::Done, 0), "{:?}", asker.said);
        let steps = asker.said.into_iter().filter_map(|report| match report {
            Report::Steps(steps) => Some(steps),
            _ => None,
        });
        steps.flatten().collect()
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_version_takes_the_place_of_the_present_one_which_goes_to_the_trash() {
        let mut scratch = Scratch::new("put-back");
        scratch.write("letter", "one", 10);
        scratch.snapshot(100);
        scratch.write("letter", "two", 110);
        let earlier = scratch.earlier("letter");
        let version = earlier.versions().rows.remove(0);
        let back = put_back(&[(version.path.clone(), earlier.now())]).unwrap();
        assert_eq!(back.folders, []);
        let steps = job(&scratch, Act::Copy, &back.copies, Vec::new());
        assert_eq!(read(scratch.now("letter")), "one");
        assert_eq!(read(scratch.now(".local/share/Trash/files/letter")), "two");
        assert_eq!(read(version.path), "one", "a snapshot keeps what it has");
        // It has its own time again, and is no earlier version of itself.
        assert_eq!(earlier.versions().rows, []);
        job(&scratch, Act::Undo, &[], steps);
        assert_eq!(read(scratch.now("letter")), "two");
        assert_eq!(earlier.versions().rows[0].modified, Moment(10, 0));
    }

    #[test]
    fn what_was_deleted_with_its_folders_comes_back_into_them() {
        let mut scratch = Scratch::new("folders");
        scratch.write("work/2026/plan", "plan", 10);
        scratch.write("work/2026/more/list", "list", 10);
        scratch.snapshot(100);
        fs::remove_dir_all(scratch.now("work")).unwrap();
        let pairs = ["work/2026/plan", "work/2026/more"].map(|inner| {
            let earlier = scratch.earlier(inner);
            let (was, _) = earlier.at(&earlier.snapshots()[0]).unwrap().unwrap();
            (was, earlier.now())
        });
        let back = put_back(&pairs).unwrap();
        let folders: Vec<_> = back.folders.iter().map(|item| item.to.clone().unwrap()).collect();
        assert_eq!(
            folders,
            ["work", "work/2026"].map(|at| scratch.now(at).to_str().unwrap().to_owned())
        );
        let steps = job(&scratch, Act::Copy, &back.items(), Vec::new());
        assert_eq!(read(scratch.now("work/2026/plan")), "plan");
        assert_eq!(read(scratch.now("work/2026/more/list")), "list");
        job(&scratch, Act::Undo, &[], steps);
        assert!(!scratch.now("work").exists());
    }

    #[test]
    fn a_folder_that_comes_back_keeps_who_may_see_into_it() {
        let mut scratch = Scratch::new("closed");
        scratch.write("private/diary", "diary", 10);
        fs::set_permissions(scratch.now("private"), Permissions::from_mode(0o700)).unwrap();
        scratch.snapshot(100);
        fs::remove_dir_all(scratch.now("private")).unwrap();
        let earlier = scratch.earlier("private/diary");
        let (was, _) = earlier.at(&earlier.snapshots()[0]).unwrap().unwrap();
        let back = put_back(&[(was, earlier.now())]).unwrap();
        job(&scratch, Act::Copy, &back.items(), Vec::new());
        assert_eq!(read(scratch.now("private/diary")), "diary");
        let mode = fs::metadata(scratch.now("private")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn the_person_is_asked_where_the_present_one_would_be_gone_for_good() {
        let side = || Side {
            path: "/users/dana/a".into(),
            folder: false,
            size: 1,
            modified: Moment(1, 0),
        };
        let clash = |id, trash| Clash { id, from: side(), to: side(), trash };
        assert!(answer(&[clash(1, true), clash(2, true)]).is_some());
        assert_eq!(answer(&[clash(1, true), clash(2, false)]), None);
    }
}
