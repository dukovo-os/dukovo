// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `breadcrumb` driven as a person drives it: Files' address bar in a
//! window that the tests narrow and widen, click, Tab through and read
//! back through the screen reader's nodes. The golden images are in
//! `golden`.

use std::cell::RefCell;

use super::{breadcrumb, fit};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::window_tree::env::Direction;
use crate::{Attributes, CommandState, Commands, Component, Cx, SetsValue, Text, col};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cmd {
    Go(Vec<String>),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        "files.go"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Go to"))
    }
}

impl SetsValue<Vec<String>> for Cmd {
    fn with_value(self, value: Vec<String>) -> Cmd {
        let Cmd::Go(_) = self;
        Cmd::Go(value)
    }
}

thread_local! {
    /// The commands the window ran, in order.
    static RAN: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn ran() -> Vec<Cmd> {
    RAN.with_borrow_mut(std::mem::take)
}

pub(super) struct Files {
    pub(super) path: Vec<String>,
    pub(super) locked: bool,
}

impl Component for Files {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![breadcrumb(&self.path, Cmd::Go)].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Files>) {
        let Cmd::Go(path) = command.clone();
        RAN.with_borrow_mut(|ran| ran.push(command));
        self.path = path;
    }

    fn command_state(&self, _command: &Cmd) -> CommandState {
        if self.locked {
            CommandState::unavailable(Text::verbatim("Nothing can be opened now"))
        } else {
            CommandState::available()
        }
    }
}

pub(super) fn path_of(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

pub(super) fn app_of(names: &[&str]) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    TestApp::showing(Files { path: path_of(names), locked: false })
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

pub(super) const DEEP: [&str; 5] = ["Home", "alex", "Documents", "Projects", "Dukovo"];

#[test]
fn the_places_read_as_links_in_a_navigation_landmark_and_the_last_as_a_label() {
    let mut app = app_of(&DEEP);
    app.expect(Role::Navigation, "Path");
    for name in ["Home", "alex", "Documents", "Projects"] {
        app.expect(Role::Link, name);
    }
    app.expect(Role::Label, "Dukovo");
    app.expect_none(Role::Link, "Dukovo");
}

#[test]
fn a_press_on_a_place_sends_the_path_up_to_it() {
    let mut app = app_of(&DEEP);
    app.click(Role::Link, "Documents");
    assert_eq!(ran(), vec![Cmd::Go(path_of(&["Home", "alex", "Documents"]))]);
    app.expect(Role::Label, "Documents");
    app.expect_none(Role::Link, "Documents");
}

#[test]
fn a_press_on_the_current_place_sends_nothing() {
    let mut app = app_of(&DEEP);
    app.click(Role::Label, "Dukovo");
    assert!(ran().is_empty());
}

#[test]
fn each_link_is_a_stop_of_tab_and_enter_follows_it() {
    let mut app = app_of(&DEEP);
    assert_eq!(focused(&mut app).as_deref(), Some("Home"));
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("alex"));
    app.press("Enter");
    assert_eq!(ran(), vec![Cmd::Go(path_of(&["Home", "alex"]))]);
}

#[test]
fn the_screen_reader_follows_a_link_with_its_default_action() {
    let mut app = app_of(&DEEP);
    app.find(Role::Link, "Projects").perform(crate::access::Action::Default);
    assert_eq!(ran(), vec![Cmd::Go(path_of(&["Home", "alex", "Documents", "Projects"]))]);
}

#[test]
fn a_path_that_fits_has_no_fold() {
    let mut app = app_of(&DEEP);
    app.expect_none(Role::PopupButton, "Earlier places");
}

#[test]
fn a_path_that_does_not_fit_folds_its_middle_into_a_menu() {
    let mut app = app_of(&DEEP);
    app.resize(230, 100);
    app.expect(Role::Link, "Home");
    app.expect(Role::Label, "Dukovo");
    app.expect(Role::PopupButton, "Earlier places");
    app.expect_none(Role::Link, "alex");
    app.click(Role::PopupButton, "Earlier places");
    let menu = app.find(Role::Menu, "").items();
    assert!(menu.starts_with(&["alex".to_owned()]), "{menu:?}");
    assert!(!menu.contains(&"Home".to_owned()), "{menu:?}");
    assert!(!menu.contains(&"Dukovo".to_owned()), "{menu:?}");
}

#[test]
fn a_place_in_the_fold_is_followed_from_the_menu() {
    let mut app = app_of(&DEEP);
    app.resize(230, 100);
    app.click(Role::PopupButton, "Earlier places");
    app.click(Role::MenuItem, "alex");
    assert_eq!(ran(), vec![Cmd::Go(path_of(&["Home", "alex"]))]);
}

