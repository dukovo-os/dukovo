// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use settings_file::files::When;

use super::{Answers, Branches, News, REST};
use crate::branch::Branch;
use crate::scratch::{Scratch, next};

/// A home with `count` folders, called by their number, each at a branch that
/// is called as it is.
fn home(count: usize) -> Scratch {
    let home = Scratch::new();
    for folder in 0..count {
        home.folder(&format!("{folder}/.git"));
        home.write(&format!("{folder}/.git/HEAD"), &format!("ref: refs/heads/b{folder}\n"));
    }
    home
}

fn branches(home: &Scratch, when: When) -> Branches<u8> {
    Branches::new(&home.path(""), when)
}

/// What comes next, and the names of the folders that were read for it.
fn read(branches: &Branches<u8>) -> (News, Vec<String>) {
    let news = next(&mut Answers(Arc::clone(&branches.answers)));
    let name = |path: &String| path.rsplit('/').next().unwrap().to_owned();
    let names = news.read.iter().map(|(folder, _)| name(folder)).collect();
    (news, names)
}

/// Whether nothing is read for as long as it would take.
fn rests(branches: &Branches<u8>) -> bool {
    std::thread::sleep(REST * 3);
    branches.answers.lock().unwrap().try_recv().is_err()
}

#[test]
fn a_folder_is_read_once_as_it_comes_on_the_screen_and_again_when_its_head_changed() {
    let home = home(2);
    home.folder("plain");
    let mut branches = branches(&home, When::Fitting);
    let [first, second, plain] = ["0", "1", "plain"].map(|name| home.path(name));
    branches.want(1, vec![first.clone(), plain.clone()]);
    let (news, names) = read(&branches);
    assert_eq!(names, ["0", "plain"]);
    assert!(branches.hear(news));
    assert_eq!(branches.of(&first), Some(&Branch::Named("b0".to_owned())));
    assert_eq!(branches.of(&plain), None);
    let head = PathBuf::from(home.path("0/.git/HEAD"));
    let watched: Vec<_> = branches.watched().into_iter().map(|(path, _)| path).collect();
    assert_eq!(watched, std::slice::from_ref(&head));

    // Another view shows it too, and the first one a folder more.
    branches.want(2, vec![first.clone()]);
    branches.want(1, vec![first.clone(), plain, second]);
    let (news, names) = read(&branches);
    assert_eq!(names, ["1"]);
    branches.hear(news);
    assert!(rests(&branches));

    home.write("0/.git/HEAD", "ref: refs/heads/other\n");
    branches.changed(&head);
    let (news, names) = read(&branches);
    assert_eq!(names, ["0"]);
    assert!(branches.hear(news));
    assert_eq!(branches.of(&first), Some(&Branch::Named("other".to_owned())));
    branches.changed(&head);
    let (news, _) = read(&branches);
    assert!(!branches.hear(news), "nothing is drawn again for the same");
}

#[test]
fn nothing_is_read_while_the_person_scrolls_and_then_what_is_on_the_screen() {
    let home = home(40);
    let mut branches = branches(&home, When::Fitting);
    for top in 0..36 {
        let shown = (top..top + 4).map(|folder| home.path(&folder.to_string()));
        branches.want(1, shown.collect());
        std::thread::sleep(Duration::from_millis(5));
    }
    let (_, names) = read(&branches);
    assert_eq!(names, ["35", "36", "37", "38"]);
    assert!(rests(&branches));
}

#[test]
fn a_folder_that_comes_back_keeps_its_branch_until_it_is_read_again() {
    let home = home(1);
    let mut branches = branches(&home, When::Fitting);
    let folder = home.path("0");
    branches.want(1, vec![folder.clone()]);
    let (news, _) = read(&branches);
    branches.hear(news);
    branches.want(1, Vec::new());
    home.write("0/.git/HEAD", "ref: refs/heads/other\n");
    branches.changed(&PathBuf::from(home.path("0/.git/HEAD")));
    assert!(rests(&branches), "no view shows it");
    branches.want(1, vec![folder.clone()]);
    assert_eq!(branches.of(&folder), Some(&Branch::Named("b0".to_owned())));
    let (news, _) = read(&branches);
    assert!(branches.hear(news));
    assert_eq!(branches.of(&folder), Some(&Branch::Named("other".to_owned())));
}

#[test]
fn a_person_who_wants_no_branches_has_none_read() {
    let home = home(1);
    let mut branches = branches(&home, When::Never);
    let folder = home.path("0");
    branches.want(1, vec![folder.clone()]);
    assert!(rests(&branches));
    assert!(branches.set(When::Fitting));
    assert!(!branches.set(When::Fitting));
    let (news, _) = read(&branches);
    branches.hear(news.clone());
    assert!(branches.of(&folder).is_some());
    assert!(branches.set(When::Never));
    assert_eq!(branches.of(&folder), None);
    assert!(!branches.hear(news), "what was read before is not meant any more");
    assert_eq!(branches.of(&folder), None);
}
