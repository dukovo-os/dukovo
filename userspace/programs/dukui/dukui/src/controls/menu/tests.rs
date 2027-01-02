// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Menus driven as a person drives them: a window with a menu bar, a
//! text field and a row with a context menu, whose menus are opened by
//! the pointer and by keys, and whose items are run, grayed, searched by
//! letters and read back through the screen reader's nodes. The golden
//! images are in `golden`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::Modifiers;
use dukui_render::tiles::{CallingThread, Pixels, Renderer};

use super::menu_button;
use super::spec::Link;
use super::widget::content;
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::i18n::Translations;
use crate::layout::{Length, Point, Rect, Size};
use crate::testing::TestApp;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Direction, Env};
use crate::{
    Attributes, CommandArg, CommandState, Commands, Component, Cx, Standard, Text, col, menu,
    text_field,
};
use crate::{button, menu_bar, row, text};

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
pub(super) enum Order {
    Title,
    Date,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum NoteCommand {
    Pin(bool),
    Sort(Order),
    MoveTo(u32),
    EmptyTrash,
    Archive,
    Name(String),
    Cut,
    Share,
}

crate::command::shows_standard!(NoteCommand);

impl Commands for NoteCommand {
    fn id(&self) -> &'static str {
        match self {
            NoteCommand::Pin(_) => "note.pin",
            NoteCommand::Sort(_) => "note.sort",
            NoteCommand::MoveTo(_) => "note.move-to",
            NoteCommand::EmptyTrash => "note.empty-trash",
            NoteCommand::Archive => "note.archive",
            NoteCommand::Name(_) => "note.name",
            NoteCommand::Cut => "note.cut",
            NoteCommand::Share => "note.share",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            NoteCommand::Cut => Attributes::new().standard("edit.cut"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            NoteCommand::Pin(_) => Text::message_in("note-pin", "note-pin = Pin\n"),
            NoteCommand::Sort(_) => Text::message_in("note-sort", "note-sort = Sort\n"),
            NoteCommand::MoveTo(1) => Text::verbatim("Folder One"),
            NoteCommand::MoveTo(_) => Text::verbatim("Folder Two"),
            NoteCommand::EmptyTrash => {
                Text::message_in("note-empty-trash", "note-empty-trash = Empty Trash\n")
            }
            NoteCommand::Archive => Text::message_in("note-archive", "note-archive = Archive\n"),
            NoteCommand::Name(_) => Text::verbatim("Name"),
            NoteCommand::Cut => Text::message_in("note-cut", "note-cut = Cut Note\n"),
            NoteCommand::Share => Text::message_in(
                "note-share",
                "note-share = Share\n    .tooltip = Share the note with the team\n",
            ),
        })
    }
}

impl crate::SetsValue<String> for NoteCommand {
    fn with_value(self, value: String) -> NoteCommand {
        match self {
            NoteCommand::Name(_) => NoteCommand::Name(value),
            other => panic!("{other:?} has no value field"),
        }
    }
}

thread_local! {
    /// The commands the window ran, in order.
    static RAN: RefCell<Vec<NoteCommand>> = const { RefCell::new(Vec::new()) };
    /// How many times the folders' method was called.
    static BUILT: RefCell<usize> = const { RefCell::new(0) };
}

pub(super) fn ran() -> Vec<NoteCommand> {
    RAN.with_borrow(Clone::clone)
}

fn built() -> usize {
    BUILT.with_borrow(|built| *built)
}

pub(super) struct Notes {
    pub(super) pinned: bool,
    pub(super) order: Order,
    pub(super) name: String,
    /// Whether the trash cannot be emptied.
    pub(super) locked: bool,
}

impl Notes {
    #[allow(clippy::unused_self)]
    fn folders(&self) -> menu::Menu<NoteCommand> {
        BUILT.with_borrow_mut(|built| *built += 1);
        crate::menu![
            Text::verbatim("Folders"),
            menu::item(NoteCommand::MoveTo(1)),
            menu::item(NoteCommand::MoveTo(2)),
        ]
    }

    #[allow(clippy::unused_self)]
    fn row_menu(&self) -> menu::ContextMenu<NoteCommand> {
        crate::context_menu![menu::item(NoteCommand::Archive), menu::item(Standard::Copy)]
    }
}

impl Component for Notes {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let bar = menu_bar![
            crate::menu![
                Text::message_in("menu-note", "menu-note = Note\n"),
                menu::check_item(self.pinned, NoteCommand::Pin),
                crate::submenu![
                    Text::message_in("menu-sort", "menu-sort = Sort By\n"),
                    menu::radio_items(self.order, NoteCommand::Sort)
                ],
                menu::submenu(Text::verbatim("Move To"), Notes::folders),
                menu::separator(),
                menu::item(NoteCommand::EmptyTrash),
                None::<menu::Entry<NoteCommand>>
            ],
            menu::edit![menu::item(NoteCommand::Cut)],
        ];
        col![
            bar,
            text_field(&self.name, NoteCommand::Name),
            button(NoteCommand::Archive).context_menu(Notes::row_menu),
            crate::prelude::split_button(
                NoteCommand::Share,
                crate::menu![Text::verbatim("More"), menu::item(NoteCommand::Archive)]
            )
        ]
        .into_element()
    }

    fn run(&mut self, command: NoteCommand, _cx: &mut Cx<Notes>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            NoteCommand::Pin(pinned) => self.pinned = pinned,
            NoteCommand::Sort(order) => self.order = order,
            NoteCommand::Name(name) => self.name = name,
            _ => {}
        }
    }

    fn command_state(&self, command: &NoteCommand) -> CommandState {
        match command {
            NoteCommand::EmptyTrash if self.locked => {
                CommandState::unavailable(Text::verbatim("The trash is locked"))
            }
            _ => CommandState::available(),
        }
    }
}

pub(super) fn app_with(locked: bool) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    BUILT.with_borrow_mut(|built| *built = 0);
    TestApp::showing(Notes { pinned: false, order: Order::Title, name: "Groceries".into(), locked })
}

