// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app can do in `/documents`, and above all what it cannot, on
//! files of the computer the tests run on.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt, chown, symlink};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime};

use file_work::plan::{Moment, Seen};
use folder_server::{Changes, FileType, TimeOrNow};

use super::nodes::ROOT;
use super::{Common, Tree, save, tidy};
use crate::drafts::Drafts;
use crate::hands::{Entry, Hands};
use crate::kept::Changed;
use crate::kept::tests::Folder;
use crate::recent::Recents;
use crate::versions::store::tests::faulty::Faulty;
use crate::who::{App, AppKey};

const NOW: Moment = Moment(1_000, 0);

/// A person's home, and an app that runs.
struct World {
    folder: Folder,
    common: Common,
    app: App,
    tree: Tree,
    _changed: Receiver<Changed>,
}

fn app(id: &str, run: u64) -> App {
    App {
        key: AppKey { id: id.into(), key: "k".into() },
        run,
        network: false,
        git_settings: false,
        in_place: false,
    }
}

impl World {
    fn new(name: &str) -> World {
        let folder = Folder::new(&format!("documents-{name}"));
        let root = folder.0.canonicalize().unwrap();
        for made in ["home/.ssh", "home/.local/state/files", "home/work", "store"] {
            fs::create_dir_all(root.join(made)).unwrap();
        }
        let path = |name: &str| root.join(name).to_str().unwrap().to_owned();
        let (changed, hears) = channel();
        let none = root.join("none");
        let common = Common {
            hands: Hands::new([].into(), changed.clone()),
            drafts: Drafts::new(<_>::default(), changed.clone()),
            recents: Recents::new(Vec::new(), (none.clone(), none), changed),
            home: path("home"),
            state: path("home/.local/state/files"),
            now: || NOW,
            runners: <_>::default(),
        };
        let app = app("org.one", 1);
        let tree = Tree::new(common.clone(), app.clone(), root.join("store/1"), 0).unwrap();
        World { folder, common, app, tree, _changed: hears }
    }

