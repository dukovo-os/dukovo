// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;

use super::{Branch, READ_MAX, read};
use crate::scratch::{Scratch, said};

const HASH: &str = "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d";

/// A home with the folder `sea`, whose `.git` is a folder.
fn sea() -> Scratch {
    let scratch = Scratch::new();
    scratch.folder("home/sea/.git");
    scratch
}

/// The branch that `folder` in `scratch` is at.
fn branch(scratch: &Scratch, folder: &str) -> Option<Branch> {
    read(&scratch.path(folder), &scratch.path("home"), false).map(|found| found.branch)
}

fn named(name: &str) -> Option<Branch> {
    Some(Branch::Named(name.to_owned()))
}

#[test]
fn a_head_names_a_branch_or_a_commit() {
    let of = Branch::of;
    assert_eq!(of("ref: refs/heads/main\n"), named("main"));
    assert_eq!(of("ref: refs/heads/main"), named("main"), "an end of line is not needed");
    assert_eq!(of("ref: refs/heads/dana/küste\r\n"), named("dana/küste"));
    assert_eq!(of(&format!("{HASH}\n")), Some(Branch::At(HASH.to_owned())));
    assert_eq!(of(&"A".repeat(64)), Some(Branch::At("a".repeat(64))));
    for wrong in [
        "",
        "\n",
        "main",
        "1a2b3c4",
        "ref: refs/heads/",
        "ref: refs/remotes/origin/main",
        // What a repository says that keeps its branches in tables.
        "ref: refs/heads/.invalid",
        "ref: refs/heads/a//b",
        "ref: refs/heads/a b",
        "ref: refs/heads/a\u{202e}niam",
        "ref: refs/heads/a\u{200b}b",
        "ref: refs/heads/a\u{1b}[31m",
    ] {
        assert_eq!(of(wrong), None, "{wrong:?}");
    }
}

#[test]
fn a_long_name_is_cut_in_the_middle_where_there_is_little_room() {
    let name = format!("release/{}-end", "x".repeat(238));
    assert_eq!(name.len(), 250);
    let branch = Branch::of(&format!("ref: refs/heads/{name}\n")).unwrap();
    assert_eq!(said(&branch.words()), name);
    let short = said(&branch.short());
    assert_eq!(short.chars().count(), 24);
    assert!(short.starts_with("release/xxxx…") && short.ends_with("x-end"), "{short}");
}

#[test]
fn a_commit_shows_by_its_first_letters_and_is_said_to_be_one() {
    let at = Branch::At(HASH.to_owned());
    assert_eq!(said(&at.short()), "at 1a2b3c4");
    assert_eq!(said(&at.spoken()), "at commit 1a2b3c4");
    assert_eq!(said(&Branch::Named("main".to_owned()).spoken()), "on branch main");
}

#[test]
fn a_folder_is_at_what_its_head_says_and_others_are_at_nothing() {
    let scratch = sea();
    assert_eq!(branch(&scratch, "home/sea"), None, "there is no HEAD");
    scratch.write("home/sea/.git/HEAD", "ref: refs/heads/main\n");
    scratch.folder("home/sea/july");
    assert_eq!(branch(&scratch, "home/sea"), named("main"));
    assert_eq!(branch(&scratch, "home/sea/july"), None, "only the folder that holds it");
    assert_eq!(branch(&scratch, "home/gone"), None);
}

#[test]
fn a_head_that_is_no_small_file_is_passed_over_and_keeps_nobody_waiting() {
    let scratch = sea();
    let head = scratch.path("home/sea/.git/HEAD");
    scratch.write("home/main", "ref: refs/heads/main\n");
    symlink("../../main", &head).unwrap();
    assert_eq!(branch(&scratch, "home/sea"), None, "a link");
    fs::remove_file(&head).unwrap();
    symlink("/dev/zero", &head).unwrap();
    assert_eq!(branch(&scratch, "home/sea"), None, "a link to what has no end");
    fs::remove_file(&head).unwrap();
    scratch.folder("home/sea/.git/HEAD");
    assert_eq!(branch(&scratch, "home/sea"), None, "a folder");
    fs::remove_dir(&head).unwrap();
    assert!(Command::new("mkfifo").arg(&head).status().unwrap().success());
    assert_eq!(branch(&scratch, "home/sea"), None, "a pipe that nobody writes to");
    fs::remove_file(&head).unwrap();
    let most = usize::try_from(READ_MAX).unwrap();
    let text = format!("{:most$}", "ref: refs/heads/main\n");
    scratch.write("home/sea/.git/HEAD", &text);
    assert_eq!(branch(&scratch, "home/sea"), named("main"), "as large as it may be");
    scratch.write("home/sea/.git/HEAD", &(text + "\n"));
    assert_eq!(branch(&scratch, "home/sea"), None, "larger");
    fs::write(&head, b"ref: refs/heads/\xff\n").unwrap();
    assert_eq!(branch(&scratch, "home/sea"), None, "no text");
}

#[test]
fn a_file_in_place_of_the_folder_leads_to_another_one_in_the_same_home_alone() {
    let scratch = sea();
    scratch.write("home/sea/.git/HEAD", "ref: refs/heads/main\n");
    scratch.folder("home/sea/.git/worktrees/two");
    scratch.write("home/sea/.git/worktrees/two/HEAD", "ref: refs/heads/two\n");
    scratch.folder("other");
    scratch.write("other/HEAD", "ref: refs/heads/other\n");
    scratch.folder("home/two");
    let leads_to = |place: &str| {
        scratch.write("home/two/.git", &format!("gitdir: {place}\n"));
        branch(&scratch, "home/two")
    };
    let own = scratch.path("home/sea/.git/worktrees/two");
    assert_eq!(leads_to(&own), named("two"));
    assert_eq!(leads_to("../sea/.git/worktrees/two"), named("two"));
    assert_eq!(leads_to(&scratch.path("other")), None, "outside the home");
    assert_eq!(leads_to("../../other"), None);
    symlink(scratch.path("other"), scratch.path("home/link")).unwrap();
    assert_eq!(leads_to("../link"), None, "outside through a link");
    assert_eq!(leads_to("../two"), None, "to itself");
    fs::remove_file(scratch.path("home/two/.git")).unwrap();
    symlink("../sea/.git", scratch.path("home/two/.git")).unwrap();
    assert_eq!(branch(&scratch, "home/two"), None, "a link is not followed");
}
