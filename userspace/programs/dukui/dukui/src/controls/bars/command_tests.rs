// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `command_bar!` driven as a person drives it: a window of Files' bar
//! that the tests narrow and widen, tab into, arrow along, press the
//! shortcuts of and arrange from its context menu, and read back through
//! the screen reader's nodes. The golden images are in `golden`.

use std::cell::RefCell;

use super::KeepVisible;
use crate::access::Role;
use crate::controls::menu::item;
use crate::controls::menu::{
    Menu, check_item, radio_items, radio_items_of, separator, submenu, submenu_of,
};
use crate::element::{Element, IntoElement};
use crate::testing::{Ending, TestApp};
use crate::window_tree::env::Direction;
use crate::{
    App, Attributes, CommandArg, CommandState, Commands, Component, Cx, SetsValue, Text, button,
    col, command_bar, menu,
};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cmd {
    NewFolder,
    Organize,
    Share,
    Print,
    Rename,
    Delete,
    Pin(bool),
    Help,
    Open(u32),
}

crate::command::shows_standard!(Cmd);

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::NewFolder => "files.new-folder",
            Cmd::Organize => "files.organize",
            Cmd::Share => "files.share",
            Cmd::Print => "files.print",
            Cmd::Rename => "files.rename",
            Cmd::Delete => "files.delete",
            Cmd::Pin(_) => "files.pin",
            Cmd::Help => "files.help",
            Cmd::Open(_) => "files.open",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::NewFolder => Attributes::new().shortcuts(&["Ctrl+Shift+N"]),
            Cmd::Print => Attributes::new().shortcuts(&["Ctrl+P"]),
            Cmd::Delete => Attributes::new().icon("document-save"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::NewFolder => "New folder",
            Cmd::Organize => "Organize",
            Cmd::Share => "Share with",
            Cmd::Print => "Print",
            Cmd::Rename => "Rename",
            Cmd::Delete => "Delete",
            Cmd::Pin(_) => "Pin",
            Cmd::Help => "Help",
            Cmd::Open(_) => "Open",
        }))
    }
}

impl SetsValue<bool> for Cmd {
    fn with_value(self, value: bool) -> Cmd {
        match self {
            Cmd::Pin(_) => Cmd::Pin(value),
            other => panic!("{other:?} has no value field"),
        }
    }
}

thread_local! {
    /// The commands the window ran, in order.
    static RAN: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn ran() -> Vec<Cmd> {
    RAN.with_borrow_mut(std::mem::take)
}

/// How a window's bar is made.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Shape {
    /// Every entry is the app's, none kept.
    Plain,
    /// Help stays in the bar.
    KeepHelp,
    /// Labels too long to keep, all kept.
    Overfull,
    /// Customizable, with Share and Print offered beside the others.
    Customizable,
    /// A line between groups, and a check item.
    Lines,
    /// Customizable, with a check item and an entry whose command names
    /// the folder that shows.
    CustomizableChanging,
    /// Customizable, with a line after the first entry.
    CustomizableLines,
    /// Menus among the entries, an icon that stands for its label, and
    /// Pin and a menu at the bar's end, which are kept.
    Menus,
    /// A menu first, and Delete and Help at the end.
    Ends,
}

pub(super) struct Files {
    pub(super) shape: Shape,
    pub(super) name: &'static str,
    /// Whether Pin is on.
    pub(super) pinned: bool,
    /// The folder that shows, which Open names.
    pub(super) folder: u32,
}

impl Files {
    #[allow(clippy::unused_self)]
    fn made(&self) -> Menu<Cmd> {
        crate::context_menu![item(Cmd::NewFolder), item(Cmd::Rename)]
    }
}

