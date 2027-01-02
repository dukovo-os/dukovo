// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `nav_pane` driven as a person drives it: a sidebar of Settings' pages
//! and one of Files' folders, which the tests click, Tab into, move along
//! with the keys and read back through the screen reader's nodes. The
//! golden images are in `golden`.

use std::cell::RefCell;

use super::{NavItem, nav_group, nav_item, nav_pane, nav_pane_within, nav_section};
use crate::access::Role;
use crate::controls::tests::pixels;
use crate::element::{Element, IntoElement};
use crate::layout::{Length, Point, Rect, Size, scroll};
use crate::style::{ControlSize, Token};
use crate::testing::TestApp;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Direction, Env};
use crate::{
    Attributes, CommandArg, CommandState, Commands, Component, Cx, Idiom, SetsValue, Text, row,
    text,
};

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
pub(super) enum Spot {
    Network,
    Display,
    Sound,
    Documents,
    Projects,
    Reports,
    Music,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cmd {
    Go(Spot),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        "places.go"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Go to"))
    }
}

impl SetsValue<Spot> for Cmd {
    fn with_value(self, value: Spot) -> Cmd {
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

/// Which pane a window has.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    /// Settings: two sections of pages.
    Pages,
    /// Files: a folder with folders inside it, and one beside it.
    Folders,
    /// Settings: two groups of pages and a page beside them.
    Groups,
    /// A window's few pages, in large rows.
    Large,
    /// The same with pictures of the app's own in place of the icons.
    Drawn,
    /// The groups in a scroll that is this high.
    Scrolled(f64),
    /// The groups, one open at a time.
    OneGroup,
}

/// The groups of pages of `Kind::Groups`.
fn groups() -> [NavItem<Spot>; 3] {
    let page = |name: &'static str, spot| nav_item("go-home", Text::verbatim(name), spot);
    [
        nav_group(
            "computer",
            Text::verbatim("System"),
            [page("Network", Spot::Network), page("Display", Spot::Display)],
        ),
        nav_group(
            "folder",
            Text::verbatim("Library"),
            [
                page("Documents", Spot::Documents),
                page("Projects", Spot::Projects),
                page("Reports", Spot::Reports),
            ],
        ),
        page("Music", Spot::Music),
    ]
}

pub(super) struct Window {
    pub(super) kind: Kind,
    pub(super) place: Spot,
    pub(super) locked: bool,
}

impl Component for Window {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let pane = match self.kind {
            Kind::Pages => nav_pane(
                &self.place,
                Cmd::Go,
                [
                    nav_item("go-home", Text::verbatim("Network"), Spot::Network),
                    nav_section(
                        Text::verbatim("Devices"),
                        [
                            nav_item("go-home", Text::verbatim("Display"), Spot::Display),
                            // One of its devices is shown.
                            nav_item("go-home", Text::verbatim("Sound"), Spot::Sound).deeper(true),
                        ],
                    ),
                ],
            )
            .into_element(),
            Kind::Folders => nav_pane(
                &self.place,
                Cmd::Go,
                [
                    nav_item("go-home", Text::verbatim("Documents"), Spot::Documents).children([
                        nav_item("go-home", Text::verbatim("Projects"), Spot::Projects),
                        nav_item("go-home", Text::verbatim("Reports"), Spot::Reports),
                    ]),
                    nav_item("go-home", Text::verbatim("Music"), Spot::Music),
                ],
            )
            .into_element(),
            Kind::Groups => nav_pane(&self.place, Cmd::Go, groups()).into_element(),
            Kind::OneGroup => {
                nav_pane(&self.place, Cmd::Go, groups()).one_group_at_a_time().into_element()
            }
            Kind::Large => {
                let page = |name, spot| nav_item("go-home", Text::verbatim(name), spot);
                let pages = [
                    page("Network", Spot::Network),
                    page("Display", Spot::Display),
                    page("Sound", Spot::Sound),
                ];
                nav_pane(&self.place, Cmd::Go, pages).control_size(ControlSize::Large)
            }
            Kind::Drawn => {
                let page = |name, spot: Spot, color| {
                    nav_item("go-home", Text::verbatim(name), spot).icon_drawn(
                        &color,
                        move |painter, cx| {
                            let size = cx.size();
                            let third = Size::new(size.width * 0.4, size.height);
                            let left = if cx.right_to_left() { size.width * 0.6 } else { 0.0 };
                            let whole = Rect::new(Point::default(), size);
                            painter.fill(&whole, cx.color(Token::Muted));
                            painter.fill(&Rect::new(Point::new(left, 0.0), third), cx.color(color));
                        },
                    )
                };
                let pages = [
                    page("Network", Spot::Network, Token::Accent),
                    page("Display", Spot::Display, Token::Highlight),
                ];
                nav_pane(&self.place, Cmd::Go, pages).control_size(ControlSize::Large)
            }
            Kind::Scrolled(height) => {
                scroll(nav_pane_within(height, &self.place, Cmd::Go, groups())).into_element()
            }
        };
        row![pane.width(Length::Fixed(176.0)), text(Text::verbatim("Content"))].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Window>) {
        let Cmd::Go(place) = command.clone();
        RAN.with_borrow_mut(|ran| ran.push(command));
        self.place = place;
    }

