// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One stored file on the disk.

use std::fs;
use std::path::PathBuf;

use crate::file::tests::Folder;
use crate::stored::disk::{Disk, Loaded, News, merged};
use crate::stored::encode::Tree;
use crate::stored::{Found, read, write_on};
use crate::time::Date;
use crate::{FileErrorKind, Stored};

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

fn day(number: u8) -> Date {
    Date::new(2026, 12, number).expect("a day")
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
    disk.write(Tree::of(value).unwrap(), &[], day(1)).expect("the file is written");
}

fn loaded<T>(value: T) -> Loaded<T> {
    Loaded { value: Some(value), ..Loaded::nothing() }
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
        let expected = Loaded { set_aside: Some(name.clone()), ..Loaded::nothing() };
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
    assert!(disk.why_left_alone().is_some());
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
    disk.write(Tree::of(&Prefs { size: 15 }).unwrap(), &[], day(1)).unwrap_err();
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
    assert_eq!(load::<Prefs>(&disk), Loaded::nothing());
    assert!(disk.why_left_alone().is_some());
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
    assert!(disk.why_left_alone().is_some());

    // A folder is there, as anything may be that is not read as a file.
    let taken = Disk::new(folder.0.clone());
    assert!(taken.take_over());
    assert!(taken.why_left_alone().is_some());

    let none = Disk::new(file(&folder, "none.toml"));
    assert!(!none.take_over());
    assert_eq!(none.why_left_alone(), None);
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

/// Best scores, which are never above 1,000 and are kept as a game's are.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "results", at_most = 200, yesterday, check = Results::is_sound)]
struct Results {
    best: Vec<u32>,
}

impl Results {
    fn of(best: &[u32]) -> Results {
        Results { best: best.to_vec() }
    }

    fn is_sound(&self) -> bool {
        self.best.iter().all(|points| *points <= 1_000)
    }
}

fn found(best: &[u32]) -> Found<Results> {
    Found { value: Some(Results::of(best)), set_aside: None, yesterday: false }
}

fn keep(folder: &Folder, today: u8, best: &[u32]) {
    write_on(day(today), &folder.0, &Results::of(best)).expect("the results are written");
}

#[test]
fn a_value_is_kept_without_an_app_in_a_folder_that_is_made() {
    let folder = Folder::new();
    let inner = folder.0.join("comet");
    assert_eq!(
        read::<Results>(&inner),
        Ok(Found { value: None, set_aside: None, yesterday: false })
    );
    write_on(day(1), &inner, &Results::of(&[30])).unwrap();
    assert_eq!(read(&inner), Ok(found(&[30])));
}

#[test]
fn a_file_or_a_value_over_its_type_s_limit_is_refused() {
    let folder = Folder::new();
    keep(&folder, 1, &[7]);
    let long = Results::of(&[1_000; 60]);
    let refused = write_on(day(1), &folder.0, &long).unwrap_err();
    assert_eq!(refused.kind(), FileErrorKind::TooLarge);
    assert_eq!(read(&folder.0), Ok(found(&[7])), "the old file is whole");

    fs::write(file(&folder, "results.toml"), format!("best = [{}]", " ".repeat(200))).unwrap();
    let read = read::<Results>(&folder.0).unwrap();
    assert_eq!(read.set_aside.as_deref(), Some("results.damaged.toml"));
}

#[test]
fn a_value_that_the_app_never_writes_is_damage() {
    let folder = Folder::new();
    fs::write(file(&folder, "results.toml"), "best = [9000]").unwrap();
    let read = read::<Results>(&folder.0).unwrap();
    assert_eq!((read.value, read.set_aside.is_some()), (None, true));
    write_on(day(1), &folder.0, &Results::of(&[9_000])).unwrap_err();
}

#[test]
fn the_copy_of_the_day_before_is_from_before_the_day_s_first_change() {
    let folder = Folder::new();
    let copy = |folder: &Folder| fs::read_to_string(file(folder, "results.yesterday.toml")).ok();
    keep(&folder, 1, &[10]);
    keep(&folder, 1, &[20]);
    assert_eq!(copy(&folder), None, "there was no day before");
    let before = fs::read_to_string(file(&folder, "results.toml")).ok();
    // Writing the same again is no change.
    keep(&folder, 2, &[20]);
    assert_eq!(copy(&folder), None);
    for best in [30, 40] {
        keep(&folder, 2, &[best]);
        assert_eq!(copy(&folder), before);
    }
    assert_eq!(names(&folder), ["results.toml", "results.yesterday.toml"]);
}

#[test]
fn a_file_that_is_damaged_or_gone_comes_back_from_the_copy_and_is_told_once() {
    let folder = Folder::new();
    keep(&folder, 1, &[10]);
    keep(&folder, 2, &[20]);
    fs::write(file(&folder, "results.toml"), "best = [").unwrap();
    let set_aside = Some("results.damaged.toml".to_owned());
    let back = Found { set_aside, yesterday: true, ..found(&[10]) };
    assert_eq!(read(&folder.0), Ok(back));
    assert_eq!(read(&folder.0), Ok(found(&[10])), "it is in its place again");

    fs::remove_file(file(&folder, "results.toml")).unwrap();
    assert_eq!(read(&folder.0), Ok(Found { yesterday: true, ..found(&[10]) }));

    for name in ["results.toml", "results.yesterday.toml"] {
        fs::write(file(&folder, name), "best = [").unwrap();
    }
    let nothing = read::<Results>(&folder.0).unwrap();
    assert_eq!((nothing.value, nothing.yesterday), (None, false));
}

#[test]
fn a_file_that_is_not_to_be_used_says_why_to_a_reader_and_a_writer() {
    let folder = Folder::new();
    fs::write(file(&folder, "results.toml"), "stored-version = 2\nbest = [5]\n").unwrap();
    assert_eq!(read::<Results>(&folder.0).unwrap_err().kind(), FileErrorKind::Newer);
    let refused = write_on(day(1), &folder.0, &Results::of(&[6])).unwrap_err();
    assert_eq!(refused.kind(), FileErrorKind::Newer);

    // Where the file belongs is something that does not read as one.
    fs::remove_file(file(&folder, "results.toml")).unwrap();
    fs::create_dir(file(&folder, "results.toml")).unwrap();
    assert!(read::<Results>(&folder.0).is_err());
    assert!(write_on(day(1), &folder.0, &Results::of(&[6])).is_err());
}

#[test]
fn a_look_tells_what_another_program_wrote_and_nothing_else() {
    let folder = Folder::new();
    let look = |disk: &Disk| disk.look(|value: &Prefs| Tree::of(value).unwrap());
    let table = |size: u16| Tree::of(&Prefs { size }).unwrap().into_table().unwrap();
    let disk = disk_in(&folder);
    assert_eq!(look(&disk), None, "there is no file");
    write(&disk, &Prefs { size: 14 });
    assert_eq!(look(&disk), None);

    // The same content under another time.
    let ours = fs::read(file(&folder, "prefs.toml")).unwrap();
    fs::remove_file(file(&folder, "prefs.toml")).unwrap();
    assert_eq!(look(&disk), None, "one that was removed is written again");
    fs::write(file(&folder, "prefs.toml"), &ours).unwrap();
    assert_eq!(look(&disk), None);

    write(&disk_in(&folder), &Prefs { size: 15 });
    let news = News { before: table(14), loaded: loaded(table(15)), by_person: false };
    assert_eq!(look(&disk), Some(news));
    assert_eq!(look(&disk), None, "it is told once");
    // What it said is what the next change is told by.
    write(&disk, &Prefs { size: 16 });
    assert_eq!(load(&disk_in(&folder)), loaded(Prefs { size: 16 }));
}

#[test]
fn two_changes_of_one_value_are_put_together_by_their_keys() {
    let table = |text: &str| text.parse::<toml::Table>().unwrap();
    let before = table("speed = 1\nsound = true\nlook = 1\ngone = 1");
    let ours = table("speed = 1\nsound = false\nlook = 2\ngone = 1");
    let theirs = table("speed = 3\nsound = true\nlook = 3");
    let both = table("speed = 3\nsound = false\nlook = 2");
    assert_eq!(merged(&before, ours, theirs), both);
}