impl Component for Files {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let bar = match self.shape {
            Shape::Plain => command_bar![
                item(Cmd::NewFolder),
                item(Cmd::Organize),
                item(Cmd::Share),
                item(Cmd::Print),
                item(Cmd::Rename),
                item(Cmd::Delete),
                item(Cmd::Help),
            ]
            .into_element(),
            Shape::KeepHelp => command_bar![
                item(Cmd::NewFolder),
                item(Cmd::Organize),
                item(Cmd::Share),
                item(Cmd::Print),
                item(Cmd::Rename),
                item(Cmd::Delete),
                item(Cmd::Help).keep_visible(),
            ]
            .into_element(),
            Shape::Overfull => command_bar![
                item(Cmd::NewFolder).keep_visible(),
                item(Cmd::Organize).keep_visible(),
                item(Cmd::Share).keep_visible(),
                item(Cmd::Print).keep_visible(),
                item(Cmd::Rename).keep_visible(),
                item(Cmd::Delete).keep_visible(),
                item(Cmd::Help),
            ]
            .into_element(),
            Shape::Customizable => {
                command_bar![item(Cmd::NewFolder), item(Cmd::Organize), item(Cmd::Rename),]
                    .customizable(self.name)
                    .optional([item(Cmd::Share), item(Cmd::Print)])
                    .into_element()
            }
            Shape::CustomizableChanging => command_bar![
                item(Cmd::NewFolder),
                check_item(self.pinned, Cmd::Pin),
                item(Cmd::Open(self.folder)),
            ]
            .customizable(self.name)
            .into_element(),
            Shape::CustomizableLines => command_bar![
                item(Cmd::NewFolder),
                separator(),
                item(Cmd::Organize),
                item(Cmd::Rename),
            ]
            .customizable(self.name)
            .into_element(),
            Shape::Lines => command_bar![
                item(Cmd::NewFolder),
                separator(),
                check_item(false, Cmd::Pin),
                item(Cmd::Organize),
                separator(),
                item(Cmd::Delete),
                item(Cmd::Help),
            ]
            .into_element(),
            Shape::Menus => command_bar![
                submenu(Text::verbatim("New"), Files::made),
                item(Cmd::Organize),
                item(Cmd::Delete).icon_only(),
                item(Cmd::Share),
                submenu(Text::verbatim("Copies"), Files::made).icon("document-save"),
            ]
            .end([
                check_item(self.pinned, Cmd::Pin).keep_visible(),
                submenu(Text::verbatim("Views"), Files::made)
                    .icon("document-save")
                    .icon_only()
                    .keep_visible(),
            ])
            .into_element(),
            Shape::Ends => command_bar![
                submenu(Text::verbatim("Folder"), |_: &Files| Files::folder_menu()),
                item(Cmd::Organize),
                item(Cmd::Share),
            ]
            .end([item(Cmd::Delete), item(Cmd::Help)])
            .into_element(),
        };
        col![bar].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Files>) {
        match command {
            Cmd::Pin(on) => self.pinned = on,
            Cmd::Open(folder) => self.folder = folder + 1,
            _ => {}
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }

    fn command_state(&self, command: &Cmd) -> CommandState {
        match command {
            Cmd::Delete => CommandState::unavailable(Text::verbatim("Nothing is selected")),
            _ => CommandState::available(),
        }
    }
}

impl Files {
    fn folder_menu() -> Menu<Cmd> {
        menu![Text::verbatim("Folder"), item(Cmd::NewFolder), item(Cmd::Rename)]
    }
}

pub(super) fn app_of(shape: Shape) -> TestApp {
    app_named(shape, "files")
}

