// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What belongs to a widget follows it as the view around it changes: the
//! surface it shows, the focus a dialog gives back, a press and a drag.
//! And what a modal dialog that opens ends behind it (section 20.3).

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::{Button, PointerKind, Role as Shell};

use super::{Modifiers, TestApp};
use crate::access::Role;
use crate::collection::{Sorts, grid_list, list, table, table_column};
use crate::drag::{DataKind, DragData, DropData, DropOperation};
use crate::element::{Element, IntoElement};
use crate::layout::{Arrangement, arrange};
use crate::widget::Length;
use crate::window_tree::access::AccessNode;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Keys, SetsValue, Standard, Text, button,
    col, context_menu, dialog, menu, popover_button, responsive, slider, text, text_field,
};

thread_local! {
    static RAN: RefCell<Vec<Desk>> = const { RefCell::new(Vec::new()) };
}

/// The commands that ran since the last call.
fn ran() -> Vec<Desk> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Desk {
    /// Opens the dialog, as the button of a row.
    Row(u32),
    /// Puts a row above the others and opens the dialog.
    RowAbove(u32),
    Ask,
    /// Opens the dialog and asks for the focus in the field behind it.
    AskAndFocus,
    Done,
    Rows(Vec<u32>),
    Say(String),
    Slid(f64),
    /// Has a placeholder stand for the view, or not.
    Load(bool),
    Open(bool),
    Locked,
    Dropped(DropData),
    Dragged(Option<DropOperation>),
}

crate::command::shows_standard!(Desk);

impl Commands for Desk {
    fn id(&self) -> &'static str {
        match self {
            Desk::Row(_) => "desk.row",
            Desk::RowAbove(_) => "desk.row-above",
            Desk::Ask => "desk.ask",
            Desk::AskAndFocus => "desk.ask-and-focus",
            Desk::Done => "desk.done",
            Desk::Rows(_) => "desk.rows",
            Desk::Say(_) => "desk.say",
            Desk::Slid(_) => "desk.slid",
            Desk::Load(_) => "desk.load",
            Desk::Open(_) => "desk.open",
            Desk::Locked => "desk.locked",
            Desk::Dropped(_) => "desk.dropped",
            Desk::Dragged(_) => "desk.dragged",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Desk::Row(row) => Text::data(&format!("Row {row}")),
            Desk::RowAbove(row) => Text::data(&format!("Row above {row}")),
            Desk::Ask => Text::verbatim("Ask"),
            Desk::Done => Text::verbatim("Done"),
            Desk::Say(_) => Text::verbatim("Say"),
            Desk::Slid(_) => Text::verbatim("Level"),
            Desk::Open(_) => Text::message_in(
                "test-desk-open",
                "test-desk-open = Share\n    .tooltip = Share this with others\n",
            ),
            Desk::Locked => Text::verbatim("Locked"),
            _ => return None,
        })
    }
}

impl SetsValue<String> for Desk {
    fn with_value(self, value: String) -> Desk {
        Desk::Say(value)
    }
}

impl SetsValue<f64> for Desk {
    fn with_value(self, value: f64) -> Desk {
        Desk::Slid(value)
    }
}

impl SetsValue<bool> for Desk {
    fn with_value(self, value: bool) -> Desk {
        Desk::Open(value)
    }
}

struct Window {
    rows: Vec<u32>,
    asking: bool,
    open: bool,
    said: String,
    level: f64,
    loading: bool,
    view: fn(&Window) -> Element<Desk>,
}

impl Component for Window {
    type Command = Desk;

    fn view(&self) -> Element<Desk> {
        (self.view)(self)
    }

    fn run(&mut self, command: Desk, cx: &mut Cx<Window>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Desk::Row(_) | Desk::Ask => self.asking = true,
            Desk::RowAbove(_) => {
                self.rows.insert(0, 9);
                self.asking = true;
            }
            Desk::AskAndFocus => {
                self.asking = true;
                cx.focus("field");
            }
            Desk::Done => self.asking = false,
            Desk::Rows(rows) => self.rows = rows,
            Desk::Say(said) => self.said = said,
            Desk::Slid(level) => self.level = level,
            Desk::Load(loading) => self.loading = loading,
            Desk::Open(open) => self.open = open,
            Desk::Locked | Desk::Dropped(_) | Desk::Dragged(_) => {}
        }
    }

    fn command_state(&self, command: &Desk) -> CommandState {
        match command {
            Desk::Locked => CommandState::unavailable(Text::verbatim("It is locked")),
            _ => CommandState::available(),
        }
    }
}

