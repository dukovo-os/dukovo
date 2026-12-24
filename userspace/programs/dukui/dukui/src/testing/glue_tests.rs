// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where popups, menus and the reader meet: Show Details in a context menu, the
//! reason a grayed item gives, a tooltip or a hover card as the reader's
//! description, the standard menus' contents, and the bar's time while a
//! popup is open.

use std::cell::RefCell;
use std::time::Duration;

use crate::access::Role;
use crate::testing::TestApp;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Text, button, col,
    menu, menu_bar, text, toggle,
};

thread_local! {
    /// The commands that ran, in order.
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<&'static str> {
    RAN.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum G {
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Refresh,
    Bold,
    Italic,
    Minimize,
    NewTab,
    Archive,
    Locked,
    Explain,
    Mute(bool),
    Trash,
    Contact,
}

impl Commands for G {
    fn id(&self) -> &'static str {
        match self {
            G::ZoomIn => "glue.zoom-in",
            G::ZoomOut => "glue.zoom-out",
            G::ZoomReset => "glue.zoom-reset",
            G::Refresh => "glue.refresh",
            G::Bold => "glue.bold",
            G::Italic => "glue.italic",
            G::Minimize => "glue.minimize",
            G::NewTab => "glue.new-tab",
            G::Archive => "glue.archive",
            G::Locked => "glue.locked",
            G::Explain => "glue.explain",
            G::Mute(_) => "glue.mute",
            G::Trash => "glue.trash",
            G::Contact => "glue.contact",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            G::ZoomIn => Attributes::new().standard("view.zoom-in"),
            G::ZoomOut => Attributes::new().standard("view.zoom-out"),
            G::ZoomReset => Attributes::new().standard("view.zoom-reset"),
            G::Refresh => Attributes::new().standard("view.refresh"),
            G::Bold => Attributes::new().standard("format.bold"),
            G::Italic => Attributes::new().standard("format.italic"),
            G::Minimize => Attributes::new().standard("window.minimize"),
            G::NewTab => Attributes::new().standard("window.new-tab"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            G::Archive => Text::verbatim("Archive"),
            G::Locked => Text::verbatim("Empty Trash"),
            G::Explain => Text::message_in(
                "glue-explain",
                "glue-explain = Explain\n    .tooltip = Says what the note is for\n",
            ),
            G::Mute(_) => Text::message_in(
                "glue-mute",
                "glue-mute = Mute\n    .tooltip = Silences the note's sounds\n",
            ),
            G::Trash => Text::verbatim("Trash"),
            G::Contact => Text::verbatim("Contact"),
            other => Text::data(other.id()),
        })
    }
}

impl crate::SetsValue<bool> for G {
    fn with_value(self, value: bool) -> G {
        G::Mute(value)
    }
}

struct Glue {
    muted: bool,
}

impl Glue {
    fn card() -> Element<G> {
        col![text(Text::verbatim("Ana Silva")), text(Text::verbatim("Writes the notes"))]
            .into_element()
    }

    #[allow(clippy::unused_self)]
    fn menu(&self) -> menu::ContextMenu<G> {
        crate::context_menu![menu::item(G::Archive)]
    }
}

impl Component for Glue {
    type Command = G;

    fn view(&self) -> Element<G> {
        let bar = menu_bar![menu::view![], menu::format![], menu::window![],];
        let all = col![
            bar,
            text(Text::verbatim("Ana")).hover_card(Glue::card).context_menu(Glue::menu),
            text(Text::verbatim("Bare"))
                .context_menu(Glue::menu)
                .tooltip(Text::verbatim("Tipped after the menu")),
            text(Text::verbatim("Later")).context_menu(Glue::menu).hover_card(Glue::card),
            text(Text::verbatim("Plain")).tooltip(Text::verbatim("A note about it")),
            text(Text::verbatim("Said once")).tooltip(Text::verbatim("Said once")),
            button(G::Explain),
            button(G::Archive),
            button(G::Contact).hover_card(Glue::card).context_menu(Glue::menu),
            toggle(self.muted, G::Mute),
            button(G::Trash),
            button(G::Locked),
        ];
        [
            G::ZoomIn,
            G::ZoomOut,
            G::ZoomReset,
            G::Refresh,
            G::Bold,
            G::Italic,
            G::Minimize,
            G::NewTab,
        ]
        .into_iter()
        .fold(all.into_element(), IntoElement::offer)
    }

