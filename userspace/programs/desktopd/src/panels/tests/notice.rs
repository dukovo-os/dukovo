// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notice of the first time, and the one that says why something was
//! not done.

use super::*;
use crate::first_time::{self, Notice};

/// A new person's desktop, with the notice driven.
fn new_person() -> Stage {
    let mut stage = Stage::made("{}", |_| {});
    stage.app.window(2);
    stage
}

/// One who used the window server's own desktop, with the notice driven.
fn moved_person() -> Stage {
    let mut stage =
        Stage::made("{}", |home| fs::write(home.join(".config/windowd.json"), "{}").unwrap());
    stage.app.window(2);
    stage
}

/// A desktop whose launch of the terminal was refused for `why`, with the
/// notice driven.
fn refused(why: &str) -> Stage {
    let mut stage = Stage::new(&["terminal"]);
    stage.asked();
    stage.app.click(Role::Button, "Terminal");
    let asked = stage.asked();
    let [ShellRequest::Launch { token, .. }] = asked.as_slice() else { panic!("{asked:?}") };
    let token = *token;
    stage.app.tell_shell(ShellEvent::Launched { token, refused: Some(why.to_owned()) });
    stage.app.window(2);
    stage
}

#[test]
fn who_is_new_is_told_how_to_begin() {
    let mut stage = new_person();
    stage.app.settle();
    stage.app.snapshot("notice-new");
}

#[test]
fn who_was_here_is_told_what_moved() {
    let mut stage = moved_person();
    stage.app.settle();
    stage.app.snapshot("notice-moved");
}

#[test]
fn who_turned_the_super_key_off_is_told_of_the_button_alone() {
    let mut stage = Stage::made("{}", |home| {
        let keys = r#"{"keys": {"changed": {"super_menu": ""}}}"#;
        fs::write(home.join("windowd.json"), keys).unwrap();
    });
    stage.app.window(2);
    stage.app.expect(Role::Label, "Press the round button in the corner to begin");
    stage.app.expect_none(Role::Label, "Press the Super key to begin");
    let heard = stage.heard();
    assert!(heard.iter().any(|said| said == "Press the round button in the corner to begin"));
    assert!(!heard.iter().any(|said| said.contains("between Ctrl and Alt")), "{heard:?}");
}

#[test]
fn the_notice_names_the_key_of_all_windows_only_where_the_table_has_its_row() {
    let has_row = ["overview", "spread"].iter().any(|id| desktop_keys::row(id).is_some());
    let mut stage = moved_person();
    stage.app.settle();
    let line = "shows every window side by side.";
    if has_row {
        stage.app.expect(Role::Label, line);
    } else {
        stage.app.expect_none(Role::Label, line);
    }
}

#[test]
fn a_refusal_is_said_in_a_notice() {
    let mut stage = refused("The terminal is not installed.");
    stage.app.expect(Role::Label, "The terminal is not installed.");
    stage.app.settle();
    stage.app.snapshot("notice-refused");
}

#[test]
fn the_super_key_closes_the_notice_and_it_is_not_shown_again() {
    let mut stage = new_person();
    assert_eq!(first_time::due(&stage.home), Some(Notice::New));
    stage.key(ShellKeyKind::Menu, 0);
    assert_eq!(first_time::due(&stage.home), None);
    stage.key(ShellKeyKind::Menu, 0);
    assert_eq!(stage.open(), 2);
}

#[test]
fn how_to_begin_goes_for_good_when_a_window_opens() {
    let mut stage = new_person();
    stage.windows(vec![window(1, "terminal")]);
    assert_eq!((stage.open(), first_time::due(&stage.home)), (2, None));
}

#[test]
fn what_moved_stays_when_a_window_opens() {
    let mut stage = moved_person();
    stage.windows(vec![window(1, "terminal")]);
    assert_eq!((stage.open(), first_time::due(&stage.home)), (3, Some(Notice::Moved)));
}

#[test]
fn the_cross_and_escape_close_the_notice_for_good() {
    for close in ["Close", "Escape"] {
        let mut stage = new_person();
        if close == "Escape" {
            stage.app.press(close);
        } else {
            stage.app.click(Role::Button, close);
        }
        assert_eq!(stage.open(), 2, "{close}");
        assert_eq!(first_time::due(&stage.home), None, "{close}");
    }
}

#[test]
fn see_every_key_opens_the_help_of_the_desktop() {
    let mut stage = moved_person();
    stage.asked();
    stage.app.click(Role::Button, "See every key");
    let asked = stage.asked();
    let [ShellRequest::Launch { launcher, task, .. }] = asked.as_slice() else {
        panic!("{asked:?}")
    };
    assert_eq!((launcher.as_str(), task.as_deref()), ("help", Some("desktop")));
    assert_eq!(stage.open(), 2);
}

#[test]
fn the_reader_says_the_notice_and_how_to_get_to_it() {
    let mut stage = refused("No.");
    let heard = stage.heard();
    assert_eq!(
        heard[heard.len() - 3..],
        ["That did not work", "No.", "Super+B goes to this notice."]
    );
}

#[test]
fn super_b_goes_to_the_notice_first_and_then_to_the_area() {
    let mut stage = refused("No.");
    stage.key(ShellKeyKind::Area, 0);
    assert!(stage.app.find(Role::Button, "Close").has_focus());
    stage.app.press("Enter");
    assert_eq!(stage.open(), 2);
    stage.app.window(0);
    stage.key(ShellKeyKind::Area, 0);
    assert!(stage.app.find(Role::Button, "Connected by cable, 192.168.1.20").has_focus());
}

#[test]
fn a_refusal_goes_by_itself_after_its_time_and_not_before() {
    let mut stage = refused("No.");
    stage.app.advance(Duration::from_secs(14));
    assert_eq!(stage.open(), 3);
    stage.app.advance(Duration::from_secs(2));
    assert_eq!(stage.open(), 2);
}
