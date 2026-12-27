// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::{Change, Taking};
use crate::rules::Rules;
use crate::store::{Id, Inside, Store, throw_away};

/// A home with an index beside it, both gone with the test.
struct Trial {
    top: PathBuf,
    store: Store,
    rules: Rules,
    taking: Taking,
}

impl Trial {
    fn new(name: &str) -> Trial {
        let top = std::env::temp_dir().join(format!("findd-take-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        fs::create_dir_all(top.join("home")).unwrap();
        let store = Store::open(&top.join("index")).unwrap().unwrap();
        let home = top.join("home").to_str().unwrap().to_owned();
        let rules = Rules { on: true, home, inside: true, ..Rules::default() };
        let mut trial = Trial { top, store, rules, taking: Taking::default() };
        trial.taking.tops(&trial.store, &trial.rules).unwrap();
        trial.go_on();
        trial
    }

    fn path(&self, name: &str) -> PathBuf {
        Path::new(&self.rules.home).join(name)
    }

    fn write(&self, name: &str, text: &str) {
        fs::create_dir_all(self.path(name).parent().unwrap()).unwrap();
        fs::write(self.path(name), text).unwrap();
    }

    fn rename(&self, from: &str, to: &str) {
        fs::rename(self.path(from), self.path(to)).unwrap();
    }

    fn id(&self, name: &str) -> Option<Id> {
        let path = self.path(name).to_str().unwrap().trim_end_matches('/').to_owned();
        self.store.at(&path).unwrap().map(|thing| thing.id)
    }

    fn read(&self, id: Id, words: &str) {
        self.store.read(&self.store.thing(id).unwrap().unwrap(), Some(words)).unwrap();
    }

    /// Looks at the folders that are still to be looked at.
    fn go_on(&mut self) {
        while let Some(folder) = self.taking.folders.pop() {
            self.taking.folder(&self.store, &self.rules, folder, None).unwrap();
        }
    }

    /// Looks at all of these folders again.
    fn look(&mut self, folders: &[&str]) {
        for folder in folders {
            let id = self.id(folder).unwrap();
            self.taking.folder(&self.store, &self.rules, id, None).unwrap();
        }
        self.go_on();
        self.taking.settle(&self.store).unwrap();
    }

    /// The files and folders of the index, with what is known of their
    /// insides.
    fn index(&self) -> BTreeMap<String, Inside> {
        let mut all = BTreeMap::new();
        let mut things = Vec::new();
        self.store.each(|thing| things.push(thing.clone())).unwrap();
        for thing in things.iter().filter(|thing| thing.folder != 0) {
            let path = self.store.path(thing).unwrap().unwrap();
            all.insert(path[self.rules.home.len() + 1..].to_owned(), thing.inside);
        }
        all
    }

    fn names(&self) -> Vec<String> {
        self.index().into_keys().collect()
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = throw_away(&self.top.join("index"));
        let _ = fs::remove_dir_all(&self.top);
    }
}

#[test]
fn all_names_are_taken_and_only_files_with_words_wait() {
    let mut trial = Trial::new("all");
    trial.write("documents/tax.txt", "x");
    trial.write("documents/empty.txt", "");
    trial.write("documents/a.png", "x");
    trial.write(".config/secret.txt", "x");
    trial.write("development/site/.git/HEAD", "x");
    trial.write("development/site/README", "x");
    trial.write("development/site/src/main.rs", "x");
    trial.write("development/site/target/out", "x");
    trial.look(&[""]);
    let waits = Inside::Waits;
    let nothing = Inside::Nothing;
    let expected = [
        (".config", nothing),
        ("development", nothing),
        ("development/site", nothing),
        ("development/site/.git", nothing),
        ("development/site/README", waits),
        ("development/site/src", nothing),
        ("development/site/src/main.rs", nothing),
        ("development/site/target", nothing),
        ("documents", nothing),
        ("documents/a.png", nothing),
        ("documents/empty.txt", nothing),
        ("documents/tax.txt", waits),
    ];
    let index = trial.index();
    assert_eq!(
        index.iter().map(|(name, inside)| (name.as_str(), *inside)).collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn a_file_is_read_again_only_when_it_changed() {
    let mut trial = Trial::new("again");
    trial.write("tax.txt", "one");
    trial.look(&[""]);
    let id = trial.id("tax.txt").unwrap();
    trial.read(id, "one");
    trial.taking.changes.clear();
    trial.look(&[""]);
    assert_eq!(trial.index()["tax.txt"], Inside::Read);
    assert_eq!(trial.taking.changes, []);

    trial.write("tax.txt", "another");
    trial.look(&[""]);
    assert_eq!((trial.id("tax.txt"), trial.index()["tax.txt"]), (Some(id), Inside::Waits));
    // As an editor saves: a new file takes the old one's name.
    trial.read(id, "another");
    trial.write("tax.txt~", "a third");
    trial.look(&[""]);
    trial.rename("tax.txt~", "tax.txt");
    trial.look(&[""]);
    assert_eq!((trial.id("tax.txt"), trial.index()["tax.txt"]), (Some(id), Inside::Waits));
    assert_eq!(trial.names(), ["tax.txt"]);
}

#[test]
fn what_is_moved_stays_what_it_was_whichever_folder_is_looked_at_first() {
    for order in [["a", "b"], ["b", "a"]] {
        let mut trial = Trial::new(&format!("moves-{}", order[0]));
        trial.write("a/deep/tax.txt", "x");
        trial.write("a/one.txt", "x");
        trial.write("b/other", "x");
        trial.look(&[""]);
        let [tax, one] = ["a/deep/tax.txt", "a/one.txt"].map(|name| trial.id(name).unwrap());
        trial.read(tax, "x");
        trial.read(one, "x");
        trial.rename("a/deep", "b/deeper");
        trial.rename("a/one.txt", "b/two.txt");
        trial.look(&order);
        assert_eq!(
            trial.names(),
            ["a", "b", "b/deeper", "b/deeper/tax.txt", "b/other", "b/two.txt"]
        );
        assert_eq!(trial.id("b/deeper/tax.txt"), Some(tax));
        assert_eq!(trial.id("b/two.txt"), Some(one));
        assert_eq!(trial.index()["b/two.txt"], Inside::Read);
    }
}

#[test]
fn a_folder_that_is_found_in_another_of_its_old_name_is_not_in_itself() {
    let mut trial = Trial::new("itself");
    trial.write("work/papers/tax.txt", "x");
    trial.look(&[""]);
    trial.rename("work", "old");
    fs::create_dir_all(trial.path("work/papers")).unwrap();
    trial.rename("old", "work/papers/old");
    // The index still has the papers in the folder that is in them now.
    trial.look(&["work/papers", ""]);
    let expected = [
        "work",
        "work/papers",
        "work/papers/old",
        "work/papers/old/papers",
        "work/papers/old/papers/tax.txt",
    ];
    assert_eq!(trial.names(), expected);
}

#[test]
fn a_second_name_of_a_file_is_one_more_file() {
    let mut trial = Trial::new("links");
    trial.write("tax.txt", "x");
    trial.look(&[""]);
    let id = trial.id("tax.txt");
    fs::hard_link(trial.path("tax.txt"), trial.path("same.txt")).unwrap();
    trial.look(&[""]);
    assert_eq!(trial.names(), ["same.txt", "tax.txt"]);
    assert_eq!(trial.id("tax.txt"), id);
}

#[test]
fn what_moves_to_where_other_rules_hold_goes_by_them() {
    let mut trial = Trial::new("rules");
    trial.write("site/target/out.txt", "x");
    trial.write("development/x", "x");
    trial.look(&[""]);
    let id = trial.id("site/target/out.txt").unwrap();
    trial.read(id, "x");
    trial.rename("site", "development/site");
    trial.look(&["", "development"]);
    let expected = ["development", "development/site", "development/site/target", "development/x"];
    assert_eq!(trial.names(), expected);
    trial.rename("development/site", "site");
    trial.look(&["", "development"]);
    assert_eq!(trial.index()["site/target/out.txt"], Inside::Waits);
    trial.rename("site", ".site");
    trial.look(&[""]);
    assert_eq!(trial.names(), [".site", "development", "development/x"]);
}

#[test]
fn a_folder_left_out_later_goes_with_all_in_it() {
    let mut trial = Trial::new("without");
    trial.write("a/b/tax.txt", "x");
    trial.look(&[""]);
    trial.rules.without = vec![trial.path("a").to_str().unwrap().into()];
    trial.taking.changes.clear();
    trial.look(&["", "a"]);
    assert_eq!(trial.names(), ["a"]);
    assert!(trial.taking.changes.iter().all(|change| matches!(change, Change::Gone(_))));
    trial.rules.also = vec![trial.top.join("other").to_str().unwrap().into()];
    fs::create_dir(trial.top.join("other")).unwrap();
    fs::write(trial.top.join("other/x"), "x").unwrap();
    assert_eq!(trial.taking.tops(&trial.store, &trial.rules).unwrap().len(), 2);
    trial.go_on();
    let at = |trial: &Trial| trial.store.at(trial.top.join("other/x").to_str().unwrap()).unwrap();
    assert!(at(&trial).is_some());
    trial.rules.also.clear();
    trial.taking.tops(&trial.store, &trial.rules).unwrap();
    assert!(at(&trial).is_none());
}

/// Changes at random, told of by name and in any order, leave the index as
/// the folders are.
#[test]
fn after_many_changes_the_index_is_what_is_there() {
    let mut trial = Trial::new("many");
    let mut random = 0x2026_1224_u64;
    let mut next = |most: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random % most as u64) as usize
    };
    let name =
        |number: usize| ["a", "b", "c", "a/d", "a/d/e", "b/f", "c/g", "c/g/h"][number].to_owned();
    for round in 0..300 {
        let mut told: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut tell = |path: &str| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            told.entry(folder.to_owned()).or_default().insert(name.to_owned());
        };
        for _ in 0..=next(4) {
            let (from, to) = (name(next(8)), name(next(8)));
            let is_there = |name: &str| trial.path(name).parent().unwrap().is_dir();
            match next(6) {
                0 if is_there(&to) && fs::create_dir(trial.path(&to)).is_ok() => tell(&to),
                1 | 2 if is_there(&to) => {
                    let file = format!("{to}.txt");
                    fs::write(trial.path(&file), format!("{round}")).unwrap();
                    tell(&file);
                }
                3 | 4 if fs::rename(trial.path(&from), trial.path(&to)).is_ok() => {
                    tell(&from);
                    tell(&to);
                }
                5 if fs::remove_dir_all(trial.path(&from)).is_ok() => tell(&from),
                _ => {}
            }
        }
        // A folder that moved is told of by its number, which is the one it
        // had: only those that are in the index by this name yet can be.
        let ids: Vec<_> =
            told.iter().filter_map(|(folder, names)| Some((trial.id(folder)?, names))).collect();
        for (id, names) in ids {
            trial.taking.folder(&trial.store, &trial.rules, id, Some(names)).unwrap();
        }
        trial.go_on();
        trial.taking.settle(&trial.store).unwrap();
        let mut there = Vec::new();
        all_below(&trial.path(""), "", &mut there);
        there.sort();
        let mut index = trial.names();
        if index != there {
            // What was told of under a name that moved on is found by a look
            // at every folder, as after the watches lost something.
            let folders: Vec<_> = index.iter().filter(|name| !is_file(name)).collect();
            let folders: Vec<&str> = folders.into_iter().map(String::as_str).collect();
            let ids: Vec<Id> = folders.iter().filter_map(|name| trial.id(name)).collect();
            trial.taking.folders.extend(ids);
            trial.taking.folders.extend(trial.id(""));
            trial.go_on();
            trial.taking.settle(&trial.store).unwrap();
            index = trial.names();
        }
        assert_eq!(index, there, "in round {round}");
    }
}

/// Whether `name` is one of a file, which all have an ending here.
fn is_file(name: &str) -> bool {
    Path::new(name).extension().is_some()
}

fn all_below(folder: &Path, name: &str, all: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let below = entry.file_name().into_string().unwrap();
        let below = if name.is_empty() { below } else { format!("{name}/{below}") };
        if entry.file_type().unwrap().is_dir() {
            all_below(&entry.path(), &below, all);
        }
        all.push(below);
    }
}
