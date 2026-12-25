// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One stored file on the disk.

use std::fs;
use std::path::PathBuf;

use crate::Stored;
use crate::file::tests::Folder;
use crate::stored::disk::{Disk, Loaded};
use crate::stored::encode::Tree;

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Prefs {
    size: u16,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(version = 2, migrate = |_: Prefs| NewerPrefs::default())]
struct NewerPrefs {
    size: u16,
    zoom: u16,
}

fn file(folder: &Folder, name: &str) -> PathBuf {
    folder.0.join(name)
}

fn disk_in(folder: &Folder) -> Disk {
    Disk::new(file(folder, "prefs.toml"))
}

fn names(folder: &Folder) -> Vec<String> {
    let entries = fs::read_dir(&folder.0).expect("the folder is read");
    let mut names: Vec<_> = entries
        .map(|entry| entry.expect("an entry is read").file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn load<T: Stored>(disk: &Disk) -> Loaded<T> {
    disk.load(|value| Tree::of(value).unwrap())
}

fn write<T: Stored>(disk: &Disk, value: &T) {
    disk.write(Tree::of(value).unwrap(), &[]).expect("the file is written");
}

fn loaded<T>(value: T) -> Loaded<T> {
    Loaded { value: Some(value), foreign: false, marks: Vec::new(), set_aside: None }
}

#[test]
fn a_value_comes_back_and_no_other_file_is_left() {
    let folder = Folder::new();
    assert_eq!(load::<Prefs>(&disk_in(&folder)).value, None);
    write(&disk_in(&folder), &Prefs { size: 14 });
    assert_eq!(load(&disk_in(&folder)), loaded(Prefs { size: 14 }));
    assert_eq!(names(&folder), ["prefs.toml"]);
}

#[test]
fn the_folder_is_made_at_the_first_write() {
    let folder = Folder::new();
    let disk = Disk::new(file(&folder, "data").join("prefs.toml"));
    write(&disk, &Prefs { size: 14 });
    assert_eq!(load(&disk), loaded(Prefs { size: 14 }));
}

#[test]
fn a_file_another_program_changed_is_told() {
    let folder = Folder::new();
    write(&disk_in(&folder), &Prefs { size: 14 });
    let ours = fs::read(file(&folder, "prefs.toml")).unwrap();
    // In place, so the digest DukUI wrote is still on the file.
    fs::write(file(&folder, "prefs.toml"), "size = 15\n").unwrap();
    assert_eq!(load(&disk_in(&folder)), Loaded { foreign: true, ..loaded(Prefs { size: 15 }) });
    // A file of its own has no digest, whatever it holds.
    fs::remove_file(file(&folder, "prefs.toml")).unwrap();
    fs::write(file(&folder, "prefs.toml"), ours).unwrap();
    assert_eq!(load(&disk_in(&folder)), Loaded { foreign: true, ..loaded(Prefs { size: 14 }) });
}

#[test]
fn a_file_that_would_not_change_is_not_written() {
    let folder = Folder::new();
    let disk = disk_in(&folder);
    write(&disk, &Prefs { size: 14 });
    fs::remove_file(file(&folder, "prefs.toml")).unwrap();
    write(&disk, &Prefs { size: 14 });
    assert!(names(&folder).is_empty());
    write(&disk, &Prefs { size: 15 });
    assert_eq!(names(&folder), ["prefs.toml"]);
}

#[test]
fn damaged_files_are_kept_aside_nine_at_most() {
    let folder = Folder::new();
    for number in 1..=11 {
        fs::write(file(&folder, "prefs.toml"), format!("size = [{number}")).unwrap();
        let name = match number {
            1 => "prefs.damaged.toml".to_owned(),
            2..=9 => format!("prefs.damaged-{number}.toml"),
            _ => "prefs.damaged-9.toml".to_owned(),
        };
        let expected = Loaded {
            value: None,
            foreign: false,
            marks: Vec::new(),
            set_aside: Some(name.clone()),
        };
        assert_eq!(load::<Prefs>(&disk_in(&folder)), expected);
        assert_eq!(fs::read_to_string(file(&folder, &name)).unwrap(), format!("size = [{number}"));
    }
    assert_eq!(names(&folder).len(), 9);
}

#[test]
fn a_file_the_system_does_not_let_the_app_read_is_left_alone() {
    let folder = Folder::new();
    // A folder opens and does not read, whoever asks.
    fs::create_dir(file(&folder, "prefs.toml")).unwrap();
    let disk = disk_in(&folder);
    assert_eq!(load::<Prefs>(&disk), Loaded::nothing());
    assert!(disk.is_left_alone());
    write(&disk, &Prefs { size: 3 });
    assert_eq!(names(&folder), ["prefs.toml"]);
}

#[test]
fn a_value_put_back_after_a_write_failed_is_written() {
    let folder = Folder::new();
    let disk = disk_in(&folder);
    write(&disk, &Prefs { size: 14 });
    // The write fails, and what it leaves is not what was written before.
    fs::remove_file(file(&folder, "prefs.toml")).unwrap();
    fs::create_dir(file(&folder, "prefs.toml")).unwrap();
    disk.write(Tree::of(&Prefs { size: 15 }).unwrap(), &[]).unwrap_err();
    fs::remove_dir(file(&folder, "prefs.toml")).unwrap();
    write(&disk, &Prefs { size: 14 });
    assert_eq!(load(&disk_in(&folder)), loaded(Prefs { size: 14 }));
}

#[test]
fn a_file_that_is_no_text_is_set_aside() {
    let folder = Folder::new();
    fs::write(file(&folder, "prefs.toml"), [0xff, 0xfe]).unwrap();
    let disk = disk_in(&folder);
    assert_eq!(load::<Prefs>(&disk).set_aside.as_deref(), Some("prefs.damaged.toml"));
    write(&disk, &Prefs { size: 3 });
    assert_eq!(names(&folder), ["prefs.damaged.toml", "prefs.toml"]);
}

#[test]
fn a_newer_file_is_never_written_over() {
    let folder = Folder::new();
    write(&disk_in(&folder), &NewerPrefs { size: 14, zoom: 2 });
    let before = fs::read(file(&folder, "prefs.toml")).unwrap();
    let disk = disk_in(&folder);
    assert_eq!(
        load::<Prefs>(&disk),
        Loaded { value: None, foreign: false, marks: Vec::new(), set_aside: None }
    );
    assert!(disk.is_left_alone());
    write(&disk, &Prefs { size: 1 });
    assert_eq!(fs::read(file(&folder, "prefs.toml")).unwrap(), before);
}

#[test]
fn a_file_that_cannot_be_taken_over_is_never_written_over() {
    let folder = Folder::new();
    // What the app that was recorded began with was of a newer version.
    let disk = disk_in(&folder);
    write(&disk_in(&folder), &NewerPrefs { size: 14, zoom: 2 });
    let text = disk.text().unwrap();
    assert_eq!(disk.load_text::<Prefs>(&text, |value| Tree::of(value).unwrap()).value, None);
    assert!(disk.is_left_alone());

    // A folder is there, as anything may be that is not read as a file.
    let taken = Disk::new(folder.0.clone());
    assert!(taken.take_over());
    assert!(taken.is_left_alone());

    let none = Disk::new(file(&folder, "none.toml"));
    assert!(!none.take_over());
    assert!(!none.is_left_alone());
}

#[test]
fn a_key_a_newer_app_added_lasts_through_every_write() {
    let folder = Folder::new();
    fs::write(file(&folder, "prefs.toml"), "size = 14\nzoom = 3\n").unwrap();
    let disk = disk_in(&folder);
    assert_eq!(load::<Prefs>(&disk).value, Some(Prefs { size: 14 }));
    for size in [15, 16] {
        write(&disk, &Prefs { size });
        let text = fs::read_to_string(file(&folder, "prefs.toml")).unwrap();
        assert_eq!(text, format!("size = {size}\nzoom = 3\n"));
    }
}
