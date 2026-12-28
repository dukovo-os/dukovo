// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden pictures of the project that are not as the app draws them
//! now, which the person takes or leaves.
//!
//! What the last tests left is known at once, whoever ran them. The app's
//! own test programs compare them all again when the person looks.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use app_watch::pictures::{Change, Difference, Pictures};
use app_watch::previews::{Program, Stop};
use dukui_host::report::Listed;

use super::work::AtWork;

/// How long a look waits for pictures that are taken: more than the disk of
/// any computer has to copy all there are.
const SETTLES_MOST: Duration = Duration::from_secs(60);

/// What a thread did with the pictures.
#[derive(Debug)]
pub enum Said {
    /// These differ.
    Differ(io::Result<Seen>),
    /// Pictures were taken or left, but for these. The project has so many
    /// now, or the first of these was not settled for this reason.
    Settled(Vec<Difference>, io::Result<usize>),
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
    /// What was seen, without those that are being settled.
    seen: Seen,
    /// The number of the last look, and what ends it while it goes on.
    number: u64,
    looks: Option<Stop>,
    /// Why the last thing that was asked did not work.
    failed: Option<String>,
    /// The threads that settle.
    settles: AtWork,
    /// Held by the one of them whose turn it is, until it has told how many
    /// pictures there are: what is heard last was counted last.
    turn: Arc<Mutex<()>>,
    at_work: AtWork,
}

impl Drop for Golden {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Golden {
    /// Those of `pictures`, of which nothing is known yet. The threads that
    /// go through them say `at_work` that they are.
    pub fn new(pictures: Pictures, at_work: AtWork) -> Golden {
        let (seen, settles) = (Seen::default(), AtWork::default());
        let turn = Arc::default();
        Golden { pictures, seen, number: 0, looks: None, failed: None, settles, turn, at_work }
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
        let (settles, work) = (self.settles.clone(), self.at_work.begin());
        let looks = move || {
            // A look takes away first what they are to take.
            settles.wait(SETTLES_MOST);
            if let Some(seen) = sees(&pictures, &stop).transpose() {
                said(number, Said::Differ(seen));
            }
            drop(work);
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
    /// them as they are, and has `said` told how far that went. While they
    /// are compared there is nothing to settle: other pictures come.
    pub fn settle(
        &mut self,
        names: &[String],
        takes: bool,
        said: impl Fn(u64, Said) + Send + 'static,
    ) {
        if self.is_looking() {
            return;
        }
        let these = |one: &mut Difference| names.contains(&one.name);
        let these: Vec<Difference> = self.seen.differing.extract_if(.., these).collect();
        let (number, pictures) = (self.number, self.pictures.clone());
        let work = (self.settles.begin(), self.at_work.begin());
        let (all, turn) = (these.clone(), Arc::clone(&self.turn));
        let settles = move || {
            let turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
            let mut these = these.into_iter();
            let mut result = Ok(());
            while let Some(one) = these.as_slice().first().filter(|_| result.is_ok()) {
                result = if takes { one.take() } else { one.leave() };
                if result.is_ok() {
                    these.next();
                }
            }
            said(number, Said::Settled(these.collect(), result.and_then(|()| pictures.count())));
            drop(turn);
            drop(work);
        };
        if let Err(error) = thread::Builder::new().name("preview-take".into()).spawn(settles) {
            self.hear(number, Said::Settled(all, Err(error)));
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
            Said::Settled(left, result) => {
                self.seen.differing.extend(left);
                self.seen.differing.sort_by(|one, other| one.name.cmp(&other.name));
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
            Project { golden: Golden::new(Pictures::of(&package), AtWork::default()), folder }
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
    fn a_picture_that_is_taken_is_not_taken_twice() {
        let mut project = Project::new("twice");
        project.hears(Golden::read);
        let (told, tells) = mpsc::channel();
        for _ in 0..2 {
            let told = told.clone();
            let said = move |number, said| told.send((number, said)).unwrap();
            project.golden.settle(&["a".into()], true, said);
        }
        for (number, said) in tells.iter().take(2) {
            project.golden.hear(number, said);
            assert_eq!(project.golden.failed(), None);
        }
        assert_eq!((project.names(), project.golden.seen().count), (vec!["b"], 2));
    }

    #[test]
    fn a_picture_that_is_taken_is_there_before_the_next_look_and_none_is_taken_during_it() {
        let mut project = Project::new("compared");
        project.hears(Golden::read);
        let (told, tells) = mpsc::channel();
        let said = || {
            let told = told.clone();
            move |number, said| told.send((number, said)).unwrap()
        };
        let settling = project.golden.settles.begin();
        project.golden.settle(&["a".into()], true, said());
        project.golden.look(Vec::new(), said());
        // The person has not seen what is drawn now.
        project.golden.settle(&["b".into()], true, |_, _| panic!("it was settled"));
        assert_eq!(project.names(), ["b"]);
        assert!(
            matches!(tells.recv().unwrap(), (_, Said::Settled(left, Ok(1))) if left.is_empty())
        );
        assert!(tells.recv_timeout(Duration::from_millis(20)).is_err(), "it is still taken");
        drop(settling);
        assert!(matches!(tells.recv().unwrap(), (_, Said::Differ(Ok(_)))));
        assert!(project.folder.join("tests/pictures/a.png").is_file());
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