fn app() -> TestApp {
    app_with(false)
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

#[test]
fn a_press_on_a_title_opens_its_menu_below_it_and_an_item_runs_its_command() {
    let mut app = app();
    app.expect_none(Role::MenuItem, "Empty Trash");
    app.click(Role::MenuItem, "Note");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1, "{surfaces:?}");
    app.expect(Role::MenuItem, "Empty Trash");
    app.click(Role::MenuItem, "Empty Trash");
    assert_eq!(ran(), vec![NoteCommand::EmptyTrash]);
    assert!(app.surfaces().is_empty(), "running an item closes the menu");
    app.expect_none(Role::MenuItem, "Empty Trash");
}

#[test]
fn a_check_item_shows_its_value_and_sends_the_other_one() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    assert!(!app.find(Role::CheckMenuItem, "Pin").is_checked());
    app.click(Role::CheckMenuItem, "Pin");
    assert_eq!(ran(), vec![NoteCommand::Pin(true)]);
    app.click(Role::MenuItem, "Note");
    assert!(app.find(Role::CheckMenuItem, "Pin").is_checked());
}

/// A list whose rows take Delete, and whose menu says so.
struct Rows;

impl Component for Rows {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        button(NoteCommand::Share).context_menu(crate::context_menu![
            menu::heading(Text::verbatim("Shown")),
            menu::radio_item(true, NoteCommand::Pin(true)),
            menu::radio_item(false, NoteCommand::Pin(false)),
            menu::item(NoteCommand::Archive).keys("Delete"),
        ])
    }

    fn run(&mut self, command: NoteCommand, _cx: &mut Cx<Rows>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

/// A drawing with a menu, that keeps in the cell what it last drew: whether
/// its menu is open.
struct Drawing(Rc<Cell<Option<bool>>>);

impl Component for Drawing {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let drew = Rc::clone(&self.0);
        crate::canvas(move |_, cx| drew.set(Some(cx.menu_is_open())))
            .redraw_when(&())
            .context_menu(crate::context_menu![menu::item(NoteCommand::Archive)])
    }

    fn run(&mut self, _: NoteCommand, _: &mut Cx<Drawing>) {}
}

/// A drawing of two folders beside a label, each with a menu of its own, that
/// keeps in the cell where the press was that opened the menu it last drew.
struct Folders(Rc<Cell<Option<Point>>>);

impl Folders {
    #[allow(clippy::unused_self)]
    fn menu(&self, press: Option<Point>) -> menu::Menu<NoteCommand> {
        let folder = press.map(|at| if at.x < 50.0 { 1 } else { 2 });
        crate::context_menu![
            folder.map(|folder| menu::item(NoteCommand::MoveTo(folder))),
            menu::item(NoteCommand::Archive),
        ]
    }
}

impl Component for Folders {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let drew = Rc::clone(&self.0);
        let drawing = crate::canvas(move |_, cx| drew.set(cx.menu_press()))
            .redraw_when(&())
            .focusable()
            .describe(Text::verbatim("Folders"))
            .width(Length::Fixed(100.0))
            .height(Length::Fixed(60.0));
        let drawing = drawing.context_menu(Folders::menu).id("folders");
        row![text(Text::verbatim("Beside them")), drawing]
    }

    fn run(&mut self, command: NoteCommand, cx: &mut Cx<Folders>) {
        if command == NoteCommand::EmptyTrash {
            cx.show_menu("folders");
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

/// A menu whose one item has a menu of its own.
struct Owned;

impl Component for Owned {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        menu_bar![crate::menu![
            Text::verbatim("Files"),
            menu::item(NoteCommand::MoveTo(1))
                .own_menu(|own| own.push(menu::item(NoteCommand::Archive))),
            menu::item(NoteCommand::MoveTo(2)),
        ]]
        .into_element()
    }

    fn run(&mut self, command: NoteCommand, _cx: &mut Cx<Owned>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

#[test]
fn an_item_with_a_menu_of_its_own_runs_its_command_and_opens_that_for_the_other_button() {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Owned);
    app.click(Role::MenuItem, "Files");
    app.click(Role::MenuItem, "Folder One");
    assert_eq!(ran(), [NoteCommand::MoveTo(1)]);
    assert!(app.surfaces().is_empty());
    app.click(Role::MenuItem, "Files");
    // An item without one has nothing to open, and the menu stays.
    app.right_click(Role::MenuItem, "Folder Two");
    app.expect_none(Role::MenuItem, "Archive");
    app.right_click(Role::MenuItem, "Folder One");
    app.click(Role::MenuItem, "Archive");
    assert_eq!(ran(), [NoteCommand::MoveTo(1), NoteCommand::Archive]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn the_keys_and_the_screen_reader_open_the_menu_of_an_item_and_escape_leaves_it_alone() {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Owned);
    for by_reader in [false, true] {
        app.click(Role::MenuItem, "Files");
        app.press("Down");
        app.expect_none(Role::MenuItem, "Archive");
        if by_reader {
            app.find(Role::MenuItem, "Folder One").perform(Action::ShowMenu);
        } else {
            app.press("Shift+F10");
        }
        app.expect(Role::MenuItem, "Archive");
        app.press("Escape");
        app.expect_none(Role::MenuItem, "Archive");
        app.expect(Role::MenuItem, "Folder One");
        app.press("Escape");
        assert!(app.surfaces().is_empty());
    }
}

#[test]
fn a_heading_is_read_and_passed_over_and_keys_shown_do_nothing_by_themselves() {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Rows);
    app.press("Delete");
    assert!(ran().is_empty(), "the list has the key, not the menu");
    app.right_click(Role::Button, "Share");
    app.expect(Role::Label, "Shown");
    assert_eq!(focused(&mut app).as_deref(), Some("Pin"));
    app.press("Up");
    assert_eq!(focused(&mut app).as_deref(), Some("Archive"), "round the end, past the heading");
    app.press("Up Enter");
    assert_eq!(ran(), [NoteCommand::Pin(false)]);
}

/// What the view says of an element after its menu and its badge is about
/// the element.
struct Wrapped;

impl Component for Wrapped {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let menu = || crate::context_menu![menu::item(NoteCommand::Archive)];
        col![
            row![text(Text::verbatim("First")), text(Text::verbatim("Second"))]
                .context_menu(menu())
                .accessible_name(Text::verbatim("Tools"))
                .description(Text::verbatim("Two of them")),
            crate::icon("folder", Text::verbatim("Folder"))
                .badge(3)
                .context_menu(menu())
                .accessible_name(Text::verbatim("Inbox"))
        ]
    }

    fn run(&mut self, _command: NoteCommand, _cx: &mut Cx<Wrapped>) {}
}

#[test]
fn what_the_view_says_after_a_context_menu_is_about_the_element() {
    let mut app = TestApp::showing(Wrapped);
    assert_eq!(app.find(Role::Group, "Tools").description(), "Two of them");
    app.expect(Role::Label, "First");
    app.expect(Role::Label, "Second");
    app.expect(Role::Image, "Inbox");
    app.expect(Role::Label, "3 unread");
}

#[test]
fn radio_items_show_the_choice_made_and_send_the_one_pressed() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    app.click(Role::MenuItem, "Sort By");
    app.expect(Role::RadioMenuItem, "Date");
    assert!(app.find(Role::RadioMenuItem, "Title").is_checked());
    assert!(!app.find(Role::RadioMenuItem, "Date").is_checked());
    app.click(Role::RadioMenuItem, "Date");
    assert_eq!(ran(), vec![NoteCommand::Sort(Order::Date)]);
    assert!(app.surfaces().is_empty(), "an item of a submenu closes every menu");
}