pub(super) fn app_named(shape: Shape, name: &'static str) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    TestApp::showing(Files { shape, name, pinned: false, folder: 0 })
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

/// The names of the entries the bar shows now, in the order the screen
/// reader reaches them, which is the order of the bar's children.
fn shown(app: &mut TestApp) -> Vec<String> {
    let id = app.find(Role::Toolbar, "").id();
    let tree = app.tree();
    let bar = tree.node(id).expect("the bar's node");
    let found: Vec<(i32, String)> = bar
        .children
        .iter()
        .filter_map(|child| tree.node(*child))
        .filter(|node| !node.name.is_empty())
        .filter_map(|node| Some((node.at?[0], node.name.clone())))
        .collect();
    let mut across: Vec<i32> = found.iter().map(|(x, _)| *x).collect();
    across.sort_unstable();
    let reading: Vec<i32> = found.iter().map(|(x, _)| *x).collect();
    assert!(
        reading == across || reading.iter().rev().eq(across.iter()),
        "the reader's order is the bar's: {found:?}"
    );
    found.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn every_entry_shows_in_a_bar_with_room() {
    let mut app = app_of(Shape::Plain);
    assert_eq!(
        shown(&mut app),
        ["New folder", "Organize", "Share with", "Print", "Rename", "Delete", "Help"]
    );
    app.expect_none(Role::PopupButton, "More");
}

#[test]
fn entries_leave_from_the_end_into_more_as_the_window_narrows() {
    let mut app = app_of(Shape::Plain);
    app.resize(420, 200);
    let kept = shown(&mut app);
    assert!(kept.len() < 7, "{kept:?}");
    assert_eq!(
        kept[..kept.len() - 1],
        ["New folder", "Organize", "Share with", "Print", "Rename", "Delete", "Help"]
            [..kept.len() - 1]
    );
    assert_eq!(kept.last().map(String::as_str), Some("More"));
    app.resize(250, 200);
    let fewer = shown(&mut app);
    assert!(fewer.len() < kept.len(), "{fewer:?} after {kept:?}");
}

#[test]
fn the_entries_that_left_are_in_the_more_menu_in_their_order() {
    let mut app = app_of(Shape::Plain);
    app.resize(300, 300);
    let names = shown(&mut app);
    let left = 7 - (names.len() - 1);
    assert!(left > 0, "{names:?}");
    app.click(Role::PopupButton, "More");
    let all = ["New folder", "Organize", "Share with", "Print", "Rename", "Delete", "Help"];
    let menu = app.find(Role::Menu, "").items();
    assert_eq!(menu, all[7 - left..], "the menu holds what left, in the bar's order");
}

#[test]
fn entries_come_back_in_order_as_the_window_grows() {
    let mut app = app_of(Shape::Plain);
    app.resize(300, 300);
    let narrow = shown(&mut app).len();
    app.resize(420, 300);
    let wider = shown(&mut app).len();
    app.resize(900, 300);
    let wide = shown(&mut app);
    assert!(wider > narrow, "{wider} after {narrow}");
    assert_eq!(wide.len(), 7, "{wide:?}");
    assert_eq!(wide[0], "New folder");
    assert_eq!(wide[6], "Help");
}

#[test]
fn an_entry_that_was_kept_stays_while_the_others_leave() {
    let mut app = app_of(Shape::KeepHelp);
    app.resize(300, 300);
    let names = shown(&mut app);
    assert!(names.contains(&"Help".to_owned()), "{names:?}");
    assert_eq!(names.last().map(String::as_str), Some("More"));
    assert!(!names.contains(&"Delete".to_owned()), "{names:?}");
}

#[test]
fn kept_entries_with_no_room_leave_after_the_others_so_that_more_always_shows() {
    let all = ["New folder", "Organize", "Share with", "Print", "Rename", "Delete"];
    for (shape, width) in [(Shape::Overfull, 260), (Shape::KeepHelp, 90)] {
        let mut app = app_of(shape);
        app.resize(width, 300);
        let mut names = shown(&mut app);
        assert_eq!(names.pop().as_deref(), Some("More"), "{names:?}");
        let [left, _, wide, _] = app.find(Role::PopupButton, "More").place().expect("it shows");
        assert!(
            u32::try_from(left + wide).unwrap() <= width,
            "all of More is in the bar: {left}, {wide}"
        );
        app.click(Role::PopupButton, "More");
        names.extend(app.find(Role::Menu, "").items());
        assert_eq!(names[..6], all, "each is in the bar or in the menu, in its order");
    }
}

#[test]
fn the_entries_of_the_end_are_at_the_end_and_leave_first() {
    let mut app = app_of(Shape::Ends);
    app.resize(700, 200);
    assert_eq!(shown(&mut app), ["Folder", "Organize", "Share with", "Delete", "Help"]);
    let mut place = |name| app.find(Role::Button, name).place().expect("it is shown");
    let ([share, _, wide, _], [delete, ..]) = (place("Share with"), place("Delete"));
    assert!(delete > share + wide + 200, "the room is before {delete}");
    let [help, _, wide, _] = place("Help");
    assert!((693..=695).contains(&(help + wide)), "the last one ends at the edge: {help}, {wide}");
    app.resize(330, 200);
    assert_eq!(shown(&mut app), ["Folder", "Organize", "Share with", "More"]);
}

#[test]
fn a_menu_of_the_bar_opens_and_its_command_runs() {
    let mut app = app_of(Shape::Ends);
    app.click(Role::PopupButton, "Folder");
    app.click(Role::MenuItem, "Rename");
    assert_eq!(ran(), [Cmd::Rename]);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Folder"), "it is a stop of the bar's");
    app.press("Right");
    assert_eq!(focused(&mut app).as_deref(), Some("Organize"));
}

#[test]
fn a_menu_that_left_the_bar_is_in_the_more_menu() {
    let mut app = app_of(Shape::Ends);
    app.resize(90, 300);
    assert_eq!(shown(&mut app), ["More"]);
    app.click(Role::PopupButton, "More");
    app.click(Role::MenuItem, "Folder");
    app.click(Role::MenuItem, "New folder");
    assert_eq!(ran(), [Cmd::NewFolder]);
}

#[test]
fn a_command_in_more_runs_when_it_is_picked() {
    let mut app = app_of(Shape::Plain);
    app.resize(250, 300);
    app.click(Role::PopupButton, "More");
    app.click(Role::MenuItem, "Help");
    assert_eq!(ran(), vec![Cmd::Help]);
}

#[test]
fn a_command_that_left_the_bar_keeps_its_shortcut() {
    let mut app = app_of(Shape::Plain);
    app.resize(250, 300);
    app.expect_none(Role::Button, "Print");
    app.press("Ctrl+P");
    assert_eq!(ran(), vec![Cmd::Print]);
}

#[test]
fn a_bar_of_kept_entries_that_cannot_fit_warns_once_in_the_log() {
    crate::log::take();
    let mut app = app_of(Shape::Overfull);
    app.settle();
    app.resize(300, 200);
    app.settle();
    let warned: Vec<String> =
        crate::log::take().into_iter().filter(|line| line.contains("keep_visible")).collect();
    assert_eq!(warned.len(), 1, "{warned:?}");
}

#[test]
fn the_bar_is_one_stop_that_the_arrows_move_along() {
    let mut app = app_of(Shape::Plain);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("New folder"));
    app.press("Right");
    assert_eq!(focused(&mut app).as_deref(), Some("Organize"));
    app.press("End");
    assert_eq!(focused(&mut app).as_deref(), Some("Help"));
    app.press("Right");
    assert_eq!(focused(&mut app).as_deref(), Some("Help"), "the arrow stops at the end");
    app.press("Left");
    assert_eq!(focused(&mut app).as_deref(), Some("Rename"), "Delete cannot run: no stop");
    app.press("Home");
    assert_eq!(focused(&mut app).as_deref(), Some("New folder"));
    app.press("Tab");
}

#[test]
fn in_a_right_to_left_window_the_left_arrow_goes_toward_the_end() {
    let mut app = app_of(Shape::Plain);
    app.set_direction(Direction::RightToLeft);
    app.press("Tab");
    app.press("Left");
    assert_eq!(focused(&mut app).as_deref(), Some("Organize"));
}

#[test]
fn the_more_button_is_the_last_stop_of_the_bar() {
    let mut app = app_of(Shape::Plain);
    app.resize(250, 300);
    app.press("Tab");
    app.press("End");
    assert_eq!(focused(&mut app).as_deref(), Some("More"));
    app.press("Down");
    app.press("Enter");
    app.expect(Role::Menu, "");
}

#[test]
fn a_press_on_an_entry_sends_its_command() {
    let mut app = app_of(Shape::Plain);
    app.click(Role::Button, "Rename");
    assert_eq!(ran(), vec![Cmd::Rename]);
}

/// What the person works in, a button here, under a bar with a menu.
struct Work;

impl Component for Work {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let bar = command_bar![
            item(Cmd::Rename),
            submenu_of(Text::verbatim("New"), |new| new.push(item(Cmd::NewFolder))),
        ];
        col![bar, button(Cmd::Share)].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Work>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

#[test]
fn a_press_in_the_bar_leaves_the_keyboard_where_the_person_works() {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Work);
    let there = Some("Share with".to_owned());
    app.click(Role::Button, "Share with");
    assert_eq!(focused(&mut app), there);
    app.click(Role::Button, "Rename");
    assert_eq!(focused(&mut app), there);
    app.click(Role::PopupButton, "New");
    app.press("Escape");
    assert_eq!(focused(&mut app), there, "with the menu closed");
    app.click(Role::PopupButton, "New");
    app.click(Role::MenuItem, "New folder");
    assert_eq!(focused(&mut app), there, "with a line of it chosen");
    assert_eq!(ran(), [Cmd::Share, Cmd::Rename, Cmd::NewFolder]);
}

#[test]
fn space_and_enter_press_the_entry_the_arrows_reached() {
    let mut app = app_of(Shape::Plain);
    app.press("Tab");
    app.press("Space");
    assert_eq!(ran(), vec![Cmd::NewFolder]);
    app.press("Right");
    app.press("Enter");
    assert_eq!(ran(), vec![Cmd::Organize]);
}

#[test]
fn a_command_that_cannot_run_is_dim_with_its_reason_and_takes_no_focus() {
    let mut app = app_of(Shape::Plain);
    app.click(Role::Button, "Delete");
    assert!(ran().is_empty());
    let delete = app.find(Role::Button, "Delete");
    assert!(!delete.is_enabled());
    assert_eq!(delete.reason(), "Nothing is selected");
    app.press("Tab");
    app.press("End");
    app.press("Left");
    assert_eq!(
        focused(&mut app).as_deref(),
        Some("Rename"),
        "Left from Help skips Delete: no stop"
    );
}

#[test]
fn a_check_entry_reads_as_a_toggle_button_with_its_state() {
    let mut app = app_of(Shape::Lines);
    assert!(!app.find(Role::ToggleButton, "Pin").is_checked());
    app.click(Role::ToggleButton, "Pin");
    assert_eq!(ran(), vec![Cmd::Pin(true)]);
}

#[test]
fn the_bar_reads_as_a_toolbar_of_buttons() {
    let mut app = app_of(Shape::Plain);
    app.expect(Role::Toolbar, "");
    for name in ["New folder", "Organize", "Help"] {
        app.expect(Role::Button, name);
    }
}

#[test]
fn a_line_between_groups_goes_with_the_entries_that_leave() {
    let mut app = app_of(Shape::Lines);
    app.resize(150, 300);
    let names = shown(&mut app);
    assert_eq!(names.last().map(String::as_str), Some("More"), "{names:?}");
    app.click(Role::PopupButton, "More");
    let menu = app.find(Role::Menu, "").items();
    assert_ne!(menu.first().map(String::as_str), Some(""), "no line begins the menu: {menu:?}");
}

/// Opens Customize Toolbar over the bar.
fn customize(app: &mut TestApp) {
    app.right_click(Role::Toolbar, "");
    app.click(Role::MenuItem, "Customize Toolbar");
}

#[test]
fn a_bar_with_no_name_has_no_context_menu() {
    let mut app = app_of(Shape::Plain);
    app.right_click(Role::Toolbar, "");
    app.expect_none(Role::MenuItem, "Customize Toolbar");
}

#[test]
fn customize_toolbar_opens_a_dialog_listing_the_entries_shown_and_the_ones_offered() {
    let mut app = app_named(Shape::Customizable, "files-lists");
    customize(&mut app);
    app.expect(Role::Button, "Move Organize up");
    app.expect(Role::Button, "Add Share with");
    app.expect(Role::Button, "Add Print");
    app.expect_none(Role::Button, "Add Rename");
}

#[test]
fn removing_an_entry_takes_it_out_of_the_bar() {
    let mut app = app_named(Shape::Customizable, "files-remove");
    customize(&mut app);
    app.click(Role::Button, "Remove Organize");
    app.click(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["New folder", "Rename"]);
}

#[test]
fn adding_an_offered_entry_puts_it_at_the_end() {
    let mut app = app_named(Shape::Customizable, "files-add");
    customize(&mut app);
    app.click(Role::Button, "Add Print");
    app.click(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["New folder", "Organize", "Rename", "Print"]);
}

#[test]
fn moving_an_entry_changes_the_order_of_the_bar_and_of_the_arrows() {
    let mut app = app_named(Shape::Customizable, "files-order");
    customize(&mut app);
    app.click(Role::Button, "Move Rename up");
    app.click(Role::Button, "Move Rename up");
    app.click(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["Rename", "New folder", "Organize"]);
    let first = app.find(Role::Button, "Rename").place().expect("a place")[0];
    let second = app.find(Role::Button, "New folder").place().expect("a place")[0];
    assert!(first < second);
    let back = focused(&mut app);
    assert_eq!(back.as_deref(), Some("New folder"), "the entry that had it before the dialog");
    app.press("Left");
    assert_eq!(focused(&mut app).as_deref(), Some("Rename"));
    app.press("Right");
    app.press("Right");
    assert_eq!(focused(&mut app).as_deref(), Some("Organize"), "the arrows follow the bar");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Organize"), "Down leaves the bar's order be");
}

#[test]
fn the_keyboard_moves_one_entry_up_twice_from_the_same_button() {
    let mut app = app_named(Shape::Customizable, "files-keys-up");
    customize(&mut app);
    while focused(&mut app).as_deref() != Some("Move Rename up") {
        app.press("Tab");
    }
    app.press("Enter");
    assert_eq!(focused(&mut app).as_deref(), Some("Move Rename up"), "the focus follows the row");
    app.press("Enter");
    app.click(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["Rename", "New folder", "Organize"]);
}

#[test]
fn a_line_in_the_apps_layout_leaves_reset_unavailable_and_is_stepped_over() {
    let mut app = app_named(Shape::CustomizableLines, "files-lines");
    customize(&mut app);
    assert!(!app.find(Role::Button, "Reset").is_enabled(), "the app's own layout shows");
    app.click(Role::Button, "Move Organize up");
    assert!(app.find(Role::Button, "Reset").is_enabled());
    app.click(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["Organize", "New folder", "Rename"]);
}

#[test]
fn reset_puts_the_apps_own_entries_back() {
    let mut app = app_named(Shape::Customizable, "files-reset");
    customize(&mut app);
    app.click(Role::Button, "Remove Organize");
    app.click(Role::Button, "Add Share with");
    app.click(Role::Button, "Reset");
    app.click(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["New folder", "Organize", "Rename"]);
}

#[test]
fn escape_closes_the_dialog_and_keeps_what_was_changed() {
    let mut app = app_named(Shape::Customizable, "files-escape");
    customize(&mut app);
    app.click(Role::Button, "Remove Organize");
    app.press("Escape");
    app.expect_none(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["New folder", "Rename"]);
}

#[test]
fn the_layout_is_there_the_next_time_the_app_runs_under_its_name() {
    let next = |name| {
        let files = move || Files { shape: Shape::Customizable, name, pinned: false, folder: 0 };
        App::new("org.example.files").window(files)
    };
    let mut app = app_named(Shape::Customizable, "files-lasting");
    customize(&mut app);
    app.click(Role::Button, "Remove Organize");
    app.click(Role::Button, "Done");
    let mut again = app.restarted(Ending::Quit, next("files-lasting"));
    assert_eq!(shown(&mut again), ["New folder", "Rename"]);
    let mut other = again.restarted(Ending::Quit, next("files-other"));
    assert_eq!(shown(&mut other), ["New folder", "Organize", "Rename"]);
}

#[test]
fn the_context_menu_opens_from_the_keyboard() {
    let mut app = app_named(Shape::Customizable, "files-key");
    app.press("Tab");
    app.press("Shift+F10");
    app.expect(Role::MenuItem, "Customize Toolbar");
}

#[test]
fn a_customized_bar_keeps_a_check_entry_that_is_toggled() {
    let mut app = app_named(Shape::CustomizableChanging, "files-check");
    customize(&mut app);
    app.click(Role::Button, "Remove New folder");
    app.click(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["Pin", "Open"]);
    app.click(Role::ToggleButton, "Pin");
    app.settle();
    assert_eq!(shown(&mut app), ["Pin", "Open"]);
    assert!(app.find(Role::ToggleButton, "Pin").is_checked());
}

#[test]
fn a_customized_bar_keeps_an_entry_whose_command_names_another_target() {
    let mut app = app_named(Shape::CustomizableChanging, "files-target");
    customize(&mut app);
    app.click(Role::Button, "Move Open up");
    app.click(Role::Button, "Done");
    assert_eq!(shown(&mut app), ["New folder", "Open", "Pin"]);
    app.click(Role::Button, "Open");
    app.click(Role::Button, "Open");
    assert_eq!(ran(), [Cmd::Open(0), Cmd::Open(1)]);
    assert_eq!(shown(&mut app), ["New folder", "Open", "Pin"]);
}

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
pub(super) enum Order {
    Title,
    Date,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Shelve {
    Add,
    Extra,
    Open,
    /// The order of the folder it names.
    Sort(Order, u32),
    /// Brings the entry that is left out at first.
    Grow,
    /// Goes to the next folder.
    Move,
}

impl Commands for Shelve {
    fn id(&self) -> &'static str {
        match self {
            Shelve::Add => "shelf.add",
            Shelve::Extra => "shelf.extra",
            Shelve::Open => "shelf.open",
            Shelve::Sort(..) => "shelf.sort",
            Shelve::Grow => "shelf.grow",
            Shelve::Move => "shelf.move",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Shelve::Add => "Add",
            Shelve::Extra => "Extra",
            Shelve::Open => "Open",
            _ => "Sort",
        }))
    }
}

