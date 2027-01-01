// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The test program that is asked for its pictures is this one:
//! [`stand_ins`] has tests that leave some as an app's previews do.

use super::*;
use crate::testing::{Scratch, package_of};

/// What a preview that does not open leaves of what it keeps for a while.
const LEFT: &str = "app-watch-left-by-a-golden-preview";

/// Previews that draw nothing and leave what one that differs leaves.
mod stand_ins {
    use std::env;

    use super::*;

    /// Leaves the picture `name` as one that is drawn in `shade`.
    fn leaves(name: &str, shade: u8) {
        if env::var_os(PICTURES).is_none_or(|value| value != KEEP) {
            return;
        }
        let kept = PathBuf::from(env::var_os(FOLDER).unwrap());
        let folder = Kind::Pictures.folder(&kept, &env::var("CARGO_PKG_NAME").unwrap());
        shaded(shade).write(&Kept::of(&folder, name).now).unwrap();
    }

    mod editor {
        #[test]
        fn dukui_preview() {
            super::leaves("editor", 9);
        }
    }

    mod tally {
        #[test]
        fn dukui_preview() {
            super::leaves("tally", 8);
        }
    }

    mod breaks {
        #[test]
        fn dukui_preview() {
            super::leaves("breaks", 9);
            if std::env::var_os(super::PICTURES).is_some() {
                std::fs::write(std::env::temp_dir().join(super::super::LEFT), "").unwrap();
                panic!("it does not open");
            }
        }
    }
}

fn shaded(shade: u8) -> Picture {
    Picture { width: 2, height: 2, data: [shade, shade, shade, 255].repeat(4) }
}

/// Leaves the picture `name` of `kind` as a test of `package` does.
fn leave(folder: &Scratch, kind: Kind, package: &str, name: &str, shade: u8) {
    let place = kind.folder(&folder.at("target/dukovo"), package);
    shaded(shade).write(&Kept::of(&place, name).now).unwrap();
}

/// Leaves the picture `name` as a test does that keeps its checksum in `file`.
fn leave_for_sums(folder: &Scratch, file: &str, name: &str, shade: u8) {
    leave(folder, Kind::Golden, "notes", name, shade);
    let place = Kind::Golden.folder(&folder.at("target/dukovo"), "notes");
    Kept::of(&place, name).keep_checksum_in(file).unwrap();
}

fn listed(test: &str) -> Listed {
    let test = format!("{test}{}", dukui_host::report::TEST);
    Listed {
        test,
        name: String::new(),
        file: "src/main.rs".into(),
        line: 1,
        golden: true,
        page: false,
    }
}

fn names_of(differing: &[Difference]) -> Vec<(&str, String)> {
    differing.iter().map(|one| (one.name.as_str(), one.change.to_string())).collect()
}

#[test]
fn what_the_tests_left_is_compared_with_the_pictures_of_the_project() {
    let folder = Scratch::new("pictures");
    let pictures = Pictures::of(&package_of(&folder));
    assert_eq!(pictures.differing().unwrap(), []);
    for name in ["editor", "same", "views/list"] {
        shaded(1).write(&folder.at(&format!("tests/pictures/{name}.png"))).unwrap();
    }
    folder.write("tests/golden/hurt.png", "no picture");
    leave(&folder, Kind::Pictures, "notes", "editor", 2);
    leave(&folder, Kind::Pictures, "notes", "editor-light", 2);
    leave(&folder, Kind::Pictures, "notes", "same", 1);
    leave(&folder, Kind::Pictures, "notes", "views/list", 2);
    leave(&folder, Kind::Golden, "notes", "hurt", 2);
    leave(&folder, Kind::Pictures, "mail", "inbox", 2);

    let differing = pictures.differing().unwrap();
    let said = names_of(&differing);
    assert_eq!(said[0], ("editor", "1 place, 100 percent".to_owned()));
    assert_eq!(said[1], ("editor-light", "a new picture".to_owned()));
    assert_eq!(said[2].0, "hurt");
    assert!(said[2].1.starts_with("the one before does not read: "), "{said:?}");
    assert_eq!(said[3].0, "views/list");
    assert_eq!(said.len(), 4, "{said:?}");
    assert_eq!(differing[0].before, folder.at("tests/pictures/editor.png"));
    assert!(differing[0].differs.is_some() && differing[1].differs.is_none());
    assert_eq!(pictures.count().unwrap(), 4);

    pictures.forget().unwrap();
    assert_eq!(pictures.differing().unwrap(), []);
    assert!(folder.at("target/dukovo/pictures/mail/inbox.png").is_file(), "another's stay");
}

#[test]
fn a_picture_of_which_a_checksum_is_kept_is_compared_and_taken_by_that() {
    let folder = Scratch::new("pictures-sums");
    let pictures = Pictures::of(&package_of(&folder));
    let sums = folder.at("tests/golden/home.sums");
    sums::write(&sums, "home-light", &shaded(1)).unwrap();
    sums::write(&sums, "home-same", &shaded(1)).unwrap();
    leave_for_sums(&folder, "home", "home-light", 2);
    leave_for_sums(&folder, "home", "home-same", 1);
    leave_for_sums(&folder, "views/list", "views/list-light", 2);

    let differing = pictures.differing().unwrap();
    let other = "some of its 2 by 2 pixels are others".to_owned();
    let new = "a new picture".to_owned();
    assert_eq!(names_of(&differing), [("home-light", other), ("views/list-light", new)]);
    assert_eq!(differing[0].before, sums);
    assert!(differing.iter().all(|one| one.is_checksum && one.differs.is_none()));
    assert_eq!(pictures.count().unwrap(), 2, "one for each line");

    for one in &differing {
        one.take().unwrap();
    }
    assert_eq!(pictures.differing().unwrap(), []);
    assert_eq!(pictures.count().unwrap(), 3);
    assert_eq!(sums::compared(&sums, "home-light", &shaded(2)), None);
    assert_eq!(sums::compared(&sums, "home-same", &shaded(1)), None, "the others stay");
    let list = folder.at("tests/golden/views/list.sums");
    assert_eq!(sums::compared(&list, "views/list-light", &shaded(2)), None);
    assert!(!folder.at("tests/golden/home-light.png").exists());
}