/// A menu whose choices have the words the view gives them.
struct Counted;

impl Component for Counted {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let words = [(Order::Title, "Titles, 3"), (Order::Date, "Dates, 1")];
        let words = words.map(|(order, words)| (order, Text::verbatim(words)));
        let menu = menu![
            Text::verbatim("Sort"),
            super::radio_items_of(Order::Date, words, NoteCommand::Sort)
        ];
        menu_button(Text::verbatim("Sort"), menu).into_element()
    }

    fn run(&mut self, command: NoteCommand, _cx: &mut Cx<Counted>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

#[test]
fn radio_items_can_have_words_of_their_own() {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Counted);
    app.click(Role::PopupButton, "Sort");
    assert!(app.find(Role::RadioMenuItem, "Dates, 1").is_checked());
    app.click(Role::RadioMenuItem, "Titles, 3");
    assert_eq!(ran(), [NoteCommand::Sort(Order::Title)]);
}

/// How long the pointer is on an item in these tests: a little more than
/// its submenu takes to open.
const RESTS: Duration = Duration::from_millis(300);

#[test]
fn a_submenu_opens_under_a_pointer_that_stays_and_closes_when_it_stays_on_another() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    app.hover(Role::MenuItem, "Sort By");
    app.expect_none(Role::RadioMenuItem, "Title");
    app.advance(RESTS);
    app.expect(Role::RadioMenuItem, "Title");
    // Another submenu takes its place, and an item with none ends it.
    app.hover(Role::MenuItem, "Move To");
    app.expect(Role::RadioMenuItem, "Title");
    app.advance(RESTS);
    app.expect_none(Role::RadioMenuItem, "Title");
    assert_eq!(app.surfaces().len(), 2, "the folders show");
    app.hover(Role::MenuItem, "Empty Trash");
    app.advance(RESTS);
    assert_eq!(app.surfaces().len(), 1);
    assert_eq!(ran(), vec![], "pointing runs nothing");
}

#[test]
fn a_submenu_opens_under_a_resting_pointer_also_when_the_clock_was_set_back() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    app.set_now("1999-12-31T00:00:00Z".parse().expect("an instant"));
    app.hover(Role::MenuItem, "Sort By");
    app.advance(RESTS);
    app.expect(Role::RadioMenuItem, "Title");
}

#[test]
fn a_submenu_stays_while_the_pointer_crosses_another_item_on_its_way_into_it() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    app.hover(Role::MenuItem, "Sort By");
    app.advance(RESTS);
    app.hover(Role::MenuItem, "Move To");
    app.advance(RESTS / 4);
    app.hover(Role::RadioMenuItem, "Title");
    app.advance(RESTS * 4);
    app.expect(Role::RadioMenuItem, "Title");
}

#[test]
fn the_keys_begin_at_what_is_lit_in_a_menu_that_a_press_opened() {
    // The focus is on Pin from the start, which nothing says.
    for (key, on) in [("Down", "Pin"), ("Up", "Empty Trash")] {
        let mut app = app();
        app.click(Role::MenuItem, "Note");
        for unlit in ["Enter", "Space"] {
            app.press(unlit);
            assert!(ran().is_empty() && app.surfaces().len() == 1, "{unlit} chose what is not lit");
        }
        app.press(key);
        assert_eq!(focused(&mut app).as_deref(), Some(on));
        app.press("Enter");
        assert_eq!((ran().len(), app.surfaces().len()), (1, 0));
    }
    // One that a key opened has its first item lit.
    let mut app = app();
    app.press("F10");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Sort By"));
    // Whether keys were used before the press does not matter.
    app.press("Escape");
    app.click(Role::MenuItem, "Note");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Pin"));
}

#[test]
fn the_keys_go_on_from_the_item_that_the_pointer_lights() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    app.hover(Role::MenuItem, "Sort By");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Move To"));
    // Once keys are used the focus goes with the pointer too, as one item is
    // lit and no more.
    app.hover(Role::MenuItem, "Empty Trash");
    assert_eq!(focused(&mut app).as_deref(), Some("Empty Trash"));
    app.press("Enter");
    assert_eq!(ran(), [NoteCommand::EmptyTrash]);
    app.click(Role::MenuItem, "Note");
    app.hover(Role::MenuItem, "Empty Trash");
    app.press("Space");
    assert_eq!(ran().len(), 2);
}

#[test]
fn a_submenu_that_a_key_closed_or_opened_goes_by_the_pointer_only_once_it_moves_elsewhere() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    app.hover(Role::MenuItem, "Sort By");
    app.advance(RESTS);
    app.press("Left");
    app.advance(RESTS * 4);
    app.expect_none(Role::RadioMenuItem, "Title");
    // The pointer lies on Sort By while the keys open Move To.
    app.press("Down");
    app.press("Right");
    app.advance(RESTS * 4);
    assert_eq!(app.surfaces().len(), 2, "the folders show");
}