    fn run(&mut self, command: G, cx: &mut Cx<Glue>) {
        RAN.with_borrow_mut(|ran| ran.push(command.id()));
        match command {
            G::Mute(muted) => self.muted = muted,
            G::Trash => {
                cx.undo(G::Archive);
                cx.offer_undo(Text::verbatim("Moved to the trash"));
            }
            _ => {}
        }
    }

    fn command_state(&self, command: &G) -> CommandState {
        match command {
            G::Locked => CommandState::unavailable(Text::verbatim("The trash is locked")),
            _ => CommandState::available(),
        }
    }
}

fn app() -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Glue { muted: false });
    app.resize(360, 360);
    app
}

#[test]
fn a_context_menu_of_an_element_with_a_card_ends_with_show_details() {
    for name in ["Ana", "Later"] {
        let mut app = app();
        app.right_click(Role::Label, name);
        app.expect(Role::MenuItem, "Archive");
        app.expect(Role::MenuItem, "Show Details");
        app.click(Role::MenuItem, "Show Details");
        let surfaces = app.surfaces();
        assert_eq!(surfaces.len(), 1, "{name}: only the card is open, the menu is closed");
        app.expect(Role::Label, "Ana Silva");
        app.press("Escape");
        assert!(app.surfaces().is_empty(), "{name}");
    }
}

#[test]
fn a_context_menu_of_an_element_without_a_card_has_no_show_details() {
    let mut app = app();
    app.right_click(Role::Label, "Bare");
    app.expect(Role::MenuItem, "Archive");
    app.expect_none(Role::MenuItem, "Show Details");
}

#[test]
fn show_details_by_the_keyboard_opens_the_card() {
    let mut app = app();
    app.find(Role::Button, "Contact").perform(crate::access::Action::Focus);
    app.press("Shift+F10");
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("Archive"));
    app.press("Down");
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("Show Details"));
    app.press("Enter");
    app.expect(Role::Label, "Ana Silva");
    assert_eq!(app.surfaces().len(), 1, "the menu closed and the card opened");
}

#[test]
fn a_grayed_button_gives_its_reason_to_the_reader() {
    let mut app = app();
    let button = app.find(Role::Button, "Empty Trash");
    assert!(!button.is_enabled());
    assert_eq!(button.reason(), "The trash is locked");
}

#[test]
fn a_tooltip_is_the_elements_description() {
    let mut app = app();
    assert_eq!(app.find(Role::Label, "Plain").description(), "A note about it");
    let repeats_its_name = app.find(Role::Label, "Said once");
    assert_eq!(repeats_its_name.description(), "");
}

#[test]
fn a_tooltip_set_after_a_context_menu_describes_the_element_all_the_same() {
    let mut app = app();
    assert_eq!(app.find(Role::Label, "Bare").description(), "Tipped after the menu");
}

#[test]
fn a_hover_card_is_read_as_its_elements_description() {
    let mut app = app();
    assert_eq!(app.find(Role::Label, "Ana").description(), "Ana Silva, Writes the notes");
}

#[test]
fn a_commands_tooltip_is_added_to_its_controls_description() {
    let mut app = app();
    assert_eq!(app.find(Role::Button, "Explain").description(), "Says what the note is for");
    assert_eq!(app.find(Role::Button, "Archive").description(), "");
    assert_eq!(
        app.find(Role::CheckBox, "Mute").description(),
        "Silences the note's sounds",
        "a toggle too"
    );
}

#[test]
fn the_bar_keeps_its_time_while_a_popup_is_open_and_the_question_stays() {
    let mut app = app();
    app.click(Role::Button, "Trash");
    assert!(app.note().is_some());
    app.press("Ctrl+Shift+P");
    assert_eq!(app.surfaces().len(), 1, "the palette is a popup");
    app.advance(Duration::from_secs(6));
    assert_eq!(app.note(), None, "the bar's five seconds run while the palette is open");
}

