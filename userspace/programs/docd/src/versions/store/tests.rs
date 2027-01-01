// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A store on a drive that fails: after each thing that is done to it, by a
//! power cut, for want of room, or because it is pulled out. Whatever
//! happens, a version that was promised is there whole.

pub(crate) mod faulty;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use file_work::is_in;

use self::faulty::{Cut, Faulty};
use super::super::index::tests::row;
use super::*;
use crate::kept::tests::Folder;

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;

/// Some morning, in seconds from 1970.
const NOW: i64 = 20_800 * DAY + 9 * HOUR;

/// A home and a stick, each with a store.
struct World {
    folder: Folder,
    disk: Arc<Faulty>,
    home: Arc<Store>,
    stick: Arc<Store>,
    now: i64,
    is_set: bool,
    percent: u32,
}

impl World {
    fn new(name: &str) -> World {
        let folder = Folder::new(&format!("store-{name}"));
        for made in ["home", "home-store", "stick/store"] {
            fs::create_dir_all(folder.0.join(made)).unwrap();
        }
        let disk = Arc::new(Faulty::default());
        disk.set_room(1 << 40, 1 << 40);
        let folder = Folder(std::mem::take(&mut { folder }.0).canonicalize().unwrap());
        let (home, stick) = stores(&folder.0, &disk);
        World { folder, disk, home, stick, now: NOW, is_set: true, percent: 5 }
    }

    /// Has docd start again.
    fn starts(&mut self) {
        (self.home, self.stick) = stores(&self.folder.0, &self.disk);
    }

    fn path(&self, name: &str) -> String {
        self.folder.0.join(name).to_str().unwrap().to_owned()
    }

    fn folders(&self) -> [PathBuf; 2] {
        [&self.home, &self.stick].map(|store| PathBuf::from(&store.place.store))
    }

    /// Saves `text` as programs do that write beside the file.
    fn saves(&self, name: &str, text: impl AsRef<[u8]>) {
        fs::create_dir_all(Path::new(&self.path(name)).parent().unwrap()).unwrap();
        let new = self.path("new");
        fs::write(&new, text).unwrap();
        fs::rename(new, self.path(name)).unwrap();
    }

    fn moves(&self, from: &str, to: &str) -> Moved {
        fs::create_dir_all(Path::new(&self.path(to)).parent().unwrap()).unwrap();
        fs::rename(self.path(from), self.path(to)).unwrap();
        Moved { from: self.path(from), to: self.path(to), joins: false }
    }

    /// Moves a file and has its versions follow.
    fn moved(&self, from: &str, to: &str) {
        let moved = self.moves(from, to);
        self.follow(&moved);
    }

    fn follow(&self, moved: &Moved) {
        for store in [&self.home, &self.stick] {
            store.follow(moved, self).unwrap();
        }
    }

    fn with<T>(&self, name: &str, does: impl FnOnce(&Store, Named<'_>) -> T) -> T {
        let path = self.path(name);
        let store = self.store_of(&path).unwrap();
        let identity = identity_at(&path);
        assert!(identity.is_some(), "the drive of this test does not say when {name} was made");
        does(
            &store,
            Named { name: &store.place.name_of(&path).unwrap(), identity, by_content: true },
        )
    }

    fn keeps_for(&self, app: &str, name: &str) -> Result<(), Refused> {
        let file = File::open(self.path(name)).unwrap();
        let (now, is_set, percent) = (Moment(self.now, 0), self.is_set, self.percent);
        let asks = Asks { app, why: Kept::Saved, now, is_set, percent, is_apart: false };
        self.with(name, |store, named| store.keep(named, &file, &asks))
    }

    fn keeps(&self, name: &str) -> Result<(), Refused> {
        self.keeps_for("org.one", name)
    }

    /// Saves and keeps each of `texts`, a minute apart.
    fn has(&mut self, name: &str, texts: &[&str]) {
        for text in texts {
            self.saves(name, text);
            self.keeps(name).unwrap();
            self.now += 60;
        }
    }

    fn rows(&self, name: &str) -> Vec<Row> {
        self.with(name, Store::list).unwrap()
    }

    /// What the versions of a file hold, the last one first. Each that is
    /// listed is there, and as large as the list says.
    fn texts(&self, name: &str) -> Vec<String> {
        let texts = self.rows(name).into_iter().map(|row| {
            let opened = self.with(name, |store, named| store.open(named, row.number));
            let (opened, file) = opened.unwrap();
            assert_eq!(opened, row);
            let text = std::io::read_to_string(file).unwrap();
            assert_eq!(text.len() as u64, row.size, "{text}");
            text
        });
        texts.collect()
    }

    /// Whether the folders of the two stores have nothing in them.
    fn is_empty(&self) -> bool {
        self.folders().iter().all(|folder| fs::read_dir(folder).unwrap().next().is_none())
    }
}

/// What all versions of a store hold, whatever they are of. What is in
/// memory is what the lists say, and all that is listed is there; if
/// `alone`, nothing else is.
fn texts_in(store: &Store, alone: bool) -> Vec<String> {
    store.used().unwrap();
    let mut texts = Vec::new();
    for id in fs::read_dir(&store.place.store).unwrap() {
        let id = id.unwrap().path();
        let Ok(index) = fs::read(id.join(INDEX)) else {
            assert!(!alone, "{id:?}");
            continue;
        };
        let index = Index::read(&index).unwrap();
        let name = id.file_name().unwrap().to_str().unwrap();
        let known = store.table().documents.get(name).cloned();
        assert_eq!(known.map(|known| known.rows.clone()), Some(index.rows.clone()));
        if alone {
            assert_eq!(fs::read_dir(&id).unwrap().count(), 1 + index.rows.len(), "{id:?}");
        }
        for row in &index.rows {
            texts.push(fs::read_to_string(id.join(row.number.to_string())).unwrap());
        }
    }
    texts.sort();
    texts
}

fn all_in(store: &Store) -> Vec<String> {
    texts_in(store, true)
}

fn stores(folder: &Path, disk: &Arc<Faulty>) -> (Arc<Store>, Arc<Store>) {
    let path = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    let store = |store: &str, top: Option<&str>| {
        let place = Place { store: path(store), top: top.map(path), remote: false };
        Arc::new(Store::new(place, disk.clone()))
    };
    (store("home-store", None), store("stick/store", Some("stick")))
}

impl Others for World {
    fn store_of(&self, path: &str) -> io::Result<Arc<Store>> {
        let on_stick = is_in(path, self.stick.place.top.as_ref().unwrap());
        Ok(if on_stick { self.stick.clone() } else { self.home.clone() })
    }