/// A bar with an entry that is there only once the shelf has grown, and
/// entries whose commands name the folder that shows.
struct Shelf {
    name: &'static str,
    grown: bool,
    folder: u32,
}

impl Component for Shelf {
    type Command = Shelve;

    fn view(&self) -> Element<Shelve> {
        let folder = self.folder;
        command_bar![
            item(Shelve::Add),
            self.grown.then(|| item(Shelve::Extra)),
            separator(),
            item(Shelve::Open),
            radio_items(Order::Title, move |order| Shelve::Sort(order, folder)),
        ]
        .customizable(self.name)
        .into_element()
    }

    fn run(&mut self, command: Shelve, _cx: &mut Cx<Shelf>) {
        match command {
            Shelve::Grow => self.grown = true,
            Shelve::Move => self.folder += 1,
            _ => {}
        }
    }
}

fn shelf(name: &'static str) -> TestApp {
    let mut app = TestApp::showing(Shelf { name, grown: false, folder: 0 });
    app.resize(800, 400);
    app.settle();
    app
}

#[test]
fn an_entry_left_out_while_the_bar_is_arranged_shows_in_its_place_when_it_comes() {
    let mut app = shelf("shelf-absent");
    customize(&mut app);
    app.click(Role::Button, "Move Open up");
    app.click(Role::Button, "Done");
    app.run(Shelve::Grow);
    app.settle();
    let entries = shown(&mut app);
    assert_eq!(entries[..2], ["Open", "Add"], "{entries:?}");
    assert_eq!(entries[2], "Extra", "{entries:?}");
    // The line has no node: it shows as the room it takes between the
    // entries of the two groups.
    let extra = app.find(Role::Button, "Extra").place().expect("a place");
    let next = app.find(Role::ToggleButton, "Title").place().expect("a place");
    assert!(next[0] - (extra[0] + extra[2]) > 4, "the line is gone: {extra:?} {next:?}");
}