#[test]
fn more_time_lengthens_the_bar() {
    let mut app = app();
    app.set_more_time(3.0);
    app.click(Role::Button, "Trash");
    app.advance(Duration::from_secs(14));
    assert!(app.note().is_some(), "three times five seconds");
    app.advance(Duration::from_secs(2));
    assert_eq!(app.note(), None);
    crate::system::set_more_time(1.0);
}

/// The names of the items of the one open menu, in order.
fn open_menu(app: &mut TestApp, title: &str) -> Vec<String> {
    app.find(Role::Button, "Explain").perform(crate::access::Action::Focus);
    app.click(Role::MenuItem, title);
    app.find(Role::Menu, "").items()
}

#[test]
fn the_view_menu_lists_the_zoom_refresh_and_full_screen_commands_the_window_handles() {
    let mut app = app();
    assert_eq!(
        open_menu(&mut app, "View"),
        ["Zoom In", "Zoom Out", "Actual Size", "Refresh", "Full Screen"],
        "Picture in Picture is left out: nothing handles it; every window goes full screen"
    );
}

#[test]
fn the_format_menu_lists_the_format_commands_the_window_handles() {
    let mut app = app();
    assert_eq!(open_menu(&mut app, "Format"), ["Bold", "Italic"]);
}

#[test]
fn the_window_menu_lists_the_window_commands_the_window_handles() {
    let mut app = app();
    assert_eq!(open_menu(&mut app, "Window"), ["Minimize", "New Tab"]);
}

#[test]
fn a_standard_menu_item_reaches_the_command_that_handles_it() {
    let mut app = app();
    open_menu(&mut app, "View");
    app.click(Role::MenuItem, "Refresh");
    assert_eq!(ran(), ["glue.refresh"]);
}

#[test]
fn golden_context_menu_with_show_details() {
    let mut app = app();
    app.resize(260, 200);
    app.right_click(Role::Label, "Ana");
    // The menu fades in as it opens: the images are of where it ends.
    app.settle();
    app.snapshot_in("context-menu-details", crate::testing::Variants::ALL);
}

/// A window whose `confirm` commands are reached every way but a control.
mod asks {
    use super::*;
    use crate::{Keys, list};

    #[derive(Clone, Debug, PartialEq)]
    pub(super) enum A {
        Erase,
        Open(u32),
        Tell,
    }

    impl Commands for A {
        fn id(&self) -> &'static str {
            match self {
                A::Erase => "asks.erase",
                A::Open(_) => "asks.open",
                A::Tell => "asks.tell",
            }
        }

        fn attributes(&self) -> Attributes {
            match self {
                A::Erase => Attributes::new().confirm().global_shortcut("Ctrl+Alt+E"),
                A::Open(_) => Attributes::new().confirm(),
                A::Tell => Attributes::new(),
            }
        }

        fn message(&self) -> Option<Text> {
            Some(match self {
                A::Erase => Text::message_in(
                    "asks-erase",
                    "asks-erase = Erase\n    .confirm = Erase everything?\n",
                ),
                A::Open(_) => Text::message_in(
                    "asks-open",
                    "asks-open = Open Row\n    .confirm = Open this row?\n",
                ),
                A::Tell => Text::verbatim("Tell"),
            })
        }
    }

    pub(super) struct Asks;

    impl Asks {
        #[allow(clippy::unused_self)]
        fn ids(&self) -> Keys<u32> {
            Keys::from(vec![1, 2, 3])
        }
    }

    impl Component for Asks {
        type Command = A;

        fn start(&self, cx: &mut Cx<Asks>) {
            cx.global_shortcut(A::Erase);
        }

        fn view(&self) -> Element<A> {
            col![
                button(A::Erase),
                button(A::Tell),
                list(Asks::ids, |_: &Asks, id: &u32| text(format!("Row {id}")))
                    .on_activate(A::Open)
                    .accessible_name(Text::verbatim("Rows")),
            ]
            .into_element()
        }

        fn run(&mut self, command: A, cx: &mut Cx<Asks>) {
            RAN.with_borrow_mut(|ran| ran.push(command.id()));
            if command == A::Tell {
                cx.show_note(Text::verbatim("Told")).command(A::Erase);
            }
        }
    }

    pub(super) fn app() -> TestApp {
        RAN.with_borrow_mut(Vec::clear);
        let mut app = TestApp::showing(Asks);
        app.resize(300, 240);
        app
    }
}