#[test]
fn places_come_back_from_the_fold_as_the_window_grows() {
    let mut app = app_of(&DEEP);
    app.resize(150, 100);
    app.expect_none(Role::Link, "Projects");
    app.resize(230, 100);
    app.expect(Role::Link, "Projects");
    app.expect_none(Role::Link, "Documents");
    app.expect(Role::PopupButton, "Earlier places");
    app.resize(900, 100);
    app.expect_none(Role::PopupButton, "Earlier places");
    app.expect(Role::Link, "alex");
}

#[test]
fn tab_and_the_reader_meet_the_fold_after_the_first_place() {
    let mut app = app_of(&DEEP);
    app.resize(230, 100);
    assert_eq!(focused(&mut app).as_deref(), Some("Home"));
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Earlier places"));
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Projects"));
    let id = app.find(Role::Navigation, "Path").id();
    let tree = app.tree();
    let read: Vec<String> = tree
        .node(id)
        .expect("the path's node")
        .children
        .iter()
        .filter_map(|child| tree.node(*child))
        .filter(|node| node.at.is_some())
        .map(|node| node.name.clone())
        .collect();
    assert_eq!(read, ["Home", "Earlier places", "Projects", "Dukovo"]);
}

#[test]
fn the_current_place_keeps_its_width_where_the_first_gives_way() {
    let mut app = app_of(&DEEP);
    app.resize(900, 100);
    let whole = app.find(Role::Label, "Dukovo").place().expect("a place")[2];
    let home = app.find(Role::Link, "Home").place().expect("a place")[2];
    app.resize(140, 100);
    let fold = app.find(Role::PopupButton, "Earlier places").place().expect("a place");
    assert!(fold[2] < 40, "the fold is as short as its face: {fold:?}");
    let current = app.find(Role::Label, "Dukovo").place().expect("a place");
    assert_eq!(current[2], whole, "the current place is whole: {current:?}");
    let first = app.find(Role::Link, "Home").place().expect("a place");
    assert!(first[2] < home, "the first place gave way: {first:?}");
}

#[test]
fn a_path_of_one_place_is_only_the_current_place() {
    let mut app = app_of(&["Home"]);
    app.expect(Role::Label, "Home");
    app.expect_none(Role::Link, "Home");
}

#[test]
fn a_place_that_cannot_be_opened_takes_no_focus_and_says_why() {
    let mut app = TestApp::showing(Files { path: path_of(&DEEP), locked: true });
    assert_eq!(focused(&mut app), None);
    app.click(Role::Link, "Home");
    assert!(ran().is_empty());
    let link = app.find(Role::Link, "Home");
    assert!(!link.is_enabled());
    assert_eq!(link.reason(), "Nothing can be opened now");
}

#[test]
fn the_order_of_the_places_follows_the_reading_direction() {
    let mut app = app_of(&DEEP);
    let start = app.find(Role::Link, "Home").place().expect("a place")[0];
    let end = app.find(Role::Label, "Dukovo").place().expect("a place")[0];
    assert!(start < end);
    app.set_direction(Direction::RightToLeft);
    let start = app.find(Role::Link, "Home").place().expect("a place")[0];
    let end = app.find(Role::Label, "Dukovo").place().expect("a place")[0];
    assert!(start > end, "the first place is at the right");
}

#[test]
fn a_path_longer_than_the_most_it_holds_keeps_the_places_nearest_the_current_one() {
    let long: Vec<String> = (0..super::MOST_PLACES + 20).map(|at| format!("p{at}")).collect();
    let names: Vec<&str> = long.iter().map(String::as_str).collect();
    let mut app = app_of(&names);
    app.expect(Role::Label, &long[long.len() - 1]);
    app.expect_none(Role::Link, "p19");
    app.click(Role::Link, "p20");
    assert_eq!(ran(), vec![Cmd::Go(long[..=20].to_vec())]);
}

#[test]
fn following_a_link_by_key_leaves_the_focus_on_the_link_before_it() {
    let mut app = app_of(&DEEP);
    app.press("Tab");
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Documents"));
    app.press("Enter");
    app.expect(Role::Label, "Documents");
    assert_eq!(focused(&mut app).as_deref(), Some("alex"));
}

mod folding {
    use super::fit;

    #[test]
    fn a_path_that_fits_folds_nothing() {
        assert_eq!(fit(&[40.0, 50.0, 60.0], 20.0, 150.0), 0);
    }

    #[test]
    fn the_middle_folds_one_place_at_a_time_from_the_second() {
        // The first place and the button take 60: the two last places need 130 more.
        assert_eq!(fit(&[40.0, 50.0, 60.0, 70.0], 20.0, 190.0), 1);
        assert_eq!(fit(&[40.0, 50.0, 60.0, 70.0], 20.0, 140.0), 2);
    }

    #[test]
    fn the_first_and_the_last_place_never_fold() {
        assert_eq!(fit(&[40.0, 50.0, 60.0, 70.0], 20.0, 10.0), 2);
    }

    #[test]
    fn a_path_of_two_places_folds_nothing() {
        assert_eq!(fit(&[400.0, 500.0], 20.0, 10.0), 0);
    }
}
