// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Versions of real files in a home of their own.

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use file_work::apps::Refused;
use file_work::plan::{Moment, Person};
use file_work::versions::{AppUse, NoVersions};

use super::disk::Direct;
use super::place::Drives;
use super::*;
use crate::kept::tests::Folder;

const NOW: Moment = Moment(1_800_000_000, 0);

const DAY: i64 = 24 * 60 * 60;

/// For how long a test waits at the most.
const WITHIN: Duration = Duration::from_secs(20);

thread_local! {
    /// How long after [`NOW`] it is for a test, in seconds.
    static LATER: Cell<i64> = const { Cell::new(0) };
}

/// What versions are made with in `folder`, which has the `home`, and the
/// other files that say something if a test wrote them.
pub(crate) fn given(folder: &Path) -> Given {
    let home = folder.join("home").to_str().unwrap().to_owned();
    Given {
        finds: Box::new(Drives { person: Person { uid: sysapi::process::uid(), home } }),
        disk: Arc::new(Direct),
        settings: (folder.join("system.json"), folder.join("own.json")),
        clock: folder.join("clock"),
        known: folder.join("versions.json"),
        now: || Moment(NOW.0 + LATER.get(), 0),
    }
}

struct World {
    folder: Folder,
    versions: Versions,
}

impl World {
    fn new(name: &str) -> World {
        let folder = Folder::new(&format!("versions-{name}"));
        let folder = Folder(std::mem::take(&mut { folder }.0).canonicalize().unwrap());
        fs::create_dir(folder.0.join("home")).unwrap();
        fs::write(folder.0.join("clock"), "Synchronized: yes, at 10:00\n").unwrap();
        let versions = Versions::new(given(&folder.0));
        World { folder, versions }
    }

    fn path(&self, name: &str) -> String {
        self.folder.0.join("home").join(name).to_str().unwrap().to_owned()
    }

    fn sets(&self, settings: &str) {
        fs::write(self.folder.0.join("own.json"), settings).unwrap();
    }

    fn has(&self, app: &str, name: &str, texts: &[&str]) {
        for text in texts {
            fs::write(self.path(name), text).unwrap();
            self.versions.keep(&self.path(name), app, Kept::Saved, None, false).unwrap();
        }
    }

    fn texts(&self, name: &str) -> Vec<String> {
        let path = self.path(name);
        let (rows, _) = self.versions.list(&path, false).unwrap();
        let texts = rows.iter().map(|row| {
            let opened = self.versions.open(&path, &row.version().id, false);
            let (opened, file) = opened.unwrap();
            assert_eq!(opened, *row);
            std::io::read_to_string(file).unwrap()
        });
        texts.collect()
    }

    fn apps(&self) -> Vec<(String, u64)> {
        let used = self.versions.used().unwrap();
        assert_eq!(used.bytes, used.apps.iter().map(|used| used.bytes).sum::<u64>());
        used.apps.into_iter().map(|AppUse { app, count, .. }| (app, count)).collect()
    }

    fn moves(&self, from: &str, to: &str) -> Moved {
        fs::rename(self.path(from), self.path(to)).unwrap();
        Moved { from: self.path(from), to: self.path(to), joins: false }
    }
}

#[test]
fn what_the_person_left_out_is_a_version_that_the_file_never_was() {
    let world = World::new("left-out");
    world.has("org.one", "a", &["one"]);
    let left_out = |text: &str| {
        let path = world.folder.0.join("left-out");
        fs::write(&path, text).unwrap();
        let file = fs::File::open(path).unwrap();
        world
            .versions
            .keep(&world.path("a"), "org.one", Kept::LeftOut, Some(&file), false)
            .unwrap();
    };
    left_out("mine");
    left_out("mine");
    assert_eq!(world.texts("a"), ["mine", "one"]);
    assert_eq!(fs::read_to_string(world.path("a")).unwrap(), "one");
    // The last version is another than the file, which is unchanged since.
    world.versions.keep(&world.path("a"), "org.one", Kept::Saved, None, false).unwrap();
    assert_eq!(world.texts("a"), ["one", "mine", "one"]);
    let (rows, _) = world.versions.list(&world.path("a"), false).unwrap();
    let why: Vec<_> = rows.iter().map(|row| row.version().why).collect();
    assert_eq!(why, [Some(Kept::Saved), Some(Kept::LeftOut), Some(Kept::Saved)]);
}