    fn command_state(&self, _command: &Cmd) -> CommandState {
        if self.locked {
            CommandState::unavailable(Text::verbatim("The settings are locked"))
        } else {
            CommandState::available()
        }
    }
}

pub(super) fn app_of(kind: Kind, place: Spot) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    TestApp::showing(Window { kind, place, locked: false })
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

#[test]
fn a_middle_press_on_a_row_sends_its_command_and_chooses_nothing() {
    struct Aside;
    impl Component for Aside {
        type Command = Cmd;

        fn view(&self) -> Element<Cmd> {
            let row = |name: &'static str, spot| nav_item("go-home", Text::verbatim(name), spot);
            let rows = [row("Network", Spot::Network), row("Display", Spot::Display)];
            nav_pane(&Spot::Network, Cmd::Go, rows).on_middle_press(Cmd::Go).into_element()
        }

        fn run(&mut self, command: Cmd, _cx: &mut Cx<Aside>) {
            RAN.with_borrow_mut(|ran| ran.push(command));
        }
    }
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Aside);
    app.middle_click(Role::ListItem, "Display");
    app.settle();
    assert_eq!(ran(), [Cmd::Go(Spot::Display)]);
}

#[test]
fn a_pane_of_pages_is_a_pane_holding_a_list() {
    let mut app = app_of(Kind::Pages, Spot::Network);
    app.expect(Role::Pane, "");
    app.expect(Role::List, "Pages");
    for name in ["Network", "Display", "Sound"] {
        app.expect(Role::ListItem, name);
    }
    app.expect(Role::Heading, "Devices");
}

#[test]
fn a_row_is_as_high_as_its_icon_where_controls_are_large() {
    let mut app = app_of(Kind::Pages, Spot::Network);
    app.set_idiom(Idiom::Couch);
    let mut top = |name| app.find(Role::ListItem, name).place().expect("a place")[1];
    assert!(top("Sound") - top("Display") >= 24, "{} {}", top("Sound"), top("Display"));
}

#[test]
fn large_rows_stand_a_step_apart_and_large_text_makes_them_higher() {
    let step = |app: &mut TestApp| {
        let mut top = |name| app.find(Role::ListItem, name).place().expect("a place")[1];
        top("Sound") - top("Display")
    };
    let mut app = app_of(Kind::Large, Spot::Network);
    assert_eq!(step(&mut app), 36);
    app.set_text_size(200);
    assert_eq!(step(&mut app), 72);
    app.press("Tab");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Display"));
    app.press("Enter");
    assert!(app.find(Role::ListItem, "Display").is_selected());
}

#[test]
fn the_row_of_the_value_is_marked_and_the_others_are_not() {
    let mut app = app_of(Kind::Pages, Spot::Display);
    assert!(app.find(Role::ListItem, "Display").is_selected());
    assert!(!app.find(Role::ListItem, "Network").is_selected());
    assert!(!app.find(Role::ListItem, "Sound").is_selected());
}