/// Answers the question on screen: yes presses the button named for the
/// command, no is Cancel.
fn answer(app: &mut TestApp, question: &str, yes: Option<&str>) {
    app.expect(Role::Heading, question);
    let mut question = app.within(Role::AlertDialog, question);
    question.find(Role::Button, yes.unwrap_or("Cancel")).perform(crate::access::Action::Default);
}

#[test]
fn a_lists_on_activate_asks_before_a_confirm_command() {
    let mut app = asks::app();
    app.find(Role::ListItem, "Row 2").perform(crate::access::Action::Default);
    assert!(ran().is_empty(), "{:?}", ran());
    answer(&mut app, "Open this row?", None);
    assert!(ran().is_empty());
    app.find(Role::ListItem, "Row 2").perform(crate::access::Action::Default);
    answer(&mut app, "Open this row?", Some("Open Row"));
    assert_eq!(ran(), ["asks.open"]);
}

#[test]
fn the_palette_asks_before_a_confirm_command() {
    let mut app = asks::app();
    app.press("Ctrl+Shift+P");
    app.type_text("Erase");
    app.press("Enter");
    assert!(ran().is_empty(), "{:?}", ran());
    answer(&mut app, "Erase everything?", Some("Erase"));
    assert_eq!(ran(), ["asks.erase"]);
}

#[test]
fn a_global_shortcut_asks_before_a_confirm_command() {
    let mut app = asks::app();
    app.press_global("Ctrl+Alt+E");
    assert!(ran().is_empty(), "{:?}", ran());
    answer(&mut app, "Erase everything?", None);
    assert!(ran().is_empty());
    app.press_global("Ctrl+Alt+E");
    answer(&mut app, "Erase everything?", Some("Erase"));
    assert_eq!(ran(), ["asks.erase"]);
}

#[test]
fn a_notes_button_asks_before_a_confirm_command() {
    let mut app = asks::app();
    app.click(Role::Button, "Tell");
    app.within(Role::Status, "Told")
        .find(Role::Button, "Erase")
        .perform(crate::access::Action::Default);
    assert_eq!(ran(), ["asks.tell"], "the bar's button asked, it did not run");
    answer(&mut app, "Erase everything?", None);
}

fn at(app: &mut TestApp) -> String {
    app.focused().map_or_else(String::new, |found| found.text())
}

#[test]
fn f6_goes_round_the_bar_and_the_apps_own_place() {
    let mut app = app();
    app.find(Role::Button, "Archive").perform(crate::access::Action::Focus);
    app.click(Role::Button, "Trash");
    app.find(Role::Button, "Archive").perform(crate::access::Action::Focus);
    app.press("F6");
    assert_eq!(at(&mut app), "Moved to the trash", "the bar at the foot is a stop");
    app.press("F6");
    assert_eq!(at(&mut app), "Archive", "then back to where the focus was");
    app.press("Shift+F6");
    assert_eq!(at(&mut app), "Moved to the trash", "Shift goes the other way");
    app.press("Shift+F6");
    assert_eq!(at(&mut app), "Archive");
}

#[test]
fn f6_with_no_region_does_nothing() {
    let mut app = app();
    app.find(Role::Button, "Archive").perform(crate::access::Action::Focus);
    app.press("F6");
    assert_eq!(at(&mut app), "Archive");
}

/// A list and a table with a selection and a context menu each.
mod rows {
    use super::*;
    use crate::{Keys, Selection, SelectionChange, list, table, table_column};

    thread_local! {
        /// The keys the table has selected.
        pub(super) static TABLED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(super) enum R {
        Select(SelectionChange<u32>),
        Open,
    }

    impl Commands for R {
        fn id(&self) -> &'static str {
            match self {
                R::Select(_) => "rows.select",
                R::Open => "rows.open",
            }
        }

        fn attributes(&self) -> Attributes {
            match self {
                R::Select(_) => Attributes::new().internal(),
                R::Open => Attributes::new(),
            }
        }

        fn message(&self) -> Option<Text> {
            match self {
                R::Select(_) => None,
                R::Open => Some(Text::verbatim("Open")),
            }
        }
    }

