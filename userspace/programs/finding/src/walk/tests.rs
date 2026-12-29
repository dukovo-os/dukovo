// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::ops::ControlFlow;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::{FAR, Found, Inside, Look, Step, leads_to_folder, target, walk};
use crate::ask::{Answer, Find};
use crate::order::Why;
use crate::question::Question;
use crate::text;

fn look<'a>(folder: &'a str, question: &'a Question) -> Look<'a> {
    Look { folder, without: &[], hidden: false, question, now: 0 }
}

/// A folder that is gone with the test.
struct Scratch(PathBuf);

impl Scratch {
    /// With these files, each with its text.
    fn new(name: &str, files: &[(&str, &str)]) -> Scratch {
        let path = std::env::temp_dir().join(format!("finding-walk-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        let scratch = Scratch(path);
        for (file, text) in files {
            let path = scratch.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        scratch
    }

    /// What `typed` finds in `folder` of it, in the order it is found.
    fn find(&self, folder: &str, typed: &str, inside: bool) -> Vec<(String, Why)> {
        let top = self.0.join(folder);
        let top = top.to_str().unwrap().trim_end_matches('/');
        let mut rows = Vec::new();
        let mut plain = Plain;
        let question = Question::read(typed);
        let near = walk(
            &look(top, &question),
            if inside { Some(&mut plain) } else { None },
            &mut |step: Step| {
                rows.extend(step.rows);
                ControlFlow::Continue(())
            },
        );
        rows.extend(near.unwrap());
        let name = |path: &str| path[top.len() + 1..].to_owned();
        rows.iter().map(|row| (name(&row.path), row.why)).collect()
    }

    fn names(&self, folder: &str, typed: &str) -> Vec<String> {
        let mut names: Vec<String> =
            self.find(folder, typed, false).into_iter().map(|(name, _)| name).collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Plain;

impl Inside for Plain {
    fn text(&mut self, path: &Path, _: &str) -> Option<String> {
        let file = fs::File::open(path).ok()?;
        text::plain(&file, 1 << 20).ok()?.map(|(text, _)| text)
    }
}

#[test]
fn files_are_found_by_name_in_all_folders_the_nearest_first() {
    let scratch = Scratch::new(
        "names",
        &[
            ("a/b/Tax.ods", "x"),
            ("a/tax-old/notes.txt", "x"),
            ("a/other.txt", "tax"),
            ("b/tax", "x"),
        ],
    );
    let found = scratch.find("a", "tax", false);
    let expected = [("tax-old".to_owned(), Why::Begins), ("b/Tax.ods".to_owned(), Why::Same)];
    assert_eq!(found, expected);
    assert_eq!(scratch.names("", "tax kind:document"), ["a/b/Tax.ods"]);
    assert_eq!(scratch.names("", "tax -old"), ["a/b/Tax.ods", "b/tax"]);
}

#[test]
fn words_may_be_in_the_name_and_the_rest_inside() {
    let scratch = Scratch::new(
        "inside",
        &[
            ("report.txt", "the taxes of May"),
            ("may.png", "tax"),
            ("tax.txt", "June"),
            ("may.txt", "draft tax"),
        ],
    );
    assert_eq!(scratch.find("", "tax may", false), []);
    let mut found = scratch.find("", "tax may", true);
    found.sort();
    let inside = |name: &str| (name.to_owned(), Why::Inside);
    assert_eq!(found, [inside("may.txt"), inside("report.txt")]);
    assert_eq!(scratch.find("", "tax may -draft", true), [inside("report.txt")]);
}

#[test]
fn what_is_hidden_is_found_only_when_it_is_meant() {
    let scratch =
        Scratch::new("hidden", &[(".config/notes", "x"), (".notes", "x"), ("notes", "x")]);
    assert_eq!(scratch.names("", "notes"), ["notes"]);
    assert_eq!(scratch.names("", ".notes"), [".notes"]);
    assert_eq!(scratch.names("", ".config"), [".config"]);
    assert_eq!(scratch.names(".config", "notes"), ["notes"]);
    let (top, question) = (scratch.0.to_str().unwrap(), Question::read("notes"));
    let count = |hidden: bool, without: &[String]| {
        let mut count = 0;
        let near = walk(&Look { hidden, without, ..look(top, &question) }, None, &mut |step| {
            count += step.rows.len();
            ControlFlow::Continue(())
        });
        near.unwrap();
        count
    };
    assert_eq!([count(false, &[]), count(true, &[])], [1, 3]);
    assert_eq!(count(true, &[format!("{top}/.config")]), 2);
}

#[test]
fn a_link_is_found_and_not_followed() {
    let scratch = Scratch::new("links", &[("a/tax", "x")]);
    symlink(scratch.0.join("a"), scratch.0.join("tax folder")).unwrap();
    symlink("nowhere", scratch.0.join("tax gone")).unwrap();
    assert_eq!(scratch.names("", "tax"), ["a/tax", "tax folder", "tax gone"]);
    assert_eq!(scratch.names("", "tax kind:folder"), ["tax folder"]);
}

#[test]
fn a_link_to_another_computer_is_known_by_its_words() {
    let scratch = Scratch::new("far", &[("a", "x")]);
    let of = |to: &str| {
        let link = scratch.0.join("link");
        let _ = fs::remove_file(&link);
        symlink(to, &link).unwrap();
        let target = target(&link).unwrap();
        (FAR.iter().any(|far| target.starts_with(far)), leads_to_folder(&link))
    };
    let up = "../".repeat(scratch.0.components().count());
    assert_eq!(of("/network/desk/plans"), (true, false));
    assert_eq!(of(&format!("{up}./phones/a")), (true, false));
    assert_eq!(of("/networks"), (false, false));
    assert_eq!(of("."), (false, true));
}

#[test]
fn a_name_that_nearly_fits_is_offered_when_nothing_does() {
    let scratch = Scratch::new("near", &[("a/invoice.pdf", "x"), ("b/list", "x")]);
    assert_eq!(scratch.find("", "invioce", false), [("a/invoice.pdf".to_owned(), Why::Near)]);
    let scratch = Scratch::new("not-near", &[("a/invoice.pdf", "x"), ("b/c/invioce", "x")]);
    assert_eq!(scratch.find("", "invioce", false), [("b/c/invioce".to_owned(), Why::Same)]);
}

#[test]
fn a_walk_ends_when_it_is_told_to() {
    let scratch = Scratch::new("ends", &[("a/tax", "x"), ("b/tax", "x"), ("c/tax", "x")]);
    let mut steps = 0;
    let top = scratch.0.to_str().unwrap();
    let near = walk(&look(top, &Question::read("tax")), None, &mut |step| {
        steps += 1;
        if step.rows.is_empty() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
    });
    assert_eq!((near.unwrap().len(), steps), (0, 2));
    let nothing = |_: Step| ControlFlow::Continue(());
    assert!(walk(&look("/no/such", &Question::read("a")), None, &mut { nothing }).is_err());
}

#[test]
fn a_folder_that_cannot_be_read_is_counted() {
    let scratch = Scratch::new("unlisted", &[("a/tax", "x"), ("b/tax", "x")]);
    let top = scratch.0.to_str().unwrap().to_owned();
    let find = Find { question: Question::read("tax"), most: 10, ..Find::default() };
    let mut found = Found::default();
    let gone = format!("{top}/gone");
    let walk = |found: &mut Found, folder: &str, say: &mut dyn FnMut(Answer) -> ControlFlow<()>| {
        let look = look(folder, &find.question);
        assert!(found.walk(&look, &find, &mut Plain, say).is_continue());
    };
    walk(&mut found, &gone, &mut |_| ControlFlow::Continue(()));
    assert_eq!((found.done.unlisted, &found.done.first_unlisted), (1, &Some(gone.clone())));
    // Those in the folder are listed one after the other: the second is
    // gone once the first was told of.
    walk(&mut found, &top, &mut |answer| {
        if let Answer::Found(rows) = answer {
            for row in rows {
                let other = if row.path.ends_with("a/tax") { "b" } else { "a" };
                let _ = fs::remove_dir_all(scratch.0.join(other));
            }
        }
        ControlFlow::Continue(())
    });
    assert_eq!((found.done.unlisted, found.done.first_unlisted), (2, Some(gone)));
    assert_eq!(found.done.found, 1);
}