#[test]
fn rows_read_their_place_among_the_rows_that_can_be_chosen() {
    let mut app = app_of(Kind::Pages, Spot::Network);
    assert_eq!(app.find(Role::ListItem, "Network").position(), Some((1, 3)));
    assert_eq!(app.find(Role::ListItem, "Sound").position(), Some((3, 3)));
}

#[test]
fn a_press_on_a_row_sends_the_command_for_its_value_and_marks_it() {
    let mut app = app_of(Kind::Pages, Spot::Network);
    app.click(Role::ListItem, "Sound");
    assert_eq!(ran(), vec![Cmd::Go(Spot::Sound)]);
    assert!(app.find(Role::ListItem, "Sound").is_selected());
    assert!(!app.find(Role::ListItem, "Network").is_selected());
}

#[test]
fn a_press_on_the_marked_row_sends_nothing() {
    let mut app = app_of(Kind::Pages, Spot::Network);
    app.click(Role::ListItem, "Network");
    assert!(ran().is_empty());
}

#[test]
fn a_press_on_the_marked_row_goes_back_to_its_page_from_a_deeper_one() {
    let mut app = app_of(Kind::Pages, Spot::Sound);
    assert!(app.find(Role::ListItem, "Sound").is_selected());
    app.click(Role::ListItem, "Sound");
    assert_eq!(ran(), vec![Cmd::Go(Spot::Sound)]);
}

#[test]
fn the_pane_is_one_stop_and_the_arrows_move_among_its_rows() {
    let mut app = app_of(Kind::Pages, Spot::Network);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Network"));
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Display"), "a header is no stop");
    app.press("Down");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Sound"), "the arrow stops at the last row");
    app.press("Up");
    assert_eq!(focused(&mut app).as_deref(), Some("Display"));
    app.press("End");
    assert_eq!(focused(&mut app).as_deref(), Some("Sound"));
    app.press("Home");
    assert_eq!(focused(&mut app).as_deref(), Some("Network"));
    assert!(ran().is_empty(), "arrows move without choosing");
}

#[test]
fn enter_and_space_choose_the_row_the_keys_are_on() {
    let mut app = app_of(Kind::Pages, Spot::Network);
    app.press("Tab");
    app.press("Down");
    app.press("Enter");
    assert_eq!(ran(), vec![Cmd::Go(Spot::Display)]);
    app.press("Down");
    app.press("Space");
    assert_eq!(ran(), vec![Cmd::Go(Spot::Sound)]);
}

#[test]
fn the_screen_reader_chooses_a_row_with_its_default_action() {
    let mut app = app_of(Kind::Pages, Spot::Network);
    app.find(Role::ListItem, "Display").perform(crate::access::Action::Default);
    assert_eq!(ran(), vec![Cmd::Go(Spot::Display)]);
}

#[test]
fn a_pane_that_cannot_be_used_takes_no_focus_and_sends_nothing() {
    let mut app =
        TestApp::showing(Window { kind: Kind::Pages, place: Spot::Network, locked: true });
    app.press("Tab");
    assert_eq!(focused(&mut app), None);
    app.click(Role::ListItem, "Sound");
    assert!(ran().is_empty());
    let row = app.find(Role::ListItem, "Sound");
    assert!(!row.is_enabled());
    assert_eq!(row.reason(), "The settings are locked");
}

#[test]
fn a_pane_with_rows_inside_rows_is_a_tree_of_items_that_open() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    app.expect(Role::Tree, "");
    assert!(app.find(Role::TreeItem, "Documents").is_expanded());
    app.expect(Role::TreeItem, "Projects");
    app.expect(Role::TreeItem, "Music");
}

#[test]
fn left_closes_an_open_row_and_takes_its_rows_out_of_the_pane() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    app.press("Tab");
    app.press("Home");
    assert_eq!(focused(&mut app).as_deref(), Some("Documents"));
    app.press("Left");
    assert!(!app.find(Role::TreeItem, "Documents").is_expanded());
    app.expect_none(Role::TreeItem, "Projects");
    assert!(ran().is_empty(), "opening and closing choose nothing");
}