fn showing(view: fn(&Window) -> Element<Desk>) -> TestApp {
    ran();
    let rows = vec![1, 2, 3, 4];
    let said = String::new();
    let (level, loading) = (0.2, false);
    let window = Window { rows, asking: false, open: false, said, level, loading, view };
    let mut app = TestApp::showing(window);
    app.resize(400, 400);
    app.settle();
    app
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

fn primary(pressed: bool) -> PointerKind {
    PointerKind::Button { button: Button::Primary, pressed }
}

/// The question every dialog here asks.
fn sure(window: &Window) -> Option<crate::Dialog<Desk>> {
    let question = || dialog(text(Text::verbatim("Sure?"))).button(Desk::Done);
    window.asking.then(|| question().on_cancel(Desk::Done))
}

/// A column of the rows' buttons, each keyed by its row.
fn rows(window: &Window) -> Element<Desk> {
    let rows = window.rows.iter().map(|row| button(Desk::Row(*row)).key(*row));
    arrange(Arrangement::Col, rows).into_element()
}

#[test]
fn the_focus_goes_to_the_rows_of_what_replaces_a_list_and_not_to_its_header() {
    let mut app = showing(|window| {
        let words = |_: &Window, row: &u32| text(Text::data(&format!("Row {row}")));
        let rows = |window: &Window| window.rows.clone();
        let files = if window.open {
            let name = table_column(Text::verbatim("Name"), words).sort_key("name");
            table(rows, [name]).sort(Sorts::by("name"), |_| Desk::Done).into_element()
        } else {
            grid_list(rows, words).into_element()
        };
        col![button(Desk::Ask), files.id("files").height(Length::Fixed(200.0))].into_element()
    });
    app.click(Role::GridCell, "Row 2");
    for (open, what) in [(true, Role::Row), (false, Role::GridCell)] {
        app.run(Desk::Open(open));
        app.settle();
        app.press("Down");
        let now = focused(&mut app).unwrap_or_default();
        assert!(app.has(what, &now), "the focus is on {now:?}, which is no {what:?}");
    }
    // Behind the list the focus is where it was.
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Ask"));
    app.run(Desk::Open(true));
    app.settle();
    assert_eq!(focused(&mut app).as_deref(), Some("Ask"));
}

#[test]
fn a_popover_opened_by_key_under_its_buttons_tooltip_takes_the_keyboard() {
    let mut app = showing(|window| {
        col![popover_button(window.open, Desk::Open, || col![button(Desk::Done)])].into_element()
    });
    app.press("Tab");
    app.advance(Duration::from_millis(700));
    assert_eq!(app.surfaces().len(), 1, "the tooltip shows");
    app.press("Enter");
    app.settle();
    let surfaces = app.surfaces();
    let grabs = surfaces.iter().any(|(id, _)| {
        matches!(app.engine().host.platform().role(*id), Some(Shell::Popup { grab: true, .. }))
    });
    assert!(grabs, "the popover took the tooltip's window, which grabs nothing");
    assert_eq!(focused(&mut app).as_deref(), Some("Done"));
}

#[test]
fn the_focus_goes_to_the_same_part_of_the_row_that_moves_up_when_its_own_goes() {
    let mut app = showing(|window| {
        let rows = window
            .rows
            .iter()
            .map(|row| col![button(Desk::Done), button(Desk::Row(*row))].into_element().key(*row));
        arrange(Arrangement::Col, rows).into_element()
    });
    app.run(Desk::Rows(vec![3, 2, 1]));
    app.click(Role::Button, "Row 3");
    assert_eq!(focused(&mut app).as_deref(), Some("Row 3"));
    app.run(Desk::Rows(vec![2, 1]));
    app.settle();
    assert_eq!(focused(&mut app).as_deref(), Some("Row 2"));
}

#[test]
fn the_dialog_of_a_row_stays_open_as_rows_come_and_go_above_it() {
    let mut app = showing(|window| {
        let rows = window.rows.iter().map(|row| {
            let rename = || dialog(text_field(&window.said, Desk::Say)).button(Desk::Done);
            let asks = (window.asking && *row == 2).then(|| rename().on_cancel(Desk::Done));
            button(Desk::Row(*row)).dialog(asks).key(*row)
        });
        arrange(Arrangement::Col, rows).into_element()
    });
    app.click(Role::Button, "Row 2");
    app.type_text("abc");
    let before = app.surfaces();
    assert_eq!(before.len(), 1);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Done"));
    for rows in [vec![9, 8, 1, 2, 3], vec![2, 3]] {
        app.run(Desk::Rows(rows));
        app.settle();
        assert_eq!(app.surfaces()[0].0, before[0].0, "its window was closed and made again");
        assert_eq!(focused(&mut app).as_deref(), Some("Done"));
    }
    // The field shows what was typed in it as the row moves, too.
    app.press("Shift+Tab");
    app.type_text("d");
    assert_eq!(ran().last(), Some(&Desk::Say("abcd".into())));
    app.run(Desk::Rows(vec![3]));
    app.settle();
    assert!(app.surfaces().is_empty(), "the row left, and its dialog with it");
}

#[test]
fn a_dialog_gives_the_focus_back_to_the_row_that_opened_it_or_to_what_took_its_place() {
    let view = |window: &Window| rows(window).dialog(sure(window));
    let mut app = showing(view);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Row 2"));
    app.press("Enter");
    app.run(Desk::Rows(vec![4, 3, 2, 1]));
    app.press("Escape");
    app.settle();
    assert!(app.surfaces().is_empty());
    assert_eq!(focused(&mut app).as_deref(), Some("Row 2"), "it moved, and the focus with it");

    app.press("Enter");
    app.run(Desk::Rows(vec![4, 3, 1]));
    app.press("Escape");
    app.settle();
    assert_eq!(focused(&mut app).as_deref(), Some("Row 1"), "the row now in its place");
}

#[test]
fn a_dialog_gives_the_focus_back_to_its_row_though_the_same_command_put_one_above() {
    let mut app = showing(|window| {
        let rows = window.rows.iter().map(|row| button(Desk::RowAbove(*row)).key(*row));
        arrange(Arrangement::Col, rows).dialog(sure(window))
    });
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Row above 2"));
    app.press("Enter");
    app.settle();
    assert_eq!(app.surfaces().len(), 1);
    app.press("Escape");
    app.settle();
    assert_eq!(focused(&mut app).as_deref(), Some("Row above 2"));
}

#[test]
fn a_dialog_does_not_give_the_focus_back_to_a_control_that_takes_none_now() {
    let mut app = showing(|window| {
        let first = if window.open { button(Desk::Locked) } else { button(Desk::Ask) };
        col![first, button(Desk::Row(1))].into_element().dialog(sure(window))
    });
    app.press("Enter");
    app.run(Desk::Open(true));
    app.press("Escape");
    app.settle();
    assert_eq!(focused(&mut app).as_deref(), Some("Row 1"));
}

#[test]
fn escape_closes_a_dialog_once_the_app_has_replaced_the_text_composed_in_it() {
    let mut app = showing(|window| {
        let question = || dialog(text_field(&window.said, Desk::Say)).button(Desk::Done);
        let asks = window.asking.then(|| question().on_cancel(Desk::Done));
        col![button(Desk::Ask)].into_element().dialog(asks)
    });
    app.click(Role::Button, "Ask");
    app.compose("abc");
    app.press("Escape");
    assert_eq!(app.surfaces().len(), 1, "the first Escape takes the composition back");
    app.compose("abc");
    app.run(Desk::Say("a value of the app's".into()));
    app.press("Escape");
    assert!(app.surfaces().is_empty());
}

#[test]
fn the_focus_asked_for_behind_a_modal_dialog_comes_once_it_closes() {
    let mut app = showing(|window| {
        let field = text_field(&window.said, Desk::Say).id("field");
        col![button(Desk::Ask), field].into_element().dialog(sure(window))
    });
    app.run(Desk::AskAndFocus);
    app.settle();
    assert_eq!(app.surfaces().len(), 1, "the dialog shows");
    ran();
    app.type_text("abc");
    assert!(ran().is_empty(), "typing reached the field behind the dialog");
    app.press("F6");
    assert_eq!(focused(&mut app).as_deref(), Some("Done"));
    app.press("Enter");
    app.settle();
    app.type_text("abc");
    assert_eq!(
        ran(),
        [Desk::Done, Desk::Say("a".into()), Desk::Say("ab".into()), Desk::Say("abc".into())]
    );
}

#[test]
fn a_dialog_that_opens_over_the_palette_closes_it_and_takes_its_keys() {
    let mut app = showing(|window| rows(window).dialog(sure(window)));
    app.press("Tab");
    app.press("Ctrl+Shift+P");
    assert_eq!(app.surfaces().len(), 1, "the palette");
    app.run(Desk::Ask);
    app.settle();
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1);
    let shell = app.engine().host.platform().role(surfaces[0].0);
    assert!(matches!(shell, Some(Shell::Dialog { modal: true, .. })), "{shell:?}");
    assert_eq!(focused(&mut app).as_deref(), Some("Done"));
    app.press("Enter");
    app.settle();
    assert!(app.surfaces().is_empty());
    assert_eq!(focused(&mut app).as_deref(), Some("Row 2"), "where it was before the palette");
}