#[test]
fn versions_are_kept_listed_and_read_while_the_person_has_them_kept() {
    let world = World::new("settings");
    fs::write(world.path("a"), "one").unwrap();
    assert_eq!(world.versions.list(&world.path("a"), false), Ok((Vec::new(), None)));
    assert!(!world.folder.0.join("home/.local").exists());
    world.has("org.one", "a", &["one", "two"]);
    world.sets(r#"{"versions": {"keep": false}}"#);
    let off = Refused::NotKept(NoVersions::Off);
    assert_eq!(
        world.versions.keep(&world.path("a"), "org.one", Kept::Saved, None, false),
        Err(off)
    );
    // Those that there are stay.
    assert_eq!(world.texts("a"), ["two", "one"]);
    assert_eq!(world.versions.list(&world.path("a"), false).unwrap().1, Some(NoVersions::Off));
    world.sets("{}");
    world.has("org.two", "a", &["three"]);
    assert_eq!(world.apps(), [("org.one".into(), 2), ("org.two".into(), 1)]);
    world.versions.clear("org.one").unwrap();
    assert_eq!(world.texts("a"), ["three"]);
}

#[test]
fn what_is_no_file_or_no_version_is_refused() {
    let world = World::new("odd");
    world.has("org.one", "a", &["one"]);
    let missing = Refused::Failed(Why::Missing);
    let gone = world.path("gone");
    assert_eq!(
        world.versions.keep(&gone, "org.one", Kept::Saved, None, false),
        Err(missing.clone())
    );
    assert_eq!(world.versions.list(&gone, false), Err(missing.clone()));
    for id in ["2", "", "x", "-1", "../../a", "index.json"] {
        let opened = world.versions.open(&world.path("a"), id, false);
        assert_eq!(opened.map(|_| ()), Err(missing.clone()), "{id}");
    }
    // A link and a folder have none.
    std::os::unix::fs::symlink("a", world.path("link")).unwrap();
    for name in ["link", ""] {
        let path = world.path(name);
        let path = path.trim_end_matches('/');
        assert!(world.versions.keep(path, "org.one", Kept::Saved, None, false).is_err(), "{name}");
    }
    assert_eq!(world.texts("a"), ["one"]);
}

#[test]
fn what_docd_does_with_files_is_followed_in_its_order() {
    let world = World::new("follow");
    world.has("org.one", "a", &["a1", "a2"]);
    world.has("org.one", "b", &["b1"]);
    fs::create_dir_all(world.path(".local/share/Trash/files")).unwrap();
    let to_trash = world.moves("a", ".local/share/Trash/files/a");
    world.versions.follow(Follow::Did(vec![to_trash]));
    // The Trash is emptied right away: each waits for what came before.
    world.versions.follow(Follow::Goes { job: 1, paths: None });
    let store = world.folder.0.join("home/.local/share/versions");
    let documents = || fs::read_dir(&store).unwrap().count();
    assert!(world.versions.rest(WITHIN));
    assert_eq!((documents(), world.texts(".local/share/Trash/files/a").len()), (2, 2));
    fs::remove_file(world.path(".local/share/Trash/files/a")).unwrap();
    world.versions.follow(Follow::Went { job: 1 });
    assert!(world.versions.rest(WITHIN));
    assert_eq!((documents(), world.texts("b")), (1, vec!["b1".into()]));
    // A folder that is deleted with what is in it.
    fs::create_dir(world.path("work")).unwrap();
    let moved = world.moves("b", "work/b");
    world.versions.follows(vec![moved]);
    let paths = Some(vec![world.path("work")]);
    world.versions.follow(Follow::Goes { job: 2, paths });
    assert!(world.versions.rest(WITHIN));
    fs::remove_dir_all(world.path("work")).unwrap();
    world.versions.follow(Follow::Went { job: 2 });
    assert!(world.versions.rest(WITHIN));
    assert_eq!(documents(), 0);
}

/// The Trash is emptied so fast that the file is gone before docd's list of
/// versions hears that it was thrown away.
#[test]
fn versions_go_with_a_file_that_went_before_its_move_was_followed() {
    let world = World::new("fast");
    fs::create_dir(world.path("work")).unwrap();
    world.has("org.one", "work/a", &["a1"]);
    fs::create_dir_all(world.path(".local/share/Trash/files/old")).unwrap();
    let to_trash = world.moves("work/a", ".local/share/Trash/files/old/a");
    fs::remove_dir_all(world.path(".local/share/Trash/files/old")).unwrap();
    world.versions.follow(Follow::Did(vec![to_trash]));
    world.versions.follow(Follow::Goes { job: 1, paths: None });
    world.versions.follow(Follow::Went { job: 1 });
    assert!(world.versions.rest(WITHIN));
    let store = world.folder.0.join("home/.local/share/versions");
    assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
    // What is on a drive that was pulled out stays for when it comes back.
    assert!(is_away("/volumes/STICK") && is_away("/network/shed/photos/a"));
    assert!(!is_away("/volumes/STICK/.Trash-1000/files/a") && !is_away("/users/dana/a"));
}

/// The drives of a person, and one more that cannot be read.
struct WithBroken(Drives, Place);

impl Finds for WithBroken {
    fn of(&self, folder: &str, made: bool) -> io::Result<Place> {
        self.0.of(folder, made)
    }

    fn all(&self) -> Vec<Place> {
        std::iter::once(self.1.clone()).chain(self.0.all()).collect()
    }

    fn home(&self) -> String {
        self.0.home()
    }

    fn is_on(&self, folder: &str, top: Option<&str>) -> io::Result<bool> {
        self.0.is_on(folder, top)
    }
}

#[test]
fn a_drive_that_cannot_be_read_hides_no_other() {
    let world = World::new("broken");
    world.has("org.one", "a", &["one"]);
    let folder = &world.folder.0;
    fs::write(folder.join("file"), "no folder").unwrap();
    let store = folder.join("file/store").to_str().unwrap().to_owned();
    let broken = Place { store, top: Some("/stick".into()), remote: false };
    let home = folder.join("home").to_str().unwrap().to_owned();
    let drives = Drives { person: Person { uid: sysapi::process::uid(), home } };
    let begins = || {
        let finds = Box::new(WithBroken(drives.clone(), broken.clone()));
        Versions::new(Given { finds, ..given(folder) })
    };
    let versions = begins();
    let used = versions.used().unwrap().apps;
    assert_eq!(used, [AppUse { app: "org.one".into(), bytes: 3, count: 1 }]);
    // What can go goes, and that is not told as if it were all.
    assert!(versions.clear("org.one").is_err());
    assert_eq!(versions.used().unwrap().apps, []);
    assert_eq!(world.texts("a"), Vec::<String>::new());
    fs::remove_dir_all(folder.join("home/.local")).unwrap();
    assert!(begins().used().is_err(), "nothing is known of any");
}

#[test]
fn those_of_an_app_go_a_month_after_it() {
    let world = World::new("apps");
    world.has("org.one", "a", &["one"]);
    world.has("text-editor", "b", &["two"]);
    let both = [("org.one".into(), 1), ("text-editor".into(), 1)];
    let installed: HashSet<String> = ["org.one".into()].into();
    let none = HashSet::new();
    let look = |days, apps: Option<&HashSet<String>>| {
        LATER.set(days * DAY);
        world.versions.look(apps);
        world.apps()
    };
    // One that docd never saw installed is a program of the system.
    assert_eq!(look(0, Some(&none)), both);
    assert_eq!(look(1, Some(&installed)), both);
    assert_eq!(look(2, Some(&none)), both);
    assert_eq!(look(31, Some(&none)), both);
    // It was there again for a day.
    assert_eq!(look(32, Some(&installed)), both);
    assert_eq!(look(40, Some(&none)), both);
    // Nobody knows which apps there are, or what time it is.
    assert_eq!(look(90, None), both);
    fs::write(world.folder.0.join("clock"), "Synchronized: no\n").unwrap();
    assert_eq!(look(90, Some(&none)), both);
    fs::write(world.folder.0.join("clock"), "Synchronized: yes, at 10:00\n").unwrap();
    assert_eq!(look(69, Some(&none)), both);
    assert_eq!(look(70, Some(&none)), [("text-editor".into(), 1)]);
}

#[test]
fn what_is_in_a_trash_is_told_by_its_path() {
    for path in [
        "/users/dana/.local/share/Trash/files/a",
        "/users/dana/.local/share/Trash/files/a/deep/b",
        "/volumes/STICK/.Trash-1000/files/a",
    ] {
        assert!(is_in_trash(path), "{path}");
    }
    for path in [
        "/users/dana/files/a",
        "/users/dana/Trash/files/a",
        "/users/dana/.local/share/Trash/info/a",
        "/volumes/STICK/.Trash-x/files/a",
        "/volumes/STICK/.Trash-1000/filesx/a",
    ] {
        assert!(!is_in_trash(path), "{path}");
    }
}