#[test]
fn an_entry_the_person_removed_stays_out_of_the_bar() {
    let mut app = shelf("shelf-removed");
    app.run(Shelve::Grow);
    app.settle();
    customize(&mut app);
    app.click(Role::Button, "Remove Extra");
    app.click(Role::Button, "Done");
    app.run(Shelve::Move);
    app.settle();
    let entries = shown(&mut app);
    assert!(!entries.contains(&"Extra".to_owned()), "{entries:?}");
}

#[test]
fn a_radio_item_stays_in_an_arranged_bar_when_its_target_changes() {
    let mut app = shelf("shelf-target");
    customize(&mut app);
    app.click(Role::Button, "Remove Add");
    app.click(Role::Button, "Done");
    let before = shown(&mut app);
    app.run(Shelve::Move);
    app.settle();
    assert_eq!(shown(&mut app), before);
    assert_eq!(before.len(), 3, "{before:?}");
}

#[test]
fn the_choices_of_one_leave_the_bar_together() {
    let mut app = shelf("leaving-shelf");
    let mut counts = Vec::new();
    for width in (60..=400).rev().step_by(10) {
        app.resize(width, 400);
        app.settle();
        counts.push(app.names(Role::ToggleButton).len());
    }
    counts.dedup();
    assert_eq!(counts, [2, 0], "both choices, or none");
}