#[test]
fn a_menu_in_a_dialog_is_made_for_the_field_the_focus_was_in_there() {
    fn copy(_: &Window) -> crate::menu::ContextMenu<Desk> {
        context_menu![menu::item(Standard::Copy)]
    }
    let mut app = showing(|window| {
        let content = col![
            text_field(&window.said, Desk::Say),
            text(Text::verbatim("Beside")).context_menu(copy)
        ];
        let asks = window.asking.then(|| dialog(content).button(Desk::Done));
        col![button(Desk::Ask)].into_element().dialog(asks)
    });
    app.click(Role::Button, "Ask");
    app.settle();
    app.type_text("abc");
    app.press("Ctrl+A");
    app.right_click(Role::Label, "Beside");
    app.settle();
    // The menu is read in the dialog's tree, as the dialog is a window of
    // its own and the menu a popup of that window.
    assert!(app.find(Role::MenuItem, "Copy").is_enabled());
    app.press("Escape");
    app.settle();
    app.expect_none(Role::MenuItem, "Copy");
    app.type_text("d");
    assert_eq!(ran().last(), Some(&Desk::Say("d".into())), "the selection was typed over");
}

#[test]
fn a_press_stays_with_its_button_when_a_row_comes_above_it() {
    let mut app = showing(rows);
    let from = app.middle_of(Role::Button, "Row 2");
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(primary(true), from, Modifiers::NONE);
    app.run(Desk::Rows(vec![9, 1, 2, 3, 4]));
    app.settle();
    ran();
    // Row 1 is under the pointer now, which was never pressed; the button
    // that was has moved down.
    let to = app.middle_of(Role::Button, "Row 2");
    assert_ne!(from, to);
    app.pointer(PointerKind::Move, to, Modifiers::NONE);
    app.pointer(primary(false), to, Modifiers::NONE);
    app.settle();
    assert_eq!(ran(), [Desk::Row(2)]);
}