#[test]
fn a_key_that_moves_the_focus_in_a_menu_forgets_the_item_the_pointer_rests_on() {
    for key in ["Down", "Up", "Home", "End", "e", "Alt+E"] {
        let mut app = app();
        app.click(Role::MenuItem, "Note");
        app.hover(Role::MenuItem, "Sort By");
        app.advance(RESTS / 4);
        if key == "e" {
            app.type_text(key);
        } else {
            app.press(key);
        }
        app.advance(RESTS * 4);
        app.expect_none(Role::RadioMenuItem, "Title");
    }
}

/// Two items of a choice of their own, and a submenu with an icon.
struct Sized(u32);

impl Component for Sized {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let large = NoteCommand::MoveTo(1);
        let small = NoteCommand::MoveTo(2);
        col![text(Text::verbatim("Sizes"))].context_menu(crate::context_menu![
            menu::radio_item(self.0 == 64, large),
            menu::radio_item(self.0 == 32, small),
            crate::submenu![Text::verbatim("More"), menu::separator()].icon("view-grid"),
        ])
    }

    fn run(&mut self, command: NoteCommand, _cx: &mut Cx<Sized>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

#[test]
fn a_radio_item_of_its_own_has_a_dot_while_it_is_selected_and_sends_its_command() {
    ran();
    let mut app = TestApp::showing(Sized(32));
    app.right_click(Role::Label, "Sizes");
    assert!(app.find(Role::RadioMenuItem, "Folder Two").is_checked());
    assert!(!app.find(Role::RadioMenuItem, "Folder One").is_checked());
    app.click(Role::RadioMenuItem, "Folder One");
    assert_eq!(ran(), vec![NoteCommand::MoveTo(1)]);
}

#[test]
fn f10_opens_the_first_menu_and_the_arrows_move_among_the_menus_and_items() {
    let mut app = app();
    app.press("F10");
    assert_eq!(app.surfaces().len(), 1);
    app.expect(Role::MenuItem, "Empty Trash");
    assert_eq!(focused(&mut app).as_deref(), Some("Pin"));
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Sort By"));
    app.press("Right");
    // Right on a submenu opens it and the keyboard goes into it.
    assert_eq!(app.surfaces().len(), 2);
    assert_eq!(focused(&mut app).as_deref(), Some("Title"));
    app.press("Left");
    assert_eq!(app.surfaces().len(), 1, "Left closes the submenu alone");
    assert_eq!(focused(&mut app).as_deref(), Some("Sort By"));
    app.press("Right");
    app.press("Escape");
    app.press("Escape");
    assert!(app.surfaces().is_empty());
}

#[test]
fn alt_alone_opens_the_first_menu_and_with_another_modifier_held_none() {
    let mut app = app();
    app.hold_alt(true);
    assert!(app.surfaces().is_empty(), "not before it is let go");
    app.hold_alt(false);
    assert_eq!(app.surfaces().len(), 1);
    app.press("Escape");
    let held = Modifiers::default();
    for others in [Modifiers { control: true, ..held }, Modifiers { shift: true, ..held }] {
        app.hold_alt_with(true, others);
        app.hold_alt_with(false, others);
        assert!(app.surfaces().is_empty(), "{others:?}");
    }
}

#[test]
fn right_and_left_in_a_menu_go_to_the_menu_beside_it() {
    let mut app = app();
    app.press("F10");
    app.press("Up");
    // Up from the first item wraps to the last.
    assert_eq!(focused(&mut app).as_deref(), Some("Empty Trash"));
    app.press("Right");
    assert_eq!(app.surfaces().len(), 1);
    app.expect(Role::MenuItem, "Cut");
    app.expect_none(Role::MenuItem, "Empty Trash");
    app.press("Left");
    app.expect(Role::MenuItem, "Empty Trash");
}

#[test]
fn escape_closes_the_menu_and_the_focus_goes_back() {
    let mut app = app();
    app.press("Tab");
    let before = focused(&mut app);
    app.press("F10");
    assert_eq!(app.surfaces().len(), 1);
    app.press("Escape");
    assert!(app.surfaces().is_empty());
    assert_eq!(focused(&mut app), before);
}

#[test]
fn enter_runs_the_item_with_the_keyboard() {
    let mut app = app();
    app.press("F10");
    app.press("Enter");
    assert_eq!(ran(), vec![NoteCommand::Pin(true)]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn alt_pressed_and_let_go_alone_opens_the_menu_bar() {
    let mut app = app();
    app.tap_alt();
    assert_eq!(app.surfaces().len(), 1);
    app.expect(Role::MenuItem, "Empty Trash");
}

#[test]
fn alt_with_another_key_does_not_open_the_menu_bar() {
    let mut app = app();
    app.press("Alt+x");
    assert!(app.surfaces().is_empty());
}

#[test]
fn typing_letters_moves_to_the_item_that_starts_with_them() {
    let mut app = app();
    app.press("F10");
    app.type_text("e");
    assert_eq!(focused(&mut app).as_deref(), Some("Empty Trash"));
    app.type_text("m");
    assert_eq!(focused(&mut app).as_deref(), Some("Empty Trash"));
    app.type_text("x");
    // No item starts with "emx": the place stays.
    assert_eq!(focused(&mut app).as_deref(), Some("Empty Trash"));
}

#[test]
fn the_same_letter_typed_again_goes_on_to_the_next_item_that_starts_with_it() {
    let mut app = app();
    app.press("F10");
    app.press("Down");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("Move To"));
    app.press("Right");
    assert_eq!(focused(&mut app).as_deref(), Some("Folder One"));
    app.type_text("f");
    assert_eq!(focused(&mut app).as_deref(), Some("Folder Two"), "the next F, not the first");
    app.type_text("f");
    assert_eq!(focused(&mut app).as_deref(), Some("Folder One"), "round the end");
}

#[test]
fn a_submenu_built_when_it_opens_is_not_built_before() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    assert_eq!(built(), 0, "opening the menu does not build its lazy submenu");
    app.expect_none(Role::MenuItem, "Folder One");
    app.click(Role::MenuItem, "Move To");
    assert!(built() >= 1);
    app.expect(Role::MenuItem, "Folder Two");
    app.click(Role::MenuItem, "Folder One");
    assert_eq!(ran(), vec![NoteCommand::MoveTo(1)]);
}

#[test]
fn an_unavailable_item_is_grayed_with_its_reason_and_does_nothing() {
    let mut app = app_with(true);
    app.click(Role::MenuItem, "Note");
    let item = app.find(Role::MenuItem, "Empty Trash");
    assert!(!item.is_enabled());
    assert_eq!(item.reason(), "The trash is locked", "the reader hears why it is grayed");
    app.click(Role::MenuItem, "Empty Trash");
    let said = app.announcements();
    assert!(
        said.iter().any(|said| said.text == "The trash is locked"),
        "pressing it says the reason: {said:?}"
    );
    assert!(ran().is_empty());
    assert_eq!(app.surfaces().len(), 1, "an item that cannot run leaves the menu open");
}

#[test]
fn the_edit_menu_offers_what_the_focused_field_handles_and_select_all_runs_on_it() {
    let mut app = app();
    app.click(Role::TextField, "Name");
    app.press("F10");
    app.press("Right");
    app.expect(Role::MenuItem, "Select All");
    assert!(app.find(Role::MenuItem, "Select All").is_enabled());
    assert!(!app.find(Role::MenuItem, "Copy").is_enabled(), "nothing is selected");
    app.click(Role::MenuItem, "Select All");
    assert!(app.surfaces().is_empty());
    assert_eq!(focused(&mut app).as_deref(), Some("Name"), "the field has the focus again");
    app.press("F10");
    app.press("Right");
    assert!(app.find(Role::MenuItem, "Copy").is_enabled(), "the field's text is selected now");
}

#[test]
fn a_secondary_press_opens_the_elements_context_menu_and_a_standard_item_reaches_its_command() {
    let mut app = app();
    app.right_click(Role::Button, "Archive");
    app.expect(Role::MenuItem, "Archive");
    app.expect(Role::MenuItem, "Copy");
    app.click(Role::MenuItem, "Archive");
    assert_eq!(ran(), vec![NoteCommand::Archive]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_drawing_is_drawn_again_as_its_context_menu_opens_and_closes() {
    let drew = Rc::default();
    let mut app = TestApp::showing(Drawing(Rc::clone(&drew)));
    app.settle();
    assert_eq!(drew.take(), Some(false));
    app.right_click_at((20.0, 20.0));
    app.settle();
    assert_eq!(drew.take(), Some(true));
    app.press("Escape");
    app.settle();
    assert_eq!(drew.take(), Some(false));
}

#[test]
fn a_context_menus_method_and_the_drawing_know_where_in_the_element_the_press_was() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let pressed = Rc::default();
        let mut app = TestApp::showing(Folders(Rc::clone(&pressed)));
        app.set_direction(direction);
        let [left, top, ..] = app.find(Role::Image, "Folders").place().expect("laid out");
        for (x, folder, other) in
            [(20, "Folder One", "Folder Two"), (80, "Folder Two", "Folder One")]
        {
            app.right_click_at((f64::from(left + x), f64::from(top + 30)));
            app.settle();
            app.expect(Role::MenuItem, folder);
            app.expect_none(Role::MenuItem, other);
            let at = pressed.get().expect("the menu is open");
            assert!((at.x - f64::from(x)).abs() <= 1.0 && (at.y - 30.0).abs() <= 1.0, "{at:?}");
            app.press("Escape");
            app.settle();
            assert_eq!(pressed.get(), None, "the menu is closed");
        }
    }
}

#[test]
fn a_context_menu_asked_for_by_a_key_or_a_command_has_no_press() {
    let pressed = Rc::default();
    let mut app = TestApp::showing(Folders(Rc::clone(&pressed)));
    // The press before is not taken for the key's.
    app.right_click(Role::Image, "Folders");
    app.press("Escape");
    app.find(Role::Image, "Folders").perform(Action::Focus);
    for by_key in [true, false] {
        if by_key {
            app.press("Shift+F10");
        } else {
            app.run(NoteCommand::EmptyTrash);
        }
        app.settle();
        app.expect(Role::MenuItem, "Archive");
        app.expect_none(Role::MenuItem, "Folder One");
        app.expect_none(Role::MenuItem, "Folder Two");
        assert_eq!(pressed.get(), None, "by key: {by_key}");
        app.press("Escape");
    }
}

#[test]
fn an_open_context_menu_stays_that_of_its_press_when_the_view_changes() {
    let mut app = TestApp::showing(Folders(Rc::default()));
    let [left, top, ..] = app.find(Role::Image, "Folders").place().expect("laid out");
    app.right_click_at((f64::from(left + 20), f64::from(top + 30)));
    app.expect(Role::MenuItem, "Folder One");
    app.run(NoteCommand::Share);
    app.settle();
    app.click(Role::MenuItem, "Folder One");
    assert_eq!(ran(), [NoteCommand::Share, NoteCommand::MoveTo(1)]);
}

#[test]
fn the_menu_key_and_shift_f10_open_the_context_menu_of_the_focused_element() {
    for menu_key in [true, false] {
        let mut app = app();
        app.find(Role::Button, "Archive").perform(crate::access::Action::Focus);
        if menu_key {
            app.press_key(&dukui_platform::Key::Named(dukui_platform::Named::ContextMenu), 127);
        } else {
            app.press("Shift+F10");
        }
        app.expect(Role::MenuItem, "Copy");
        app.press("Escape");
        assert!(app.surfaces().is_empty(), "menu key: {menu_key}");
    }
}

#[test]
fn the_arrows_that_open_and_close_a_submenu_swap_in_a_right_to_left_window() {
    let mut app = app();
    app.set_direction(crate::testing::Direction::RightToLeft);
    app.press("F10");
    app.press("Down");
    app.press("Left");
    app.expect(Role::RadioMenuItem, "Title");
    app.press("Right");
    app.expect_none(Role::RadioMenuItem, "Title");
}

/// Where the one popup the window shows is, as `[left, top, right, bottom]`.
fn popup_edges(app: &mut TestApp) -> [i32; 4] {
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1, "{surfaces:?}");
    let area = surfaces[0].1.expect("the window server placed it");
    let (width, height) = (i32::try_from(area.width).unwrap(), i32::try_from(area.height).unwrap());
    [area.x, area.y, area.x + width, area.y + height]
}

