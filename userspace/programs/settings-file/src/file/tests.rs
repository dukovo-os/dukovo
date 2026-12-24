// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

use super::*;
use crate::with;

/// Names the file a process this test program starts is to change.
const FILE_OF_CHILD: &str = "SETTINGS_FILE_OF_CHILD";
/// Names what that process does.
const WORK_OF_CHILD: &str = "SETTINGS_FILE_WORK_OF_CHILD";

/// A folder of a test's own, gone with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("settings-file-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        Folder(path)
    }

    fn file(&self) -> PathBuf {
        self.0.join("windowd.json")
    }

    /// The names in it, but for the lock's file.
    fn names(&self) -> Vec<String> {
        let names = fs::read_dir(&self.0).unwrap();
        let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.filter(|name| name != ".windowd.json.lock").collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Has `key` be `value` in the file.
fn put(file: &Path, key: &str, value: &Value) -> Result<Option<Change>, String> {
    change(file, |text| with(text, &[], key, value).map(Some))
}

/// This test program once more, as a process that does `work` to `file`:
/// it runs the test [`a_process_that_a_test_starts`] alone.
fn child(work: &str, file: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "file::tests::a_process_that_a_test_starts"])
        .env(FILE_OF_CHILD, file)
        .env(WORK_OF_CHILD, work)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

/// The keys of long texts that [`a_process_that_a_test_starts`] writes
/// for as long as it is let: the same number in each, so that a file with
/// two versions in it shows.
const LONG_KEYS: usize = 200;

#[test]
fn a_process_that_a_test_starts() {
    let Some(file) = std::env::var_os(FILE_OF_CHILD) else { return };
    let (file, work) = (PathBuf::from(file), std::env::var(WORK_OF_CHILD).unwrap());
    if work == "for ever" {
        for round in 0..=u64::MAX {
            let long = Value::from(format!("{round} ").repeat(200));
            let keys = (0..LONG_KEYS).map(|at| (at.to_string(), long.clone()));
            let text = Value::Object(keys.collect()).to_string();
            change(&file, |_| Ok(Some(text))).unwrap();
        }
    }
    for at in 0..20 {
        put(&file, &format!("{work} {at}"), &json!(at)).unwrap();
    }
}

#[test]
fn a_change_says_what_the_file_had_and_has() {
    let folder = Folder::new("change");
    let file = folder.file();
    assert_eq!(read(&file).unwrap(), None);
    let made = put(&file, "a", &json!(1)).unwrap().unwrap();
    assert_eq!(made, Change { before: None, after: "{\n  \"a\": 1\n}\n".into() });
    let again = put(&file, "a", &json!(2)).unwrap().unwrap();
    assert_eq!(again.before.as_ref(), Some(&made.after));
    assert_eq!(read(&file).unwrap(), Some(again.after));
    assert_eq!(folder.names(), ["windowd.json"]);
}

#[test]
fn a_change_that_changes_nothing_leaves_the_file_itself() {
    let folder = Folder::new("same");
    let file = folder.file();
    put(&file, "a", &json!(1)).unwrap();
    let node = fs::metadata(&file).unwrap().ino();
    assert_eq!(put(&file, "a", &json!(1)), Ok(None));
    assert_eq!(change(&file, |_| Ok(None)), Ok(None));
    assert_eq!(fs::metadata(&file).unwrap().ino(), node);
    let refused = change(&file, |_| Err("not today".into())).unwrap_err();
    assert_eq!(refused, format!("{}: not today", file.display()));
    assert_eq!(fs::metadata(&file).unwrap().ino(), node);
}

#[test]
fn a_file_keeps_its_mode_and_its_owner_and_a_missing_folder_is_the_persons_alone() {
    let folder = Folder::new("mode");
    let file = folder.0.join("home/.config/windowd.json");
    put(&file, "a", &json!(1)).unwrap();
    for made in ["home", "home/.config"] {
        assert_eq!(fs::metadata(folder.0.join(made)).unwrap().mode() & 0o777, 0o700, "{made}");
    }
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    // Only root gives a file to another.
    let owner = if sysapi::process::euid() == 0 { (1000, 1001) } else { (0, 0) };
    if owner.0 != 0 {
        fchown(File::open(&file).unwrap(), Some(owner.0), Some(owner.1)).unwrap();
    }
    put(&file, "a", &json!(2)).unwrap();
    let found = fs::metadata(&file).unwrap();
    assert_eq!(found.mode() & 0o7777, 0o640);
    if owner.0 != 0 {
        assert_eq!((found.uid(), found.gid()), owner);
    }
}