#[test]
fn a_press_ends_where_a_placeholder_covers_the_control_it_went_to() {
    let mut app = showing(|window| {
        let level = slider(window.level, Desk::Slid).range(0.0..=1.0);
        col![level, button(Desk::Done)].placeholder_while(window.loading).into_element()
    });
    let slider = app.middle_of(Role::Slider, "Level");
    let done = app.middle_of(Role::Button, "Done");
    for at in [slider, done] {
        app.pointer(PointerKind::Move, at, Modifiers::NONE);
        app.pointer(primary(true), at, Modifiers::NONE);
        app.run(Desk::Load(true));
        app.settle();
        ran();
        app.pointer(primary(false), at, Modifiers::NONE);
        app.run(Desk::Load(false));
        app.settle();
        app.pointer(PointerKind::Move, (at.0 + 20.0, at.1), Modifiers::NONE);
        app.settle();
        assert_eq!(ran(), [Desk::Load(false)], "it still held the pointer");
    }
    app.click(Role::Button, "Done");
    assert_eq!(ran(), [Desk::Done]);
}

/// The rows as a list that is dragged and takes drops.
fn shelf(_: &Window) -> Element<Desk> {
    fn keys(window: &Window) -> Keys<u32> {
        window.rows.iter().copied().collect()
    }
    list(keys, |_: &Window, row: &u32| text(format!("Item {row}")))
        .drag(|_: &Window, keys: &Keys<u32>| DragData::own(keys.clone()).on_done(Desk::Dragged))
        .drop(&[DataKind::own::<Keys<u32>>()], Desk::Dropped)
        .accessible_name(Text::verbatim("Shelf"))
        .into_element()
}

