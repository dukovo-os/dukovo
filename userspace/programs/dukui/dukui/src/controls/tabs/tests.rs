// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `tabs` driven as a person drives them: a window with a button before
//! the tabs and a field in each page, which the tests click, Tab through
//! and press the tab keys in, and read back through the screen reader's
//! nodes. The golden images are in `golden`.

use std::cell::RefCell;

use super::{tab, tabs};
use crate::access::Role;
use crate::command::SetsValue;
use crate::controls::text;
use crate::element::{Element, IntoElement};
use crate::layout::{Arrangement, Vector, arrange, scroll};
use crate::testing::TestApp;
use crate::window_tree::env::Direction;
use crate::{
    Attributes, CommandArg, CommandState, Commands, Component, Cx, Text, button, col, text_field,
};

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
pub(super) enum SettingsPage {
    General,
    Network,
    Updates,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cmd {
    Page(SettingsPage),
    Before,
    Field(String),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Page(_) => "settings.page",
            Cmd::Before => "settings.before",
            Cmd::Field(_) => "settings.field",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Cmd::Page(_) => Text::message_in(
                "settings-page",
                "settings-page = Page\n    .title = Settings pages\n",
            ),
            Cmd::Before => Text::verbatim("Before"),
            Cmd::Field(_) => Text::verbatim("Field"),
        })
    }
}

impl SetsValue<SettingsPage> for Cmd {
    fn with_value(self, value: SettingsPage) -> Cmd {
        match self {
            Cmd::Page(_) => Cmd::Page(value),
            other => panic!("{other:?} has no page"),
        }
    }
}

impl SetsValue<String> for Cmd {
    fn with_value(self, value: String) -> Cmd {
        match self {
            Cmd::Field(_) => Cmd::Field(value),
            other => panic!("{other:?} has no text"),
        }
    }
}

thread_local! {
    /// The commands the window ran, in order.
    static RAN: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
    /// The pages the view made, in order.
    static MADE: RefCell<Vec<SettingsPage>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Cmd> {
    RAN.with_borrow_mut(std::mem::take)
}

fn made() -> Vec<SettingsPage> {
    MADE.with_borrow_mut(std::mem::take)
}

/// A window of tabs, with the `unread` count of the Updates tab and
/// whether the tabs can be used.
pub(super) struct Settings {
    pub(super) page: SettingsPage,
    pub(super) unread: u32,
    pub(super) locked: bool,
    /// Whether there is a network to have a page.
    pub(super) wired: bool,
}

fn page_of(page: SettingsPage) -> Element<Cmd> {
    MADE.with_borrow_mut(|made| made.push(page));
    text_field("", Cmd::Field).into_element()
}

impl Component for Settings {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![
            button(Cmd::Before),
            tabs(
                &self.page,
                Cmd::Page,
                [
                    tab(Text::verbatim("General"), || page_of(SettingsPage::General)),
                    tab(Text::verbatim("Network"), || page_of(SettingsPage::Network))
                        .only_if(self.wired),
                    tab(Text::verbatim("Updates"), || page_of(SettingsPage::Updates))
                        .badge(self.unread),
                ]
            ),
        ]
        .into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Settings>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        if let Cmd::Page(page) = command {
            self.page = page;
        }
    }

    fn command_state(&self, command: &Cmd) -> CommandState {
        match command {
            Cmd::Page(_) if self.locked => {
                CommandState::unavailable(Text::verbatim("The settings are locked"))
            }
            _ => CommandState::available(),
        }
    }
}

pub(super) fn app_with(unread: u32, locked: bool) -> TestApp {
    app_of(Settings { page: SettingsPage::General, unread, locked, wired: true })
}

fn app_of(settings: Settings) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    MADE.with_borrow_mut(Vec::clear);
    TestApp::showing(settings)
}

