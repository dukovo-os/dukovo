// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;
use std::time::Duration;

use file_work::plan::{Act, Item, Person, Plan, Word};
use file_work::said::{How, Report};

use super::*;
use crate::engine::Job;
use crate::talk::Talk;

fn mount(path: &str, source: &str, kind: &str) -> Mount {
    let (source, path, kind) = (source.into(), path.into(), kind.into());
    Mount { source, path, kind, read_only: false, label: None, owner: None, unwritten: false }
}

/// What the kernel says of the disks: a stick, a disk of NVMe, and one that
/// turns.
fn says(disk: &str, what: &str) -> Option<String> {
    let said = match (disk, what) {
        ("sdb1" | "nvme0n1p2" | "sdc1", "partition") => "1",
        ("sdb", "transport") => "usb",
        ("sdc", "queue/rotational") | ("sdb" | "sdc", "size") => "1",
        _ => return None,
    };
    Some(said.to_owned())
}

#[test]
fn a_drive_is_known_by_the_disk_that_its_partition_is_on() {
    let mounts = [
        mount("/", "nvme0n1p2", "btrfs"),
        mount("/volumes/STICK", "sdb1", "fat"),
        mount("/volumes/LOCKED", "sdb1-unlocked", "ntfs"),
        mount("/volumes/OLD", "sdc1", "ext4"),
        mount("/network/nas", "sshfs", "fuse"),
    ];
    let drive = |path: &str| drive_of(&mounts, path, &says);
    let system = drive("/users/dana/a");
    assert_eq!((system.source.as_str(), system.top.as_str()), ("nvme0n1p2", "/"));
    assert!(system.clones && !system.is_fleeting() && !system.spins);
    let stick = drive("/volumes/STICK/photos");
    assert_eq!((stick.names, stick.file_max), (Names::Windows, Some(FAT_FILE_MAX)));
    assert!(stick.removable && drive("/volumes/LOCKED").removable);
    assert!(drive("/volumes/OLD").spins && !drive("/volumes/OLD").removable);
    assert!(drive("/network/nas/a").remote);
    // A name that only begins alike is another folder.
    assert_eq!(drive("/volumes/STICKER").top, "/");
}

#[test]
fn a_folder_on_another_computer_is_not_on_the_main_disk() {
    let system = System;
    for path in ["/network/nas/media/Films", "/phones/Pixel 9/DCIM"] {
        let drive = system.drive(path);
        assert!(drive.remote && !drive.clones && drive.is_fleeting(), "{path}: {drive:?}");
        assert_ne!(drive.source, system.drive("/").source, "{path}");
    }
}

#[test]
fn a_drive_that_was_pulled_out_is_known_again_by_its_number() {
    let mounts = [mount("/", "nvme0n1p2", "btrfs"), mount("/volumes/STICK", "sdb1", "fat")];
    let stick = Drive {
        number: Some("0A1B-2C3D".into()),
        ..drive_of(&mounts, "/volumes/STICK/photos", &says)
    };
    assert!(stick.is_there(&stick) && stick.is_same(&stick));
    // Still attached, but its disk is gone.
    let stale = drive_of(&mounts, &stick.top, &|_, _| None);
    assert!(stale.top == stick.top && !stick.is_there(&stale) && !stick.is_same(&stale));
    let other = Drive { number: Some("4E5F-6071".into()), ..stick.clone() };
    assert!(stick.is_there(&other) && !stick.is_same(&other));
    let unknown = Drive { number: None, ..stick.clone() };
    assert!(!unknown.is_same(&unknown));
}

#[test]
fn volumeds_list_says_the_number_of_a_drive() {
    let list = r#"{"drives":[
        {"device":"nvme0n1p2","place":"/","kind":"system","state":"open","size":1,
         "number":"1","whose":"files"},
        {"name":"STICK","device":"sdb1","place":"/volumes/STICK","kind":"usb","state":"open",
         "size":1,"number":"0A1B-2C3D","whose":{"person":1000}}]}"#;
    assert_eq!(number_at(list, "/volumes/STICK").as_deref(), Some("0A1B-2C3D"));
    assert_eq!((number_at(list, "/volumes/OTHER"), number_at("", "/")), (None, None));
}