/// Presses "Item 2" of the shelf, has the shelf hold `rows`, and drags on
/// to its foot. Gives the keys that were dropped there.
fn dragged_after(rows: Vec<u32>) -> Option<Vec<u32>> {
    let mut app = showing(shelf);
    let from = app.middle_of(Role::ListItem, "Item 2");
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(primary(true), from, Modifiers::NONE);
    app.run(Desk::Rows(rows));
    app.settle();
    let foot = (from.0, 300.0);
    for to in [(from.0, from.1 + 6.0), foot] {
        app.pointer(PointerKind::Move, to, Modifiers::NONE);
    }
    app.pointer(primary(false), foot, Modifiers::NONE);
    app.settle();
    ran().into_iter().find_map(|command| match command {
        Desk::Dropped(data) => data.own::<Keys<u32>>().map(|keys| keys.to_vec()),
        _ => None,
    })
}

#[test]
fn a_drag_takes_the_row_that_was_pressed_wherever_it_is_when_it_starts() {
    assert_eq!(dragged_after(vec![9, 1, 2, 3, 4]), Some(vec![2]));
    assert_eq!(dragged_after(vec![1, 3, 4]), None, "the row pressed has left the list");
}

#[test]
fn a_modal_dialog_that_opens_ends_the_drag_behind_it() {
    let mut app = showing(|window| {
        let card = text(Text::verbatim("Card"))
            .drag(|_: &Window| DragData::own(7_u32).on_done(Desk::Dragged));
        let note = text(Text::verbatim("Note"))
            .drag(|_: &Window| DragData::text("a note").on_done(Desk::Dragged));
        let kinds = [DataKind::Text, DataKind::own::<u32>()];
        let desk = text(Text::verbatim("Desk")).drop(&kinds, Desk::Dropped);
        col![card, note, desk].spacing(60.0).into_element().dialog(sure(window))
    });
    let to = app.middle_of(Role::Label, "Desk");
    let mut asked_during = |name: &str| {
        app.start_drag((Role::Label, name), to, Modifiers::NONE);
        app.pointer(PointerKind::Move, to, Modifiers::NONE);
        app.run(Desk::Ask);
        app.settle();
        let asked = ran();
        app.pointer(primary(false), to, Modifiers::NONE);
        app.settle();
        let let_go = ran();
        app.press("Escape");
        ran();
        (asked, let_go)
    };
    assert_eq!(asked_during("Card"), (vec![Desk::Ask, Desk::Dragged(None)], vec![]));
    // What another program takes goes on over its windows.
    assert_eq!(asked_during("Note"), (vec![Desk::Ask], vec![Desk::Dragged(None)]));
    // The next drag, once the dialog is answered, is as any other.
    app.drag((Role::Label, "Card"), (Role::Label, "Desk"));
    let dropped = ran().into_iter().filter(|command| matches!(command, Desk::Dropped(_)));
    assert_eq!(dropped.count(), 1);
}

#[test]
fn a_command_that_cannot_run_is_grayed_in_a_dialog_from_its_first_frame() {
    let mut app = showing(|window| {
        let locked = || dialog(button(Desk::Locked)).button(Desk::Done);
        col![button(Desk::Ask)].into_element().dialog(window.asking.then(locked))
    });
    app.click(Role::Button, "Ask");
    assert!(!app.find(Role::Button, "Locked").is_enabled());
}