fn app() -> TestApp {
    app_with(3, false)
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

#[test]
fn only_the_shown_tabs_page_is_made() {
    let mut app = app();
    app.expect(Role::Tab, "General");
    assert!(made().iter().all(|page| *page == SettingsPage::General));
}

#[test]
fn a_press_on_a_tab_sends_its_command_and_shows_its_page() {
    let mut app = app();
    made();
    app.click(Role::Tab, "Network");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Network)]);
    assert!(app.find(Role::Tab, "Network").is_selected());
    assert!(!app.find(Role::Tab, "General").is_selected());
    let pages = made();
    assert!(pages.contains(&SettingsPage::Network), "{pages:?}");
    assert!(!pages.contains(&SettingsPage::Updates), "{pages:?}");
}

#[test]
fn a_press_on_the_shown_tab_sends_nothing() {
    let mut app = app();
    app.click(Role::Tab, "General");
    assert!(ran().is_empty());
}

#[test]
fn the_screen_reader_reads_a_tab_list_of_tabs_over_a_named_panel() {
    let mut app = app();
    app.expect(Role::TabList, "Settings pages");
    for name in ["General", "Network", "Updates"] {
        app.expect(Role::Tab, name);
    }
    assert!(app.find(Role::Tab, "General").is_selected());
    assert_eq!(app.find(Role::Tab, "Network").position(), Some((2, 3)));
    app.expect(Role::TabPanel, "General");
    app.click(Role::Tab, "Updates");
    app.expect(Role::TabPanel, "Updates");
    app.expect_none(Role::TabPanel, "General");
}

#[test]
fn a_tab_that_is_left_out_is_no_place_for_the_mouse_the_keys_or_the_reader() {
    let page = SettingsPage::General;
    let mut app = app_of(Settings { page, unread: 0, locked: false, wired: false });
    app.expect_none(Role::Tab, "Network");
    assert_eq!(app.find(Role::Tab, "Updates").position(), Some((2, 2)));
    app.press("Tab");
    app.press("Tab");
    app.press("Ctrl+Tab");
    app.expect(Role::TabPanel, "Updates");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Updates)]);
}

#[test]
fn a_tabs_count_is_read_as_its_description() {
    let mut app = app();
    assert_eq!(app.find(Role::Tab, "Updates").description(), "3 unread");
    assert_eq!(app.find(Role::Tab, "Network").description(), "");
}

#[test]
fn a_count_of_nothing_shows_and_reads_none() {
    let mut app = app_with(0, false);
    assert_eq!(app.find(Role::Tab, "Updates").description(), "");
}

#[test]
fn the_tabs_are_one_stop_that_lands_on_the_shown_tab() {
    let mut app = app();
    assert_eq!(focused(&mut app).as_deref(), Some("Before"));
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("General"));
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Field"));
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("General"));
}

#[test]
fn an_arrow_moves_to_the_next_tab_and_picks_it() {
    let mut app = app();
    app.press("Tab");
    app.press("Right");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Network)]);
    assert_eq!(focused(&mut app).as_deref(), Some("Network"));
    app.press("Right");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Updates)]);
    app.press("Right");
    assert!(ran().is_empty(), "the arrow stops at the last tab");
    app.press("Left");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Network)]);
}

#[test]
fn in_a_right_to_left_window_the_left_arrow_goes_to_the_next_tab() {
    let mut app = app();
    app.set_direction(Direction::RightToLeft);
    app.press("Tab");
    app.press("Left");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Network)]);
}

#[test]
fn home_and_end_pick_the_first_and_the_last_tab() {
    let mut app = app();
    app.press("Tab");
    app.press("End");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Updates)]);
    assert_eq!(focused(&mut app).as_deref(), Some("Updates"));
    app.press("Home");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::General)]);
    assert_eq!(focused(&mut app).as_deref(), Some("General"));
}

#[test]
fn the_tab_keys_pick_the_next_and_the_previous_tab_going_round() {
    let mut app = app();
    app.press("Tab");
    app.press("Ctrl+Tab");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Network)]);
    app.press("Ctrl+PageDown");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Updates)]);
    app.press("Ctrl+Tab");
    assert_eq!(
        ran(),
        vec![Cmd::Page(SettingsPage::General)],
        "the last tab goes round to the first"
    );
    app.press("Ctrl+Shift+Tab");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Updates)], "and the first back to the last");
    app.press("Ctrl+PageUp");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Network)]);
}

