// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::Write;
use std::os::unix::fs::symlink;

use super::*;
use crate::change;

const NAME: &str = "windowd.json";

/// No file.
const NONE: [&Path; 0] = [];

/// A folder of a test's own, gone with the test, with the system's folder
/// and a home folder in it.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let path = std::env::temp_dir().join(format!("watched-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        for folder in ["system", "home"] {
            fs::create_dir_all(path.join(folder)).unwrap();
        }
        Place(path)
    }

    fn system(&self) -> PathBuf {
        self.0.join("system").join(NAME)
    }

    fn own(&self) -> PathBuf {
        self.0.join("home/.config").join(NAME)
    }

    fn watched(&self) -> Watched {
        Watched::new([&*self.system(), &*self.own()], [&*self.0.join("system/localtime")])
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What `watched` finds changed after a time that is quiet, from
/// `now_ns` on.
fn quietly(watched: &mut Watched, now_ns: u64) -> Vec<PathBuf> {
    assert_eq!(watched.changed(now_ns), NONE, "a change is not told at once");
    watched.changed(now_ns + QUIET_NS)
}

#[test]
fn a_file_that_is_written_or_replaced_is_told_once_the_writing_is_over() {
    let place = Place::new("written");
    let mut watched = place.watched();
    assert_eq!(quietly(&mut watched, 0), NONE);
    assert_eq!(watched.due(), None);
    // As a shell writes it, in place.
    let mut file = fs::File::create(place.system()).unwrap();
    assert_eq!(watched.changed(1000), NONE);
    assert_eq!(watched.due(), Some(1000 + QUIET_NS));
    file.write_all(b"{}").unwrap();
    assert_eq!(watched.changed(2000), NONE);
    assert_eq!(watched.changed(1000 + QUIET_NS), NONE, "it was written since");
    assert_eq!(watched.changed(2000 + QUIET_NS), [place.system()]);
    assert_eq!((watched.due(), quietly(&mut watched, 1 << 40)), (None, vec![]));
    fs::write(place.system(), "{ }").unwrap();
    assert_eq!(quietly(&mut watched, 1 << 41), [place.system()]);
    // As the settings are changed, by a rename.
    change(&place.system(), |_| Ok(Some("{\"a\": 1}".into()))).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 42), [place.system()]);
    fs::write(place.system(), "{}").unwrap();
    assert_eq!(quietly(&mut watched, 1 << 43), [place.system()], "the new file is watched too");
    fs::remove_file(place.system()).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 44), [place.system()]);
}

#[test]
fn a_file_that_is_never_quiet_is_looked_at_after_half_a_second() {
    let place = Place::new("busy");
    let mut watched = place.watched();
    let step = QUIET_NS / 2;
    let rounds = WAIT_MOST_NS / step;
    for round in 0..rounds {
        fs::write(place.system(), round.to_string()).unwrap();
        assert_eq!(watched.changed(round * step), NONE, "round {round}");
    }
    fs::write(place.system(), "last").unwrap();
    assert_eq!(watched.changed(rounds * step), [place.system()]);
}

#[test]
fn a_file_written_as_it_was_is_no_change_and_nor_is_another_file() {
    let place = Place::new("same");
    fs::write(place.system(), "{}").unwrap();
    let mut watched = place.watched();
    fs::write(place.system(), "{}").unwrap();
    assert_eq!(quietly(&mut watched, 0), NONE);
    fs::write(place.0.join("system/hostname"), "desk").unwrap();
    assert_eq!(watched.changed(1 << 40), NONE);
    assert_eq!(watched.due(), None, "another file's change wakes nobody again");
}

#[test]
fn a_folder_that_is_not_there_yet_is_heard_of_when_it_is_made() {
    let place = Place::new("later");
    let home = place.0.join("home");
    fs::remove_dir(&home).unwrap();
    let mut watched = place.watched();
    fs::create_dir(&home).unwrap();
    assert_eq!(quietly(&mut watched, 0), NONE);
    fs::create_dir(home.join(".config")).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 40), NONE);
    fs::write(place.own(), "{}").unwrap();
    assert_eq!(quietly(&mut watched, 1 << 41), [place.own()]);
    // All of it at once, and gone at once.
    fs::remove_dir_all(&home).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 42), [place.own()]);
    change(&place.own(), |_| Ok(Some("{}".into()))).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 43), [place.own()]);
}