/// A choice of which one stays in the bar longer than the other.
struct Choices;

impl Component for Choices {
    type Command = Shelve;

    fn view(&self) -> Element<Shelve> {
        let sort = |order| Shelve::Sort(order, 0);
        let choice = |order, label| [(order, Text::verbatim(label))];
        command_bar![
            item(Shelve::Add),
            radio_items_of(Order::Title, choice(Order::Title, "Title"), sort).keep_visible(),
            radio_items_of(Order::Title, choice(Order::Date, "Date"), sort),
        ]
        .into_element()
    }

    fn run(&mut self, _: Shelve, _cx: &mut Cx<Choices>) {}
}

#[test]
fn a_choice_that_is_kept_stays_when_the_others_leave() {
    let mut app = TestApp::showing(Choices);
    let mut shown = Vec::new();
    for width in (60..=400).rev().step_by(10) {
        app.resize(width, 400);
        app.settle();
        shown.push(app.names(Role::ToggleButton).join(" "));
    }
    shown.dedup();
    assert_eq!(shown, ["Title Date", "Title", ""]);
}

#[test]
fn the_open_dialog_lists_an_entry_the_view_gains() {
    let mut app = shelf("shelf-open-dialog");
    customize(&mut app);
    app.expect_none(Role::Button, "Remove Extra");
    app.run(Shelve::Grow);
    app.settle();
    app.expect(Role::Button, "Remove Extra");
}

