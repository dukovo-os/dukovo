// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::path::PathBuf;

use finding::class::Class;

use super::{Counts, Inside, Seen, Store, Thing, is_damage, throw_away};

/// A database that is gone with the test.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let name = format!("findd-store-{}-{name}", std::process::id());
        let scratch = Scratch(std::env::temp_dir().join(name));
        throw_away(&scratch.0).unwrap();
        scratch
    }

    fn open(&self) -> Store {
        Store::open(&self.0).unwrap().unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = throw_away(&self.0);
    }
}

fn seen(class: Class, ino: u64) -> Seen {
    Seen { class, ino, size: 5, changed: 7, touched: 8 }
}

/// `/home` with `a/b/tax.txt` in it: the numbers of all four.
fn some(store: &Store) -> [u32; 4] {
    let home = store.add(0, "/home", &seen(Class::Folder, 1), Inside::Nothing).unwrap();
    let a = store.add(home, "a", &seen(Class::Folder, 2), Inside::Nothing).unwrap();
    let b = store.add(a, "b", &seen(Class::Folder, 3), Inside::Nothing).unwrap();
    let tax = store.add(b, "tax.txt", &seen(Class::Text, u64::MAX), Inside::Waits).unwrap();
    [home, a, b, tax]
}

fn read(store: &Store, id: u32, words: &str) {
    store.read(&store.thing(id).unwrap().unwrap(), Some(words)).unwrap();
    assert_eq!(store.counts(), store.count().unwrap());
}

fn with(store: &Store, parts: &[&str], goes_on: bool) -> Vec<u32> {
    let parts: Vec<String> = parts.iter().map(|part| (*part).to_owned()).collect();
    let mut found = Vec::new();
    store.with_words(&parts, goes_on, |id| found.push(id)).unwrap();
    found
}

#[test]
fn a_thing_is_read_as_it_was_written() {
    let scratch = Scratch::new("things");
    let store = scratch.open();
    let [home, a, b, tax] = some(&store);
    let thing = store.named(b, "tax.txt").unwrap().unwrap();
    let expected = Thing {
        id: tax,
        folder: b,
        name: "tax.txt".into(),
        seen: seen(Class::Text, u64::MAX),
        listed: 0,
        inside: Inside::Waits,
    };
    assert_eq!(thing, expected);
    assert_eq!(store.path(&thing).unwrap().unwrap(), "/home/a/b/tax.txt");
    assert_eq!(store.with_ino(u64::MAX).unwrap(), [thing]);
    assert_eq!((store.folders_in(0).unwrap(), store.folders_in(b).unwrap()), (vec![home], vec![]));
    assert_eq!(store.counts(), Counts { names: 4, read: 0, waiting: 1 });
    assert_eq!(store.folders_in(home).unwrap(), [a]);
    let at = |path: &str| store.at(path).unwrap().map(|thing| thing.id);
    assert_eq!([at("/home"), at("/home/a/b")], [Some(home), Some(b)]);
    assert_eq!(at("/home/a/b/tax.txt"), Some(tax));
    assert_eq!([at("/home/b"), at("/home/a/b/tax.txt/c"), at("/home2"), at("/")], [None; 4]);
}

#[test]
fn a_folder_that_moves_takes_all_in_it_along() {
    let scratch = Scratch::new("moves");
    let store = scratch.open();
    let [home, _, b, tax] = some(&store);
    let mut thing = store.thing(b).unwrap().unwrap();
    (thing.folder, thing.name) = (home, "c".into());
    store.change(&thing, thing.inside).unwrap();
    let tax = store.thing(tax).unwrap().unwrap();
    assert_eq!(store.path(&tax).unwrap().unwrap(), "/home/c/tax.txt");
}

