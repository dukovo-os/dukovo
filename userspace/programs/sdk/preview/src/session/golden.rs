// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden pictures of the project that are not as the app draws them
//! now, which the person takes or leaves.
//!
//! What the last tests left is known at once, whoever ran them. The app's
//! own test programs compare them all again when the person looks.

use std::io;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use app_watch::pictures::{Change, Difference, Pictures};
use app_watch::previews::{Program, Stop};
use dukui_host::report::Listed;

/// What a thread did with the pictures.
#[derive(Debug)]
pub enum Said {
    /// These differ.
    Differ(io::Result<Seen>),
    /// The pictures of these names were taken or left. The project has so
    /// many now, or the next one was not settled for this reason.
    Settled(Vec<String>, io::Result<usize>),
}

/// What was seen of the pictures.
#[derive(Debug, Default)]
pub struct Seen {
    /// Those that differ, by their names.
    pub differing: Vec<Difference>,
    /// How many there are, with those that are new.
    pub count: usize,
    /// When they were compared, and how long that took. None when an
    /// earlier test did.
    pub compared: Option<(SystemTime, Duration)>,
    /// A preview did not open, so its pictures were not compared.
    pub part: bool,
}

impl Seen {
    /// What there is where these differ and the project has `kept` pictures.
    fn of(differing: Vec<Difference>, kept: usize) -> Seen {
        Seen { count: kept + new_in(&differing), differing, ..Seen::default() }
    }
}

fn new_in(differing: &[Difference]) -> usize {
    differing.iter().filter(|one| one.change == Change::New).count()
}

/// The golden pictures of the project.
pub struct Golden {
    pictures: Pictures,
    seen: Seen,
    /// The number of the last look, and what ends it while it goes on.
    number: u64,
    looks: Option<Stop>,
    /// Why the last thing that was asked did not work.
    failed: Option<String>,
}

impl Drop for Golden {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Golden {
    /// Those of `pictures`, of which nothing is known yet.
    pub fn new(pictures: Pictures) -> Golden {
        Golden { pictures, seen: Seen::default(), number: 0, looks: None, failed: None }
    }

    /// What was seen last.
    pub fn seen(&self) -> &Seen {
        &self.seen
    }

    /// Whether they are being compared.
    pub fn is_looking(&self) -> bool {
        self.looks.is_some()
    }

    /// Why the last thing that was asked did not work.
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Has `said` told of what the last tests left.
    pub fn read(&mut self, said: impl Fn(u64, Said) + Send + 'static) {
        self.begin(said, |pictures, _| {
            Ok(Some(Seen::of(pictures.differing()?, pictures.count()?)))
        });
    }

    /// Has `programs` compare the pictures of their previews, and `said` told
    /// of what differs.
    pub fn look(
        &mut self,
        programs: Vec<(Program, Vec<Listed>)>,
        said: impl Fn(u64, Said) + Send + 'static,
    ) {
        self.begin(said, move |pictures, stop| {
            let began = Instant::now();
            let Some(looked) = pictures.look(&programs, stop)? else { return Ok(None) };
            Ok(Some(Seen {
                compared: Some((SystemTime::now(), began.elapsed())),
                part: !looked.whole,
                ..Seen::of(looked.differing, pictures.count()?)
            }))
        });
    }

    fn begin(
        &mut self,
        said: impl Fn(u64, Said) + Send + 'static,
        sees: impl FnOnce(&Pictures, &Stop) -> io::Result<Option<Seen>> + Send + 'static,
    ) {
        self.stop();
        self.number += 1;
        let (number, stop, pictures) = (self.number, Stop::default(), self.pictures.clone());
        self.looks = Some(stop.clone());
        let looks = move || {
            if let Some(seen) = sees(&pictures, &stop).transpose() {
                said(number, Said::Differ(seen));
            }
        };
        if let Err(error) = thread::Builder::new().name("preview-golden".into()).spawn(looks) {
            self.hear(number, Said::Differ(Err(error)));
        }
    }

    /// Ends the look that goes on.
    pub fn stop(&mut self) {
        if let Some(looks) = self.looks.take() {
            looks.stop();
        }
    }