#[test]
fn a_menu_opens_under_its_title_whichever_way_the_window_reads() {
    for rtl in [false, true] {
        for title in ["Note", "Edit"] {
            let mut app = app();
            if rtl {
                app.set_direction(crate::testing::Direction::RightToLeft);
            }
            let [left, top, width, height] =
                app.find(Role::MenuItem, title).place().expect("laid out");
            app.click(Role::MenuItem, title);
            let [popup_left, popup_top, popup_right, _] = popup_edges(&mut app);
            assert_eq!(popup_top, top + height, "{title}, rtl {rtl}: under the title");
            // The menu starts at the title's start edge and runs on from it.
            let (at, title_edge) =
                if rtl { (popup_right, left + width) } else { (popup_left, left) };
            assert!(at.abs_diff(title_edge) <= 1, "{title}, rtl {rtl}: {at} for {title_edge}");
        }
    }
}

#[test]
fn a_context_menu_opened_by_key_starts_at_the_elements_bottom_start_corner() {
    for rtl in [false, true] {
        let mut app = app();
        if rtl {
            app.set_direction(crate::testing::Direction::RightToLeft);
        }
        let [left, top, width, height] =
            app.find(Role::Button, "Archive").place().expect("laid out");
        app.find(Role::Button, "Archive").perform(crate::access::Action::Focus);
        app.press("Shift+F10");
        let [popup_left, popup_top, popup_right, _] = popup_edges(&mut app);
        assert_eq!(popup_top, top + height, "rtl {rtl}");
        let (at, edge) = if rtl { (popup_right, left + width) } else { (popup_left, left) };
        assert!(at.abs_diff(edge) <= 1, "rtl {rtl}: {at} for {edge}");
    }
}