#[test]
fn a_menu_in_the_bar_opens_under_its_button_and_is_a_submenu_in_more() {
    let mut app = app_of(Shape::Menus);
    app.click(Role::PopupButton, "New");
    app.click(Role::MenuItem, "Rename");
    assert_eq!(ran(), [Cmd::Rename]);
    app.resize(330, 300);
    app.expect_none(Role::PopupButton, "Copies");
    app.click(Role::PopupButton, "More");
    app.click(Role::MenuItem, "Copies");
    app.click(Role::MenuItem, "New folder");
    assert_eq!(ran(), [Cmd::NewFolder]);
}

#[test]
fn an_icon_that_stands_for_its_label_says_it_in_its_tip() {
    let mut app = app_of(Shape::Menus);
    let [_, _, icon, _] = app.find(Role::Button, "Delete").place().expect("it shows");
    let [_, _, words, _] = app.find(Role::Button, "Organize").place().expect("it shows");
    assert!(icon < words, "{icon} is as wide as {words}");
    for (role, name) in [(Role::Button, "Delete"), (Role::PopupButton, "Views")] {
        app.hover(role, name);
        app.advance(std::time::Duration::from_secs(2));
        assert_eq!(app.surfaces().len(), 1, "the tip of {name}");
    }
}

/// A command of the app's that handles a standard one, in a bar with its
/// label and as an icon.
#[derive(Clone, Debug, PartialEq)]
struct Look;