#[test]
fn a_picture_is_taken_or_left_and_is_gone_from_the_list() {
    let folder = Scratch::new("pictures-taken");
    let pictures = Pictures::of(&package_of(&folder));
    shaded(1).write(&folder.at("tests/pictures/editor.png")).unwrap();
    leave(&folder, Kind::Pictures, "notes", "editor", 2);
    leave(&folder, Kind::Golden, "notes", "views/tally", 3);
    let differing = pictures.differing().unwrap();
    let [editor, tally] = &differing[..] else { panic!("{differing:?}") };
    editor.leave().unwrap();
    assert_eq!(Picture::read(&editor.before).unwrap(), shaded(1));
    assert_eq!(names_of(&pictures.differing().unwrap()).len(), 1);
    tally.take().unwrap();
    assert_eq!(Picture::read(&folder.at("tests/golden/views/tally.png")).unwrap(), shaded(3));
    assert_eq!(pictures.differing().unwrap(), []);
    assert!(tally.take().is_err(), "it is no longer there to take");
    assert_eq!(Picture::read(&tally.before).unwrap(), shaded(3));
}

#[test]
fn a_picture_that_cannot_be_written_leaves_the_project_as_it_was() {
    let folder = Scratch::new("pictures-refused");
    let pictures = Pictures::of(&package_of(&folder));
    leave(&folder, Kind::Pictures, "notes", "editor", 2);
    // A folder has the picture's name, so nothing can take its place.
    folder.write("tests/pictures/editor.png/a", "");
    let differing = pictures.differing().unwrap();
    assert!(differing[0].take().is_err());
    let here = fs::read_dir(folder.at("tests/pictures")).unwrap();
    let names: Vec<_> = here.map(|one| one.unwrap().file_name()).collect();
    assert_eq!(names, ["editor.png"]);
    assert!(differing[0].now.is_file(), "it can be taken later");
}

#[test]
fn a_picture_is_of_the_preview_and_the_variant_that_its_name_says() {
    let previews = [listed("notes"), listed("notes::light"), listed("editor::long_titles")];
    let of = |name: &str| {
        let difference = Difference {
            name: name.to_owned(),
            before: PathBuf::new(),
            is_checksum: false,
            now: PathBuf::new(),
            differs: None,
            change: Change::New,
        };
        let found = difference.preview(&previews);
        found.map(|(preview, variant)| (preview.test.clone(), variant.to_owned()))
    };
    let found = |preview: &str, variant: &str| Some((listed(preview).test, variant.to_owned()));
    assert_eq!(of("editor-long_titles"), found("editor::long_titles", ""));
    assert_eq!(of("editor-long_titles-compact"), found("editor::long_titles", "compact"));
    assert_eq!(of("notes-light"), found("notes::light", ""));
    assert_eq!(of("notes-light-100-ltr"), found("notes", "light-100-ltr"));
    assert_eq!(of("notes-light-dark-200-rtl"), found("notes::light", "dark-200-rtl"));
    assert_eq!(of("notesapp"), None);
}

#[test]
fn a_program_is_asked_for_the_pictures_of_its_golden_previews_alone() {
    let folder = Scratch::new("pictures-looked");
    let pictures = Pictures::of(&package_of(&folder));
    let program = Program {
        path: std::env::current_exe().unwrap(),
        project: folder.path().to_owned(),
        resources: None,
    };
    let here = |name: &str| listed(&format!("pictures::tests::stand_ins::{name}"));
    let plain = Listed { golden: false, ..here("breaks") };
    let stop = Stop::default();
    leave(&folder, Kind::Pictures, "notes", "gone", 1);
    leave(&folder, Kind::Golden, "notes", "tally", 1);
    let look = |previews: &[&[Listed]]| {
        let programs: Vec<(Program, Vec<Listed>)> =
            previews.iter().map(|some| (program.clone(), some.to_vec())).collect();
        pictures.look(&programs, &stop).unwrap()
    };
    let looked = look(&[&[here("editor"), plain.clone()], &[plain], &[here("tally")]]).unwrap();
    let new = || "a new picture".to_owned();
    assert_eq!(names_of(&looked.differing), [("editor", new()), ("tally", new())]);
    assert!(looked.whole);
    assert_eq!(pictures.differing().unwrap().len(), 3, "what a test left is not the previews'");

    let looked = look(&[&[here("breaks")], &[here("editor")]]).unwrap();
    assert!(!looked.whole, "a preview that does not open was not compared");
    assert_eq!(names_of(&looked.differing), [("breaks", new()), ("editor", new())]);
    assert!(!std::env::temp_dir().join(LEFT).exists(), "it went with the folder it was given");
    stop.stop();
    assert_eq!(look(&[&[here("editor")]]), None);
}