/// An element as high as a list, low in its window.
struct High;

impl Component for High {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let list = button(NoteCommand::Share).height(Length::Fixed(300.0));
        let menu = crate::context_menu![menu::item(NoteCommand::Archive)];
        col![text(Text::verbatim("The window's own")), list.context_menu(menu)]
    }

    fn run(&mut self, _command: NoteCommand, _cx: &mut Cx<High>) {}
}

#[test]
fn a_context_menu_opened_by_key_in_an_area_starts_at_its_top() {
    let mut app = TestApp::showing(High);
    let [left, top, ..] = app.find(Role::Button, "Share").place().expect("laid out");
    app.press("Tab");
    app.press("Shift+F10");
    let [popup_left, popup_top, ..] = popup_edges(&mut app);
    assert_eq!((popup_left, popup_top), (left, top));
}

#[test]
fn a_context_menu_opened_by_key_beside_the_screen_s_edge_stays_under_the_element() {
    let mut app = app();
    let [left, top, width, height] = app.find(Role::Button, "Archive").place().expect("laid out");
    let right = left + width;
    // The window is 300 points from the start of a screen that ends beside
    // the button.
    app.set_screen(300, 0, u32::try_from(300 + right + 4).unwrap(), 700);
    app.find(Role::Button, "Archive").perform(crate::access::Action::Focus);
    app.press("Shift+F10");
    let [_, popup_top, popup_right, _] = popup_edges(&mut app);
    assert_eq!((popup_top, popup_right), (top + height, right), "it ends where the element does");
}

#[test]
fn shift_f10_with_another_modifier_held_opens_no_context_menu() {
    for chord in ["Ctrl+Shift+F10", "Alt+Shift+F10", "Super+Shift+F10"] {
        let mut app = app();
        app.find(Role::Button, "Archive").perform(crate::access::Action::Focus);
        app.press(chord);
        assert!(app.surfaces().is_empty(), "{chord}");
    }
}

#[test]
fn alt_and_a_titles_letter_open_its_menu() {
    for (chord, shown) in [("Alt+n", "Empty Trash"), ("Alt+e", "Select All")] {
        let mut app = app();
        app.press(chord);
        assert_eq!(app.surfaces().len(), 1, "{chord}");
        app.expect(Role::MenuItem, shown);
    }
    let mut app = app();
    app.press("Alt+z");
    assert!(app.surfaces().is_empty(), "no title has Z");
}

#[test]
fn a_title_reads_expanded_while_its_menu_is_open_and_collapsed_after() {
    let mut app = app();
    assert!(!app.find(Role::MenuItem, "Note").is_expanded());
    app.click(Role::MenuItem, "Note");
    assert!(app.find(Role::MenuItem, "Note").is_expanded());
    assert!(!app.find(Role::MenuItem, "Edit").is_expanded(), "only the open one");
    app.press("Escape");
    assert!(!app.find(Role::MenuItem, "Note").is_expanded());
    app.click(Role::MenuItem, "Note");
    app.click(Role::MenuItem, "Empty Trash");
    assert!(!app.find(Role::MenuItem, "Note").is_expanded(), "an item ran and closed it");
}

#[test]
fn a_separator_is_read_as_one() {
    let mut app = app();
    app.click(Role::MenuItem, "Note");
    app.expect(Role::Separator, "");
}

#[test]
fn an_entry_that_repeats_a_standard_item_of_its_menu_is_shown_once() {
    let mut app = app();
    app.press("Alt+e");
    app.expect(Role::MenuItem, "Cut");
    app.expect_none(Role::MenuItem, "Cut Note");
}

#[test]
fn a_split_buttons_command_shows_its_tooltip_on_the_rest() {
    let mut app = app();
    app.hover(Role::PopupButton, "Share");
    app.advance(Duration::from_millis(600));
    app.expect(Role::Label, "Share the note with the team");
}

#[derive(Clone, Debug, PartialEq)]
enum Change {
    Grow,
    Pick(&'static str),
}

impl Commands for Change {
    fn id(&self) -> &'static str {
        match self {
            Change::Grow => "change.grow",
            Change::Pick(id) => id,
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Change::Grow => "Grow",
            Change::Pick(id) => id,
        }))
    }
}

/// A window whose menus gain an entry, and lose a submenu for a command,
/// once it has grown.
#[derive(Default)]
struct Growing {
    grown: bool,
    picked: Rc<RefCell<Vec<&'static str>>>,
}