impl Commands for Look {
    fn id(&self) -> &'static str {
        "page.look"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().standard("edit.find")
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Find in the page"))
    }
}

struct Looking {
    bare: bool,
}

impl Component for Looking {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        let entry = item(Look);
        let entry = if self.bare { entry.icon_only() } else { entry.keep_visible() };
        command_bar![entry].into_element()
    }

    fn run(&mut self, _command: Look, _cx: &mut Cx<Looking>) {}
}

#[test]
fn the_icon_of_the_standard_command_stands_for_the_label_of_one_that_handles_it() {
    let wide = |bare| {
        let mut app = TestApp::showing(Looking { bare });
        app.settle();
        let [_, _, wide, _] = app.find(Role::Button, "Find in the page").place().expect("it shows");
        wide
    };
    assert!(wide(true) < 40 && wide(false) > 80, "{} and {}", wide(true), wide(false));
}

#[test]
fn what_is_kept_at_the_end_stays_there_while_the_others_leave() {
    let mut app = app_of(Shape::Menus);
    for width in [900, 330] {
        app.resize(width, 300);
        let [left, _, wide, _] = app.find(Role::PopupButton, "Views").place().expect("it shows");
        assert_eq!(left + wide, width as i32 - 6, "at the end of {width}");
        app.expect(Role::ToggleButton, "Pin");
    }
    app.press("Tab");
    app.press("End");
    assert_eq!(focused(&mut app).as_deref(), Some("Views"));
    app.press("Left");
    app.press("Left");
    assert_eq!(focused(&mut app).as_deref(), Some("More"));
}