#[test]
fn right_opens_a_closed_row_and_a_second_right_moves_into_it() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    app.press("Tab");
    app.press("Home");
    app.press("Left");
    app.press("Right");
    assert!(app.find(Role::TreeItem, "Documents").is_expanded());
    app.expect(Role::TreeItem, "Reports");
    app.press("Right");
    assert_eq!(focused(&mut app).as_deref(), Some("Projects"));
}

#[test]
fn left_on_a_row_inside_another_goes_to_the_row_it_is_in() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    app.press("Tab");
    app.press("Home");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Projects"));
    app.press("Left");
    assert_eq!(focused(&mut app).as_deref(), Some("Documents"));
}

#[test]
fn rows_read_their_level_in_a_tree() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    assert_eq!(app.find(Role::TreeItem, "Documents").level(), Some(1));
    assert_eq!(app.find(Role::TreeItem, "Projects").level(), Some(2));
}

#[test]
fn a_tree_row_reads_its_place_among_its_siblings() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    assert_eq!(app.find(Role::TreeItem, "Documents").position(), Some((1, 2)));
    assert_eq!(app.find(Role::TreeItem, "Projects").position(), Some((1, 2)));
    assert_eq!(app.find(Role::TreeItem, "Reports").position(), Some((2, 2)));
    assert_eq!(app.find(Role::TreeItem, "Music").position(), Some((2, 2)));
}

#[test]
fn a_press_on_the_chevron_opens_and_closes_without_choosing() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    let [left, top, _, height] = app.find(Role::TreeItem, "Documents").place().expect("a place");
    app.press_at((f64::from(left + 10), f64::from(top + height / 2)));
    assert!(!app.find(Role::TreeItem, "Documents").is_expanded());
    assert!(ran().is_empty());
}

#[test]
fn which_rows_are_closed_lasts_while_the_view_changes() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    app.press("Tab");
    app.press("Home");
    app.press("Left");
    app.click(Role::TreeItem, "Music");
    app.click(Role::TreeItem, "Documents");
    assert_eq!(ran(), vec![Cmd::Go(Spot::Documents)]);
    assert!(!app.find(Role::TreeItem, "Documents").is_expanded());
}

#[test]
fn in_a_right_to_left_window_the_left_arrow_opens_a_row() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    app.set_direction(Direction::RightToLeft);
    app.press("Tab");
    app.press("Home");
    app.press("Right");
    assert!(!app.find(Role::TreeItem, "Documents").is_expanded(), "Right closes in RTL");
    app.press("Left");
    assert!(app.find(Role::TreeItem, "Documents").is_expanded());
}

#[test]
fn the_screen_reader_opens_and_closes_a_row() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    app.find(Role::TreeItem, "Documents").perform(crate::access::Action::Collapse);
    app.expect_none(Role::TreeItem, "Reports");
    app.find(Role::TreeItem, "Documents").perform(crate::access::Action::Expand);
    app.expect(Role::TreeItem, "Reports");
}

#[test]
fn a_pane_of_more_rows_than_it_holds_leaves_the_rest_out_and_logs_it_once() {
    let rows: Vec<_> = (0..super::MOST_ROWS + 5)
        .map(|_| nav_item("go-home", Text::verbatim("Row"), Spot::Music))
        .collect();
    crate::log::take();
    let pane: Element<Cmd> = nav_pane(&Spot::Music, Cmd::Go, rows).into_element();
    let list = &pane.node.children[0];
    assert_eq!(list.children.len(), super::MOST_ROWS);
    let written = crate::log::take();
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(written[0].contains("at most"), "{written:?}");
}

/// A pane of folders which a drive can appear above, and whose Music
/// folder can gain folders of its own.
#[derive(Default)]
struct Drives {
    mounted: bool,
    nested: bool,
}

