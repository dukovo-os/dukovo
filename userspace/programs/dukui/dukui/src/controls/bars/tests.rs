// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Info bars and status bars in a window: the roles the screen reader
//! reads, the button of a bar, the grounds of its kinds and the items of
//! the status bar. The golden images are in `golden`.

use dukui_tokens::Resolved;

use super::{InfoKind, info_bar};
use crate::access::{Politeness, Role};
use crate::controls::tests::{Cmd, E, click, env, near, pixel, pixels, place, shown_in, token};
use crate::element::{Element, IntoElement};
use crate::layout::spacer;
use crate::{Text, col, status_bar, text};

fn bar(kind: InfoKind) -> E {
    col![info_bar(kind, Text::verbatim("Could not connect."))].into_element()
}

#[test]
fn an_error_is_an_alert_and_the_other_kinds_are_statuses() {
    for (kind, role) in [
        (InfoKind::Error, Role::Alert),
        (InfoKind::Warning, Role::Status),
        (InfoKind::Info, Role::Status),
        (InfoKind::Success, Role::Status),
    ] {
        let mut window = shown_in(env(), &bar(kind), 300.0, 100.0);
        let nodes = crate::controls::tests::nodes(&mut window);
        let found = nodes.iter().find(|node| node.node.role() == Some(role));
        let node = found.unwrap_or_else(|| panic!("{kind:?} reads as {role:?}"));
        assert_eq!(node.node.name(), Some(&Text::verbatim("Could not connect.")));
    }
}

#[test]
fn a_bar_takes_the_width_it_is_given_and_grows_with_its_words() {
    let words =
        Text::verbatim("Backup disk is almost full. Free some room or choose another disk.");
    let view: E = col![info_bar(InfoKind::Warning, words)].into_element();
    let wide = shown_in(env(), &view, 600.0, 200.0);
    let narrow = shown_in(env(), &view, 200.0, 200.0);
    assert_eq!(place(&wide, &[0]).width(), 600.0);
    assert_eq!(place(&narrow, &[0]).width(), 200.0);
    assert!(place(&narrow, &[0]).height() > place(&wide, &[0]).height(), "more lines");
}

#[test]
fn a_bar_with_a_command_has_a_button_that_sends_it() {
    let view: E =
        col![info_bar(InfoKind::Error, Text::verbatim("Could not connect.")).command(Cmd::Save)]
            .into_element();
    let mut window = shown_in(env(), &view, 400.0, 100.0);
    assert_eq!(click(&mut window, &[0, 0]), vec![Cmd::Save]);
    let button = place(&window, &[0, 0]);
    let bar = place(&window, &[0]);
    assert!(button.right() < bar.right(), "the button is inside the bar, at its end");
}

#[test]
fn a_bar_with_two_commands_has_a_button_for_each_in_their_order() {
    let view: E = col![
        info_bar(InfoKind::Warning, Text::verbatim("Large file."))
            .command(Cmd::Save)
            .command(Cmd::Pin(true))
    ]
    .into_element();
    let mut window = shown_in(env(), &view, 500.0, 100.0);
    assert_eq!(click(&mut window, &[0, 0, 0]), vec![Cmd::Save]);
    assert_eq!(click(&mut window, &[0, 0, 1]), vec![Cmd::Pin(true)]);
    assert!(place(&window, &[0, 0, 0]).right() < place(&window, &[0, 0, 1]).left());
}

#[test]
fn a_bar_without_a_command_has_no_button() {
    let window = shown_in(env(), &bar(InfoKind::Info), 300.0, 100.0);
    assert!(window.node(&[0, 0]).is_none());
}

#[test]
fn each_kind_is_drawn_on_the_ground_of_its_status_color() {
    let tokens = Resolved::built_in();
    for (kind, ground) in [
        (InfoKind::Success, "ok-soft"),
        (InfoKind::Warning, "warn-soft"),
        (InfoKind::Error, "bad-soft"),
        (InfoKind::Info, "pane"),
    ] {
        let mut window = shown_in(env(), &bar(kind), 300.0, 100.0);
        let drawn = pixels(&mut window, 300, 100);
        assert!(near(pixel(&drawn, 300, 250, 12), token(tokens, ground)), "{kind:?} on {ground}");
    }
}