#[test]
fn files_are_found_by_the_words_in_them_until_they_are_gone() {
    let scratch = Scratch::new("words");
    let store = scratch.open();
    let [_, a, b, tax] = some(&store);
    let other = store.add(b, "other", &seen(Class::Text, 9), Inside::Waits).unwrap();
    read(&store, tax, "2026 café income taxes 税金");
    read(&store, other, "2026 tax");
    assert_eq!(with(&store, &["2026"], false), [tax, other]);
    assert_eq!(with(&store, &["tax"], false), [other]);
    assert_eq!(with(&store, &["tax"], true), [tax, other]);
    assert_eq!(with(&store, &["2026", "inc"], true), [tax]);
    assert_eq!(with(&store, &["税金"], false), [tax]);
    assert_eq!(with(&store, &["caf"], false), [0; 0]);
    assert_eq!(store.counts().read, 2);

    store.forget_all_words().unwrap();
    assert_eq!((with(&store, &["2026"], false), store.counts().waiting), (vec![], 2));
    read(&store, tax, "2026 café income taxes 税金");
    read(&store, other, "wages");
    assert_eq!(with(&store, &["2026"], false), [tax]);
    let mut gone = store.remove(a).unwrap();
    gone.sort_unstable();
    assert_eq!(gone, [a, b, tax, other]);
    assert_eq!(with(&store, &["wages"], false), [0; 0]);
    assert_eq!(store.counts(), store.count().unwrap());
    assert_eq!(store.counts().names, 1);
}

#[test]
fn the_file_changed_last_is_read_first() {
    let scratch = Scratch::new("next");
    let store = scratch.open();
    let [_, _, b, tax] = some(&store);
    let newer = Seen { changed: 9, ..seen(Class::Text, 9) };
    let newer = store.add(b, "newer", &newer, Inside::Waits).unwrap();
    let next = |now| store.next_to_read(now, 1).unwrap().map(|thing| thing.id);
    assert_eq!([next(100), next(9), next(8)], [Some(newer), Some(tax), Some(newer)]);
    store.read(&store.thing(newer).unwrap().unwrap(), None).unwrap();
    assert_eq!([next(100), next(8)], [Some(tax), None]);
}

#[test]
fn a_note_is_kept_until_it_is_taken_away() {
    let scratch = Scratch::new("about");
    let store = scratch.open();
    store.set_about("broken", Some(3)).unwrap();
    assert_eq!(store.about("broken").unwrap(), Some(3));
    store.set_about("broken", None).unwrap();
    assert_eq!(store.about("broken").unwrap(), None);
}

#[test]
fn a_reader_sees_what_is_written_down_and_not_before() {
    let scratch = Scratch::new("reader");
    let store = scratch.open();
    let reader = Store::open_to_read(&scratch.0).unwrap();
    store.begin().unwrap();
    some(&store);
    assert!(store.is_open());
    assert_eq!(reader.count().unwrap().names, 0);
    store.commit().unwrap();
    assert_eq!(reader.count().unwrap().names, 4);
    assert!(reader.add(0, "/x", &seen(Class::Folder, 1), Inside::Nothing).is_err());
}

#[test]
fn a_database_of_another_kind_or_damaged_is_told() {
    let scratch = Scratch::new("other");
    drop(scratch.open());
    assert!(Store::open(&scratch.0).unwrap().is_some());
    let conn = rusqlite::Connection::open(&scratch.0).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);
    assert!(Store::open(&scratch.0).unwrap().is_none());

    fs::write(&scratch.0, "this is no database, however long it goes on. ".repeat(100)).unwrap();
    assert!(is_damage(&Store::open(&scratch.0).unwrap_err()));
    throw_away(&scratch.0).unwrap();
    let store = scratch.open();
    some(&store);
    store.conn.execute("UPDATE things SET class = 77", []).unwrap();
    assert!(is_damage(&store.thing(1).unwrap_err()));
    throw_away(&scratch.0).unwrap();
    throw_away(&scratch.0).unwrap();
    assert!(!is_damage(&Store::open_to_read(&scratch.0).unwrap_err()));
}

#[test]
fn an_index_of_version_1_is_built_again() {
    let scratch = Scratch::new("version-1");
    drop(scratch.open());
    let conn = rusqlite::Connection::open(&scratch.0).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    drop(conn);
    assert!(Store::open(&scratch.0).unwrap().is_none());
}

#[test]
fn what_was_taken_away_leaves_room_for_more() {
    let scratch = Scratch::new("room");
    let store = scratch.open();
    let folder = store.add(0, "/users/dana", &seen(Class::Folder, 1), Inside::Nothing).unwrap();
    for file in 0..2_000 {
        store.add(folder, &format!("{file}.txt"), &seen(Class::Text, 2), Inside::Nothing).unwrap();
    }
    let full = store.used().unwrap();
    assert_eq!(store.bytes().unwrap(), full);
    store.remove(folder).unwrap();
    assert_eq!(store.bytes().unwrap(), full);
    assert!(store.used().unwrap() < full / 2);
}