#[test]
fn a_command_that_cannot_run_is_grayed_in_a_view_built_for_its_room() {
    let mut app = showing(|_| responsive(|_: &Window, _| button(Desk::Locked).into_element()));
    assert!(!app.find(Role::Button, "Locked").is_enabled());
}

/// The commands the node numbered `id` among `nodes` and the nodes below
/// them offers the reader.
fn offered(nodes: &[AccessNode], id: u32) -> Option<Vec<&str>> {
    nodes.iter().find_map(|node| {
        if node.id != id {
            return offered(&node.children, id);
        }
        Some(node.node.commands().iter().map(|(command, _)| command.as_str()).collect())
    })
}

#[test]
fn a_command_that_cannot_run_is_grayed_in_a_row_as_it_scrolls_into_sight() {
    let mut app = showing(|window| {
        let label = |window: &Window, row: &u32| match row {
            60 => col![text(Text::verbatim("Item 60")), button(Desk::Locked), button(Desk::Ask)]
                .into_element(),
            _ => text(format!("Item {row} of {}", window.rows.len())).into_element(),
        };
        list(|window: &Window| window.rows.iter().copied().collect::<Keys<u32>>(), label)
            .id("rows")
            .accessible_name(Text::data(&format!("{} rows", window.rows.len())))
            .into_element()
    });
    app.run(Desk::Rows((1..=90).collect()));
    app.expect_none(Role::ListItem, "Item 60");
    app.scroll(Role::List, "90 rows", crate::layout::Vector::new(0.0, 10_000.0));
    let item = app.find(Role::ListItem, "Item 60").id();
    let nodes = app.engine_mut().host.shown_mut().tree_mut().access_nodes();
    let offered = offered(&nodes, item).expect("the row is read as one");
    assert_eq!(offered, ["desk.ask"], "what the row's controls can run");
}

#[test]
fn the_details_of_a_row_that_left_do_not_open_again_when_it_is_back() {
    let mut app = showing(|window| {
        let rows = window.rows.iter().map(|row| {
            text(format!("Item {row}"))
                .hover_card(|| text(Text::verbatim("About it")).into_element())
                .key(*row)
        });
        arrange(Arrangement::Col, rows).into_element()
    });
    let item = app.find(Role::Label, "Item 2").id();
    let path = app.engine().host.shown().tree().path_of(accesskit::NodeId(item.into()));
    assert!(app.engine_mut().host.show_details(&path.expect("the row shows")));
    assert_eq!(app.surfaces().len(), 1);
    app.run(Desk::Rows(vec![1, 3]));
    assert!(app.surfaces().is_empty());
    app.run(Desk::Rows(vec![1, 2, 3]));
    assert!(app.surfaces().is_empty());
}

/// A window that names what it doesn't show.
struct Astray;

#[derive(Clone, Debug, PartialEq)]
struct Look(bool);

impl Commands for Look {
    fn id(&self) -> &'static str {
        "astray.look"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl Component for Astray {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        let words = |words| text(Text::verbatim(words));
        responsive(move |_: &Astray, _| {
            col![
                button(Look(false)).content(words("First")),
                button(Look(true)).content(words("There")).id("there"),
            ]
            .into_element()
        })
    }

    fn run(&mut self, Look(there): Look, cx: &mut Cx<Astray>) {
        cx.focus(if there { "there" } else { "nowhere" });
    }
}

#[test]
fn a_focus_asked_for_by_a_command_that_changes_nothing_is_given_at_once() {
    let mut app = TestApp::showing(Astray);
    assert!(!app.find_id("there").has_focus());
    app.run(Look(true));
    assert!(app.find_id("there").has_focus());
}

#[test]
#[should_panic(expected = "cx.focus(\"nowhere\")")]
fn a_focus_that_finds_nothing_fails_the_test() {
    let mut app = TestApp::showing(Astray);
    app.run(Look(true));
    app.run(Look(false));
    app.settle();
}
