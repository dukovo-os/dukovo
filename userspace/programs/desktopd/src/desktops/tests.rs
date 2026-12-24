// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dukui::testing::screen;

use super::*;

fn row(numbers: &[u32]) -> Vec<ShellDesktops> {
    vec![ShellDesktops {
        screen: ScreenId(1),
        row: numbers.to_vec(),
        shown: 0,
        arranged: false,
        layouts: vec![],
    }]
}

fn kept(names: &[&str]) -> Kept {
    Kept::from([("DP-1".to_owned(), names.iter().map(|&n| n.to_owned()).collect())])
}

fn heard(names: &mut Names, numbers: &[u32], file: &Kept) -> (Vec<String>, Vec<String>) {
    let changes = names.heard(&[screen(1)], &row(numbers), file);
    let asked = changes.requests.iter().map(|request| match request {
        ShellRequest::AddDesktop(_) => "add".to_owned(),
        ShellRequest::NameDesktop(_, place, name) => format!("{place}={name}"),
        other => format!("{other:?}"),
    });
    let written =
        changes.kept.into_iter().map(|(screen, names)| format!("{screen}: {}", names.join(",")));
    (asked.collect(), written.collect())
}

#[test]
fn a_sign_in_makes_the_named_desktops_again_and_tells_their_names() {
    let (mut names, file) = (Names::default(), kept(&["Work", "", "Music"]));
    let (asked, written) = heard(&mut names, &[5], &file);
    assert_eq!(asked, ["add", "add", "0=Work"]);
    assert!(written.is_empty(), "the file holds more than the row until the others come");
    let (asked, written) = heard(&mut names, &[5, 6], &file);
    assert_eq!(asked, ["0=Work", "1="]);
    assert!(written.is_empty());
    let (asked, written) = heard(&mut names, &[5, 6, 7], &file);
    assert_eq!(asked, ["0=Work", "1=", "2=Music"]);
    assert!(written.is_empty(), "the file says what there is");
}

#[test]
fn nothing_is_told_or_written_while_nothing_changes() {
    let (mut names, file) = (Names::default(), Kept::new());
    let (asked, written) = heard(&mut names, &[1, 2], &file);
    assert_eq!((asked, written), (vec!["0=".to_owned(), "1=".to_owned()], Vec::new()));
    assert_eq!(heard(&mut names, &[1, 2], &file), (Vec::new(), Vec::new()));
}

#[test]
fn a_name_goes_with_its_desktop_wherever_it_moves_and_with_it_when_it_closes() {
    let mut names = Names::default();
    heard(&mut names, &[1, 2], &Kept::new());
    names.rename(ScreenId(1), 1, "Work");
    let (asked, written) = heard(&mut names, &[1, 2], &Kept::new());
    assert_eq!((asked, written), (vec!["0=Work".into(), "1=".into()], vec!["DP-1: Work".into()]));
    let (asked, written) = heard(&mut names, &[2, 1], &kept(&["Work"]));
    assert_eq!(asked, ["0=", "1=Work"]);
    assert_eq!(written, ["DP-1: ,Work"]);
    let (_, written) = heard(&mut names, &[2], &kept(&["", "Work"]));
    assert_eq!(written, ["DP-1: "]);
    assert_eq!(names.name(ScreenId(1), 1), "");
}

#[test]
fn a_screen_that_is_plugged_in_again_is_restored_from_the_file() {
    let (mut names, file) = (Names::default(), kept(&["Work"]));
    heard(&mut names, &[1], &file);
    names.heard(&[], &[], &file);
    assert_eq!(names.name(ScreenId(1), 1), "");
    let (asked, _) = heard(&mut names, &[9], &file);
    assert_eq!(asked, ["0=Work"]);
}

#[test]
fn a_name_holds_no_control_character_and_at_most_64_bytes() {
    assert_eq!(cleaned("  Work\n\u{9b} "), "Work");
    assert_eq!(cleaned(&"é".repeat(40)), "é".repeat(32));
    let mut names = Names::default();
    names.rename(ScreenId(1), 1, "a");
    names.rename(ScreenId(1), 1, " ");
    assert_eq!(names.name(ScreenId(1), 1), "");
}

#[test]
fn names_another_writes_into_the_file_are_taken_by_their_places() {
    let mut names = Names::default();
    heard(&mut names, &[1, 2], &Kept::new());
    names.rename(ScreenId(1), 1, "Work");
    heard(&mut names, &[1, 2], &Kept::new());
    heard(&mut names, &[1, 2], &kept(&["Work"]));
    let (asked, written) = heard(&mut names, &[1, 2], &kept(&["Mail", "Play", "Music"]));
    assert_eq!(asked, ["add", "0=Mail", "1=Play"]);
    assert!(written.is_empty(), "{written:?}");
    let (asked, written) = heard(&mut names, &[1, 2, 3], &kept(&["Mail", "Play", "Music"]));
    assert_eq!((asked[2].as_str(), written), ("2=Music", Vec::new()));
    let (asked, written) = heard(&mut names, &[1, 2, 3], &kept(&[]));
    assert_eq!((asked, written), (vec!["0=".into(), "1=".into(), "2=".into()], Vec::new()));
}

#[test]
fn a_write_that_did_not_reach_the_file_is_asked_again_only_after_a_change() {
    let mut names = Names::default();
    heard(&mut names, &[1], &Kept::new());
    names.rename(ScreenId(1), 1, "Work");
    let (_, written) = heard(&mut names, &[1], &Kept::new());
    assert_eq!(written, ["DP-1: Work"]);
    // The file has what it had, and the name holds for the session.
    for _ in 0..3 {
        assert_eq!(heard(&mut names, &[1], &Kept::new()), (Vec::new(), Vec::new()));
    }
    names.retry();
    assert_eq!(heard(&mut names, &[1], &Kept::new()).1, ["DP-1: Work"]);
    names.rename(ScreenId(1), 1, "Play");
    assert_eq!(heard(&mut names, &[1], &Kept::new()).1, ["DP-1: Play"]);
}