    fn is_on(&self, folder: &str, place: &Place) -> io::Result<bool> {
        Ok(self.store_of(folder)?.place == *place)
    }

    fn percent(&self) -> u32 {
        self.percent
    }
}

/// Has `does` stop after each thing that it does to the disk, in a world as
/// `before` left it: once, or for good until docd starts again or the power
/// does. Each time `after` looks at what is there, and is told whether it was
/// done all the same.
fn stopped<T>(
    name: &str,
    before: impl Fn(&mut World),
    does: impl Fn(&World) -> T,
    after: impl Fn(&mut World, T, bool),
) {
    let mut steps = 0;
    for (once, cut) in [
        (true, Cut::Not),
        (false, Cut::Not),
        (false, Cut::Kept),
        (false, Cut::Undone),
        (false, Cut::Lists),
        (false, Cut::Again),
    ] {
        for step in 0.. {
            assert!(step < 200, "it does not come to an end");
            let mut world = World::new(name);
            before(&mut world);
            world.folders().iter().for_each(|store| world.disk.all_written(store));
            world.disk.did();
            if once {
                world.disk.fails_after(step, libc::EIO);
            } else {
                world.disk.stops_after(step, libc::EIO);
            }
            let done = does(&world);
            eprintln!("{once} {cut:?} after {step}: {:?}", world.disk.did());
            let is_stopped = world.disk.works();
            if cut == Cut::Again {
                world.starts();
                let _ = (world.home.used(), world.stick.used());
            }
            if cut != Cut::Not {
                world.folders().iter().for_each(|store| world.disk.cut(store, cut));
                world.starts();
            }
            after(&mut world, done, is_stopped);
            for store in [&world.home, &world.stick] {
                texts_in(store, false);
            }
            // What was not removed goes when docd starts again.
            world.starts();
            for store in [&world.home, &world.stick] {
                all_in(store);
            }
            if !is_stopped {
                break;
            }
            steps += 1;
        }
    }
    // A test that stops nothing would find nothing.
    assert!(steps > 12, "{steps}");
}

#[test]
fn whenever_the_first_keeping_stops_there_is_a_whole_version_or_none() {
    stopped(
        "first",
        |world| world.saves("home/a", "one"),
        |world| world.keeps("home/a"),
        |world, kept, _| {
            let texts = world.texts("home/a");
            assert!(texts == ["one"] || kept.is_err() && texts.is_empty(), "{kept:?} {texts:?}");
            world.has("home/a", &["one", "two"]);
            assert_eq!(world.texts("home/a"), ["two", "one"]);
        },
    );
}

#[test]
fn whenever_a_later_keeping_stops_all_that_was_promised_is_there() {
    stopped(
        "later",
        |world| {
            world.has("home/a", &["one", "two"]);
            world.saves("home/a", "three");
        },
        |world| world.keeps("home/a"),
        |world, kept, _| {
            let texts = world.texts("home/a");
            let all = ["three", "two", "one"];
            assert!(texts == all || kept.is_err() && texts == all[1..], "{kept:?} {texts:?}");
            world.has("home/a", &["four"]);
            let texts = world.texts("home/a");
            assert_eq!(
                (&*texts[0], &texts[texts.len() - 2..]),
                ("four", &["two".into(), "one".into()][..])
            );
        },
    );
}

#[test]
fn whenever_versions_are_thinned_out_those_that_stay_are_there() {
    stopped(
        "thinned",
        |world| {
            // The second one is the newest of its hour.
            world.has("home/a", &["one", "two"]);
            world.now += 2 * DAY;
            world.saves("home/a", "three");
        },
        |world| world.keeps("home/a"),
        |world, kept, _| {
            let texts = world.texts("home/a");
            assert!(texts.contains(&"two".into()), "{texts:?}");
            match kept {
                Ok(()) => assert_eq!(texts, ["three", "two"]),
                Err(_) => assert!(texts.contains(&"one".into()) || texts[0] == "three"),
            }
        },
    );
}

#[test]
fn whenever_an_old_version_goes_on_its_day_the_rest_is_there() {
    stopped(
        "old",
        |world| {
            world.has("home/a", &["one", "two"]);
            world.has("home/b", &["three"]);
            world.now += 40 * DAY;
        },
        |world| world.home.look(Some(world.now), 5),
        |world, looked, is_stopped| {
            looked.unwrap();
            assert_eq!(world.texts("home/b"), ["three"]);
            let texts = world.texts("home/a");
            assert!(texts == ["two"] || is_stopped && texts == ["two", "one"], "{texts:?}");
            world.home.look(Some(world.now), 5).unwrap();
            assert_eq!(world.texts("home/a"), ["two"]);
        },
    );
}

#[test]
fn whenever_an_app_is_cleared_those_of_others_are_there() {
    stopped(
        "cleared",
        |world| {
            world.has("home/a", &["one", "two"]);
            world.has("home/b", &["three"]);
            world.saves("home/a", "four");
            world.keeps_for("org.two", "home/a").unwrap();
        },
        |world| world.home.clear("org.one"),
        |world, cleared, is_stopped| {
            // What is still there is not told as gone.
            let is_all = world.texts("home/a").len() == 1 && world.rows("home/b").is_empty();
            assert!(cleared.is_ok() && is_all || is_stopped, "{cleared:?}");
            assert_eq!(world.texts("home/a")[0], "four");
            assert!(is_stopped || world.texts("home/a").len() == 1);
            world.home.clear("org.one").unwrap();
            assert_eq!(world.texts("home/a"), ["four"]);
            assert!(world.rows("home/b").is_empty());
            assert_eq!(world.home.used().unwrap(), [("org.two".into(), (4, 1))].into());
        },
    );
}

#[test]
fn whenever_those_of_a_deleted_file_stop_going_none_is_broken() {
    stopped(
        "deleted",
        |world| {
            world.has("home/a", &["one", "two"]);
            world.has("home/b", &["three"]);
        },
        |world| {
            let path = world.path("home/a");
            world.home.goes(1, |going| going == path).unwrap();
            fs::remove_file(&path).unwrap();
            world.home.went(1, world).unwrap();
        },
        |world, (), is_stopped| {
            assert_eq!(world.texts("home/b"), ["three"]);
            // Once some of them are gone the rest goes too.
            world.starts();
            let left = all_in(&world.home);
            assert!(left == ["one", "three", "two"] || left == ["three"], "{left:?}");
            world.saves("home/a", "new");
            let texts = world.texts("home/a");
            assert!(is_stopped || texts.is_empty(), "{texts:?}");
        },
    );
}

#[test]
fn whenever_a_move_stops_the_versions_are_found_by_the_file() {
    stopped(
        "renamed",
        |world| {
            world.has("home/a", &["one", "two"]);
            world.has("home/b", &["three"]);
        },
        |world| {
            // The one that was there is gone.
            let moved = world.moves("home/a", "home/b");
            let _ = world.home.follow(&moved, world);
        },
        |world, (), _| {
            assert_eq!(world.texts("home/b"), ["two", "one"]);
            // Those of the other are kept, and nobody's.
            assert_eq!(texts_in(&world.home, false), ["one", "three", "two"]);
            world.starts();
            assert_eq!(world.texts("home/b"), ["two", "one"]);
        },
    );
}

#[test]
fn whenever_a_move_to_another_drive_stops_each_version_is_on_one_of_them() {
    let all = ["one", "three", "two"];
    stopped(
        "carried",
        |world| world.has("home/a", &["one", "two", "three"]),
        |world| {
            let moved = world.moves("home/a", "stick/b");
            let _ = world.home.follow(&moved, world);
        },
        |world, (), is_stopped| {
            let [here, there] = [&world.home, &world.stick].map(|store| texts_in(store, false));
            for text in all {
                let is_there = |texts: &[String]| texts.iter().any(|one| one == text);
                assert!(is_there(&here) || is_there(&there), "{text}: {here:?} {there:?}");
            }
            assert!(is_stopped || here.is_empty() && there == all, "{here:?} {there:?}");
            // The newest come first.
            let texts = world.texts("stick/b");
            assert_eq!(texts, ["three", "two", "one"][..texts.len()]);
            world.has("stick/b", &["four"]);
            assert_eq!(world.texts("stick/b")[0], "four");
        },
    );
}

#[test]
fn whenever_versions_of_the_same_numbers_stop_coming_each_is_on_one_of_the_drives() {
    let all = ["four", "one", "three", "two"];
    stopped(
        "numbers",
        |world| {
            // Without a clock both begin at the first.
            world.is_set = false;
            world.has("home/a", &["one", "two"]);
            world.moves("home/a", "stick/b");
            world.has("stick/b", &["three", "four"]);
        },
        |world| {
            let [from, to] = ["home/a", "stick/b"].map(|name| world.path(name));
            let _ = world.home.follow(&Moved { from, to, joins: false }, world);
        },
        |world, (), is_stopped| {
            let [here, there] = [&world.home, &world.stick].map(|store| texts_in(store, false));
            for text in all {
                let is_there = |texts: &[String]| texts.iter().any(|one| one == text);
                assert!(is_there(&here) || is_there(&there), "{text}: {here:?} {there:?}");
            }
            assert!(is_stopped || here.is_empty() && there == all, "{here:?} {there:?}");
            let texts = world.texts("stick/b");
            assert_eq!(texts, ["four", "three", "two", "one"][..texts.len()]);
            // It goes on where it stopped, and nothing is there twice.
            let [from, to] = ["home/a", "stick/b"].map(|name| world.path(name));
            world.home.follow(&Moved { from, to, joins: false }, world).unwrap();
            assert_eq!(world.texts("stick/b"), ["four", "three", "two", "one"]);
        },
    );
}

#[test]
fn a_document_that_lost_its_list_keeps_its_versions() {
    let mut world = World::new("lost-list");
    world.has("home/a", &["one", "two"]);
    let id = fs::read_dir(&world.home.place.store).unwrap().next().unwrap().unwrap().path();
    let list = fs::read(id.join(INDEX)).unwrap();
    // A drive that was pulled out as one list took the place of another has
    // the new one still by the name it was written under, half of it, or
    // neither.
    for new in [Some(&list[..]), Some(&list[..list.len() / 2]), None] {
        fs::remove_file(id.join(INDEX)).unwrap();
        if let Some(new) = new {
            fs::write(id.join(NEW), new).unwrap();
        }
        world.starts();
        assert_eq!(all_in(&world.home), ["one", "two"]);
        assert_eq!(world.texts("home/a"), ["two", "one"]);
        world.keeps("home/a").unwrap();
        world.starts();
        assert_eq!(world.texts("home/a"), ["two", "one"]);
    }
    world.has("home/a", &["three"]);
    assert_eq!(world.texts("home/a"), ["three", "two", "one"]);
    // Those of a file that holds something else are there and nobody's.
    fs::remove_file(id.join(INDEX)).unwrap();
    world.starts();
    world.saves("home/a", "another");
    assert!(world.rows("home/a").is_empty());
    world.has("home/a", &["another"]);
    assert_eq!(all_in(&world.home), ["another", "one", "three", "two"]);
}

/// The folder of the only document in `store`.
fn only(store: &Store) -> PathBuf {
    fs::read_dir(&store.place.store).unwrap().next().unwrap().unwrap().path()
}

#[test]
fn a_list_that_cannot_be_written_again_costs_no_version() {
    // docd runs on, or starts again meanwhile.
    for starts in [false, true] {
        let mut world = World::new("unwritten");
        world.has("stick/a", &["one", "two"]);
        fs::remove_file(only(&world.stick).join(INDEX)).unwrap();
        if starts {
            world.starts();
        }
        // The stick is full, or can only be read.
        world.disk.stops_after(0, libc::ENOSPC);
        for _ in 0..2 {
            assert_eq!(world.texts("stick/a"), ["two", "one"]);
            world.stick.look(Some(world.now), 5).unwrap();
        }
        assert!(world.keeps("stick/a").is_err(), "nothing is promised that is not written");
        world.disk.works();
        world.has("stick/a", &["two", "three"]);
        for _ in 0..2 {
            world.stick.look(Some(world.now), 5).unwrap();
            assert_eq!(world.texts("stick/a"), ["three", "two", "one"]);
            assert_eq!(all_in(&world.stick), ["one", "three", "two"]);
            world.starts();
        }
    }
}

#[test]
fn a_list_beside_the_old_one_is_kept_while_it_cannot_take_its_place() {
    let mut world = World::new("beside");
    world.has("stick/a", &["one", "two"]);
    let id = only(&world.stick);
    fs::rename(id.join(INDEX), id.join(NEW)).unwrap();
    world.starts();
    world.disk.fails_after(1, libc::EIO);
    assert_eq!(world.texts("stick/a"), ["two", "one"]);
    assert!(world.disk.works());
    world.saves("stick/a", "three");
    world.starts();
    // It says who kept them and of which file they are.
    let by = |rows: Vec<Row>| rows.into_iter().map(|row| row.by).collect::<Vec<_>>();
    assert_eq!(by(world.rows("stick/a")), vec![Keeper::App("org.one".into()); 2]);
}

#[test]
fn versions_go_from_a_full_drive_though_their_list_cannot_be_written() {
    let mut world = World::new("full-lost");
    world.has("stick/a", &["one", "two"]);
    fs::remove_file(only(&world.stick).join(INDEX)).unwrap();
    world.starts();
    world.disk.hook({
        let disk = Arc::downgrade(&world.disk);
        // There is no room for what is written.
        move |what| {
            if let (Some(disk), "write") = (disk.upgrade(), what) {
                disk.fails_after(0, libc::ENOSPC);
            }
        }
    });
    let found = world.stick.used().unwrap();
    assert_eq!(found, [(String::new(), (6, 2))].into(), "they are counted apart");
    world.stick.clear("").unwrap();
    assert!(world.is_empty());
}

#[test]
fn a_lost_list_costs_no_version_while_another_computer_may_be_at_work() {
    let mut world = World::new("lost-remote");
    world.has("home/a", &["one", "two"]);
    let place = Place { remote: true, ..world.home.place.clone() };
    let disk = world.disk.clone();
    let starts = || Arc::new(Store::new(place.clone(), disk.clone()));
    let id = only(&world.home);
    world.home = starts();
    world.home.used().unwrap();
    fs::remove_file(id.join(INDEX)).unwrap();
    // A docd that ran meanwhile knows that this is no first list.
    assert_eq!(world.texts("home/a"), ["two", "one"]);
    fs::remove_file(id.join(INDEX)).unwrap();
    let numbers = || {
        let names = fs::read_dir(&id).unwrap().map(|entry| entry.unwrap().file_name());
        let numbers = names.filter_map(|name| name.into_string().ok()?.parse().ok());
        numbers.collect::<BTreeSet<u64>>()
    };
    let there = numbers();
    let ages = |number: &u64| {
        let version = File::open(id.join(number.to_string())).unwrap();
        let then = std::time::SystemTime::now() - Duration::from_secs(2 * DAY as u64);
        version.set_modified(then).unwrap();
    };
    ages(there.first().unwrap());
    world.home = starts();
    world.home.look(Some(world.now), 5).unwrap();
    assert_eq!(numbers(), there);
    assert!(!id.join(INDEX).exists(), "the other computer has it written soon");
    ages(there.last().unwrap());
    world.home = starts();
    assert_eq!(world.texts("home/a"), ["two", "one"]);
    assert_eq!(all_in(&world.home), ["one", "two"]);
}

#[test]
fn only_who_may_read_every_file_has_versions_by_their_content() {
    let mut world = World::new("by-content");
    let confined = |world: &World, name: &str| {
        let rows = world
            .with(name, |store, named| store.list(Named { by_content: false, ..named }).unwrap());
        rows.len()
    };
    let lost = |world: &World, versions: usize| {
        let ids = fs::read_dir(&world.stick.place.store).unwrap().map(|id| id.unwrap().path());
        let is_it = |id: &PathBuf| fs::read_dir(id).unwrap().count() == versions + 1;
        fs::remove_file(ids.into_iter().find(is_it).unwrap().join(INDEX)).unwrap();
    };
    world.has("stick/letter", &["one", "two"]);
    // docd remembers of which file they are as long as it runs.
    lost(&world, 2);
    assert_eq!(confined(&world, "stick/letter"), 2);
    lost(&world, 2);
    world.starts();
    world.saves("stick/copy", "two");
    assert_eq!((confined(&world, "stick/copy"), confined(&world, "stick/letter")), (0, 0));
    assert_eq!(world.texts("stick/copy"), ["two", "one"]);
    // The app's versions of the copy are a document of their own.
    let file = File::open(world.path("stick/copy")).unwrap();
    let now = Moment(world.now, 0);
    let (why, is_set, percent, is_apart) = (Kept::Opened, true, 5, false);
    let asks = Asks { app: "org.two", why, now, is_set, percent, is_apart };
    let kept = world.with("stick/copy", |store, named| {
        store.keep(Named { by_content: false, ..named }, &file, &asks)
    });
    assert_eq!((kept, confined(&world, "stick/copy")), (Ok(()), 1));
    assert_eq!(world.texts("stick/letter"), ["two", "one"]);
}

#[test]
fn a_store_is_read_once_whatever_lies_in_it() {
    let mut world = World::new("strange");
    world.has("home/a", &["one"]);
    let store = &world.folders()[0];
    fs::write(store.join("0123456789abcdef"), "a file").unwrap();
    std::os::unix::fs::symlink("/", store.join("a".repeat(16))).unwrap();
    let lists = [("b", INDEX_MAX + 1, false), ("c", 0, true)];
    for (id, size, is_folder) in lists {
        let list = store.join(id.repeat(16)).join(INDEX);
        fs::create_dir_all(if is_folder { &list } else { list.parent().unwrap() }).unwrap();
        if !is_folder {
            File::create(&list).unwrap().set_len(size).unwrap();
        }
    }
    world.starts();
    assert_eq!(world.home.used().unwrap(), [("org.one".into(), (3, 1))].into());
    assert!(world.home.table().tag.is_some(), "it is read again for each question");
    assert_eq!(world.texts("home/a"), ["one"]);
}

#[test]
fn a_store_without_measure_is_not_read_and_takes_no_memory() {
    let world = World::new("without-measure");
    let store = &world.folders()[1];
    let id = |number: u32| format!("{number:016x}");
    for number in 0..3 {
        let path = "x".repeat(usize::try_from(ALL_MAX / 2).unwrap());
        puts(store, &id(number), &Index::new(path, None));
    }
    let is_refused = || {
        let used = world.stick.used().map(|_| ()).map_err(|why| why.kind());
        let table = world.stick.table();
        assert!(table.documents.is_empty() && table.turns.is_empty());
        used == Err(io::ErrorKind::FileTooLarge)
    };
    assert!(is_refused());
    // It is not read a second time as long as nothing is made or removed
    // there.
    for number in 0..3 {
        fs::write(store.join(id(number)).join(INDEX), "").unwrap();
    }
    assert!(is_refused());
    fs::remove_dir_all(store.join(id(0))).unwrap();
    assert_eq!(world.stick.used().unwrap(), BTreeMap::new());
}

#[test]
fn a_stick_that_is_pulled_out_meanwhile_has_all_it_had_when_it_is_back() {
    for cut in [Cut::Not, Cut::Kept, Cut::Undone, Cut::Lists] {
        for step in 0.. {
            assert!(step < 100, "it does not come to an end");
            let mut world = World::new("pulled");
            world.has("stick/a", &["one", "two"]);
            world.saves("stick/a", "three");
            let store = PathBuf::from(&world.stick.place.store);
            world.disk.all_written(&store);
            let (top, away) = (world.path("stick"), world.path("away"));
            world.disk.stops_after(step, libc::ENODEV);
            let left = Mutex::new(step);
            world.disk.hook({
                let (top, away) = (top.clone(), away.clone());
                move |_| {
                    let mut left = left.lock().unwrap();
                    if *left == 0 {
                        let _ = fs::rename(&top, &away);
                    }
                    *left = left.saturating_sub(1);
                }
            });
            let kept = world.keeps("stick/a");
            world.disk.no_hook();
            if !world.disk.works() {
                assert_eq!((step > 6, kept), (true, Ok(())));
                break;
            }
            // What comes after the new list was written out is no reason
            // to fail, and says nothing of the version.
            if let Err(why) = kept {
                assert_eq!(why, Refused::NotKept(NoVersions::Drive(Why::DriveGone)));
            }
            // Nothing is taken for deleted because its drive is not there.
            let path = world.path("stick/a");
            let _ = world.stick.goes(1, |going| going == path);
            let _ = world.stick.went(1, &world);
            let _ = world.stick.look(Some(world.now + 90 * DAY), 5);
            fs::rename(&away, &top).unwrap();
            world.disk.cut(&store, cut);
            let texts = world.texts("stick/a");
            let all = ["three", "two", "one"];
            assert!(texts == all || texts == all[1..], "{cut:?} {step} {texts:?}");
            world.keeps("stick/a").unwrap();
            assert_eq!(world.texts("stick/a"), all);
            all_in(&world.stick);
        }
    }
}

#[test]
fn a_full_drive_keeps_what_it_has_and_room_for_the_document() {
    let mut world = World::new("full");
    world.has("home/a", &["one"]);
    world.saves("home/a", "two");
    let full = Err(Refused::NotKept(NoVersions::Drive(Why::Full)));
    // There is room for the version, but not for the document after it.
    world.disk.set_room(SPARE + 5, 1 << 40);
    assert_eq!(world.keeps("home/a"), full);
    assert_eq!(world.texts("home/a"), ["one"]);
    // A copy that shares its data takes none.
    world.disk.shares();
    assert_eq!(world.keeps("home/a"), Ok(()));
    // The drive finds out in the middle.
    world.saves("home/a", "three");
    for step in 0.. {
        world.disk.did();
        world.disk.fails_after(step, libc::ENOSPC);
        let kept = world.keeps("home/a");
        let texts = world.texts("home/a");
        if !world.disk.works() {
            break;
        }
        if kept.is_err() {
            assert_eq!(kept, full, "after {:?}", world.disk.did());
        }
        assert!(texts.ends_with(&["two".into(), "one".into()]), "{texts:?}");
        all_in(&world.home);
    }
    assert_eq!(world.texts("home/a"), ["three", "two", "one"]);
}

#[test]
fn a_file_that_is_written_to_meanwhile_is_kept_as_it_was_at_one_time() {
    let world = World::new("changed");
    world.saves("home/a", "one");
    let path = world.path("home/a");
    let writes = Arc::new(Mutex::new(2));
    world.disk.hook({
        let writes = writes.clone();
        move |what| {
            let mut writes = writes.lock().unwrap();
            if what == "copy" && *writes > 0 {
                *writes -= 1;
                fs::write(&path, format!("then {writes}")).unwrap();
            }
        }
    });
    world.keeps("home/a").unwrap();
    assert_eq!(world.texts("home/a"), ["then 0"]);
    // Somebody writes to it all the time.
    *writes.lock().unwrap() = usize::MAX;
    let changed = Err(Refused::NotKept(NoVersions::Drive(Why::Changed)));
    world.saves("home/a", "two");
    assert_eq!(world.keeps("home/a"), changed);
    assert_eq!(world.texts("home/a"), ["then 0"]);
    all_in(&world.home);
}

#[test]
fn the_same_again_is_no_version() {
    let mut world = World::new("same");
    world.has("home/a", &["one", "one", "two", "two", "one"]);
    assert_eq!(world.texts("home/a"), ["one", "two", "one"]);
    // A large one is compared piece by piece.
    let mut large = "x".repeat(PIECE + 9);
    world.has("home/b", &[&large, &large]);
    assert_eq!(world.rows("home/b").len(), 1);
    large.replace_range(PIECE + 8.., "y");
    world.has("home/b", &[&large]);
    assert_eq!(world.rows("home/b").len(), 2);
}

#[test]
fn a_file_that_nobody_touched_is_not_read_again() {
    let mut world = World::new("untouched");
    world.has("home/a", &["one"]);
    // What says so is that another version is taken for the same.
    let id = fs::read_dir(&world.home.place.store).unwrap().next().unwrap().unwrap().path();
    let version = id.join(world.rows("home/a")[0].number.to_string());
    replaces(&version, b"eno");
    world.keeps("home/a").unwrap();
    assert_eq!(world.texts("home/a"), ["eno"]);
    // It was touched, and is another file at the same place.
    for change in [true, false] {
        thread::sleep(Duration::from_millis(20));
        if change {
            fs::write(world.path("home/a"), "two").unwrap();
        } else {
            world.saves("home/a", "one");
        }
        world.keeps("home/a").unwrap();
    }
    assert_eq!(world.texts("home/a"), ["one", "two", "eno"]);
}

#[test]
fn a_clock_that_jumps_makes_no_version_go() {
    let mut world = World::new("clock");
    world.has("home/a", &["one", "two"]);
    world.now -= 400 * DAY;
    world.has("home/a", &["three", "four"]);
    world.home.look(Some(world.now), 5).unwrap();
    // One that nobody set says that it is 1970.
    let now = std::mem::replace(&mut world.now, 0);
    world.is_set = false;
    world.has("home/a", &["five", "six"]);
    world.home.look(None, 5).unwrap();
    let all = ["six", "five", "four", "three", "two", "one"];
    assert_eq!(world.texts("home/a"), all);
    // It is set again: nothing is old at once.
    world.home.look(Some(now + 400 * DAY), 5).unwrap();
    (world.now, world.is_set) = (now + 400 * DAY, true);
    let texts = world.texts("home/a");
    assert_eq!(texts[..2], all[..2]);
    // Those from before are as old as the clock says that was right then.
    assert_eq!(texts[2..], ["four", "two"]);
}

#[test]
fn two_apps_that_keep_one_file_at_once_lose_nothing() {
    let world = World::new("at-once");
    world.saves("home/a", "0");
    thread::scope(|scope| {
        for app in 1..=4 {
            let world = &world;
            scope.spawn(move || {
                for time in 0..12 {
                    let new = world.path(&format!("new-{app}"));
                    fs::write(&new, format!("{app} for the {time}. time")).unwrap();
                    fs::rename(new, world.path("home/a")).unwrap();
                    world.keeps_for(&format!("org.{app}"), "home/a").unwrap();
                }
            });
        }
    });
    let rows = world.rows("home/a");
    assert!(rows.is_sorted_by(|a, b| a.number > b.number));
    // Each time there was something new, unless another app kept it.
    assert!(rows.len() >= 12, "{}", rows.len());
    world.texts("home/a");
    assert_eq!(fs::read_dir(&world.home.place.store).unwrap().count(), 1);
    world.saves("home/a", "last");
    world.keeps("home/a").unwrap();
    assert_eq!(world.texts("home/a")[0], "last");
    assert_eq!(all_in(&world.home).len(), world.rows("home/a").len());
}

#[test]
fn a_new_file_is_taken_in_once_whoever_comes_first() {
    let world = World::new("first");
    world.saves("home/a", "0");
    world.with("home/a", |store, named| {
        store.folder().unwrap();
        // Two apps found at the same time that there is nothing of it.
        let first = store.new_document(named);
        assert!(first.is_some());
        assert_eq!(store.new_document(named), None);
        assert_eq!(store.find(named), first);
        // Nor does it matter by which name.
        assert_eq!(store.new_document(Named { name: "/other", ..named }), None);
    });
}

#[test]
fn a_long_copy_keeps_nobody_waiting_but_those_of_the_same_file() {
    let world = World::new("side-by-side");
    world.saves("home/long", "long");
    world.saves("home/short", "short");
    let (copies, begun) = channel();
    let (goes_on, may_go_on) = channel::<()>();
    let gate = Mutex::new(Some((copies, may_go_on)));
    world.disk.hook(move |what| {
        // The first copy waits.
        let gate = if what == "copy" { gate.lock().unwrap().take() } else { None };
        if let Some((copies, may_go_on)) = gate {
            copies.send(()).unwrap();
            may_go_on.recv().unwrap();
        }
    });
    thread::scope(|scope| {
        let long = scope.spawn(|| world.keeps_for("org.one", "home/long"));
        begun.recv().unwrap();
        let (kept, is_kept) = channel();
        let of_the_same = world.keeps_for("org.two", "home/short");
        assert_eq!((of_the_same, world.texts("home/short")), (Ok(()), vec!["short".into()]));
        world.home.look(Some(world.now), 5).unwrap();
        assert!(world.rows("home/long").is_empty());
        let world = &world;
        scope.spawn(move || kept.send(world.keeps_for("org.two", "home/long")));
        assert!(is_kept.recv_timeout(Duration::from_millis(50)).is_err());
        goes_on.send(()).unwrap();
        assert_eq!(long.join().unwrap(), Ok(()));
        assert_eq!(is_kept.recv(), Ok(Ok(())));
    });
    assert_eq!(world.texts("home/long"), ["long"]);
}

/// Puts `text` in the place of a file of a store, which may be read only.
fn replaces(path: &Path, text: &[u8]) {
    fs::remove_file(path).unwrap();
    fs::write(path, text).unwrap();
}

/// Has a document in a store that somebody else put there.
fn puts(store: &Path, id: &str, index: &Index) {
    fs::create_dir(store.join(id)).unwrap();
    fs::write(store.join(id).join(INDEX), serde_json::to_vec(index).unwrap()).unwrap();
    for row in &index.rows {
        fs::write(store.join(id).join(row.number.to_string()), "x".repeat(row.size as usize))
            .unwrap();
    }
}

#[test]
fn ten_thousand_versions_are_kept_listed_and_thinned_out() {
    let mut world = World::new("many");
    world.saves("home/a", "now");
    let count = thin::ROWS as u64;
    // One each four seconds, for half a day.
    let rows = (1..=count).map(|number| row(number, NOW - 4 * (count - number) as i64, 9));
    let index = Index { last: count, ..Index::new(world.path("home/a"), None) };
    puts(&world.folders()[0], &"a".repeat(16), &Index { rows: rows.collect(), ..index });
    assert_eq!(world.rows("home/a").len(), thin::ROWS);
    world.now += 1;
    world.keeps("home/a").unwrap();
    // No document has more. The first goes for the last.
    let rows = world.rows("home/a");
    let ends = (rows[0].number, rows[rows.len() - 1].number);
    assert_eq!((rows.len(), ends), (thin::ROWS, (count + 1, 2)));
    world.home.look(Some(NOW + 2 * DAY), 5).unwrap();
    let hours = world.rows("home/a").len();
    assert!((12..=13).contains(&hours), "{hours}");
    all_in(&world.home);
}

#[test]
fn ten_thousand_documents_are_found_and_follow_their_folder() {
    let mut world = World::new("documents");
    let store = &world.folders()[0];
    for number in 0..10_000 {
        let path =
            world.path(&format!("home/{}/{number}", if number < 100 { "few" } else { "many" }));
        let rows = vec![row(1, NOW + number, 1)];
        let index = Index { last: 1, rows, ..Index::new(path, None) };
        puts(store, &format!("{number:016x}"), &index);
    }
    fs::create_dir(world.path("home/few")).unwrap();
    world.saves("home/few/7", "seven");
    world.saves("home/many/700", "seven hundred");
    assert_eq!(world.home.used().unwrap(), [("org.one".into(), (10_000, 10_000))].into());
    assert_eq!(world.rows("home/few/7")[0].moment.0, NOW + 7);
    world.moved("home/few", "home/some/few");
    assert_eq!(world.rows("home/some/few/7")[0].moment.0, NOW + 7);
    assert_eq!(world.rows("home/many/700")[0].moment.0, NOW + 700);
    // Then there is room for nine tenths of them.
    world.disk.set_room(1 << 40, 180_000);
    world.now += DAY;
    world.keeps("home/many/700").unwrap();
    let (bytes, count) = world.home.used().unwrap()["org.one"];
    assert_eq!((bytes, count), (9_000, 9_000 - 12));
    assert_eq!(world.texts("home/many/700").len(), 1);
}

#[test]
fn a_file_that_is_saved_over_keeps_its_versions_and_one_that_was_moved_too() {
    let mut world = World::new("found");
    world.has("home/a", &["one", "two"]);
    fs::write(world.path("home/a"), "written in place").unwrap();
    assert_eq!(world.texts("home/a"), ["two", "one"]);
    // Another program moves it, which docd is not told.
    world.moves("home/a", "home/b");
    assert_eq!(world.texts("home/b"), ["two", "one"]);
    world.keeps("home/b").unwrap();
    world.saves("home/a", "another");
    assert!(world.rows("home/a").is_empty());
    world.has("home/a", &["another"]);
    // They change places, by a third name.
    world.moves("home/a", "home/c");
    world.moves("home/b", "home/a");
    world.moves("home/c", "home/b");
    world.has("home/b", &["another one"]);
    world.has("home/a", &["three"]);
    assert_eq!(world.texts("home/b")[0], "another one");
    assert_eq!(world.texts("home/a")[0], "three");
    let count = all_in(&world.home).len();
    assert_eq!(count, 6);
}

#[test]
fn one_that_is_moved_over_another_has_its_own() {
    let mut world = World::new("over");
    world.has("home/a", &["a1", "a2"]);
    world.has("home/b", &["b1"]);
    // By another program: `b` left its own place.
    world.moves("home/b", "home/a");
    world.keeps("home/a").unwrap();
    assert_eq!(world.texts("home/a"), ["b1"]);
    // Those of the other are kept until their room is needed.
    assert_eq!(all_in(&world.home), ["a1", "a2", "b1"]);
    world.starts();
    world.home.look(Some(world.now), 5).unwrap();
    assert_eq!(world.texts("home/a"), ["b1"]);
}

#[test]
fn versions_follow_a_file_into_the_trash_and_back_and_a_folder_with_all_in_it() {
    let mut world = World::new("followed");
    world.has("home/work/a", &["one", "two"]);
    world.has("home/work/deep/b", &["three"]);
    world.has("home/work-2", &["four"]);
    world.moved("home/work", "home/trash/work.2");
    // A new file at the old place is another one.
    world.saves("home/work/a", "new");
    assert!(world.rows("home/work/a").is_empty());
    assert_eq!(world.texts("home/work-2"), ["four"]);
    fs::remove_dir_all(world.path("home/work")).unwrap();
    world.moved("home/trash/work.2", "home/work");
    world.starts();
    assert_eq!(world.texts("home/work/a"), ["two", "one"]);
    assert_eq!(world.texts("home/work/deep/b"), ["three"]);
}

#[test]
fn versions_go_with_what_is_deleted_for_good_and_with_nothing_else() {
    let mut world = World::new("gone");
    world.has("home/work/a", &["one"]);
    world.has("home/work/b", &["two"]);
    world.has("home/c", &["three"]);
    let work = world.path("home/work");
    world.home.goes(1, |path| is_in(path, &work)).unwrap();
    // The job was stopped before the second one.
    fs::remove_file(world.path("home/work/a")).unwrap();
    world.home.went(1, &world).unwrap();
    assert_eq!(all_in(&world.home), ["three", "two"]);
    world.saves("home/work/a", "new");
    assert!(world.rows("home/work/a").is_empty());
    assert_eq!(world.texts("home/work/b"), ["two"]);
    // A job that is unknown says nothing.
    world.home.went(1, &world).unwrap();
    fs::remove_dir_all(&work).unwrap();
    world.home.went(2, &world).unwrap();
    assert_eq!(all_in(&world.home), ["three", "two"]);
}

#[test]
fn a_file_that_another_program_deletes_leaves_its_versions_to_nobody() {
    let mut world = World::new("away");
    world.has("home/a", &["one"]);
    fs::remove_file(world.path("home/a")).unwrap();
    world.home.look(Some(world.now), 5).unwrap();
    world.saves("home/a", "new");
    assert!(world.rows("home/a").is_empty());
    world.has("home/a", &["new"]);
    world.starts();
    assert_eq!(world.texts("home/a"), ["new"]);
    assert_eq!(all_in(&world.home), ["new", "one"]);
}

#[test]
fn versions_go_from_drive_to_drive_and_join_those_that_are_there() {
    let mut world = World::new("drives");
    world.has("home/a", &["one", "two"]);
    let moved = world.moves("home/a", "stick/a");
    // An app was faster than the versions.
    world.has("stick/a", &["three"]);
    world.follow(&moved);
    assert_eq!(world.texts("stick/a"), ["three", "two", "one"]);
    assert!(all_in(&world.home).is_empty());
    // The stick is attached elsewhere, and what is on it is the same.
    fs::rename(world.path("stick"), world.path("volume")).unwrap();
    let place =
        Place { store: world.path("volume/store"), top: Some(world.path("volume")), remote: false };
    world.stick = Arc::new(Store::new(place, world.disk.clone()));
    assert_eq!(world.texts("volume/a"), ["three", "two", "one"]);
    world.moved("volume/a", "home/b");
    assert_eq!(world.texts("home/b"), ["three", "two", "one"]);
    assert!(world.is_empty() || all_in(&world.stick).is_empty());
}

#[test]
fn versions_stay_behind_on_a_drive_when_the_other_has_no_room() {
    let mut world = World::new("behind");
    world.has("home/a", &["one", "two"]);
    let moved = world.moves("home/a", "stick/a");
    world.disk.set_room(SPARE, 1 << 40);
    world.follow(&moved);
    assert!(world.rows("stick/a").is_empty());
    assert_eq!(all_in(&world.home), ["one", "two"]);
    // They are its own again when it comes back.
    world.disk.set_room(1 << 40, 1 << 40);
    world.moved("stick/a", "home/a");
    assert_eq!(world.texts("home/a"), ["two", "one"]);
}

#[test]
fn an_app_has_its_share_of_the_drive_and_the_oldest_go_first() {
    let mut world = World::new("share");
    world.has("home/a", &["1234567890", "123456789012"]);
    world.saves("home/other", "1234567890");
    world.keeps_for("org.two", "home/other").unwrap();
    world.has("home/b", &["b"]);
    world.disk.set_room(1 << 40, 600);
    // 30 bytes. The newest of a document is the last to go.
    world.has("home/b", &["12345678", "1234567"]);
    assert_eq!(world.rows("home/a").len(), 1);
    assert_eq!(world.rows("home/b").len(), 3);
    world.has("home/b", &["12345678901234567890"]);
    assert!(world.rows("home/a").is_empty());
    assert_eq!(world.texts("home/b"), ["12345678901234567890"]);
    assert_eq!(world.rows("home/other").len(), 1);
    // One that is larger than all of it has none, and costs no other.
    let large = "x".repeat(31);
    world.saves("home/b", &large);
    let too_large = NoVersions::TooLarge;
    assert_eq!(world.keeps("home/b"), Err(Refused::NotKept(too_large.clone())));
    assert_eq!(world.home.refuses(31, 5), Some(too_large));
    assert_eq!(world.home.refuses(30, 5), None);
    assert_eq!(world.rows("home/b").len(), 1);
    world.saves("home/c", &large);
    assert!(world.keeps("home/c").is_err());
    assert_eq!(fs::read_dir(&world.home.place.store).unwrap().count(), 2);
}

#[test]
fn versions_that_come_from_another_drive_have_no_more_room_than_any() {
    let mut world = World::new("room-there");
    world.has("stick/a", &["123456789012", "123456789013", "123456789014"]);
    // 30 bytes for an app.
    world.disk.set_room(1 << 40, 600);
    world.moved("stick/a", "home/a");
    assert_eq!(world.texts("home/a"), ["123456789014", "123456789013"]);
    // Nor has one document, whoever kept them.
    world.disk.set_room(1 << 40, 1 << 40);
    let (count, size) = (thin::TIMES + 2, thin::LEAST);
    let by = |number| match number % 2 {
        0 => Keeper::Computer,
        _ => Keeper::App("org.one".into()),
    };
    let rows = (1..=count).map(|number| Row { by: by(number), ..row(number, NOW, size) });
    world.saves("stick/b", "b");
    let identity = identity_at(&world.path("stick/b"));
    let index = Index { last: count, rows: rows.collect(), ..Index::new("b".into(), identity) };
    puts(&world.folders()[1], &"b".repeat(16), &index);
    world.moved("stick/b", "home/b");
    let there: Vec<u64> = world.rows("home/b").iter().map(|row| row.number).collect();
    assert_eq!(there, (3..=count).rev().collect::<Vec<_>>());
    assert!(all_in(&world.stick).is_empty());
}

#[test]
fn versions_that_the_computer_made_have_a_share_of_the_drive_too() {
    let world = World::new("computer");
    let rows = (1..=4).map(|number| Row { by: Keeper::Computer, ..row(number, NOW, 10) });
    let index = Index::new(world.path("home/a"), None);
    puts(&world.folders()[0], &"a".repeat(16), &Index { last: 4, rows: rows.collect(), ..index });
    world.saves("home/a", "a");
    world.disk.set_room(1 << 40, 600);
    world.home.look(Some(NOW), 5).unwrap();
    assert_eq!(world.rows("home/a").len(), 3);
}

#[test]
fn a_list_that_says_any_size_is_added_up_all_the_same() {
    let world = World::new("sizes");
    let rows = [row(1, NOW, u64::MAX), row(2, NOW, u64::MAX)].to_vec();
    let index = Index { last: 2, rows, ..Index::new(world.path("home/a"), None) };
    let folder = world.folders()[0].join("a".repeat(16));
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(INDEX), serde_json::to_vec(&index).unwrap()).unwrap();
    assert_eq!(world.home.used().unwrap(), [("org.one".into(), (u64::MAX, 2))].into());
}

