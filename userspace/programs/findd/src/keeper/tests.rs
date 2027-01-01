// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use finding::ask::{Does, Status};

use super::{Keeper, Times, Word};
use crate::bell::{Tells, line};
use crate::inside::{Plain, Read, Reads};
use crate::power::{Places, Power};
use crate::rules::Rules;
use crate::shared::Shared;
use crate::store::{Inside, Store, Thing};

/// Reads as [`Plain`], but nothing while it is told not to.
struct Sometimes(Arc<AtomicBool>);

impl Reads for Sometimes {
    fn read(&self, file: &fs::File, name: &str, most: usize) -> Read {
        if self.0.load(Ordering::Relaxed) { Plain.read(file, name, most) } else { Read::Later }
    }
}

/// A home whose index is kept, all gone with the test.
struct Trial {
    top: PathBuf,
    rules: Rules,
    shared: Arc<Shared>,
    reads: Arc<AtomicBool>,
    /// Over how large an index no file is read.
    largest: u64,
    keeps: Option<(Tells<Word>, JoinHandle<()>)>,
}

impl Trial {
    fn new(name: &str) -> Trial {
        let top = std::env::temp_dir().join(format!("findd-keeper-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        fs::create_dir_all(top.join("home")).unwrap();
        let home = top.join("home").to_str().unwrap().to_owned();
        let rules = Rules { on: true, home, inside: true, on_battery: true, ..Rules::default() };
        let reads = Arc::new(AtomicBool::new(true));
        let file = top.join("index");
        let shared = Shared::new(
            file,
            rules.clone(),
            Box::new(Sometimes(reads.clone())),
            Box::new(Vec::new),
        );
        Trial { top, rules, shared: Arc::new(shared), reads, largest: u64::MAX, keeps: None }
    }

    fn start(&mut self) {
        let (tells, told) = line().unwrap();
        let places = Places {
            supplies: self.top.join("supplies"),
            changes: self.top.join("changes"),
            saving: self.top.join("power/now.toml"),
        };
        let times = Times {
            quiet: Duration::from_millis(10),
            quiet_most: Duration::from_millis(50),
            unchanged: Duration::from_millis(10),
            after_question: Duration::ZERO,
            names_stay: Duration::from_mins(1),
            unwatched: Duration::from_millis(100),
            lost: Duration::from_millis(10),
            rests: 0,
            // A test sees what waits for this long, on a busy machine too.
            again: Duration::from_millis(500),
        };
        let mut keeper = Keeper::new(self.shared.clone(), told, Power::new(places), times);
        keeper.largest = self.largest;
        self.keeps = Some((tells, std::thread::spawn(|| keeper.run())));
    }

    fn stop(&mut self) {
        if let Some((tells, runs)) = self.keeps.take() {
            drop(tells);
            runs.join().unwrap();
        }
    }

    /// Has the folder `name`, or all, be taken again, and gives what is said
    /// to that.
    fn again(&self, name: Option<&str>) -> bool {
        let folder = name.map(|name| self.path(name).to_str().unwrap().to_owned());
        let (says, said) = std::sync::mpsc::channel();
        self.tell(Word::Again(folder, Box::new(move |done| says.send(done).unwrap())));
        said.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    fn tell(&self, word: Word) {
        self.keeps.as_ref().unwrap().0.tell(word);
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn path(&self, name: &str) -> PathBuf {
        Path::new(&self.rules.home).join(name)
    }

    /// Waits until `is_so` of the index as it is written down.
    fn wait_until(&self, what: &str, is_so: impl Fn(&Status, &Store) -> bool) {
        let since = Instant::now();
        loop {
            let store = Store::open_to_read(&self.shared.file);
            if store.is_ok_and(|store| is_so(&self.shared.status(), &store)) {
                return;
            }
            assert!(since.elapsed() < Duration::from_secs(5), "not {what}: {}", self.now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits until the files with these names, and no others, have `word`
    /// inside. One that is written now may be read first while it is empty.
    fn wait_to_find(&self, word: &str, names: &[&str]) {
        self.wait_until(&format!("{word} in {names:?}"), |_, _| self.with(word) == names);
    }

    /// The index as it is, for a test that failed.
    fn now(&self) -> String {
        let store = Store::open_to_read(&self.shared.file);
        let things = store.map_or_default(|store| things(&store));
        format!("{:?}, with {things:#?}", self.shared.status())
    }

    /// Waits until the index has these names, and each file was read.
    fn wait_for(&self, names: &[&str]) {
        let expected: BTreeSet<String> = names.iter().map(|name| (*name).to_owned()).collect();
        self.wait_until(&format!("{names:?}"), |status, store| {
            // The status is said a moment after the index is written down.
            let waits = |thing: &Thing| thing.inside == Inside::Waits;
            let is_read = !self.shared.rules().inside || !things(store).iter().any(waits);
            status.does == Does::Keeps && is_read && self.names(store) == expected
        });
    }

    fn names(&self, store: &Store) -> BTreeSet<String> {
        let name = |thing: &Thing| {
            let path = store.path(thing).unwrap()?;
            Some(path.strip_prefix(&self.rules.home)?.strip_prefix('/')?.to_owned())
        };
        things(store).iter().filter_map(name).collect()
    }

    /// The names of the files that have this word inside.
    fn with(&self, word: &str) -> Vec<String> {
        let store = Store::open_to_read(&self.shared.file).unwrap();
        let mut names = Vec::new();
        let mut ids = Vec::new();
        store.with_words(&[word.to_owned()], false, |id| ids.push(id)).unwrap();
        for id in ids {
            names.push(store.thing(id).unwrap().unwrap().name);
        }
        names.sort();
        names
    }
}

fn things(store: &Store) -> Vec<Thing> {
    let mut things = Vec::new();
    // While it is thrown away and made again, there is nothing in it.
    let _ = store.each(|thing| things.push(thing.clone()));
    things
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.stop();
        let _ = fs::remove_dir_all(&self.top);
    }
}

#[test]
fn all_is_in_the_index_and_so_is_each_change() {
    let mut trial = Trial::new("changes");
    trial.write("a/tax.txt", "the income");
    trial.start();
    trial.wait_for(&["a", "a/tax.txt"]);
    assert_eq!(trial.with("income"), ["tax.txt"]);

    trial.write("b/deep/new.txt", "wages");
    trial.wait_for(&["a", "a/tax.txt", "b", "b/deep", "b/deep/new.txt"]);
    trial.write("a/tax.txt", "the deductions");
    trial.wait_to_find("deductions", &["tax.txt"]);
    assert_eq!(trial.with("income"), [""; 0]);

    fs::rename(trial.path("b/deep"), trial.path("a/deeper")).unwrap();
    trial.wait_for(&["a", "a/deeper", "a/deeper/new.txt", "a/tax.txt", "b"]);
    trial.wait_to_find("wages", &["new.txt"]);
    // What is in a folder that was moved is still watched.
    trial.write("a/deeper/more.txt", "wages");
    trial.wait_to_find("wages", &["more.txt", "new.txt"]);

    fs::remove_dir_all(trial.path("a")).unwrap();
    trial.wait_for(&["b"]);
    assert_eq!(trial.with("wages"), [""; 0]);
    trial.wait_until("said", |status, _| (status.names, status.read, status.unread) == (2, 0, 0));
}

#[test]
fn a_file_that_changes_in_a_full_index_is_not_found_by_its_old_words() {
    let mut trial = Trial::new("full");
    trial.write("letter.txt", "apples");
    trial.start();
    trial.wait_for(&["letter.txt"]);
    assert_eq!(trial.with("apples"), ["letter.txt"]);

    trial.stop();
    trial.largest = 0;
    trial.write("letter.txt", "bananas and pears");
    trial.start();
    trial
        .wait_until("forgotten", |status, _| status.unread == 1 && trial.with("apples").is_empty());
    assert_eq!(trial.with("bananas"), [""; 0]);
}

#[test]
fn what_changed_while_nobody_watched_is_found_at_the_next_start() {
    let mut trial = Trial::new("starts");
    for name in ["a/one.txt", "a/two.txt", "b/three.txt"] {
        trial.write(name, "first");
    }
    trial.start();
    trial.wait_for(&["a", "a/one.txt", "a/two.txt", "b", "b/three.txt"]);
    trial.stop();
    trial.write("a/one.txt", "second");
    fs::remove_file(trial.path("a/two.txt")).unwrap();
    fs::rename(trial.path("b"), trial.path("c")).unwrap();
    trial.start();
    trial.wait_until("all of it", |status, _| {
        status.does == Does::Keeps && trial.with("second") == ["one.txt"]
    });
    trial.wait_for(&["a", "a/one.txt", "c", "c/three.txt"]);
    assert_eq!(trial.with("first"), ["three.txt"]);
}

#[test]
fn a_file_that_cannot_be_read_now_is_tried_again() {
    let mut trial = Trial::new("later");
    trial.reads.store(false, Ordering::Relaxed);
    trial.write("a.txt", "tax");
    trial.write("b.txt", "tax\0");
    trial.start();
    trial.wait_until("waiting", |status, _| status.does == Does::Inside && status.unread == 2);
    trial.reads.store(true, Ordering::Relaxed);
    trial.wait_for(&["a.txt", "b.txt"]);
    assert_eq!(trial.with("tax"), ["a.txt"]);
    let store = Store::open_to_read(&trial.shared.file).unwrap();
    let other = things(&store).into_iter().find(|thing| thing.name == "b.txt").unwrap();
    assert_eq!(other.inside, Inside::Unreadable);
}

#[test]
fn the_index_goes_by_what_the_person_wants() {
    let mut trial = Trial::new("rules");
    trial.write("a/one.txt", "tax");
    trial.write("b/two.txt", "tax");
    trial.start();
    trial.wait_for(&["a", "a/one.txt", "b", "b/two.txt"]);
    let without = vec![trial.path("a").to_str().unwrap().to_owned()];
    trial.tell(Word::Rules(Rules { without, ..trial.rules.clone() }));
    trial.wait_for(&["a", "b", "b/two.txt"]);
    trial.tell(Word::Rules(Rules { inside: false, ..trial.rules.clone() }));
    trial.wait_for(&["a", "a/one.txt", "b", "b/two.txt"]);
    trial.wait_until("no words", |_, _| trial.with("tax").is_empty());
    trial.tell(Word::Rules(trial.rules.clone()));
    trial.wait_to_find("tax", &["one.txt", "two.txt"]);

    trial.tell(Word::Rules(Rules { on: false, ..trial.rules.clone() }));
    let since = Instant::now();
    while trial.shared.file.exists() || trial.shared.status() != Status::default() {
        assert!(since.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(trial.shared.database(), None);
    trial.tell(Word::Rules(trial.rules.clone()));
    trial.wait_for(&["a", "a/one.txt", "b", "b/two.txt"]);
}

#[test]
fn a_damaged_index_is_built_again_and_says_so_until_it_is_whole() {
    let mut trial = Trial::new("damaged");
    trial.write("a.txt", "tax");
    fs::write(&trial.shared.file, "no database at all. ".repeat(500)).unwrap();
    trial.reads.store(false, Ordering::Relaxed);
    trial.start();
    trial.wait_until("said", |status, _| status.broken.is_some() && status.names == 2);
    trial.reads.store(true, Ordering::Relaxed);
    trial.wait_for(&["a.txt"]);
    trial.wait_until("whole", |status, _| status.broken.is_none());
    // What others found in the one of before is nothing of this one.
    trial.tell(Word::Damaged(0));
    assert!(trial.again(None));
    trial.wait_until("another", |_, _| trial.shared.database() == Some(2));
    trial.wait_for(&["a.txt"]);
}

#[test]
fn a_folder_is_taken_again_and_only_one_that_is_in_the_index() {
    let mut trial = Trial::new("again");
    trial.write("a/tax.txt", "tax");
    trial.write("a/b/new.txt", "wages");
    trial.start();
    trial.wait_for(&["a", "a/b", "a/b/new.txt", "a/tax.txt"]);
    let id = |name: &str| {
        let store = Store::open_to_read(&trial.shared.file).unwrap();
        store.at(trial.path(name).to_str().unwrap()).unwrap().map(|thing| thing.id)
    };
    let before = ["a", "a/b", "a/tax.txt"].map(id);
    assert!(trial.again(Some("a")));
    trial.wait_until("taken again", |_, _| id("a/tax.txt") > before[2]);
    trial.wait_for(&["a", "a/b", "a/b/new.txt", "a/tax.txt"]);
    assert_eq!(
        (trial.with("tax"), trial.with("wages")),
        (vec!["tax.txt".into()], vec!["new.txt".into()])
    );
    // Each has a number that none had before, and is watched by it.
    assert!(id("a") == before[0] && id("a/b") > before[2]);
    trial.write("a/b/more.txt", "wages");
    trial.wait_to_find("wages", &["more.txt", "new.txt"]);

    assert!(!trial.again(Some("no such")) && !trial.again(Some("a/tax.txt")));
    trial.tell(Word::Rules(Rules { on: false, ..trial.rules.clone() }));
    assert!(!trial.again(Some("a")));
    // With the index off it has still to be gone when that is said.
    fs::write(&trial.shared.file, "left by another").unwrap();
    assert!(trial.again(None));
    assert!(!trial.shared.file.exists());
}

#[test]
fn a_file_is_read_again_when_its_rights_change() {
    let mut trial = Trial::new("rights");
    trial.write("a.txt", "tax");
    trial.start();
    trial.wait_for(&["a.txt"]);
    let touched = || {
        let store = Store::open_to_read(&trial.shared.file).unwrap();
        things(&store).into_iter().find(|thing| thing.name == "a.txt").unwrap().seen.touched
    };
    let before = touched();
    let rights = std::os::unix::fs::PermissionsExt::from_mode(0o640);
    fs::set_permissions(trial.path("a.txt"), rights).unwrap();
    trial.wait_until("seen", |_, _| touched() > before);
    trial.wait_for(&["a.txt"]);
    assert_eq!(trial.with("tax"), ["a.txt"]);
}

#[test]
fn a_link_to_a_folder_is_a_name_of_its_own_with_nothing_in_it() {
    let mut trial = Trial::new("links");
    trial.write("documents/work/tax.txt", "tax");
    trial.write(".secret/key.txt", "tax");
    let link = |to: &str, name: &str| std::os::unix::fs::symlink(to, trial.path(name)).unwrap();
    link("documents/work", "work");
    link(".secret", "secret");
    link("..", "documents/home");
    let names = [
        ".secret",
        "documents",
        "documents/home",
        "documents/work",
        "documents/work/tax.txt",
        "secret",
        "work",
    ];
    trial.start();
    trial.wait_for(&names);
    trial.stop();
    // At the next start every folder of the index is looked at once more.
    trial.start();
    trial.write("documents/work/new.txt", "wages");
    let mut names = names.to_vec();
    names.insert(4, "documents/work/new.txt");
    trial.wait_for(&names);
    std::thread::sleep(Duration::from_millis(300));
    trial.wait_for(&names);
    trial.write("documents/work/later.txt", "wages");
    names.insert(4, "documents/work/later.txt");
    trial.wait_for(&names);
    trial.wait_to_find("wages", &["later.txt", "new.txt"]);
}

/// Changes at random by another thread leave the index as the folders are.
#[test]
fn after_a_storm_of_changes_the_index_is_what_is_there() {
    let mut trial = Trial::new("storm");
    trial.start();
    let mut random = 0x2026_1224_u64;
    let mut next = |most: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random % most as u64) as usize
    };
    let names = ["a", "b", "c", "a/d", "a/d/e", "b/f", "c/g", "c/g/h"];
    for round in 0..20 {
        for _ in 0..100 {
            let [from, to] = [names[next(8)], names[next(8)]].map(|name| trial.path(name));
            // Many of these cannot be, and then nothing changes.
            let _ = match next(6) {
                0 => fs::create_dir(to),
                1 | 2 => fs::write(to.with_extension("txt"), format!("{round}")),
                3 | 4 => fs::rename(from, to),
                _ => fs::remove_dir_all(from),
            };
            if next(20) == 0 {
                std::thread::sleep(Duration::from_millis(next(30) as u64));
            }
        }
        let mut there = BTreeSet::new();
        all_below(&trial.path(""), "", &mut there);
        trial.wait_until(&format!("{there:?} in round {round}"), |status, store| {
            status.does == Does::Keeps && trial.names(store) == there
        });
    }
}

fn all_below(folder: &Path, name: &str, all: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let below = entry.file_name().into_string().unwrap();
        let below = if name.is_empty() { below } else { format!("{name}/{below}") };
        if entry.file_type().unwrap().is_dir() {
            all_below(&entry.path(), &below, all);
        }
        all.insert(below);
    }
}