impl Component for Drives {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let drive =
            self.mounted.then(|| nav_item("go-home", Text::verbatim("Network"), Spot::Network));
        let inside =
            self.nested.then(|| nav_item("go-home", Text::verbatim("Reports"), Spot::Reports));
        let music = nav_item("go-home", Text::verbatim("Music"), Spot::Music).children(inside);
        let documents = nav_item("go-home", Text::verbatim("Documents"), Spot::Documents);
        let items = drive.into_iter().chain([documents, music]);
        // Scrolled across, the pane is as wide as its widest row.
        crate::layout::scroll(nav_pane(&Spot::Documents, Cmd::Go, items))
            .horizontal()
            .into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Drives>) {
        match command {
            Cmd::Go(Spot::Display) => self.mounted = true,
            Cmd::Go(Spot::Sound) => self.nested = true,
            command => RAN.with_borrow_mut(|ran| ran.push(command)),
        }
    }
}

fn drives() -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Drives::default());
    app.press("Tab");
    app.press("Down");
    app
}

#[test]
fn the_keys_stay_on_their_row_when_a_row_appears_above_it() {
    let mut app = drives();
    assert_eq!(focused(&mut app).as_deref(), Some("Music"));
    app.run(Cmd::Go(Spot::Display));
    app.settle();
    assert_eq!(focused(&mut app).as_deref(), Some("Music"));
    app.press("Enter");
    assert_eq!(ran(), [Cmd::Go(Spot::Music)]);
}

#[test]
fn a_list_that_becomes_a_tree_makes_room_for_the_chevrons() {
    let mut app = drives();
    let width = |app: &mut TestApp, role| app.find(role, "Documents").place().expect("a row")[2];
    let listed = width(&mut app, Role::ListItem);
    app.run(Cmd::Go(Spot::Sound));
    app.settle();
    app.expect(Role::TreeItem, "Music");
    assert!(width(&mut app, Role::TreeItem) > listed, "the rows are as wide as before");
}

#[test]
fn a_page_reads_its_place_in_its_group() {
    let mut app = app_of(Kind::Groups, Spot::Projects);
    app.resize(320, 260);
    let page = app.find(Role::TreeItem, "Projects");
    assert_eq!(page.description(), "page 2 of 3 in Library");
    assert!(page.is_selected());
    assert_eq!(app.find(Role::TreeItem, "Music").description(), "");
}

#[test]
fn every_group_is_open_while_the_whole_tree_fits_and_else_the_one_of_the_page_shown() {
    let mut app = app_of(Kind::Groups, Spot::Projects);
    app.resize(320, 260);
    app.expect(Role::TreeItem, "Network");
    app.resize(320, 180);
    app.expect_none(Role::TreeItem, "Network");
    app.expect(Role::TreeItem, "Reports");
}

#[test]
fn a_pane_in_a_scroll_goes_by_the_height_it_is_told() {
    let mut app = app_of(Kind::Scrolled(120.0), Spot::Network);
    app.resize(320, 120);
    app.expect(Role::TreeItem, "Display");
    app.expect_none(Role::TreeItem, "Reports");
}

#[test]
fn a_pane_in_a_scroll_keeps_its_groups_open_while_most_of_it_shows() {
    let mut app = app_of(Kind::Scrolled(180.0), Spot::Network);
    app.resize(320, 180);
    app.expect(Role::TreeItem, "Display");
    app.expect(Role::TreeItem, "Reports");
}

#[test]
fn a_press_opens_and_closes_a_group_and_it_stays_so() {
    let mut app = app_of(Kind::Groups, Spot::Projects);
    app.resize(320, 260);
    app.click(Role::TreeItem, "System");
    app.expect_none(Role::TreeItem, "Network");
    app.click(Role::TreeItem, "Music");
    app.expect_none(Role::TreeItem, "Network");
    app.click(Role::TreeItem, "System");
    app.resize(320, 180);
    app.expect(Role::TreeItem, "Network");
    app.expect_none(Role::TreeItem, "Reports");
    assert_eq!(ran(), [Cmd::Go(Spot::Music)], "a group shows no page");
}