    fn path(&self, name: &str) -> String {
        self.folder.0.canonicalize().unwrap().join(name).to_str().unwrap().to_owned()
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Hands what is called `name` to the app, and gives its number's node.
    fn hand(&mut self, name: &str, change: bool) -> u64 {
        let place = self.path(name);
        let folder = fs::metadata(&place).is_ok_and(|facts| facts.is_dir());
        let entry = Entry {
            place,
            folder,
            change,
            along: Vec::new(),
            used: NOW,
            copy: false,
            in_place: false,
            goes: false,
        };
        let number = self.common.hands.hand(&self.app.key, None, vec![entry]).unwrap()[0];
        self.tree.look(ROOT, &number.to_string()).unwrap().ino
    }

    /// The node at the path `names` beneath the node `at`, as the kernel
    /// finds it.
    fn walk(&mut self, at: u64, names: &str) -> io::Result<u64> {
        names.split('/').try_fold(at, |at, name| Ok(self.tree.look(at, name)?.ino))
    }

    fn read(&mut self, ino: u64) -> io::Result<String> {
        let open = self.tree.open(ino, false)?;
        let read = self.tree.read(open, 0, 100);
        self.tree.close(open);
        read.map(|bytes| String::from_utf8(bytes).unwrap())
    }

    fn names(&mut self, ino: u64) -> Vec<String> {
        let mut names: Vec<String> = self
            .tree
            .list(ino)
            .unwrap()
            .into_iter()
            .map(|listed| listed.name.into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Makes `name` with `text` in the folder `parent`, as a program does
    /// before it renames it.
    fn make(&mut self, parent: u64, name: &str, text: &str) -> u64 {
        let (_, open) = self.tree.create(parent, name, 0o644).unwrap();
        self.tree.write(open, 0, text.as_bytes()).unwrap();
        open
    }
}

/// The number of the error that `done` ended with.
#[track_caller]
fn refused<T>(done: io::Result<T>) -> i32 {
    done.err().expect("a refusal").raw_os_error().expect("an error of the system")
}

#[test]
fn an_app_finds_what_it_was_handed_and_nothing_else() {
    let mut world = World::new("finds");
    world.write("home/work/a.txt", "one");
    world.write("home/work/b.txt", "two");
    let number = world.hand("home/work/a.txt", false);
    let file = world.walk(number, "a.txt").unwrap();
    assert_eq!(world.read(file).unwrap(), "one");
    assert_eq!((world.names(ROOT), world.names(number)), (vec!["1".into()], vec!["a.txt".into()]));
    for (parent, name) in [(number, "b.txt"), (ROOT, "2"), (ROOT, "01"), (file, "x")] {
        let refused = refused(world.tree.look(parent, name));
        assert!(matches!(refused, libc::ENOENT | libc::ENOTDIR), "{name}: {refused}");
    }
    // The kernel never asks for these, and they lead nowhere if it did.
    for name in ["..", ".", "", "../b.txt", "a.txt/../b.txt"] {
        assert!(world.tree.look(number, name).is_err(), "{name}");
    }
    // Another app's number is not this one's.
    let other = app("org.two", 2);
    let place = world.path("home/work/b.txt");
    let entry = Entry {
        place,
        folder: false,
        change: true,
        along: Vec::new(),
        used: NOW,
        copy: false,
        in_place: false,
        goes: false,
    };
    assert_eq!(
        world.common.hands.hand(&other.key, None, vec![entry.clone(), entry]),
        Some(vec![1, 1])
    );
    assert_eq!(world.walk(ROOT, "1/a.txt").unwrap(), file);
    assert_eq!(world.tree.attr(12_345).map_err(|e| e.raw_os_error()), Err(Some(libc::ESTALE)));
}

#[test]
fn what_is_only_to_be_read_stays_as_it_is() {
    let mut world = World::new("read-only");
    world.write("home/work/a.txt", "one");
    fs::create_dir(world.path("home/work/folder")).unwrap();
    world.write("home/work/folder/b.txt", "two");
    let number = world.hand("home/work/a.txt", false);
    let file = world.walk(number, "a.txt").unwrap();
    let attr = world.tree.attr(file).unwrap();
    assert_eq!((attr.perm & 0o222, attr.kind, attr.size), (0, FileType::RegularFile, 3));
    assert_eq!(refused(world.tree.open(file, true)), libc::EACCES);
    assert_eq!(refused(world.tree.create(number, ".a.tmp", 0o644)), libc::EACCES);
    assert_eq!(refused(world.tree.remove(number, "a.txt", false)), libc::EACCES);
    let number = world.hand("home/work/folder", false);
    let folder = world.walk(number, "folder").unwrap();
    let file = world.walk(folder, "b.txt").unwrap();
    let size = Changes { size: Some(0), ..Changes::default() };
    assert_eq!(refused(world.tree.change(file, &size)), libc::EACCES);
    assert_eq!(refused(world.tree.make_folder(folder, "new", 0o755)), libc::EACCES);
    assert_eq!(refused(world.tree.create(folder, "new", 0o644)), libc::EACCES);
    assert_eq!(refused(world.tree.remove(folder, "b.txt", false)), libc::EACCES);
    let rename = world.tree.rename((folder, "b.txt"), (folder, "c.txt"), true);
    assert_eq!(refused(rename), libc::EACCES);
    assert_eq!(
        (world.text("home/work/a.txt"), world.names(folder)),
        ("one".into(), vec!["b.txt".into()])
    );
}

#[test]
fn a_program_saves_as_it_does_anywhere() {
    let mut world = World::new("saves");
    world.write("home/work/a.txt", "old");
    let place = world.path("home/work/a.txt");
    fs::set_permissions(&place, fs::Permissions::from_mode(0o640)).unwrap();
    let number = world.hand("home/work/a.txt", true);
    let old = world.walk(number, "a.txt").unwrap();
    let reads = world.tree.open(old, false).unwrap();
    let writes = world.make(number, ".a.txt.tmp", "new text");
    assert_eq!(world.names(number), [".a.txt.tmp", "a.txt"]);
    assert_eq!(world.names(ROOT), ["1"]);
    let beside = world.walk(number, ".a.txt.tmp").unwrap();
    // The person sees nothing of it until it is there whole.
    assert_eq!(fs::read_dir(world.path("home/work")).unwrap().count(), 1);
    world.tree.sync(writes).unwrap();
    world.tree.rename((number, ".a.txt.tmp"), (number, "a.txt"), true).unwrap();
    assert_eq!(
        (world.text("home/work/a.txt").as_str(), world.names(number)),
        ("new text", vec!["a.txt".into()])
    );
    assert_eq!(fs::metadata(&place).unwrap().mode() & 0o777, 0o640);
    assert_eq!(fs::read_dir(world.path("home/work")).unwrap().count(), 1, "no part stays");
    assert_eq!(fs::read_dir(world.path("store/1")).unwrap().count(), 0);
    // Who had the old one open still reads it, and what was the new one is
    // the file now, also where it is open.
    assert_eq!(world.tree.read(reads, 0, 100).unwrap(), b"old");
    assert_eq!(world.walk(number, "a.txt").unwrap(), beside);
    world.tree.write(writes, 0, b"NEW").unwrap();
    assert_eq!(world.text("home/work/a.txt"), "NEW text");
    assert_eq!(
        refused(world.tree.attr(old).and_then(|_| world.tree.open(old, false))),
        libc::ESTALE
    );
    // It was used last, and the app still has it.
    assert_eq!(world.common.recents.to_write()[0].path, place);
    // Again, and written in place, as some programs do.
    let _ = world.make(number, "x", "third");
    world.tree.rename((number, "x"), (number, "a.txt"), true).unwrap();
    let file = world.walk(number, "a.txt").unwrap();
    let writes = world.tree.open(file, true).unwrap();
    world.tree.change(file, &Changes { size: Some(1), ..Changes::default() }).unwrap();
    world.tree.write(writes, 1, b"!").unwrap();
    assert_eq!(
        (world.text("home/work/a.txt").as_str(), world.tree.attr(file).unwrap().size),
        ("t!", 2)
    );
}

#[test]
fn a_file_that_another_program_saved_is_another_one() {
    let mut world = World::new("saved-elsewhere");
    world.write("home/work/a.txt", "old");
    let number = world.hand("home/work/a.txt", true);
    let old = world.walk(number, "a.txt").unwrap();
    let reads = world.tree.open(old, false).unwrap();
    assert_eq!(world.walk(number, "a.txt").unwrap(), old);
    // As every program does that saves whole.
    world.write("home/work/b.txt", "new text");
    fs::rename(world.path("home/work/b.txt"), world.path("home/work/a.txt")).unwrap();
    // The kernel reads what it has open for all who have one node, so the
    // new file has to have its own.
    let new = world.walk(number, "a.txt").unwrap();
    assert_ne!(new, old);
    assert_eq!(world.read(new).unwrap(), "new text");
    assert_eq!(world.tree.read(reads, 0, 100).unwrap(), b"old");
    assert_eq!(world.tree.attr(old).unwrap().nlink, 0, "who has it open sees that it is gone");
}

#[test]
fn a_file_without_a_name_is_changed_through_who_has_it_open() {
    let mut world = World::new("nameless");
    fs::create_dir(world.path("home/work/folder")).unwrap();
    let number = world.hand("home/work/folder", true);
    let folder = world.walk(number, "folder").unwrap();
    let open = world.make(folder, "a.txt", "text");
    let file = world.walk(folder, "a.txt").unwrap();
    world.tree.remove(folder, "a.txt", false).unwrap();
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
    let change = Changes {
        mode: Some(0o600),
        size: Some(2),
        modified: Some(TimeOrNow::SpecificTime(then)),
        ..Changes::default()
    };
    let is = world.tree.change(file, &change).unwrap();
    assert_eq!((is.perm, is.size, is.mtime), (0o600, 2, then));
    world.tree.close(open);
    assert_eq!(refused(world.tree.change(file, &change)), libc::ESTALE);
}

#[test]
fn a_file_can_be_saved_for_the_first_time() {
    let mut world = World::new("first");
    let number = world.hand("home/work/new.txt", true);
    assert_eq!(refused(world.walk(number, "new.txt")), libc::ENOENT);
    assert!(world.names(number).is_empty());
    let _ = world.make(number, "part", "one");
    // One that came there meanwhile is replaced only by who says so.
    world.write("home/work/new.txt", "other");
    let new = world.tree.rename((number, "part"), (number, "new.txt"), false);
    assert_eq!((refused(new), world.text("home/work/new.txt").as_str()), (libc::EEXIST, "other"));
    fs::remove_file(world.path("home/work/new.txt")).unwrap();
    world.tree.rename((number, "part"), (number, "new.txt"), false).unwrap();
    assert_eq!(world.text("home/work/new.txt"), "one");
    // Straight at its place too.
    world.tree.remove(number, "new.txt", false).unwrap();
    let _ = world.make(number, "new.txt", "two");
    assert_eq!(world.text("home/work/new.txt"), "two");
}

#[test]
fn a_folder_where_nothing_can_be_made_is_written_in_place() {
    if sysapi::process::euid() == 0 {
        // Root may make files anywhere.
        return;
    }
    let mut world = World::new("in-place");
    world.write("home/work/a.txt", "a longer text");
    let folder = world.path("home/work");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let number = world.hand("home/work/a.txt", true);
    let _ = world.make(number, "x", "short");
    let saved = world.tree.rename((number, "x"), (number, "a.txt"), true);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    saved.unwrap();
    assert_eq!(world.text("home/work/a.txt"), "short");
}

/// Has `name`, a file of the person's, belong to somebody else, so that it is
/// written in place. False if this process may not.
fn is_anothers(world: &World, name: &str) -> bool {
    let is_root = sysapi::process::euid() == 0;
    if is_root {
        chown(world.path(name), Some(1000), None).unwrap();
        fs::set_permissions(world.path(name), fs::Permissions::from_mode(0o666)).unwrap();
    }
    is_root
}

#[test]
fn a_saved_file_has_the_time_that_the_app_s_own_had() {
    let mut world = World::new("times");
    let at = SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 120_000_000);
    for name in ["new.txt", "old.txt", "in-place.txt"] {
        let file = format!("home/work/{name}");
        if name != "new.txt" {
            world.write(&file, "old");
        }
        if name == "in-place.txt" && !is_anothers(&world, &file) {
            continue;
        }
        let number = world.hand(&file, true);
        let _ = world.make(number, "part", "text");
        let part = world.walk(number, "part").unwrap();
        let change = Changes { modified: Some(TimeOrNow::SpecificTime(at)), ..Changes::default() };
        world.tree.change(part, &change).unwrap();
        world.tree.rename((number, "part"), (number, name), true).unwrap();
        let saved = world.walk(number, name).unwrap();
        assert_eq!(world.tree.attr(saved).unwrap().mtime, at, "{name}");
        assert_eq!(world.text(&file), "text");
    }
}

#[test]
fn what_another_program_writes_while_a_file_is_saved_stays() {
    for case in ["new", "old", "in place"] {
        let mut world = World::new("meanwhile");
        if case != "new" {
            world.write("home/work/a.txt", "old");
        }
        if case == "in place" && !is_anothers(&world, "home/work/a.txt") {
            continue;
        }
        let number = world.hand("home/work/a.txt", true);
        let _ = world.make(number, "part", "mine");
        let disk = Arc::new(Faulty::default());
        world.tree.disk = disk.clone();
        let place = world.path("home/work/a.txt");
        disk.hook(move |what| {
            if what == "sync" {
                fs::write(&place, "another's").unwrap();
            }
        });
        let saved = world.tree.rename((number, "part"), (number, "a.txt"), true);
        assert_eq!((refused(saved), &*world.text("home/work/a.txt")), (libc::EBUSY, "another's"));
        assert_eq!(fs::read_dir(world.path("home/work")).unwrap().count(), 1, "no part stays");
        assert_eq!(fs::read_dir(world.path("store/1")).unwrap().count(), 1, "nor what it held");
        // Whoever knows of that may have theirs there all the same.
        disk.no_hook();
        world.tree.rename((number, "part"), (number, "a.txt"), true).unwrap();
        assert_eq!(world.text("home/work/a.txt"), "mine");
    }
}

#[test]
fn a_file_is_saved_once_its_name_is_on_the_disk() {
    let mut world = World::new("unsure");
    let disk = Arc::new(Faulty::default());
    world.tree.disk = disk.clone();
    // The last thing that is done fails, for a new file and for an old one.
    for text in ["one", "two"] {
        let number = world.hand("home/work/a.txt", true);
        let _ = world.make(number, "part", text);
        disk.fails_after(2, libc::EIO);
        let saved = world.tree.rename((number, "part"), (number, "a.txt"), true);
        assert_eq!(refused(saved), libc::EIO, "{text}");
        assert!(disk.works());
        world.tree.rename((number, "part"), (number, "a.txt"), true).unwrap();
        assert_eq!(world.text("home/work/a.txt"), text);
        assert_eq!(fs::read_dir(world.path("store/1")).unwrap().count(), 0);
    }
}

#[test]
fn a_saved_file_stays_in_its_group_and_with_its_owner() {
    if sysapi::process::euid() != 0 {
        // Only root gives files away.
        return;
    }
    let mut world = World::new("group");
    for (name, owner) in [("a.txt", (0, 7)), ("b.txt", (1000, 7))] {
        let file = format!("home/work/{name}");
        world.write(&file, "a longer text");
        let place = world.path(&file);
        chown(&place, Some(owner.0), Some(owner.1)).unwrap();
        fs::set_permissions(&place, fs::Permissions::from_mode(0o664)).unwrap();
        let number = world.hand(&file, true);
        let _ = world.make(number, "x", "short");
        world.tree.rename((number, "x"), (number, name), true).unwrap();
        assert_eq!(world.text(&file), "short");
        let is = fs::metadata(&place).unwrap();
        assert_eq!((is.uid(), is.gid(), is.mode() & 0o777), (owner.0, owner.1, 0o664), "{name}");
        assert_eq!(fs::read_dir(world.path("store/1")).unwrap().count(), 0, "nothing is kept");
    }
}

#[test]
fn a_file_that_was_half_written_in_place_holds_what_it_did() {
    let world = World::new("half");
    let run = world.path("store/7");
    fs::create_dir(&run).unwrap();
    let half = |number: u32, name: &str, held: &str| {
        world.write(name, "new and mo");
        fs::write(format!("{run}/old-{number}"), held).unwrap();
        fs::write(format!("{run}/over-{number}"), world.path(name)).unwrap();
    };
    half(1, "home/work/a.txt", "old");
    half(2, "home/work/b.txt", "old");
    // Somebody wrote this one long after.
    let later = SystemTime::now() + Duration::from_hours(3);
    let file = File::options().write(true).open(world.path("home/work/b.txt")).unwrap();
    file.set_modified(later).unwrap();
    // The drive of this one is not there now.
    half(3, "home/work/c.txt", "old");
    fs::remove_file(world.path("home/work/c.txt")).unwrap();
    assert!(!save::put_back(run.as_ref(), false));
    assert_eq!(world.text("home/work/a.txt"), "old");
    assert_eq!(world.text("home/work/b.txt"), "new and mo");
    let mut left: Vec<_> =
        fs::read_dir(&run).unwrap().map(|file| file.unwrap().file_name()).collect();
    left.sort_unstable();
    assert_eq!(left, ["old-3", "over-3"]);
    // Nothing else has what that file held, so it is kept until the drive is
    // there again.
    world.write("store/7/1", "made by the app");
    tidy(world.path("store").as_ref())();
    assert_eq!(world.text("store/7/old-3"), "old");
    assert!(fs::metadata(world.path("store/7/1")).is_err());
    world.write("home/work/c.txt", "new and mo");
    tidy(world.path("store").as_ref())();
    assert_eq!(world.text("home/work/c.txt"), "old");
    assert!(fs::metadata(&run).is_err());
}

#[test]
fn a_file_that_somebody_mended_after_a_write_failed_stays_as_it_is() {
    let world = World::new("mended");
    let run = world.path("store/7");
    fs::create_dir(&run).unwrap();
    for (number, name) in [(1, "mended.txt"), (2, "shorter.txt"), (3, "as-left.txt")] {
        let place = world.path(&format!("home/work/{name}"));
        fs::write(&place, "new and mo").unwrap();
        fs::write(format!("{run}/old-{number}"), "old").unwrap();
        fs::write(format!("{run}/over-{number}"), &place).unwrap();
        let left = Seen::from(&fs::metadata(&place).unwrap());
        fs::write(format!("{run}/left-{number}"), serde_json::to_vec(&left).unwrap()).unwrap();
    }
    let change = |name: &str, text: &str, when: SystemTime| {
        world.write(name, text);
        let file = File::options().write(true).open(world.path(name)).unwrap();
        file.set_modified(when).unwrap();
    };
    change("home/work/mended.txt", "mended", SystemTime::now() + Duration::from_mins(1));
    // An older copy of it that was put in its place keeps its time.
    std::thread::sleep(Duration::from_millis(20));
    change("home/work/shorter.txt", "a copy", SystemTime::now() - Duration::from_hours(9));
    // New rights are no new content.
    let rights = fs::Permissions::from_mode(0o600);
    fs::set_permissions(world.path("home/work/as-left.txt"), rights).unwrap();
    assert!(save::put_back(run.as_ref(), false));
    assert_eq!(world.text("home/work/mended.txt"), "mended");
    assert_eq!(world.text("home/work/shorter.txt"), "a copy");
    assert_eq!(world.text("home/work/as-left.txt"), "old");
    assert_eq!(fs::read_dir(&run).unwrap().count(), 0);
}

#[test]
fn a_file_whose_second_write_is_cut_off_holds_what_it_did() {
    let world = World::new("second-write");
    let run = world.path("store/7");
    fs::create_dir(&run).unwrap();
    let place = world.path("home/work/a.txt");
    fs::write(&place, "new and mo").unwrap();
    fs::write(format!("{run}/old-1"), "old").unwrap();
    fs::write(format!("{run}/over-1"), &place).unwrap();
    // The first write failed long ago, and left it so.
    let left = Seen::from(&fs::metadata(&place).unwrap());
    fs::write(format!("{run}/left-1"), serde_json::to_vec(&left).unwrap()).unwrap();
    let over = File::options().write(true).open(format!("{run}/over-1")).unwrap();
    over.set_modified(SystemTime::now() - Duration::from_hours(9)).unwrap();
    save::writes_again(run.as_ref(), "1").unwrap();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&place, "newer a").unwrap();
    assert!(save::put_back(run.as_ref(), false));
    assert_eq!(world.text("home/work/a.txt"), "old");
}

#[test]
fn what_the_desktop_runs_stays_as_it_is_wherever_the_person_keeps_it() {
    let mut world = World::new("guarded");
    for folder in ["home/dotfiles/config", "home/.local/share/launchers"] {
        fs::create_dir_all(world.path(folder)).unwrap();
    }
    symlink("dotfiles/config", world.path("home/.config")).unwrap();
    symlink("../../../dotfiles/run.json", world.path("home/.local/share/launchers/run.json"))
        .unwrap();
    for file in ["config/desktop.json", "config/app.conf", "run.json"] {
        world.write(&format!("home/dotfiles/{file}"), "{}");
    }
    // As for an app that starts now.
    let store = world.folder.0.join("store/2");
    world.app.run = 2;
    world.tree = Tree::new(world.common.clone(), world.app.clone(), store, 0).unwrap();
    let number = world.hand("home/dotfiles", true);
    let all = world.walk(number, "dotfiles").unwrap();
    let config = world.walk(all, "config").unwrap();
    let commands = world.walk(config, "desktop.json").unwrap();
    assert!(world.tree.open(commands, false).is_ok());
    assert_eq!(world.tree.attr(commands).unwrap().perm & 0o222, 0);
    let launcher = world.walk(all, "run.json").unwrap();
    for file in [commands, launcher] {
        assert_eq!(refused(world.tree.open(file, true)), libc::EACCES);
        let cut = Changes { size: Some(0), ..Changes::default() };
        assert_eq!(refused(world.tree.change(file, &cut)), libc::EACCES);
    }
    let conf = world.walk(config, "app.conf").unwrap();
    assert!(world.tree.open(conf, true).is_ok(), "all else is the app's to change");
    for name in ["desktop.json", "windowd.json", ".desktop.json.lock", ".desktop.json.new"] {
        let onto = world.tree.rename((config, "app.conf"), (config, name), true);
        assert_eq!(refused(onto), libc::EACCES, "{name}");
        assert_eq!(refused(world.tree.make_folder(config, name, 0o700)), libc::EACCES, "{name}");
        assert_eq!(refused(world.tree.remove(config, name, false)), libc::EACCES, "{name}");
    }
    let moved = world.tree.rename((all, "config"), (all, "other"), false);
    assert_eq!(refused(moved), libc::EACCES, "nor does the folder go from under it");
    // A person may edit their settings: they chose that very file.
    let number = world.hand("home/dotfiles/config/desktop.json", true);
    let file = world.walk(number, "desktop.json").unwrap();
    assert!(world.tree.open(file, true).is_ok());
}

/// bundled(8) takes what is there for the data of the app of its name.
#[test]
fn an_app_with_the_home_puts_no_folder_where_apps_data_comes_from() {
    let mut world = World::new("app-data");
    let number = world.hand("home", true);
    let home = world.walk(number, "home").unwrap();
    assert_eq!(refused(world.tree.make_folder(home, "app-data", 0o700)), libc::EACCES);
    fs::create_dir_all(world.path("home/app-data")).unwrap();
    let data = world.walk(home, "app-data").unwrap();
    assert_eq!(refused(world.tree.make_folder(data, "notes", 0o700)), libc::EACCES);
    assert!(world.tree.make_folder(home, "other", 0o700).is_ok());
}

#[test]
fn what_the_desktop_goes_by_is_guarded_by_whatever_name_it_is_reached() {
    let mut world = World::new("guarded-names");
    fs::create_dir_all(world.path("volume/settings")).unwrap();
    symlink("../volume/settings", world.path("home/.config")).unwrap();
    world.write("volume/settings/desktop.json", "{}");
    // As on a drive that finds one file by two names.
    let also = world.path("volume/settings/DESKTO~1.JSO");
    fs::hard_link(world.path("volume/settings/desktop.json"), also).unwrap();
    let store = world.folder.0.join("store/2");
    world.app.run = 2;
    world.tree = Tree::new(world.common.clone(), world.app.clone(), store, 0).unwrap();
    let number = world.hand("volume", true);
    let settings = world.walk(number, "volume/settings").unwrap();
    let file = world.walk(settings, "DESKTO~1.JSO").unwrap();
    assert_eq!(refused(world.tree.open(file, true)), libc::EACCES);
    assert_eq!(refused(world.tree.remove(settings, "DESKTO~1.JSO", false)), libc::EACCES);
    // To such a drive the long s is an S.
    for name in ["de\u{17f}ktop.json", "WINDOWD.json"] {
        assert_eq!(refused(world.tree.create(settings, name, 0o600)), libc::EACCES, "{name}");
    }
    assert!(world.tree.create(settings, "mine.json", 0o600).is_ok());
    // They chose that very file, by either name.
    let number = world.hand("volume/settings/DESKTO~1.JSO", true);
    let file = world.walk(number, "DESKTO~1.JSO").unwrap();
    assert!(world.tree.open(file, true).is_ok());
}

#[test]
fn versions_are_shown_to_no_app_in_whatever_letters() {
    let mut world = World::new("versions-hidden");
    let number = world.hand("home/work", true);
    for name in [".Versions-1000", ".VERSIONS-1001"] {
        fs::create_dir_all(world.path(&format!("home/work/{name}/0a"))).unwrap();
        let work = world.walk(number, "work").unwrap();
        assert_eq!(refused(world.walk(work, name)), libc::ENOENT, "{name}");
        assert_eq!(world.names(work), [""; 0], "{name}");
    }
}

#[test]
fn a_folder_around_docd_s_own_cannot_be_moved_away() {
    let mut world = World::new("state");
    let number = world.hand("home/.local", true);
    let local = world.walk(number, ".local").unwrap();
    let away = world.tree.rename((local, "state"), (local, "s2"), true);
    assert_eq!(refused(away), libc::EACCES);
    assert_eq!(refused(world.tree.remove(local, "state", true)), libc::EACCES);
    let state = world.walk(local, "state").unwrap();
    assert!(world.tree.make_folder(state, "mine", 0o700).is_ok());
}

#[test]
fn what_put_back_goes_by_is_not_written_by_an_app_with_the_folder_around_it() {
    let mut world = World::new("notes");
    let notes = ".local/state/settings-file";
    fs::create_dir_all(world.path(&format!("home/{notes}"))).unwrap();
    world.write(&format!("home/{notes}/changed.json"), "{}");
    let store = world.folder.0.join("store/2");
    world.app.run = 2;
    world.tree = Tree::new(world.common.clone(), world.app.clone(), store, 0).unwrap();
    let number = world.hand("home/.local/state", true);
    let state = world.walk(number, "state").unwrap();
    let folder = world.walk(state, "settings-file").unwrap();
    let file = world.walk(folder, "changed.json").unwrap();
    assert_eq!(refused(world.tree.open(file, true)), libc::EACCES);
    assert_eq!(refused(world.tree.remove(folder, "changed.json", false)), libc::EACCES);
    let away = world.tree.rename((state, "settings-file"), (state, "other"), false);
    assert_eq!(refused(away), libc::EACCES);
}

#[test]
fn what_is_taken_back_is_out_of_reach_though_it_is_open() {
    let mut world = World::new("taken-back");
    world.write("home/work/a.txt", "one");
    let number = world.hand("home/work/a.txt", true);
    let file = world.walk(number, "a.txt").unwrap();
    let (reads, writes) =
        (world.tree.open(file, false).unwrap(), world.tree.open(file, true).unwrap());
    let made = world.make(number, "x", "two");
    world.common.hands.take_back("org.one", &[world.path("home/work/a.txt")]);
    assert_eq!(refused(world.tree.read(reads, 0, 10)), libc::EACCES);
    assert_eq!(refused(world.tree.write(writes, 0, b"x")), libc::EACCES);
    assert_eq!(refused(world.tree.write(made, 0, b"x")), libc::EACCES);
    assert_eq!(refused(world.tree.attr(file)), libc::EACCES);
    assert_eq!(refused(world.tree.open(file, false)), libc::EACCES);
    let save = world.tree.rename((number, "x"), (number, "a.txt"), true);
    assert_eq!(refused(save), libc::EACCES);
    assert_eq!(refused(world.tree.look(ROOT, "1")), libc::ENOENT);
    assert!(world.names(ROOT).is_empty());
    // The right to change it can go alone.
    let number = world.hand("home/work/a.txt", false);
    assert_eq!(number, world.walk(ROOT, "2").unwrap());
    assert_eq!(world.text("home/work/a.txt"), "one");
}

#[test]
fn no_link_leads_out_of_a_folder() {
    let mut world = World::new("links");
    world.write("home/secret", "secret");
    fs::create_dir(world.path("home/work/folder")).unwrap();
    world.write("home/work/folder/a", "a");
    symlink(world.path("home/secret"), world.path("home/work/folder/link")).unwrap();
    symlink(world.path("home"), world.path("home/work/folder/up")).unwrap();
    let number = world.hand("home/work/folder", true);
    let folder = world.walk(number, "folder").unwrap();
    let link = world.walk(folder, "link").unwrap();
    assert_eq!(world.tree.attr(link).unwrap().kind, FileType::Symlink);
    assert_eq!(world.tree.target(link).unwrap(), world.path("home/secret"));
    assert_eq!(refused(world.tree.open(link, false)), libc::ELOOP);
    assert_eq!(refused(world.tree.open(link, true)), libc::ELOOP);
    let size = Changes { size: Some(0), ..Changes::default() };
    assert_eq!(refused(world.tree.change(link, &size)), libc::EISDIR);
    let mode = Changes { mode: Some(0o777), ..Changes::default() };
    assert_eq!(refused(world.tree.change(link, &mode)), libc::EOPNOTSUPP);
    let up = world.walk(folder, "up").unwrap();
    assert!(world.tree.look(up, "secret").is_err());
    // A folder on the way that becomes a link leads nowhere any more.
    fs::rename(world.path("home/work"), world.path("home/work2")).unwrap();
    symlink(world.path("home/work2"), world.path("home/work")).unwrap();
    assert!(world.tree.look(folder, "a").is_err());
    // Nor does the file itself.
    world.write("home/b.txt", "b");
    let number = world.hand("home/b.txt", true);
    fs::remove_file(world.path("home/b.txt")).unwrap();
    symlink(world.path("home/secret"), world.path("home/b.txt")).unwrap();
    let file = world.walk(number, "b.txt").unwrap();
    assert_eq!(refused(world.tree.open(file, true)), libc::ELOOP);
    let _ = world.make(number, "x", "mine");
    let save = world.tree.rename((number, "x"), (number, "b.txt"), true);
    assert_eq!((refused(save), world.text("home/secret").as_str()), (libc::EISDIR, "secret"));
}

#[test]
fn what_programs_keep_in_the_home_is_not_shown() {
    let mut world = World::new("hidden");
    world.write("home/.ssh/id", "key");
    world.write("home/.profile", "profile");
    world.write("home/work/.hidden", "shown");
    world.write("home/.local/state/files/handed", "{}");
    let number = world.hand("home", true);
    let home = world.walk(number, "home").unwrap();
    assert_eq!(world.names(home), ["work"]);
    for name in [".ssh", ".profile", ".local", ".new"] {
        assert_eq!(refused(world.tree.look(home, name)), libc::ENOENT, "{name}");
        assert_eq!(refused(world.tree.create(home, name, 0o644)), libc::ENOENT, "{name}");
        assert_eq!(refused(world.tree.make_folder(home, name, 0o755)), libc::ENOENT, "{name}");
        assert_eq!(refused(world.tree.remove(home, name, false)), libc::ENOENT, "{name}");
        let into = world.tree.rename((home, "work"), (home, name), true);
        assert_eq!(refused(into), libc::ENOENT, "{name}");
    }
    let work = world.walk(home, "work").unwrap();
    assert_eq!(world.names(work), [".hidden"]);
    // Chosen itself, it is the app's; docd's own folder never is.
    let number = world.hand("home/.ssh", false);
    assert!(world.walk(number, ".ssh/id").is_ok());
    let number = world.hand("home/.local", true);
    let state = world.walk(number, ".local/state").unwrap();
    assert!(world.names(state).is_empty());
    assert_eq!(refused(world.tree.look(state, "files")), libc::ENOENT);
}

#[test]
fn a_folder_is_worked_in_as_any_other() {
    let mut world = World::new("folder");
    fs::create_dir(world.path("home/work/folder")).unwrap();
    let number = world.hand("home/work/folder", true);
    let folder = world.walk(number, "folder").unwrap();
    let sub = world.tree.make_folder(folder, "sub", 0o755).unwrap().ino;
    let open = world.make(sub, "a.tmp", "text");
    world.tree.rename((sub, "a.tmp"), (folder, "a.txt"), false).unwrap();
    assert_eq!(world.text("home/work/folder/a.txt"), "text");
    world.tree.write(open, 0, b"TEXT").unwrap();
    assert_eq!(world.text("home/work/folder/a.txt"), "TEXT");
    let _ = world.make(sub, "b.txt", "other");
    let taken = world.tree.rename((sub, "b.txt"), (folder, "a.txt"), false);
    assert_eq!(refused(taken), libc::EEXIST);
    assert_eq!(refused(world.tree.remove(folder, "sub", true)), libc::ENOTEMPTY);
    // What is in a folder goes with it.
    let file = world.walk(sub, "b.txt").unwrap();
    world.tree.rename((folder, "sub"), (folder, "new"), true).unwrap();
    assert_eq!(world.read(file).unwrap(), "other");
    world.tree.remove(sub, "b.txt", false).unwrap();
    world.tree.remove(folder, "new", true).unwrap();
    assert_eq!(world.names(folder), ["a.txt"]);
    // One that is open stays for who has it open.
    let file = world.walk(folder, "a.txt").unwrap();
    world.tree.remove(folder, "a.txt", false).unwrap();
    assert_eq!((world.tree.attr(file).unwrap().size, world.names(folder)), (4, vec![]));
    // The folder itself is not the app's to move, and beside it is no room.
    assert_eq!(refused(world.tree.rename((number, "folder"), (number, "x"), true)), libc::EPERM);
    assert_eq!(refused(world.tree.remove(number, "folder", true)), libc::EPERM);
    assert_eq!(refused(world.tree.create(number, "x", 0o644)), libc::EACCES);
    assert_eq!(refused(world.tree.make_folder(number, "x", 0o755)), libc::EACCES);
    assert_eq!(refused(world.tree.create(ROOT, "x", 0o644)), libc::EACCES);
}

#[test]
fn nothing_goes_from_one_thing_to_another() {
    let mut world = World::new("across");
    for name in ["one", "two"] {
        fs::create_dir(world.path(&format!("home/work/{name}"))).unwrap();
    }
    world.write("home/work/one/a", "a");
    world.write("home/work/file", "file");
    let (one, two) = (world.hand("home/work/one", true), world.hand("home/work/two", true));
    let file = world.hand("home/work/file", true);
    let (one, two) = (world.walk(one, "one").unwrap(), world.walk(two, "two").unwrap());
    let _ = world.make(file, "x", "x");
    for (from, to) in [
        ((one, "a"), (two, "a")),
        ((one, "a"), (file, "file")),
        ((file, "x"), (one, "x")),
        ((one, "a"), (file, "y")),
    ] {
        assert_eq!(refused(world.tree.rename(from, to, true)), libc::EXDEV, "{from:?} {to:?}");
    }
    assert_eq!(refused(world.tree.rename((file, "file"), (file, "file~"), true)), libc::EPERM);
    assert_eq!(refused(world.tree.rename((file, "x"), (ROOT, "x"), true)), libc::EXDEV);
    assert_eq!(
        (world.text("home/work/one/a"), world.text("home/work/file")),
        ("a".into(), "file".into())
    );
}

#[test]
fn no_bit_and_no_owner_does_more_than_a_program_may() {
    let mut world = World::new("rights");
    world.write("home/work/a.sh", "x");
    let number = world.hand("home/work/a.sh", true);
    let file = world.walk(number, "a.sh").unwrap();
    let mode = Changes { mode: Some(0o6755), ..Changes::default() };
    assert_eq!(world.tree.change(file, &mode).unwrap().perm, 0o755);
    assert_eq!(fs::metadata(world.path("home/work/a.sh")).unwrap().mode() & 0o7777, 0o755);
    let given = Changes { uid: Some(12_345), ..Changes::default() };
    assert_eq!(refused(world.tree.change(file, &given)), libc::EPERM);
    // Where the temporary folder keeps notes, those of the file stay through
    // a save, with where it came from.
    let folder = sysapi::dir::Dir::open(&world.path("home/work")).unwrap();
    let origin = "user.xdg.origin.url";
    if folder.set_xattr_at("a.sh", origin, Some(b"https://example.org")).is_err() {
        return;
    }
    let _ = world.make(number, "x", "new");
    world.tree.rename((number, "x"), (number, "a.sh"), true).unwrap();
    assert_eq!(world.text("home/work/a.sh"), "new");
    assert_eq!(folder.xattr_at("a.sh", origin).unwrap(), b"https://example.org");
}

#[test]
fn a_file_of_an_app_with_the_network_says_so() {
    let mut world = World::new("network");
    let app = App { network: true, run: 2, ..world.app.clone() };
    world.tree = Tree::new(world.common.clone(), app, world.folder.0.join("store/2"), 0).unwrap();
    let number = world.hand("home/work/a.sh", true);
    let _ = world.make(number, "x", "#!/bin/sh");
    world.tree.rename((number, "x"), (number, "a.sh"), true).unwrap();
    let folder = sysapi::dir::Dir::open(&world.path("home/work")).unwrap();
    if folder.set_xattr_at("a.sh", "user.test", Some(b"1")).is_ok() {
        let file = fs::File::open(world.path("home/work/a.sh")).unwrap();
        let origin = file_types::marks::Origin::of(&file).expect("a mark");
        assert!(origin.asks_first());
    }
}

#[test]
fn a_pipe_is_not_there() {
    let mut world = World::new("special");
    fs::create_dir(world.path("home/work/folder")).unwrap();
    let pipe = world.path("home/work/folder/pipe");
    sysapi::fs::make_fifo(pipe.as_ref(), 0o600).unwrap();
    let number = world.hand("home/work/folder", true);
    let folder = world.walk(number, "folder").unwrap();
    assert!(world.names(folder).is_empty());
    assert_eq!(refused(world.tree.look(folder, "pipe")), libc::ENOENT);
    assert_eq!(refused(world.tree.remove(folder, "pipe", false)), libc::ENOENT);
}

#[test]
fn what_a_crash_leaves_is_removed() {
    let world = World::new("tidy");
    let store = world.path("store/9");
    fs::create_dir(&store).unwrap();
    let part = file_work::names::part("a.txt", 0x646f_6364, 5);
    let other = file_work::names::part("a.txt", 1, 5);
    for (known, name) in [("part-1", part.as_str()), ("part-2", &other), ("part-3", "a.txt")] {
        world.write(&format!("home/work/{name}"), "half");
        fs::write(format!("{store}/{known}"), world.path(&format!("home/work/{name}"))).unwrap();
    }
    tidy(world.path("store").as_ref())();
    assert_eq!(fs::read_dir(world.path("store")).unwrap().count(), 0);
    let mut left: Vec<_> = fs::read_dir(world.path("home/work"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, [other, "a.txt".into()]);
}

#[test]
fn a_file_that_was_saved_since_is_not_put_back() {
    let mut world = World::new("saved-since");
    world.write("home/work/a.txt", "new and mo");
    fs::create_dir(world.path("store/9")).unwrap();
    world.write("store/9/old-1", "old");
    world.write("store/9/over-1", &world.path("home/work/a.txt"));
    let number = world.hand("home/work/a.txt", true);
    let _ = world.make(number, "x", "whole");
    world.tree.rename((number, "x"), (number, "a.txt"), true).unwrap();
    tidy(world.path("store").as_ref())();
    assert_eq!(world.text("home/work/a.txt"), "whole");
}

#[test]
fn a_part_on_a_drive_that_is_not_there_is_removed_once_it_is() {
    let mut world = World::new("part-away");
    let part = file_work::names::part("a.txt", 0x646f_6364, 5);
    let place = format!("home/drive/{part}");
    // Of a run before, and of one that ends now.
    fs::create_dir(world.path("store/9")).unwrap();
    for run in ["store/9", "store/1"] {
        world.write(&format!("{run}/part-5"), &world.path(&place));
    }
    tidy(world.path("store").as_ref())();
    let after = Tree::new(world.common.clone(), app("org.two", 3), world.path("store/3").into(), 0);
    drop(std::mem::replace(&mut world.tree, after.unwrap()));
    let is_known = |run: &str| fs::exists(world.path(&format!("{run}/part-5"))).unwrap();
    assert!(is_known("store/9") && is_known("store/1"));
    fs::create_dir(world.path("home/drive")).unwrap();
    world.write(&place, "half");
    tidy(world.path("store").as_ref())();
    assert!(!fs::exists(world.path(&place)).unwrap());
    assert!(!is_known("store/9") && !is_known("store/1"));
}

#[test]
fn a_run_takes_its_own_files_with_it() {
    let mut world = World::new("ends");
    world.write("home/work/a.txt", "a");
    let number = world.hand("home/work/a.txt", true);
    let _ = world.make(number, "x", "x");
    let copy = "store/copies/copy-1/sent.txt";
    fs::create_dir_all(world.path("store/copies/copy-1")).unwrap();
    world.write(copy, "sent");
    let place = world.path(copy);
    let entry = Entry {
        place,
        folder: false,
        change: true,
        along: Vec::new(),
        used: NOW,
        copy: true,
        in_place: false,
        goes: false,
    };
    let _ = world.common.hands.hand(&world.app.key, None, vec![entry]);
    let World { tree, folder, .. } = world;
    drop(tree);
    assert!(!folder.0.join("store/1").exists() && !folder.0.join("store/copies/copy-1").exists());
    assert!(folder.0.join("home/work/a.txt").exists());
}

#[test]
fn an_app_that_has_its_file_moved_goes_on_with_what_it_has_open() {
    let mut world = World::new("moved");
    world.write("home/work/a.txt", "one two");
    fs::create_dir(world.path("home/other")).unwrap();
    let number = world.hand("home/work/a.txt", true);
    let file = world.walk(number, "a.txt").unwrap();
    let [reads, writes] = [false, true].map(|write| world.tree.open(file, write).unwrap());
    let (from, to) = (world.path("home/work/a.txt"), world.path("home/other/b.txt"));
    let hands = world.common.hands.clone();
    assert!(hands.begin_move(&from));
    // It is read meanwhile, but whoever changes it has to try again: what is
    // written to the old one now would not be in the copy.
    assert_eq!(world.tree.read(reads, 0, 100).unwrap(), b"one two");
    assert_eq!(refused(world.tree.write(writes, 0, b"X")), libc::EBUSY);
    let size = Changes { size: Some(0), ..Changes::default() };
    assert_eq!(refused(world.tree.change(file, &size)), libc::EBUSY);
    // As it goes to another drive it is another file.
    fs::copy(&from, &to).unwrap();
    fs::remove_file(&from).unwrap();
    hands.follow(&world.app.key, &from, &to);
    hands.is_moved(&from, Some(&to));
    world.tree.write(writes, 0, b"ONE").unwrap();
    assert_eq!(world.tree.read(reads, 0, 100).unwrap(), b"ONE two");
    assert_eq!(world.text("home/other/b.txt"), "ONE two");
    assert_eq!(world.names(number), ["b.txt"]);
    assert_eq!(refused(world.walk(number, "a.txt")), libc::ENOENT);
    world.tree.sync(writes).unwrap();
    // It is saved there from now on.
    let _ = world.make(number, "x", "three");
    world.tree.rename((number, "x"), (number, "b.txt"), true).unwrap();
    assert_eq!(world.text("home/other/b.txt"), "three");
    assert!(!fs::exists(&from).unwrap());
}

#[test]
fn a_move_that_did_not_happen_changes_nothing() {
    let mut world = World::new("not-moved");
    world.write("home/work/a.txt", "one");
    let number = world.hand("home/work/a.txt", true);
    let file = world.walk(number, "a.txt").unwrap();
    let writes = world.tree.open(file, true).unwrap();
    let from = world.path("home/work/a.txt");
    let hands = world.common.hands.clone();
    assert!(hands.begin_move(&from));
    // Who waits for it goes on as soon as it is over.
    let ends = std::thread::spawn({
        let from = from.clone();
        move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            hands.is_moved(&from, None);
        }
    });
    world.tree.write(writes, 0, b"ONE").unwrap();
    ends.join().unwrap();
    assert_eq!(world.text("home/work/a.txt"), "ONE");
    // The file went with the drive that it was to go to: what is written to
    // it now would be nowhere.
    let to = world.path("home/work/b.txt");
    let hands = &world.common.hands;
    assert!(hands.begin_move(&from));
    fs::remove_file(&from).unwrap();
    hands.follow(&world.app.key, &from, &to);
    hands.is_moved(&from, Some(&to));
    assert_eq!(refused(world.tree.write(writes, 0, b"x")), libc::ESTALE);
}

#[test]
fn no_app_sees_the_versions_that_docd_keeps() {
    let mut world = World::new("versions");
    fs::create_dir_all(world.path("home/.local/share/versions/0123456789abcdef")).unwrap();
    fs::create_dir_all(world.path("home/.local/share/fonts")).unwrap();
    fs::create_dir_all(world.path("volume/.Versions-1000/0123456789abcdef")).unwrap();
    world.write("volume/a.txt", "a");
    let home = world.hand("home", true);
    let share = world.walk(home, "home/.local/share");
    assert!(share.is_err() || share.is_ok_and(|share| world.names(share) == ["fonts"]));
    assert!(world.walk(home, "home/.local/share/versions").is_err());
    let volume = world.hand("volume", true);
    let volume = world.walk(volume, "volume").unwrap();
    assert_eq!(world.names(volume), ["a.txt"]);
    assert_eq!(refused(world.tree.look(volume, ".Versions-1000")), libc::ENOENT);
    // Nor does it take their place.
    assert!(world.tree.make_folder(volume, ".Versions-1000", 0o755).is_err());
    assert!(world.tree.rename((volume, "a.txt"), (volume, ".Versions-1000"), true).is_err());
}