#[test]
fn a_status_bar_holds_its_items_in_a_row_with_a_line_between_neighbors() {
    let view: E = col![status_bar![
        text(Text::verbatim("24 items")).caption(),
        text(Text::verbatim("3 selected")).caption(),
        spacer::<Cmd>(),
        text(Text::verbatim("100%")).caption(),
    ]]
    .into_element();
    let window = shown_in(env(), &view, 400.0, 100.0);
    let bar = place(&window, &[0]);
    assert_eq!(bar.width(), 400.0);
    // Items and lines alternate, and the spacer has no line on either side.
    let row = window.node(&[0, 0]).expect("the row");
    let kinds: Vec<&str> = row.children.iter().map(|child| child.name).collect();
    assert_eq!(kinds, ["text", "status divider", "text", "spacer", "text"]);
}

#[test]
fn an_empty_item_of_a_status_bar_takes_no_line_of_its_own() {
    let view: E = col![status_bar![
        text(Text::verbatim("24 items")).caption(),
        Element::empty(),
        text(Text::verbatim("3 selected")).caption(),
    ]]
    .into_element();
    let window = shown_in(env(), &view, 400.0, 100.0);
    let row = window.node(&[0, 0]).expect("the row");
    let kinds: Vec<&str> = row.children.iter().map(|child| child.name).collect();
    assert_eq!(kinds, ["text", "status divider", "text"]);
}

#[test]
fn a_status_bar_is_a_landmark_that_announces_nothing() {
    let view: E = col![status_bar![text(Text::verbatim("24 items")).caption()]].into_element();
    let mut window = shown_in(env(), &view, 400.0, 100.0);
    let nodes = crate::controls::tests::nodes(&mut window);
    assert!(nodes.iter().any(|node| node.node.role() == Some(Role::StatusBar)));
    assert!(!nodes.iter().any(|node| matches!(node.node.role(), Some(Role::Alert | Role::Status))));
}

#[test]
fn a_button_that_leaves_the_words_too_little_room_goes_under_them() {
    let view: E =
        col![info_bar(InfoKind::Error, Text::verbatim("Could not connect.")).command(Cmd::Save)]
            .into_element();
    let beside = shown_in(env(), &view, 400.0, 200.0);
    let under = shown_in(env(), &view, 180.0, 200.0);
    let (wide, narrow) = (place(&beside, &[0, 0]), place(&under, &[0, 0]));
    assert!(wide.top() < 12.0, "beside the words it is level with them");
    assert!(narrow.top() > 19.0, "under the words it is below their first line");
    assert!(narrow.right() <= 180.0);
    assert!(place(&under, &[0]).height() >= narrow.bottom());
    let narrower = shown_in(env(), &view, 120.0, 200.0);
    let label = place(&narrower, &[0, 0]).width();
    assert_eq!(label, wide.width(), "with the whole row for its label");
}

/// A window whose bar turns into an error when Save runs.
struct Syncing {
    failed: bool,
}

impl crate::Component for Syncing {
    type Command = Cmd;

    fn view(&self) -> E {
        let bar = if self.failed {
            info_bar(InfoKind::Error, Text::verbatim("Could not connect."))
        } else {
            info_bar(InfoKind::Info, Text::verbatim("Connecting."))
        };
        col![bar, crate::button(Cmd::Save)].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut crate::Cx<Syncing>) {
        if command == Cmd::Save {
            self.failed = true;
        }
    }
}

#[test]
fn the_reader_is_told_the_words_a_bar_takes_from_a_later_view() {
    let mut app = crate::testing::TestApp::showing(Syncing { failed: false });
    app.settle();
    let before = app.announcements().len();
    app.run(Cmd::Save);
    let said: Vec<(String, Politeness)> = app
        .announcements()
        .into_iter()
        .skip(before)
        .map(|said| (said.text, said.politeness))
        .collect();
    assert_eq!(said, [("Could not connect.".to_owned(), Politeness::Assertive)]);
}

/// A window that shows a bar once Save runs.
struct Saving {
    saved: bool,
}

impl crate::Component for Saving {
    type Command = Cmd;

    fn view(&self) -> E {
        let bar = if self.saved {
            info_bar(InfoKind::Success, Text::verbatim("Saved.")).into_element()
        } else {
            crate::element::Element::empty()
        };
        col![bar, crate::button(Cmd::Save)].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut crate::Cx<Saving>) {
        if command == Cmd::Save {
            self.saved = true;
        }
    }
}

#[test]
fn the_reader_is_told_the_words_of_a_bar_as_it_appears() {
    let mut app = crate::testing::TestApp::showing(Saving { saved: false });
    app.settle();
    let before = app.announcements().len();
    app.run(Cmd::Save);
    let said: Vec<(String, Politeness)> = app
        .announcements()
        .into_iter()
        .skip(before)
        .map(|said| (said.text, said.politeness))
        .collect();
    assert_eq!(said, [("Saved.".to_owned(), Politeness::Polite)]);
}