#[test]
fn the_group_of_the_page_shown_does_not_close() {
    let mut app = app_of(Kind::Groups, Spot::Projects);
    app.resize(320, 260);
    app.click(Role::TreeItem, "Library");
    app.expect(Role::TreeItem, "Reports");
    app.click(Role::TreeItem, "Music");
    app.click(Role::TreeItem, "Library");
    app.expect_none(Role::TreeItem, "Reports");
}

#[test]
fn right_and_left_open_and_close_a_group_and_enter_shows_a_page() {
    let mut app = app_of(Kind::Groups, Spot::Music);
    app.resize(320, 260);
    app.press("Tab");
    app.press("Home");
    assert_eq!(focused(&mut app).as_deref(), Some("System"));
    app.press("Left");
    app.expect_none(Role::TreeItem, "Network");
    app.press("Right");
    app.press("Right");
    assert_eq!(focused(&mut app).as_deref(), Some("Network"));
    app.press("Enter");
    assert_eq!(ran(), [Cmd::Go(Spot::Network)]);
    app.press("Left");
    assert_eq!(focused(&mut app).as_deref(), Some("System"));
    app.press("Enter");
    app.expect(Role::TreeItem, "Network");
}

#[test]
fn the_page_that_is_gone_to_looks_as_if_the_pane_had_opened_on_it() {
    let size = Size::new(320.0, 260.0);
    let shows = |window: &mut WindowTree, place: Spot| {
        let pane: Element<Cmd> = nav_pane(&place, Cmd::Go, groups()).into_element();
        window.show(&pane.node);
        window.layout(size);
    };
    let mut fresh = WindowTree::new(Env::for_tests());
    shows(&mut fresh, Spot::Reports);
    let mut moved = WindowTree::new(Env::for_tests());
    shows(&mut moved, Spot::Projects);
    let before = pixels(&mut moved, 320, 260);
    shows(&mut moved, Spot::Reports);
    let after = pixels(&mut moved, 320, 260);
    assert_ne!(after, before);
    assert!(after == pixels(&mut fresh, 320, 260), "the names have the weights of the new place");
}

#[test]
fn a_press_on_a_group_closes_the_one_that_was_opened_before_it() {
    let mut app = app_of(Kind::OneGroup, Spot::Music);
    app.resize(320, 260);
    app.expect_none(Role::TreeItem, "Network");
    app.click(Role::TreeItem, "System");
    app.expect(Role::TreeItem, "Network");
    app.click(Role::TreeItem, "Library");
    app.expect(Role::TreeItem, "Reports");
    app.expect_none(Role::TreeItem, "Network");
    app.click(Role::TreeItem, "Library");
    app.expect_none(Role::TreeItem, "Reports");
    assert!(ran().is_empty(), "a group shows no page");
}

#[test]
fn a_group_opened_with_its_arrow_stays_open_when_another_is_pressed() {
    let mut app = app_of(Kind::OneGroup, Spot::Music);
    app.resize(320, 260);
    app.press("Tab");
    app.press("Home");
    app.press("Right");
    app.click(Role::TreeItem, "Library");
    app.expect(Role::TreeItem, "Network");
    app.expect(Role::TreeItem, "Reports");
}

#[test]
fn the_group_of_the_page_gone_to_opens_and_may_be_closed() {
    let mut app = app_of(Kind::OneGroup, Spot::Projects);
    app.resize(320, 260);
    app.expect(Role::TreeItem, "Projects");
    app.click(Role::TreeItem, "Library");
    app.expect_none(Role::TreeItem, "Projects");
}

#[test]
fn a_letter_goes_on_to_the_next_row_that_begins_with_it() {
    let mut app = app_of(Kind::OneGroup, Spot::Music);
    app.resize(320, 260);
    app.press("Tab");
    app.press("Home");
    app.press("l");
    assert_eq!(focused(&mut app).as_deref(), Some("Library"));
    app.press("m");
    assert_eq!(focused(&mut app).as_deref(), Some("Music"));
    app.press("s");
    assert_eq!(focused(&mut app).as_deref(), Some("System"));
}