impl Growing {
    fn menu(&self) -> menu::ContextMenu<Change> {
        let first = self.grown.then(|| menu::item(Change::Pick("x.first")));
        let deep = (!self.grown)
            .then(|| crate::submenu![Text::verbatim("Deep"), menu::item(Change::Pick("x.deep"))]);
        let shallow = self.grown.then(|| menu::item(Change::Pick("x.shallow")));
        crate::context_menu![
            first,
            menu::item(Change::Pick("x.a")),
            menu::item(Change::Pick("x.b")),
            deep,
            shallow
        ]
    }
}

impl Component for Growing {
    type Command = Change;

    fn view(&self) -> Element<Change> {
        let one = self
            .grown
            .then(|| crate::menu![Text::verbatim("New"), menu::item(Change::Pick("x.new"))]);
        let mut menus =
            vec![crate::menu![Text::verbatim("Old"), menu::item(Change::Pick("x.old"))]];
        if let Some(one) = one {
            menus.insert(0, one);
        }
        col![menu::MenuBar::of(menus), button(Change::Grow).context_menu(Growing::menu)]
            .into_element()
    }

    fn run(&mut self, command: Change, _: &mut Cx<Growing>) {
        match command {
            Change::Grow => self.grown = true,
            Change::Pick(id) => self.picked.borrow_mut().push(id),
        }
    }
}

fn growing() -> (TestApp, Rc<RefCell<Vec<&'static str>>>) {
    let component = Growing::default();
    let picked = Rc::clone(&component.picked);
    let mut app = TestApp::showing(component);
    app.settle();
    (app, picked)
}

#[test]
fn an_item_keeps_the_focus_when_an_entry_appears_above_it_in_an_open_menu() {
    let (mut app, picked) = growing();
    app.right_click(Role::Button, "Grow");
    app.press("Down");
    app.press("Down");
    assert_eq!(focused(&mut app).as_deref(), Some("x.b"));
    app.run(Change::Grow);
    app.settle();
    assert_eq!(focused(&mut app).as_deref(), Some("x.b"));
    app.press("Enter");
    assert_eq!(*picked.borrow(), ["x.b"]);
}

#[test]
fn an_open_submenu_closes_when_its_item_gives_way_to_a_command() {
    let (mut app, _) = growing();
    app.right_click(Role::Button, "Grow");
    app.click(Role::MenuItem, "Deep");
    assert_eq!(app.surfaces().len(), 2);
    app.run(Change::Grow);
    app.settle();
    assert_eq!(app.surfaces().len(), 1, "the submenu hangs from another item");
}

#[test]
fn the_bar_keeps_its_open_menu_when_a_menu_appears_before_it() {
    let (mut app, _) = growing();
    app.click(Role::MenuItem, "Old");
    app.expect(Role::MenuItem, "x.old");
    app.run(Change::Grow);
    app.settle();
    app.expect(Role::MenuItem, "x.old");
    app.expect_none(Role::MenuItem, "x.new");
}

/// A window with a split button whose own command cannot run.
struct Locked;

impl Component for Locked {
    type Command = Change;

    fn view(&self) -> Element<Change> {
        let more = crate::menu![Text::verbatim("More"), menu::item(Change::Pick("x.more"))];
        col![crate::prelude::split_button(Change::Pick("x.locked"), more)].into_element()
    }

    fn run(&mut self, _: Change, _: &mut Cx<Locked>) {}

    fn command_state(&self, command: &Change) -> CommandState {
        match command {
            Change::Pick("x.locked") => CommandState::unavailable(Text::verbatim("It is locked")),
            _ => CommandState::available(),
        }
    }
}

#[test]
fn a_split_button_whose_command_cannot_run_says_why_and_still_opens_its_menu() {
    let mut app = TestApp::showing(Locked);
    app.settle();
    let button = app.find(Role::PopupButton, "x.locked");
    assert!(!button.is_enabled(), "the button reads as enabled");
    assert_eq!(button.reason(), "It is locked");
    app.click(Role::PopupButton, "x.locked");
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said, ["It is locked"]);
    app.find(Role::PopupButton, "x.locked").perform(Action::Expand);
    app.settle();
    app.expect(Role::MenuItem, "x.more");
}

/// A list with a menu of its own, whose command opens the menu of what it
/// names.
struct Named;

#[derive(Clone, Debug, PartialEq)]
struct Open(&'static str);

crate::command::shows_standard!(Open);

impl Commands for Open {
    fn id(&self) -> &'static str {
        "list.open-menu"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Open the menu"))
    }
}

impl Component for Named {
    type Command = Open;

    fn view(&self) -> Element<Open> {
        let menu = crate::context_menu![menu::item(Standard::Copy)];
        col![
            col![text(Text::verbatim("Within")).id("within")].context_menu(menu),
            text(Text::verbatim("Bare")).id("bare")
        ]
        .into_element()
    }

    fn run(&mut self, Open(name): Open, cx: &mut Cx<Named>) {
        cx.show_menu(name);
    }
}

#[test]
fn cx_show_menu_opens_the_menu_of_the_element_it_names_or_of_the_one_around_it() {
    for (name, opens) in [("within", true), ("bare", false), ("nothing", false)] {
        let mut app = TestApp::showing(Named);
        app.run(Open(name));
        assert_eq!(app.surfaces().len(), usize::from(opens), "{name}");
    }
}

/// A list with a menu, and in it a line whose menu has no entries now.
struct Emptied;

impl Component for Emptied {
    type Command = Open;

    fn view(&self) -> Element<Open> {
        let line = button(Open("line")).id("line").context_menu(crate::context_menu![]);
        let menu = crate::context_menu![menu::item(Standard::Copy)];
        col![line.id("menu")].context_menu(menu)
    }

    fn run(&mut self, Open(name): Open, cx: &mut Cx<Emptied>) {
        cx.show_menu(name);
    }
}

#[test]
fn a_context_menu_with_no_entries_leaves_the_press_to_what_is_around_it() {
    let asks: [fn(&mut TestApp); 3] = [
        |app| app.right_click(Role::Button, "Open the menu"),
        |app| app.press("Tab Shift+F10"),
        |app| app.run(Open("menu")),
    ];
    for (at, ask) in asks.iter().enumerate() {
        let mut app = TestApp::showing(Emptied);
        ask(&mut app);
        app.expect(Role::MenuItem, "Copy");
        assert_eq!(app.surfaces().len(), 1, "{at}");
    }
}