    pub(super) struct Rows {
        pub(super) listed: Selection<u32>,
        pub(super) tabled: Selection<u32>,
    }

    impl Rows {
        #[allow(clippy::unused_self)]
        fn ids(&self) -> Keys<u32> {
            Keys::from(vec![1, 2, 3])
        }

        #[allow(clippy::unused_self)]
        fn menu(&self) -> menu::ContextMenu<R> {
            crate::context_menu![menu::item(R::Open)]
        }
    }

    impl Component for Rows {
        type Command = R;

        fn view(&self) -> Element<R> {
            let items = list(Rows::ids, |_: &Rows, id: &u32| text(format!("Item {id}")))
                .selection(&self.listed, R::Select)
                .accessible_name(Text::verbatim("Items"))
                .into_element()
                .context_menu(Rows::menu);
            let grid = table(
                Rows::ids,
                [table_column(Text::verbatim("Name"), |_: &Rows, id: &u32| {
                    text(format!("Cell {id}"))
                })],
            )
            .selection(&self.tabled, R::Select)
            .accessible_name(Text::verbatim("Cells"))
            .into_element()
            .context_menu(Rows::menu);
            col![items, grid].into_element()
        }

        fn run(&mut self, command: R, _cx: &mut Cx<Rows>) {
            RAN.with_borrow_mut(|ran| ran.push(command.id()));
            if let R::Select(change) = command {
                // The two selections are told apart by the keys' range.
                self.listed.apply(change.clone());
                self.tabled.apply(change);
                TABLED.with_borrow_mut(|keys| *keys = self.tabled.keys().to_vec());
            }
        }
    }

    pub(super) fn app() -> TestApp {
        RAN.with_borrow_mut(Vec::clear);
        let mut app =
            TestApp::showing(Rows { listed: Selection::default(), tabled: Selection::default() });
        app.resize(300, 300);
        app
    }
}

#[test]
fn a_secondary_press_on_an_unselected_row_selects_it_before_the_menu_opens() {
    let mut app = rows::app();
    app.click(Role::ListItem, "Item 1");
    app.right_click(Role::ListItem, "Item 3");
    app.expect(Role::MenuItem, "Open");
    assert!(app.find(Role::ListItem, "Item 3").is_selected());
    assert!(!app.find(Role::ListItem, "Item 1").is_selected(), "the menu acts on that row alone");
}

#[test]
fn a_secondary_press_on_a_selected_row_keeps_the_selection() {
    let mut app = rows::app();
    app.click(Role::ListItem, "Item 1");
    app.click_with(Role::ListItem, "Item 2", crate::testing::Modifiers::CTRL);
    app.right_click(Role::ListItem, "Item 2");
    app.expect(Role::MenuItem, "Open");
    assert!(app.find(Role::ListItem, "Item 1").is_selected());
    assert!(app.find(Role::ListItem, "Item 2").is_selected());
}

#[test]
fn a_secondary_press_on_a_table_row_selects_it_too() {
    let mut app = rows::app();
    app.click(Role::RowHeader, "Cell 1");
    app.right_click(Role::RowHeader, "Cell 2");
    app.expect(Role::MenuItem, "Open");
    assert_eq!(rows::TABLED.with_borrow(Clone::clone), [2]);
}

#[test]
fn a_context_menu_opened_by_key_on_a_list_opens_at_the_row_with_the_keyboard() {
    let mut app = rows::app();
    app.click(Role::ListItem, "Item 1");
    app.press("Down");
    app.press("Down");
    let [_, top, _, height] = app.find(Role::ListItem, "Item 3").place().expect("laid out");
    app.press("Shift+F10");
    app.expect(Role::MenuItem, "Open");
    let surfaces = app.surfaces();
    let area = surfaces[0].1.expect("the window server placed it");
    assert!(area.y.abs_diff(top + height) <= 1, "{area:?} under the row at {top}+{height}");
}