    /// Takes the pictures of `names` as the app draws them now, or leaves
    /// them as they are, and has `said` told how far that went.
    pub fn settle(
        &mut self,
        names: &[String],
        takes: bool,
        said: impl Fn(u64, Said) + Send + 'static,
    ) {
        let all = self.seen.differing.iter();
        let these: Vec<Difference> = all.filter(|one| names.contains(&one.name)).cloned().collect();
        let (number, pictures) = (self.number, self.pictures.clone());
        let settles = move || {
            let mut done = Vec::new();
            let result = these.into_iter().try_for_each(|one| {
                if takes { one.take() } else { one.leave() }?;
                done.push(one.name);
                Ok(())
            });
            said(number, Said::Settled(done, result.and_then(|()| pictures.count())));
        };
        if let Err(error) = thread::Builder::new().name("preview-take".into()).spawn(settles) {
            self.hear(number, Said::Settled(Vec::new(), Err(error)));
        }
    }

    /// Hears what came of the look `number`, or of what was settled of it.
    pub fn hear(&mut self, number: u64, said: Said) {
        if number != self.number {
            return;
        }
        let error = match said {
            Said::Differ(seen) => {
                self.looks = None;
                seen.map(|seen| self.seen = seen).err()
            }
            Said::Settled(names, result) => {
                self.seen.differing.retain(|one| !names.contains(&one.name));
                result.map(|kept| self.seen.count = kept + new_in(&self.seen.differing)).err()
            }
        };
        self.failed = error.map(|error| error.to_string());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::mpsc;

    use app_build::cargo::Package;

    use super::*;

    /// A project whose last tests left the pictures `a` and `b`, which it
    /// has none of.
    struct Project {
        folder: PathBuf,
        golden: Golden,
    }

    impl Drop for Project {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.folder).unwrap();
        }
    }

    impl Project {
        fn new(name: &str) -> Project {
            let folder = format!("dukovo-golden-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let left = folder.join("target/dukovo/pictures/notes");
            fs::create_dir_all(&left).unwrap();
            for name in ["a", "b"] {
                fs::write(left.join(format!("{name}.png")), name).unwrap();
            }
            let package = Package {
                manifest: folder.join("Cargo.toml"),
                name: "notes".into(),
                program: "notes".into(),
                workspace: folder.clone(),
                target: folder.join("target"),
            };
            Project { golden: Golden::new(Pictures::of(&package)), folder }
        }

        /// Asks for something, and hears of it.
        fn hears(&mut self, asks: impl FnOnce(&mut Golden, Box<dyn Fn(u64, Said) + Send>)) {
            let (told, tells) = mpsc::channel();
            let said = move |number, said| told.send((number, said)).unwrap();
            asks(&mut self.golden, Box::new(said));
            let (number, said) = tells.recv().unwrap();
            self.golden.hear(number, said);
        }

        fn names(&self) -> Vec<&str> {
            self.golden.seen().differing.iter().map(|one| &*one.name).collect()
        }
    }

    #[test]
    fn what_the_last_tests_left_is_taken_or_left_one_by_one() {
        let mut project = Project::new("settled");
        project.hears(Golden::read);
        assert_eq!(project.names(), ["a", "b"]);
        assert_eq!(project.golden.seen().count, 2, "with those that are new");
        assert!(!project.golden.is_looking());
        project.hears(|golden, said| golden.settle(&["a".into()], true, said));
        assert_eq!((project.names(), project.golden.seen().count), (vec!["b"], 2));
        assert_eq!(fs::read(project.folder.join("tests/pictures/a.png")).unwrap(), b"a");
        project.hears(|golden, said| golden.settle(&["b".into()], false, said));
        assert!(project.names().is_empty());
        assert_eq!(project.golden.seen().count, 1);
        assert!(!project.folder.join("tests/pictures/b.png").exists());
    }

    #[test]
    fn a_picture_that_cannot_be_taken_stays_and_says_why() {
        let mut project = Project::new("refused");
        project.hears(Golden::read);
        fs::remove_file(project.folder.join("target/dukovo/pictures/notes/a.png")).unwrap();
        let names = ["a".to_owned(), "b".to_owned()];
        project.hears(|golden, said| golden.settle(&names, true, said));
        assert_eq!(project.names(), ["a", "b"]);
        assert!(project.golden.failed().is_some());
    }

    #[test]
    fn a_look_that_a_newer_one_overtook_changes_nothing() {
        let mut project = Project::new("overtaken");
        project.hears(Golden::read);
        let old = project.golden.number;
        project.golden.look(Vec::new(), |_, _| {});
        project.golden.hear(old, Said::Differ(Ok(Seen::default())));
        assert_eq!(project.names(), ["a", "b"]);
        assert!(project.golden.is_looking());
    }
}