/// An item with a shortcut of the Super key.
#[derive(Clone, Debug, PartialEq)]
struct Files;

crate::command::shows_standard!(Files);

impl Commands for Files {
    fn id(&self) -> &'static str {
        "desk.files"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().shortcuts(&["Super+E"])
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Files"))
    }
}

/// A menu of an item, a line and a submenu, laid out as its popup is.
fn drawn_menu(direction: Direction) -> WindowTree {
    let menu = menu::Menu::<Files>::untitled(|entries| {
        entries.push(menu::item(Files));
        entries.push(menu::separator());
        entries.push(menu::submenu_of(Text::verbatim("More"), |more| {
            more.push(menu::item(Files));
        }));
        entries.push(menu::item(Standard::Close));
    });
    let mut env = Env::for_tests();
    env.direction = direction;
    let mut window = WindowTree::new(env);
    window.show(&content(&menu.specs, &Link::new(), &Translations::english(), true));
    window.layout(Size::new(200.0, 100.0));
    window
}

#[test]
fn a_menu_s_rows_are_25_high_and_each_item_is_read_with_its_shortcut() {
    let mut window = drawn_menu(Direction::LeftToRight);
    for item in [0, 2, 3] {
        assert_eq!(window.node(&[item]).expect("an item").place.height(), 25.0);
    }
    let mut nodes = window.access_nodes();
    let mut shortcuts = Vec::new();
    while let Some(node) = nodes.pop() {
        shortcuts.extend(node.node.shortcut().map(str::to_owned));
        nodes.extend(node.children);
    }
    assert_eq!(shortcuts, ["Control+W", "Super+E"], "from the end");
}

#[test]
fn an_item_shows_the_keys_it_is_given_as_the_app_runs_in_place_of_its_command_s() {
    let shown = |keys: Option<&str>| {
        let menu = menu::Menu::<Files>::untitled(|entries| {
            let item = menu::item(Files);
            entries.push(match keys {
                Some(keys) => item.keys(keys),
                None => item,
            });
        });
        let mut window = WindowTree::new(Env::for_tests());
        window.show(&content(&menu.specs, &Link::new(), &Translations::english(), true));
        window.layout(Size::new(300.0, 100.0));
        let mut nodes = window.access_nodes();
        let mut shortcuts = Vec::new();
        while let Some(node) = nodes.pop() {
            shortcuts.extend(node.node.shortcut().map(str::to_owned));
            nodes.extend(node.children);
        }
        shortcuts
    };
    assert_eq!(shown(None), ["Super+E"]);
    assert_eq!(shown(Some("Super+Shift+F9")), ["Super+Shift+F9"]);
    assert_eq!(shown(Some("Ctrl+Alt++")), ["Control+Alt++"]);
}

#[test]
fn a_hint_shows_in_place_of_the_keys_and_the_reader_says_it() {
    let menu = menu::Menu::<Files>::untitled(|entries| {
        entries.push(menu::item(Files).hint(Text::verbatim("found by itself")));
    });
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&content(&menu.specs, &Link::new(), &Translations::english(), true));
    window.layout(Size::new(300.0, 100.0));
    let mut nodes = window.access_nodes();
    let mut said = Vec::new();
    while let Some(node) = nodes.pop() {
        assert_eq!(node.node.shortcut(), None);
        said.extend(node.node.description().cloned());
        nodes.extend(node.children);
    }
    assert_eq!(said, [Text::verbatim("found by itself")]);
}

#[test]
fn a_submenu_s_arrow_is_at_the_end_of_its_row_and_a_line_parts_marks_from_labels() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut window = drawn_menu(direction);
        let rows: Vec<Rect> = (0..3).map(|row| window.node(&[row]).expect("a row").place).collect();
        let scene = window.paint();
        let mut data = vec![0_u8; 200 * 100 * 4];
        let mut pixels = Pixels::new(&mut data, 200, 100, 800).expect("a picture");
        Renderer::new().draw(&scene, &mut pixels, None, &CallingThread);
        // The pixel `along` points from where the row `row` starts to read,
        // `down` from its top.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a place in a small picture"
        )]
        let pixel = |row: usize, along: f64, down: f64| {
            let place = rows[row];
            let x = match direction {
                Direction::LeftToRight => place.left() + along,
                Direction::RightToLeft => place.right() - along - 1.0,
            };
            let at = ((place.top() + down) as usize * 200 + x as usize) * 4;
            data[at..at + 4].to_vec()
        };
        // The line is 3 points before the labels, in every row.
        for row in 0..3 {
            assert_ne!(pixel(row, 29.0, 1.0), pixel(row, 28.0, 1.0), "{direction:?} {row}");
            assert_eq!(pixel(row, 28.0, 1.0), pixel(row, 30.0, 1.0), "{direction:?} {row}");
        }
        // The arrow ends 8 points before the row does.
        let end = rows[2].width() - 8.0;
        assert_ne!(pixel(2, end - 4.0, 12.0), pixel(2, end + 2.0, 12.0), "{direction:?}");
    }
}

/// A menu whose items show keys a person chose for a game.
struct Flags;

impl Component for Flags {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        button(NoteCommand::Share).context_menu(crate::context_menu![
            menu::item(NoteCommand::Archive).game_key(crate::widget::KeyCode::KeyW),
            menu::item(NoteCommand::MoveTo(2)).game_key(None),
        ])
    }

    fn run(&mut self, command: NoteCommand, _cx: &mut Cx<Flags>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

#[test]
fn a_game_s_key_shows_as_the_person_s_keyboard_prints_it_and_is_no_shortcut() {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Flags);
    app.set_layout(crate::testing::KeyboardLayout::French);
    app.press("z");
    assert!(ran().is_empty(), "the game has the key, not the menu");
    app.right_click(Role::Button, "Share");
    app.settle();
    let tree = app.tree();
    let nodes = tree.order().into_iter().filter_map(|id| tree.node(id));
    let hints: Vec<_> =
        nodes.map(|node| node.hint.clone()).filter(|hint| !hint.is_empty()).collect();
    assert_eq!(hints, ["Z"]);
    app.press("z");
    assert!(ran().is_empty(), "nor does it run the item in the open menu");
}