#[test]
fn the_tab_keys_work_from_a_control_in_the_page() {
    let mut app = app();
    app.press("Tab");
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Field"));
    app.press("Ctrl+PageDown");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Network)]);
}

#[test]
fn the_tab_keys_on_a_tab_move_the_focus_to_the_tab_they_pick() {
    let mut app = app();
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("General"));
    app.press("Ctrl+Tab");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Network)]);
    assert_eq!(focused(&mut app).as_deref(), Some("Network"));
    assert!(app.find(Role::Tab, "Network").is_selected());
    app.press("Ctrl+Shift+Tab");
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::General)]);
    assert_eq!(focused(&mut app).as_deref(), Some("General"));
    app.press("Ctrl+PageUp");
    assert_eq!(focused(&mut app).as_deref(), Some("Updates"), "the first goes round to the last");
}

/// Tabs whose pages are long columns of lines in a scroll.
struct Long {
    page: SettingsPage,
}

fn lines(name: &str) -> Element<Cmd> {
    let lines: Vec<Element<Cmd>> =
        (0..60).map(|at| text(Text::data(&format!("{name} {at}"))).into_element()).collect();
    scroll(arrange(Arrangement::Col, lines)).into_element()
}

impl Component for Long {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        tabs(
            &self.page,
            Cmd::Page,
            [
                tab(Text::verbatim("General"), || lines("General")),
                tab(Text::verbatim("Network"), || lines("Network")),
                tab(Text::verbatim("Updates"), || lines("Updates")),
            ],
        )
        .into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Long>) {
        if let Cmd::Page(page) = command {
            self.page = page;
        }
    }
}

#[test]
fn the_next_tabs_page_keeps_nothing_of_the_scroll_of_the_page_before() {
    let mut app = TestApp::showing(Long { page: SettingsPage::General });
    app.settle();
    let top = |app: &mut TestApp, name: &str| app.find(Role::Label, name).place().map(|at| at[1]);
    let first = top(&mut app, "General 0");
    app.scroll(Role::Label, "General 0", Vector::new(0.0, 400.0));
    app.settle();
    assert_ne!(top(&mut app, "General 0"), first, "the page scrolled");
    app.click(Role::Tab, "Network");
    app.settle();
    assert_eq!(top(&mut app, "Network 0"), first, "the next page shows its top");
}

#[test]
fn tabs_that_cannot_be_used_take_no_focus_and_send_nothing() {
    let mut app = app_with(3, true);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Field"));
    app.click(Role::Tab, "Network");
    app.press("Ctrl+Tab");
    assert!(ran().is_empty());
    let tab = app.find(Role::Tab, "Network");
    assert!(!tab.is_enabled());
    assert_eq!(tab.reason(), "The settings are locked");
}

#[test]
fn the_screen_reader_picks_a_tab_with_its_default_action() {
    let mut app = app();
    app.find(Role::Tab, "Updates").perform(crate::access::Action::Default);
    assert_eq!(ran(), vec![Cmd::Page(SettingsPage::Updates)]);
}

#[test]
fn tabs_that_fit_keep_their_own_width() {
    assert!(super::widest_that_fits(&[50.0, 100.0], 150.0).is_infinite());
}

#[test]
fn tabs_that_do_not_fit_cut_the_longest_first() {
    let cap = super::widest_that_fits(&[50.0, 100.0, 200.0], 250.0);
    assert!((cap - 100.0).abs() < 1e-9, "{cap}");
}

#[test]
fn every_tab_stays_inside_a_narrow_window() {
    let mut app = app();
    app.resize(150, 200);
    for name in ["General", "Network", "Updates"] {
        let [left, _, width, _] = app.find(Role::Tab, name).place().expect("a place");
        assert!(left >= 0 && left + width <= 150, "{name} is at {left}, {width} wide");
    }
}