#[test]
fn a_link_at_the_files_place_stays_a_link_and_what_it_leads_to_changes() {
    let folder = Folder::new("link");
    let kept = folder.0.join("kept");
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("mine.json"), "{}").unwrap();
    symlink("again.json", kept.join("first.json")).unwrap();
    symlink("mine.json", kept.join("again.json")).unwrap();
    symlink("kept/first.json", folder.file()).unwrap();
    put(&folder.file(), "a", &json!(1)).unwrap();
    assert_eq!(fs::read_link(folder.file()).unwrap(), Path::new("kept/first.json"));
    assert_eq!(fs::read_link(kept.join("again.json")).unwrap(), Path::new("mine.json"));
    assert!(!fs::symlink_metadata(kept.join("mine.json")).unwrap().is_symlink());
    assert_eq!(read(&kept.join("mine.json")).unwrap().unwrap(), "{\n  \"a\": 1\n}\n");
    // One that leads to no file yet has that file made.
    fs::remove_file(folder.file()).unwrap();
    symlink(kept.join("new/other.json"), folder.file()).unwrap();
    put(&folder.file(), "a", &json!(1)).unwrap();
    assert!(kept.join("new/other.json").is_file());
    // One that leads to itself leads nowhere.
    fs::remove_file(folder.file()).unwrap();
    symlink("windowd.json", folder.file()).unwrap();
    assert!(put(&folder.file(), "a", &json!(1)).is_err());
}

#[test]
fn a_folder_that_is_a_link_is_written_into() {
    let folder = Folder::new("folder-link");
    fs::create_dir(folder.0.join("dotfiles")).unwrap();
    symlink("dotfiles", folder.0.join(".config")).unwrap();
    put(&folder.0.join(".config/windowd.json"), "a", &json!(1)).unwrap();
    assert!(folder.0.join("dotfiles/windowd.json").is_file());
    assert!(fs::symlink_metadata(folder.0.join(".config")).unwrap().is_symlink());
}

