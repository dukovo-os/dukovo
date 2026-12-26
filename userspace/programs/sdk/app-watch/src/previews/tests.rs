// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program these tests ask is this one: [`stand_ins`] has tests that
//! answer as an app's previews do.

use std::time::Instant;

use dukui_host::shown::Shown;

use super::*;
use crate::testing::Scratch;

/// Previews that show nothing, and end as an app's might.
mod stand_ins {
    use std::time::Duration;

    use dukui_host::report::{MODE, Seen, Told};

    use super::*;

    /// Answers for the preview whose test is in `module`, at `line`. `show`
    /// is given the name of each variant as it is shown.
    fn preview(module: &str, line: u32, show: fn(&str)) {
        let Some(mode) = std::env::var_os(MODE) else { return };
        let (_, below) = module.split_once("::").unwrap();
        let test = format!("{below}{}", report::TEST);
        if mode == report::LIST {
            let name = below.rsplit("::").next().unwrap().to_owned();
            let listed =
                Listed { test, name, file: "src/main.rs".into(), line, golden: false, page: false };
            println!("{}", listed.line().unwrap());
            return;
        }
        let ask = Ask::read(mode.as_ref()).unwrap();
        for place in ask.previews.get(&test).into_iter().flatten() {
            let variant = ask.variants[*place].name.clone();
            let begins = Told::Begins { test: test.clone(), variant: variant.clone() };
            println!("{}", begins.line().unwrap());
            show(&variant);
            let picture = PathBuf::from(format!("{}-{variant}.png", report::stem(&test)));
            std::fs::write(ask.out.join(&picture), "a picture").unwrap();
            let (findings, opened) = (vec![], Duration::from_millis(1));
            let seen = Seen { variant, picture: Some(picture), findings, failed: None, opened };
            println!("{}", Told::Seen { test: test.clone(), seen }.line().unwrap());
        }
    }

    mod quick {
        #[test]
        fn dukui_preview() {
            super::preview(module_path!(), 30, |_| ());
        }
    }

    mod ends {
        #[test]
        fn dukui_preview() {
            super::preview(module_path!(), 20, |variant| {
                if variant == "light" {
                    eprintln!("no light");
                    std::process::exit(0);
                }
            });
        }
    }

    mod repeats {
        use super::*;

