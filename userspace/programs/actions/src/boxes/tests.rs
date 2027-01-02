// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::os::unix::fs::symlink;
use std::path::PathBuf;

use super::*;

/// A home of its own for one test.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let path = std::env::temp_dir().join(format!("boxes-{}-{name}", std::process::id()));
        // It is there only after a run that was stopped.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Home(fs::canonicalize(path).unwrap())
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn refused(&self, given: &Path) -> String {
        usable(given, self.path()).unwrap_err()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // What is left is in the system's folder for such files.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn boxed(name: &str, folders: &[&str]) -> Boxed {
    let folders = folders.iter().map(|path| Folder { path: (*path).into(), write: true });
    Boxed { name: name.into(), folders: folders.collect(), program: vec![], internet: false }
}

#[test]
fn a_folder_in_the_home_is_given_by_its_real_path() {
    let home = Home::new("real");
    let code = home.folder("Code/app");
    assert_eq!(usable(&code, home.path()).unwrap(), code.to_str().unwrap());
    let around = home.folder("Code/other").join("../app");
    assert_eq!(usable(&around, home.path()).unwrap(), code.to_str().unwrap());
}

#[test]
fn a_folder_that_cannot_be_given_is_named_with_the_reason() {
    let home = Home::new("refused");
    let code = home.folder("Code");
    symlink(&code, home.0.join("link")).unwrap();
    fs::write(home.0.join("file"), "").unwrap();
    let says = |path: PathBuf, part: &str| {
        let why = home.refused(&path);
        assert!(why.contains(part) && why.contains(path.to_str().unwrap()), "{why}");
    };
    says(home.0.join("gone"), "it was moved or removed");
    says(home.0.join("link"), "is a link to");
    says(home.0.join("file"), "is no folder");
    says(home.0.clone(), "is your home folder");
    says(home.folder(".ssh/keys"), "holds keys");
    says(home.folder(".local/state/actions/boxes/x/home"), "your boxes");
    says(home.folder(".config/nukesh"), "decides what starts");
    says(home.folder("applications/commands"), "where your applications are");
    assert!(home.refused(home.0.parent().unwrap()).contains("holds your home folder"));
    assert!(home.refused(Path::new("/")).contains("holds your home folder"));
}

#[test]
fn a_box_has_folders_of_the_home_of_shared_and_of_disks_alone() {
    let home = "/users/ada";
    for path in ["/users/ada/Code", "/users/ada/.config", "/shared/work", "/volumes/USB/site"] {
        assert_eq!(allowed(path, home), Ok(()), "{path}");
    }
    for path in [
        "/system/settings",
        "/processes/1",
        "/devices",
        "/applications",
        "/tmp/x",
        "/shared",
        "/volumes",
        "/users/adam",
        "/network/server",
    ] {
        assert!(allowed(path, home).unwrap_err().words.contains(path), "{path}");
    }
}

#[test]
fn a_name_is_one_word_and_no_command() {
    for name in ["Code", "a", "web-2.0_x", "é", "7"] {
        assert_eq!(name_ok(name), Ok(()), "{name}");
    }
    let long = "a".repeat(NAME_MOST + 1);
    for name in ["", ".", "..", "-x", "a b", "a/b", "a\nb", "list", "remove", &long] {
        assert!(name_ok(name).is_err(), "{name:?}");
    }
}

#[test]
fn a_box_is_called_after_its_folder() {
    assert_eq!(name_for("/users/ada/Code"), "Code");
    assert_eq!(name_for("/users/ada/My notes!"), "My-notes");
    assert_eq!(name_for("/users/ada/.config"), "config");
    assert_eq!(name_for("/users/ada/list"), "box");
    assert_eq!(name_for("/users/ada/…"), "box");
    assert_eq!(name_for(&format!("/{}", "a".repeat(99))), "a".repeat(NAME_MOST));
}

#[test]
fn a_box_from_another_process_is_checked() {
    let good = boxed("Code", &["/users/ada/Code", "/shared/work"]);
    assert_eq!(Boxed::read(good.json().unwrap().as_bytes()), Ok(good.clone()));
    let many: Vec<String> = (0..=FOLDERS_MOST).map(|number| format!("/shared/{number}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for bad in [
        boxed("a/b", &["/shared/a"]),
        boxed("Code", &[]),
        boxed("Code", &many),
        boxed("Code", &["Code"]),
        boxed("Code", &["/shared/a\nb"]),
        boxed("Code", &["/shared/a", "/shared/a"]),
        boxed("Code", &["/shared/a/b", "/shared/a"]),
        boxed("Code", &[&format!("/shared/{}", "a".repeat(BOX_MOST))]),
        Boxed { program: vec!["a".into(); WORDS_MOST + 1], ..good.clone() },
        Boxed { program: vec![String::new()], ..good.clone() },
    ] {
        assert!(bad.check().is_err(), "{bad:?}");
        assert!(Boxed::read(bad.json().unwrap().as_bytes()).is_err());
    }
    // A name that begins as another's is no folder in it.
    assert_eq!(boxed("Code", &["/shared/a", "/shared/ab"]).check(), Ok(()));
}

#[test]
fn the_first_line_says_what_the_box_has() {
    let mut code = boxed("Code", &["/users/ada/Code", "/shared/work"]);
    code.folders[1].write = false;
    code.internet = true;
    assert_eq!(
        code.first_line("/users/ada"),
        "Box “Code”: ~/Code, /shared/work (to read), with the internet."
    );
}

#[test]
fn a_box_is_kept_listed_and_removed() {
    let home = Home::new("kept");
    let boxes = Boxes::of(home.path());
    assert_eq!(boxes.load("Code"), Ok(None));
    let code = boxed("Code", &["/users/ada/Code"]);
    boxes.keep(&code).unwrap();
    assert_eq!(boxes.load("Code"), Ok(Some(code.clone())));
    assert!(boxes.home("Code").is_dir());
    boxes.keep(&boxed("Another", &["/shared/a"])).unwrap();
    fs::write(boxes.file("Another"), "{}").unwrap();
    let (found, failed) = boxes.list();
    assert_eq!(found, [code]);
    assert_eq!(failed.len(), 1, "{failed:?}");
    boxes.remove("Code").unwrap();
    assert_eq!(boxes.load("Code"), Ok(None));
    assert!(boxes.remove("Code").unwrap_err().contains("there is no box Code"));
}

#[test]
fn a_box_that_runs_is_not_removed() {
    let home = Home::new("held");
    let boxes = Boxes::of(home.path());
    boxes.keep(&boxed("Code", &["/shared/a"])).unwrap();
    let (one, other) = (boxes.hold("Code").unwrap(), boxes.hold("Code").unwrap());
    assert!(boxes.remove("Code").unwrap_err().contains("is running"));
    drop((one, other));
    boxes.remove("Code").unwrap();
}

#[test]
fn a_record_of_another_box_is_none_of_this_name() {
    let home = Home::new("renamed");
    let boxes = Boxes::of(home.path());
    boxes.keep(&boxed("Code", &["/shared/a"])).unwrap();
    fs::rename(
        home.0.join(".local/state/actions/boxes/Code"),
        home.0.join(".local/state/actions/boxes/Mail"),
    )
    .unwrap();
    assert!(boxes.load("Mail").unwrap_err().contains("it is of the box Code"));
}