#[test]
fn what_is_no_settings_file_is_neither_read_nor_written_over() {
    let folder = Folder::new("wrong");
    let file = folder.file();
    fs::write(&file, b"{\"a\": \"\xff\"}").unwrap();
    assert!(read(&file).unwrap_err().to_string().contains("not text in UTF-8"));
    assert!(put(&file, "a", &json!(1)).unwrap_err().ends_with("not text in UTF-8"));
    let long = " ".repeat(usize::try_from(FILE_MOST).unwrap() + 1);
    fs::write(&file, &long).unwrap();
    assert!(read(&file).is_err() && put(&file, "a", &json!(1)).is_err());
    assert_eq!(fs::metadata(&file).unwrap().len(), FILE_MOST + 1);
    fs::write(&file, "{}").unwrap();
    assert!(change(&file, |_| Ok(Some(long))).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(read(&file).is_err() && put(&file, "a", &json!(1)).is_err());
    assert_eq!(folder.names(), ["windowd.json"]);
}

#[test]
fn two_writers_at_once_lose_nothing_threads_and_processes_alike() {
    let folder = Folder::new("writers");
    let file = folder.file();
    let children = ["one", "two", "three"].map(|name| child(name, &file));
    thread::scope(|scope| {
        for name in ["four", "five", "six"] {
            let file = &file;
            scope.spawn(move || {
                for at in 0..20 {
                    put(file, &format!("{name} {at}"), &json!(at)).unwrap();
                }
            });
        }
    });
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let text = read(&file).unwrap().unwrap();
    let root = crate::object_of("the file", &text).unwrap();
    for name in ["one", "two", "three", "four", "five", "six"] {
        for at in 0..20 {
            assert_eq!(root.get(&format!("{name} {at}")), Some(&json!(at)), "{name} {at}");
        }
    }
    assert_eq!(root.len(), 120);
    assert_eq!(folder.names(), ["windowd.json"]);
}

#[test]
fn a_write_that_is_cut_leaves_a_whole_file() {
    let folder = Folder::new("cut");
    let file = folder.file();
    put(&file, "a", &json!(1)).unwrap();
    // Cut before the rename: the old file is as it was.
    let (open, name) = place_of(&file).unwrap();
    let beside = Beside::written(&open, name, "{\"a\": 2}", None).unwrap();
    assert_eq!(folder.names().len(), 2);
    assert_eq!(read(&file).unwrap().unwrap(), "{\n  \"a\": 1\n}\n");
    drop(beside);
    assert_eq!(folder.names(), ["windowd.json"]);
    // Cut anywhere, by the end of the process: whatever version is there
    // is one version, and the next writer finds the lock free.
    for round in 0..12 {
        let mut writer = child("for ever", &file);
        thread::sleep(Duration::from_millis(20 + round * 7));
        writer.kill().unwrap();
        writer.wait().unwrap();
        let text = read(&file).unwrap().unwrap();
        let root = crate::object_of("the file", &text).unwrap();
        assert!(root.len() == LONG_KEYS || root.contains_key("a"), "{} keys", root.len());
        assert!(root.values().all(|value| value == &root[root.keys().next().unwrap()]));
        change(&file, |_| Ok(Some("{\"a\": 1}".into()))).unwrap();
    }
}

#[test]
fn a_new_version_is_never_in_the_settings_files_folder_until_it_takes_its_place() {
    let folder = Folder::new("beside");
    let file = folder.file();
    fs::write(&file, "{}").unwrap();
    // What a writer that was cut left, and what is no folder, are in no one's way.
    fs::create_dir(folder.0.join(".windowd.json.new")).unwrap();
    fs::write(folder.0.join(".windowd.json.new/windowd.json"), "a part").unwrap();
    let (open, name) = place_of(&file).unwrap();
    let old = open.stat_at(name).unwrap().unwrap();
    let new = Beside::written(&open, name, "{\"a\": 1}", Some(&old)).unwrap();
    assert_eq!(folder.names(), [".windowd.json.new", "windowd.json"]);
    let own = folder.0.join(written_in(name));
    assert_eq!(fs::metadata(&own).unwrap().mode() & 0o777, 0o700);
    assert_eq!(fs::read_to_string(own.join(name)).unwrap(), "{\"a\": 1}");
    new.place().unwrap();
    assert_eq!(folder.names(), ["windowd.json"]);
    assert_eq!(read(&file).unwrap().unwrap(), "{\"a\": 1}");
    symlink("elsewhere", folder.0.join(".windowd.json.new")).unwrap();
    put(&file, "a", &json!(2)).unwrap();
    assert_eq!(folder.names(), ["windowd.json"]);
}

#[test]
fn a_writer_that_waits_too_long_for_the_lock_says_so_and_writes_nothing() {
    let folder = Folder::new("lock");
    let file = folder.file();
    let (open, name) = place_of(&file).unwrap();
    let held = lock(&open, name, LOCK_WAIT).unwrap();
    let wait = Duration::from_millis(50);
    let refused = change_within(&file, wait, |_| Ok(Some("{}".into()))).unwrap_err();
    let why = "another program is changing it and has not finished in 50ms";
    assert_eq!(refused, format!("{}: {why}", file.display()));
    assert_eq!(folder.names(), [""; 0]);
    drop(held);
    assert!(change_within(&file, wait, |_| Ok(Some("{}".into()))).unwrap().is_some());
}

#[test]
fn a_lock_that_another_program_holds_is_the_file_with_its_own_name_beside_the_settings() {
    let folder = Folder::new("lock-name");
    let file = folder.file();
    let held = File::create(folder.0.join(locked_by("windowd.json"))).unwrap();
    held.lock().unwrap();
    let wait = Duration::from_millis(20);
    change_within(&file, wait, |_| Ok(Some("{}".into()))).unwrap_err();
    drop(held);
    change_within(&file, wait, |_| Ok(Some("{}".into()))).unwrap();
}

#[test]
fn a_file_with_a_second_name_gets_a_file_of_its_own_with_the_same_text_and_mode() {
    let folder = Folder::new("names");
    let file = folder.file();
    // None there, and one with a single name, stay as they are.
    assert_eq!(leave_one_name(&file), Ok(false));
    fs::write(&file, "{\"a\": 1}").unwrap();
    fs::set_permissions(&file, Permissions::from_mode(0o640)).unwrap();
    let was = fs::metadata(&file).unwrap().ino();
    assert_eq!(leave_one_name(&file), Ok(false));
    assert_eq!(fs::metadata(&file).unwrap().ino(), was);
    let second = folder.0.join("kept");
    fs::hard_link(&file, &second).unwrap();
    // By a link to it as well, which stays one.
    let link = folder.0.join("link.json");
    symlink("windowd.json", &link).unwrap();
    assert_eq!(leave_one_name(&link), Ok(true));
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    fs::write(&second, "written by the second name").unwrap();
    assert_eq!(read(&file).unwrap().unwrap(), "{\"a\": 1}");
    let now = fs::metadata(&file).unwrap();
    assert_eq!((now.nlink(), now.mode() & 0o777), (1, 0o640));
}