        #[test]
        fn dukui_preview() {
            preview(module_path!(), 40, |variant| {
                let seen = Seen {
                    variant: "dark".into(),
                    picture: None,
                    findings: Vec::new(),
                    failed: None,
                    opened: Duration::ZERO,
                };
                let test = format!("previews::tests::stand_ins::repeats{}", report::TEST);
                let line = Told::Seen { test, seen }.line().unwrap();
                if variant == "light" {
                    loop {
                        println!("{line}");
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            });
        }
    }

    mod leaves {
        #[test]
        fn dukui_preview() {
            super::preview(module_path!(), 50, |variant| {
                std::fs::write(std::env::temp_dir().join("left-by-a-preview"), "").unwrap();
                if variant == "light" {
                    std::process::abort();
                }
            });
        }
    }

    mod hangs {
        #[test]
        fn dukui_preview() {
            super::preview(module_path!(), 10, |variant| {
                if variant == "light" {
                    loop {
                        std::thread::park();
                    }
                }
            });
        }
    }
}

/// This program.
fn program(folder: &Scratch) -> Program {
    let path = std::env::current_exe().unwrap();
    Program { path, project: folder.path().to_owned(), resources: None }
}

fn question() -> Question {
    let variant = |name: &str| Variant { name: name.to_owned(), shown: Shown::default() };
    let variants = ["dark", "light", "small"].map(variant).to_vec();
    Question { variants, pictures: true, findings: true, in_turn: false }
}

/// The previews of this program with these names.
fn named(program: &Program, names: &[&str]) -> Vec<Listed> {
    let all = list(program, &Stop::default()).unwrap().unwrap();
    names.iter().map(|name| all.iter().find(|one| one.name == *name).unwrap().clone()).collect()
}

/// The variants in which the preview `answer` is of failed, with why.
fn failed(answer: &Answer) -> Vec<(&str, &str)> {
    let failed = answer.seen.iter().filter_map(|seen| {
        assert_eq!(seen.failed.is_some(), seen.picture.is_none());
        Some((seen.variant.as_str(), seen.failed.as_deref()?))
    });
    failed.collect()
}

#[test]
fn a_program_s_previews_are_listed_by_their_places_in_the_code() {
    let folder = Scratch::new("previews-list");
    let listed = list(&program(&folder), &Stop::default()).unwrap().unwrap();
    let names: Vec<&str> = listed.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["hangs", "ends", "quick", "repeats", "leaves"]);
    assert_eq!(listed[2].test, "previews::tests::stand_ins::quick::dukui_preview");
}

#[test]
fn each_variant_is_told_as_it_comes_and_the_pictures_go_with_the_answers() {
    let folder = Scratch::new("previews-ask");
    let program = program(&folder);
    let previews = named(&program, &["quick"]);
    let mut told = Vec::new();
    let seen = |preview: &Listed, seen: &Seen| {
        assert!(seen.picture.as_ref().unwrap().is_file());
        told.push((preview.name.clone(), seen.variant.clone()));
    };
    let answers = ask(&program, &previews, &question(), &Stop::default(), seen).unwrap().unwrap();
    assert_eq!(told, ["dark", "light", "small"].map(|name| ("quick".to_owned(), name.to_owned())));
    let [answer] = answers.answers.as_slice() else { panic!("{answers:?}") };
    assert_eq!((&answer.preview, answer.seen.len()), (&previews[0], 3));
    let picture = answer.seen[0].picture.clone().unwrap();
    assert!(picture.is_file());
    drop(answers);
    assert!(!picture.exists() && !picture.parent().unwrap().exists());
}

#[test]
fn a_preview_that_ends_the_program_or_hangs_costs_that_variant_alone() {
    let folder = Scratch::new("previews-ends");
    let program = program(&folder);
    let previews = named(&program, &["ends", "quick", "hangs"]);
    let silent = Duration::from_secs(3);
    let mut told = 0;
    let answers =
        ask_within(silent, &program, &previews, &question(), &Stop::default(), |_, _| told += 1);
    let answers = answers.unwrap().unwrap().answers;
    assert_eq!(told, 9);
    let ended = "it ended the program, which wrote last:\nno light";
    assert_eq!(failed(&answers[0]), [("light", ended)]);
    assert_eq!(failed(&answers[1]), []);
    assert_eq!(failed(&answers[2]), [("light", "it never came to an end, and was stopped")]);
    for answer in &answers {
        let variants: Vec<&str> = answer.seen.iter().map(|seen| seen.variant.as_str()).collect();
        assert_eq!(variants, ["dark", "light", "small"]);
    }
}

#[test]
fn a_preview_that_tells_the_same_for_ever_is_stopped_as_one_that_hangs() {
    let folder = Scratch::new("previews-repeats");
    let program = program(&folder);
    let previews = named(&program, &["repeats"]);
    let question = Question { pictures: false, ..question() };
    let mut told = 0;
    let silent = Duration::from_secs(2);
    let answers =
        ask_within(silent, &program, &previews, &question, &Stop::default(), |_, _| told += 1);
    let answers = answers.unwrap().unwrap().answers;
    let why = answers[0].seen.iter().map(|seen| seen.failed.as_deref()).collect::<Vec<_>>();
    assert_eq!(why, [None, Some("it never came to an end, and was stopped"), None]);
    assert_eq!(told, 3);
}

#[test]
fn what_a_preview_that_ended_badly_left_goes_with_the_answers() {
    let folder = Scratch::new("previews-leaves");
    let program = program(&folder);
    let previews = named(&program, &["leaves"]);
    let answers = ask(&program, &previews, &question(), &Stop::default(), |_, _| ());
    let answers = answers.unwrap().unwrap();
    assert_eq!(failed(&answers.answers[0]).len(), 1);
    let left =
        answers.answers[0].seen[0].picture.as_ref().unwrap().with_file_name("left-by-a-preview");
    assert!(left.exists());
    drop(answers);
    assert!(!left.exists());
}

#[test]
fn a_program_without_the_preview_says_so_in_its_answer() {
    let folder = Scratch::new("previews-gone");
    let program = program(&folder);
    let mut previews = named(&program, &["quick"]);
    previews[0].test = "gone::dukui_preview".to_owned();
    let answers = ask(&program, &previews, &question(), &Stop::default(), |_, _| ());
    let answers = answers.unwrap().unwrap().answers;
    let failed = failed(&answers[0]);
    assert_eq!(failed.len(), 3);
    assert!(failed[0].1.starts_with("the test program ended and did not show it"), "{failed:?}");
}

#[test]
fn a_stop_ends_the_previews_that_are_shown_and_lets_no_others_begin() {
    let folder = Scratch::new("previews-stop");
    let program = program(&folder);
    let previews = named(&program, &["hangs"]);
    let stop = Stop::default();
    let began = Instant::now();
    // It hangs in the variant after the first.
    let answers = ask(&program, &previews, &question(), &stop, |_, _| stop.stop()).unwrap();
    assert!(answers.is_none());
    assert!(began.elapsed() < SILENT_MOST);
    assert!(list(&program, &stop).unwrap().is_none());
}

#[test]
fn a_program_that_is_not_there_is_an_error() {
    let folder = Scratch::new("previews-none");
    let program = Program { path: folder.at("none"), ..program(&folder) };
    let error = list(&program, &Stop::default()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}