/// A folder that goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("file-job-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().canonicalize().unwrap().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        Folder(folder)
    }

    fn at(&self, path: &str) -> String {
        self.0.join(path).to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn errno_of<V>(done: io::Result<V>) -> Option<i32> {
    done.err().and_then(|e| e.raw_os_error())
}

#[test]
fn a_name_in_use_is_not_given_and_a_link_not_followed() {
    let folder = Folder::new("names");
    fs::write(folder.at("a"), "a").unwrap();
    fs::write(folder.at("b"), "b").unwrap();
    fs::create_dir(folder.at("in")).unwrap();
    symlink(folder.at("in"), folder.at("link")).unwrap();
    symlink(folder.at("a"), folder.at("to a")).unwrap();
    let top = Dir::open(&folder.at("")).unwrap();
    assert_eq!(errno_of(System.rename(&top, "a", &top, "b")), Some(libc::EEXIST));
    assert_eq!(errno_of(System.rename(&top, "a", &top, "to a")), Some(libc::EEXIST));
    assert_eq!(errno_of(System.make_folder(&top, "in", 0o700)), Some(libc::EEXIST));
    assert_eq!(errno_of(System.create(&top, "to a", 0o600)), Some(libc::EEXIST));
    assert!(System.enter(&top, "link").is_err() && System.open(&top, "to a").is_err());
    assert_eq!(System.facts(&top, "link").unwrap().unwrap().kind, Kind::Link);
    assert_eq!(System.facts(&top, "none").unwrap(), None);
    System.remove(&top, "to a").unwrap();
    assert_eq!(fs::read_to_string(folder.at("a")).unwrap(), "a");
}

#[test]
fn rights_go_to_the_file_that_was_looked_at() {
    let folder = Folder::new("rights");
    fs::write(folder.at("a"), "a").unwrap();
    let top = Dir::open(&folder.at("")).unwrap();
    let seen = System.facts(&top, "a").unwrap().unwrap();
    let rights = NewRights { mode: 0o640, ..NewRights::default() };
    System.set_rights(&top, "a", seen.id(), &rights).unwrap();
    assert_eq!(System.facts(&top, "a").unwrap().unwrap().mode, 0o640);
    // Another file has its name now.
    fs::write(folder.at("b"), "b").unwrap();
    fs::rename(folder.at("b"), folder.at("a")).unwrap();
    let before = fs::metadata(folder.at("a")).unwrap().mode();
    assert_eq!(errno_of(System.set_rights(&top, "a", seen.id(), &rights)), Some(libc::ESTALE));
    assert_eq!(fs::metadata(folder.at("a")).unwrap().mode(), before);
}

/// Keeps what a job says.
struct Said(Vec<Report>);

impl Talk for Said {
    fn say(&mut self, report: Report) {
        self.0.push(report);
    }

    fn heard(&mut self) -> Option<Word> {
        None
    }

    fn hear(&mut self, _: Option<Duration>) -> Option<Word> {
        Some(Word::Stop)
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

/// Whoever opens a pipe waits for one who writes to it.
#[test]
fn reading_ahead_opens_files_alone() {
    let folder = Folder::new("ahead");
    fs::write(folder.at("a"), "a").unwrap();
    symlink("a", folder.at("link")).unwrap();
    sysapi::fs::make_fifo(folder.at("pipe").as_ref(), 0o700).unwrap();
    let at = Dir::open(&folder.at("")).unwrap();
    let next = ["pipe", "link", "gone", "a"].map(|name| Ahead { folder: &at, name, at: 0 });
    System.read_ahead(&next, 1, &AtomicBool::new(false));
}

#[test]
fn a_copy_of_real_files_is_whole_and_an_undo_puts_it_in_the_trash() {
    let folder = Folder::new("copy");
    fs::create_dir_all(folder.at("home/from/far")).unwrap();
    let large: Vec<u8> = (0..3_000_000_u32).map(|at| (at / 7) as u8).collect();
    fs::write(folder.at("home/from/large"), &large).unwrap();
    fs::write(folder.at("home/from/far/run"), "run").unwrap();
    fs::set_permissions(folder.at("home/from/far/run"), fs::Permissions::from_mode(0o750)).unwrap();
    symlink("far/run", folder.at("home/from/link")).unwrap();
    let uid = fs::metadata(&folder.0).unwrap().uid();
    let person = Person { uid, home: folder.at("home") };
    let run = |act: Act, items: &[Item], steps| {
        let mut said = Said(Vec::new());
        Job::new(&System, &mut said, &Plan::new(act, person.clone())).run(items, steps);
        let Some(Report::Ended(ended)) = said.0.last() else { panic!("no end: {:?}", said.0) };
        assert_eq!((ended.how, ended.left), (How::Done, 0), "{:?}", said.0);
        let steps = said.0.into_iter().filter_map(|report| match report {
            Report::Steps(steps) => Some(steps),
            _ => None,
        });
        steps.flatten().collect::<Vec<_>>()
    };
    let item = Item::going(folder.at("home/from"), folder.at("home/to"));
    let steps = run(Act::Copy, &[item], Vec::new());
    assert!(fs::read(folder.at("home/to/large")).unwrap() == large);
    let facts = |path: &str| {
        let facts = fs::symlink_metadata(folder.at(path)).unwrap();
        (facts.mode(), facts.len(), facts.mtime(), facts.mtime_nsec())
    };
    for path in ["", "/large", "/far", "/far/run", "/link"] {
        assert_eq!(facts(&format!("home/from{path}")), facts(&format!("home/to{path}")), "{path}");
    }
    run(Act::Undo, &[], steps);
    assert!(!fs::exists(folder.at("home/to")).unwrap());
    let thrown = folder.at("home/.local/share/Trash/files/to/far/run");
    assert_eq!(fs::read_to_string(thrown).unwrap(), "run");
}

/// ext4 says that it is full where an attribute is too large for it. Making
/// room does not help then, so nobody is asked to.
#[test]
fn an_attribute_that_is_too_large_is_not_kept() {
    for code in [libc::ENOSPC, libc::E2BIG, libc::ERANGE] {
        let mut not_kept = Vec::new();
        kept(as_too_large(error(code)), NotKept::Notes, &mut not_kept).unwrap();
        assert_eq!(not_kept, [NotKept::Notes]);
    }
    let broken = kept(as_too_large(error(libc::EIO)), NotKept::Notes, &mut Vec::new());
    assert_eq!(errno(&broken.unwrap_err()), libc::EIO);
}

#[test]
fn the_top_of_a_drive_is_listed_once_while_it_is_as_it_was() {
    let path = std::env::temp_dir().join(format!("file-job-stores-{}", std::process::id()));
    fs::create_dir_all(path.join(".Versions-7")).unwrap();
    fs::create_dir_all(path.join("Photos")).unwrap();
    let top = Dir::open(path.to_str().unwrap()).unwrap();
    let id = System.facts_of(Held::Folder(&top)).unwrap().id();
    assert_eq!(System.stores(&top).unwrap(), [".Versions-7"]);
    let changes = |change: &dyn Fn(&mut Listed)| {
        change(STORES.lock().unwrap().get_mut(&id).unwrap());
    };
    // What is remembered is told.
    changes(&|listed| listed.names.push("remembered".into()));
    assert_eq!(System.stores(&top).unwrap(), [".Versions-7", "remembered"]);
    // Another one is there at once, and nothing is remembered for long.
    std::thread::sleep(Duration::from_millis(20));
    fs::create_dir(path.join(".Versions-8")).unwrap();
    let mut stores = System.stores(&top).unwrap();
    stores.sort();
    assert_eq!(stores, [".Versions-7", ".Versions-8"]);
    changes(&|listed| {
        listed.names.clear();
        listed.at = Instant::now().checked_sub(LISTED_FOR).unwrap();
    });
    assert_eq!(System.stores(&top).unwrap().len(), 2);
    fs::remove_dir_all(path).unwrap();
}