#[test]
fn what_docd_did_not_write_is_left_alone() {
    let mut world = World::new("odd");
    world.has("home/a", &["one"]);
    let store = &world.folders()[0];
    // By a later docd, damaged, and nothing of the kind.
    let index = Index::new(world.path("home/b"), None);
    let rows = vec![row(1, NOW, 3)];
    puts(store, &"b".repeat(16), &Index { form: 9, last: 1, rows, ..index });
    fs::create_dir(store.join("c".repeat(16))).unwrap();
    for file in ["index.json", "1", "2", "notes"] {
        fs::write(store.join("c".repeat(16)).join(file), "{").unwrap();
    }
    fs::write(store.join("notes"), "mine").unwrap();
    let there = || {
        let of = |id: &str| fs::read_dir(store.join(id.repeat(16))).unwrap().count();
        (of("b"), of("c"), store.join("notes").exists())
    };
    for _ in 0..2 {
        assert_eq!(world.texts("home/a"), ["one"]);
        world.saves("home/b", "new");
        world.keeps("home/b").unwrap();
        assert_eq!(world.texts("home/b"), ["new"]);
        world.home.look(Some(world.now), 5).unwrap();
        assert_eq!(there(), (2, 4, true));
        world.starts();
    }
}

#[test]
fn what_another_computer_may_be_at_work_on_is_left_for_a_day() {
    let mut world = World::new("remote");
    world.has("home/a", &["one"]);
    let place = Place { remote: true, ..world.home.place.clone() };
    let id = fs::read_dir(&place.store).unwrap().next().unwrap().unwrap().path();
    fs::write(id.join("9999999999"), "theirs").unwrap();
    let old = File::create(id.join("8")).unwrap();
    old.set_modified(std::time::SystemTime::now() - Duration::from_secs(2 * DAY as u64)).unwrap();
    world.home = Arc::new(Store::new(place, world.disk.clone()));
    assert_eq!(world.texts("home/a"), ["one"]);
    assert!(id.join("9999999999").exists() && !id.join("8").exists());
    // It lists it, and has another document.
    let mut index = Index::read(&fs::read(id.join(INDEX)).unwrap()).unwrap();
    index.last = 9_999_999_999;
    index.rows.push(row(index.last, NOW, 6));
    replaces(&id.join(INDEX), &serde_json::to_vec(&index).unwrap());
    let theirs = Index::new(world.path("home/b"), None);
    let theirs = Index { last: 1, rows: vec![row(1, NOW, 4)], ..theirs };
    puts(&world.folders()[0], &"b".repeat(16), &theirs);
    world.saves("home/b", "ours");
    assert_eq!(world.texts("home/a"), ["theirs", "one"]);
    assert_eq!(world.texts("home/b"), ["xxxx"]);
    world.has("home/a", &["two"]);
    assert_eq!(world.texts("home/a"), ["two", "theirs", "one"]);
}