#[test]
fn a_folder_and_a_file_that_are_links_are_watched_at_both_ends() {
    let place = Place::new("links");
    let home = place.0.join("home");
    for folder in ["dots", "others", "files"] {
        fs::create_dir(home.join(folder)).unwrap();
    }
    fs::write(home.join("files/mine"), "{}").unwrap();
    symlink("../files/mine", home.join("dots").join(NAME)).unwrap();
    symlink("dots", home.join(".config")).unwrap();
    let mut watched = place.watched();
    // The file at the end, written and replaced.
    fs::write(home.join("files/mine"), "{ }").unwrap();
    assert_eq!(quietly(&mut watched, 0), [place.own()]);
    change(&place.own(), |_| Ok(Some("{\"a\": 1}".into()))).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 40), [place.own()]);
    // The link to it, and the link to the folder.
    fs::remove_file(home.join("dots").join(NAME)).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 41), [place.own()]);
    fs::write(home.join("others").join(NAME), "{}").unwrap();
    symlink("others", home.join("next")).unwrap();
    fs::rename(home.join("next"), home.join(".config")).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 42), [place.own()]);
}

#[test]
fn a_link_is_told_when_it_leads_elsewhere_and_not_when_the_file_there_changes() {
    let place = Place::new("zone");
    let link = place.0.join("system/localtime");
    fs::write(place.0.join("Paris"), "one").unwrap();
    symlink("../Paris", &link).unwrap();
    let mut watched = place.watched();
    fs::write(place.0.join("Paris"), "two").unwrap();
    assert_eq!(quietly(&mut watched, 0), NONE);
    let next = place.0.join("system/localtime.new");
    symlink("../Tokyo", &next).unwrap();
    fs::rename(&next, &link).unwrap();
    assert_eq!(quietly(&mut watched, 1 << 40), [link]);
}

#[test]
fn what_the_program_wrote_itself_is_not_told_but_what_another_did_before_is() {
    let place = Place::new("own");
    fs::write(place.system(), "{}").unwrap();
    let mut watched = place.watched();
    let made = change(&place.system(), |_| Ok(Some("{\"a\": 1}".into()))).unwrap().unwrap();
    watched.wrote(&place.system(), &made);
    assert_eq!(quietly(&mut watched, 0), NONE);
    fs::write(place.system(), "{\"b\": 1}").unwrap();
    let with_both = "{\"b\": 1, \"a\": 2}";
    let made = change(&place.system(), |_| Ok(Some(with_both.into()))).unwrap().unwrap();
    watched.wrote(&place.system(), &made);
    assert_eq!(quietly(&mut watched, 1 << 40), [place.system()]);
}

#[test]
fn a_look_that_is_asked_for_is_at_once_and_leaves_nothing_to_tell() {
    let place = Place::new("asked");
    let mut watched = place.watched();
    fs::write(place.system(), "{}").unwrap();
    assert_eq!(watched.look(), [place.system()]);
    assert_eq!(quietly(&mut watched, 0), NONE);
    assert_eq!(watched.trouble(), None);
}

#[test]
fn files_without_a_watch_are_looked_at_every_few_seconds_until_there_is_one() {
    let place = Place::new("refused");
    let mut watched = place.watched();
    // As where the kernel gives the person no more of them.
    watched.heard = None;
    assert_eq!(watched.due(), Some(0), "it has to be told the time");
    fs::write(place.system(), "{}").unwrap();
    assert_eq!(watched.changed(5), NONE);
    assert_eq!(watched.due(), Some(5 + UNWATCHED_NS));
    assert_eq!(watched.changed(6), NONE);
    assert_eq!(watched.changed(5 + UNWATCHED_NS), [place.system()]);
    assert!(watched.waited_on().is_some(), "and the look asks for one again");
    assert_eq!(watched.due(), None);
}

#[test]
fn a_folder_is_told_when_a_file_in_it_is_made_written_or_removed() {
    let place = Place::new("folder");
    let folder = place.0.join("home/.local/share/launchers");
    let mut watched = Watched::new(NONE, NONE);
    watched.watch_folder(&folder);
    let own = std::slice::from_ref(&folder);
    // The folder is made with its first file.
    crate::replace(&folder.join("notes.json"), b"{}").unwrap();
    assert_eq!(quietly(&mut watched, 0), own);
    assert_eq!(quietly(&mut watched, 1), NONE);
    crate::replace(&folder.join("other.json"), b"{}").unwrap();
    assert_eq!(quietly(&mut watched, 2), own);
    // An editor that writes the file where it is.
    fs::write(folder.join("notes.json"), b"{ }").unwrap();
    assert_eq!(quietly(&mut watched, 3), own);
    fs::remove_file(folder.join("other.json")).unwrap();
    assert_eq!(quietly(&mut watched, 4), own);
    // A file on its way to another's place is none.
    fs::write(folder.join(".notes.json.1"), b"{").unwrap();
    assert_eq!(quietly(&mut watched, 5), NONE);
}
