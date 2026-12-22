// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 23a audit's cases in a window.

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::{Button, PointerKind, Role as Shell};

use super::TestApp;
use crate::access::{Action, Role};
use crate::drag::{DataKind, DragData, DropData};
use crate::prelude::*;
use crate::testing::Modifiers;
use crate::time::Date;
use crate::{Attributes, SetsValue};

thread_local! {
    static RAN: RefCell<Vec<X>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<X> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum X {
    Row(u32),
    Ask,
    AskAndFocus,
    Done,
    Turn,
    Insert(u32),
    Remove(u32),
    Say(String),
    Open(bool),
    Day(Date),
    Locked,
    Select(SelectionChange<u32>),
    Near,
    Fill(u32),
    Dropped(DropData),
    Ran(&'static str),
}

impl Commands for X {
    fn id(&self) -> &'static str {
        match self {
            X::Row(_) => "x.row",
            X::Ask => "x.ask",
            X::AskAndFocus => "x.ask-and-focus",
            X::Done => "x.done",
            X::Turn => "x.turn",
            X::Insert(_) => "x.insert",
            X::Remove(_) => "x.remove",
            X::Say(_) => "x.say",
            X::Open(_) => "x.open",
            X::Day(_) => "x.day",
            X::Locked => "x.locked",
            X::Select(_) => "x.select",
            X::Near => "x.near",
            X::Fill(_) => "x.fill",
            X::Dropped(_) => "x.dropped",
            X::Ran(id) => id,
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            X::Open(_) => Attributes::new().view(),
            X::Row(_) | X::Ask | X::Done | X::Say(_) | X::Day(_) | X::Locked | X::Ran(_) => {
                Attributes::new()
            }
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            X::Row(n) => Text::data(&format!("Row {n}")),
            X::Ask => Text::verbatim("Ask"),
            X::Done => Text::verbatim("Done"),
            X::Say(_) => Text::verbatim("Say"),
            X::Open(_) => Text::message_in(
                "x-open",
                "x-open = Share\n    .tooltip = Share this with others\n",
            ),
            X::Day(_) => Text::verbatim("Day"),
            X::Locked => Text::verbatim("Locked"),
            X::Ran(id) => Text::verbatim(id),
            _ => return None,
        })
    }
}

impl SetsValue<String> for X {
    fn with_value(self, value: String) -> X {
        X::Say(value)
    }
}

impl SetsValue<bool> for X {
    fn with_value(self, value: bool) -> X {
        X::Open(value)
    }
}

impl SetsValue<Date> for X {
    fn with_value(self, value: Date) -> X {
        X::Day(value)
    }
}

pub(super) struct Any {
    rows: Vec<u32>,
    asking: bool,
    open: bool,
    said: String,
    selection: Selection<u32>,
    view: fn(&Any) -> Element<X>,
}

fn showing(view: fn(&Any) -> Element<X>) -> TestApp {
    ran();
    let mut app = TestApp::showing(Any {
        rows: vec![1, 2, 3, 4],
        asking: false,
        open: false,
        said: String::new(),
        selection: Selection::default(),
        view,
    });
    app.resize(400, 400);
    app.settle();
    app
}

impl Component for Any {
    type Command = X;

    fn view(&self) -> Element<X> {
        (self.view)(self)
    }

    fn run(&mut self, command: X, cx: &mut Cx<Any>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            X::Row(_) | X::Ask => self.asking = true,
            X::AskAndFocus => {
                self.asking = true;
                cx.focus("field");
            }
            X::Done => self.asking = false,
            X::Turn => self.rows.reverse(),
            X::Insert(n) => self.rows.insert(0, n),
            X::Remove(n) => self.rows.retain(|row| *row != n),
            X::Fill(n) => self.rows = (1..=n).collect(),
            X::Say(said) => self.said = said,
            X::Open(open) => self.open = open,
            X::Select(change) => self.selection.apply(change),
            _ => {}
        }
    }

    fn command_state(&self, command: &X) -> CommandState {
        match command {
            X::Locked => CommandState::unavailable(Text::verbatim("It is locked")),
            X::Day(_) if self.open => CommandState::unavailable(Text::verbatim("It is locked")),
            _ => CommandState::available(),
        }
    }
}

const MS: fn(u64) -> Duration = Duration::from_millis;

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

fn press_button(pressed: bool) -> PointerKind {
    PointerKind::Button { button: Button::Primary, pressed }
}

#[test]
fn audit_h1_a_popover_opened_by_key_under_its_tooltip_grabs() {
    let mut app = showing(|any| {
        col![popover_button(any.open, X::Open, || col![button(X::Done)])].into_element()
    });
    app.press("Tab");
    app.advance(MS(700));
    assert_eq!(app.surfaces().len(), 1, "the tooltip shows");
    app.press("Enter");
    app.settle();
    assert_eq!(ran(), [X::Open(true)]);
    let surfaces = app.surfaces();
    let grabs = surfaces.iter().any(|(id, _)| {
        matches!(app.engine().host.platform().role(*id), Some(Shell::Popup { grab: true, .. }))
    });
    assert!(grabs, "the popover does not grab");
    assert_eq!(focused(&mut app).as_deref(), Some("Done"));
}

fn rows_with_dialog(any: &Any) -> Element<X> {
    let rows = any.rows.iter().map(|n| {
        let asks = (any.asking && *n == 2)
            .then(|| dialog(text_field(&any.said, X::Say)).button(X::Done).on_cancel(X::Done));
        button(X::Row(*n)).dialog(asks).id(*n)
    });
    crate::layout::arrange(crate::layout::Arrangement::Col, rows).into_element()
}

#[test]
fn audit_h2_a_row_added_above_keeps_the_dialog_of_a_row_open() {
    let mut app = showing(rows_with_dialog);
    app.click(Role::Button, "Row 2");
    app.type_text("abc");
    let before = app.surfaces();
    assert_eq!(before.len(), 1);
    app.run(X::Insert(9));
    app.settle();
    let after = app.surfaces();
    assert_eq!(before[0].0, after[0].0, "the dialog's window was closed and made again");
}

#[test]
fn audit_h3_the_focus_goes_back_to_the_button_that_opened_the_dialog() {
    let mut app = showing(|any| {
        let rows = any.rows.iter().map(|n| button(X::Row(*n)).id(*n));
        let asks = any
            .asking
            .then(|| dialog(text(Text::verbatim("Sure?"))).button(X::Done).on_cancel(X::Done));
        crate::layout::arrange(crate::layout::Arrangement::Col, rows).into_element().dialog(asks)
    });
    app.press("Tab");
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Row 2"));
    app.press("Enter");
    app.run(X::Turn);
    app.press("Escape");
    app.settle();
    assert_eq!(app.surfaces().len(), 0);
    assert_eq!(focused(&mut app).as_deref(), Some("Row 2"));
}

fn field_and_dialog(any: &Any) -> Element<X> {
    let asks = any
        .asking
        .then(|| dialog(text(Text::verbatim("Sure?"))).button(X::Done).on_cancel(X::Done));
    col![button(X::Ask), text_field(&any.said, X::Say).id("field")].into_element().dialog(asks)
}

#[test]
fn audit_h5_cx_focus_does_not_send_typing_behind_a_modal_dialog() {
    let mut app = showing(field_and_dialog);
    app.run(X::AskAndFocus);
    app.settle();
    assert_eq!(app.surfaces().len(), 1, "the dialog shows");
    ran();
    app.type_text("abc");
    assert!(ran().is_empty(), "typing reached the field behind the dialog");
}

#[test]
fn audit_h4_a_dialog_that_opens_ends_the_drag() {
    fn carry(_: &Any) -> DragData {
        DragData::text("a card")
    }
    let mut app = showing(|any| {
        let asks = any
            .asking
            .then(|| dialog(text(Text::verbatim("Lost"))).button(X::Done).on_cancel(X::Done));
        col![
            text(Text::verbatim("Card")).drag(carry),
            text(Text::verbatim("Desk")).drop(&[DataKind::Text], X::Dropped)
        ]
        .spacing(60.0)
        .into_element()
        .dialog(asks)
    });
    let from = app.middle_of(Role::Label, "Card");
    let to = app.middle_of(Role::Label, "Desk");
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(press_button(true), from, Modifiers::NONE);
    app.pointer(PointerKind::Move, (from.0, from.1 + 12.0), Modifiers::NONE);
    app.pointer(PointerKind::Move, to, Modifiers::NONE);
    app.run(X::Ask);
    app.settle();
    assert_eq!(app.surfaces().len(), 1, "the dialog shows");
    app.pointer(press_button(false), to, Modifiers::NONE);
    app.settle();
    let ran = ran();
    assert!(!ran.iter().any(|x| matches!(x, X::Dropped(_))), "dropped behind the dialog: {ran:?}");
}

fn shelf(any: &Any) -> Element<X> {
    fn rows(any: &Any) -> Keys<u32> {
        any.rows.iter().copied().collect()
    }
    let _ = any;
    list(rows, |_: &Any, n: &u32| text(format!("Item {n}")))
        .selection(&any.selection, X::Select)
        .on_near_end(X::Near)
        .drag(|_: &Any, keys: &Keys<u32>| DragData::own(keys.clone()))
        .drop(&[DataKind::own::<Keys<u32>>()], X::Dropped)
        .accessible_name(Text::verbatim("Shelf"))
        .into_element()
}

#[test]
fn audit_h7_a_drag_takes_the_row_pressed() {
    let mut app = showing(shelf);
    let from = app.middle_of(Role::ListItem, "Item 2");
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(press_button(true), from, Modifiers::NONE);
    app.run(X::Insert(9));
    app.settle();
    app.pointer(PointerKind::Move, (from.0, from.1 + 6.0), Modifiers::NONE);
    let far = (from.0, 300.0);
    app.pointer(PointerKind::Move, far, Modifiers::NONE);
    app.pointer(press_button(false), far, Modifiers::NONE);
    app.settle();
    let keys = ran().into_iter().find_map(|x| match x {
        X::Dropped(data) => data.own::<Keys<u32>>().map(|keys| keys.to_vec()),
        _ => None,
    });
    assert_eq!(keys, Some(vec![2]), "the drag carries another row");
}

#[test]
fn audit_t5_the_end_coming_near_is_told_again_after_a_shorter_list_replaced_the_items() {
    let mut app = showing(shelf);
    app.run(X::Fill(500));
    app.settle();
    app.click(Role::ListItem, "Item 1");
    app.press("End");
    app.settle();
    let near = |ran: Vec<X>| ran.iter().filter(|x| **x == X::Near).count();
    assert!(near(ran()) >= 1, "told near the end of 500");
    app.run(X::Fill(100));
    app.settle();
    app.click(Role::ListItem, "Item 100");
    app.press("Home");
    app.settle();
    ran();
    app.press("End");
    app.settle();
    assert_eq!(near(ran()), 1, "not told near the end of the 100 that replaced them");
}

#[test]
fn audit_t6_the_keyboard_stays_near_a_row_that_was_removed() {
    let mut app = showing(shelf);
    app.run(X::Fill(100));
    app.settle();
    app.click(Role::ListItem, "Item 5");
    app.run(X::Remove(5));
    app.settle();
    app.press("Down");
    app.settle();
    let first = app.find(Role::ListItem, "Item 1").is_selected();
    assert!(!first, "the keyboard went to the list's first row");
}

#[test]
fn audit_c5_a_calendar_whose_command_is_unavailable_reads_as_disabled() {
    let mut app =
        showing(|_| col![calendar(Date::new(2026, 12, 9).expect("a day"), X::Day)].into_element());
    app.run(X::Open(true));
    app.settle();
    let enabled = app.find(Role::Grid, "December 2026").is_enabled();
    assert!(!enabled, "the calendar reads as enabled");
}

#[test]
fn audit_c11_an_unavailable_split_button_reads_as_disabled_with_its_reason() {
    let mut app = showing(|_| {
        col![split_button(
            X::Locked,
            crate::menu![Text::verbatim("More"), crate::menu::item(X::Done)]
        )]
        .into_element()
    });
    assert_eq!(app.find(Role::PopupButton, "Locked").reason(), "It is locked");
}

#[test]
fn audit_c1_a_menu_rebuilt_while_open_keeps_the_focus_on_its_item() {
    fn menu(any: &Any) -> crate::menu::ContextMenu<X> {
        let more = any.open.then(|| crate::menu::item(X::Ran("x.first")));
        crate::context_menu![
            more,
            crate::menu::item(X::Ran("x.a")),
            crate::menu::item(X::Ran("x.b"))
        ]
    }
    let mut app = showing(|_| col![button(X::Done).context_menu(menu)].into_element());
    app.right_click(Role::Button, "Done");
    app.press("Down");
    app.settle();
    let before = focused(&mut app).expect("an item has the focus");
    app.run(X::Open(true));
    app.settle();
    assert_eq!(focused(&mut app), Some(before));
}

#[test]
fn audit_c4_the_reader_picks_a_row_of_an_open_combo_list() {
    let mut app = showing(|any| {
        col![combo_field(&any.said, X::Say, |_: &Any, _: &str| {
            vec![Suggestion::new("ana"), Suggestion::new("bo")]
        })]
        .into_element()
    });
    app.press("Tab");
    app.press("Alt+Down");
    app.settle();
    app.find(Role::ListItem, "bo").perform(Action::Default);
    app.settle();
    let ran = ran();
    assert!(ran.contains(&X::Say("bo".into())), "{ran:?}");
}

fn field_with_copy(any: &Any) -> Element<X> {
    fn menu(_: &Any) -> crate::menu::ContextMenu<X> {
        crate::context_menu![crate::menu::item(crate::Standard::Copy)]
    }
    col![text_field(&any.said, X::Say), text(Text::verbatim("Beside")).context_menu(menu)]
        .into_element()
}

fn copy_is_offered(app: &mut TestApp) -> bool {
    app.type_text("abc");
    app.press("Ctrl+A");
    app.right_click(Role::Label, "Beside");
    app.settle();
    app.find(Role::MenuItem, "Copy").is_enabled()
}

#[test]
fn audit_h6_control_a_menu_beside_a_field_in_a_window_offers_copy() {
    let mut app = showing(field_with_copy);
    app.press("Tab");
    assert!(copy_is_offered(&mut app), "Copy is grayed");
}

#[test]
fn audit_h6_a_menu_beside_a_field_in_a_dialog_offers_copy() {
    let mut app = showing(|any| {
        let asks =
            any.asking.then(|| dialog(field_with_copy(any)).button(X::Done).on_cancel(X::Done));
        col![button(X::Ask)].into_element().dialog(asks)
    });
    app.click(Role::Button, "Ask");
    app.settle();
    assert_eq!(app.surfaces().len(), 1, "the dialog shows");
    app.type_text("abc");
    app.press("Ctrl+A");
    app.right_click(Role::Label, "Beside");
    app.settle();
    // The menu is in the tree of the app's window, though the dialog is
    // modal, so `find`, which searches the dialog, does not see it.
    let engine = app.engine_mut();
    let tree = engine.host.platform().tree(engine.window()).expect("the window's tree");
    let shown = super::found::outline(tree, tree.root().expect("a root").id);
    assert!(shown.contains("Role::MenuItem \"Copy\""), "{shown}");
    assert!(!shown.contains("\"Copy\", disabled"), "Copy is grayed: {shown}");
}

#[test]
fn audit_h8_control_typing_in_a_window_keeps_its_order() {
    let mut app = showing(field_with_copy);
    app.press("Tab");
    app.type_text("abc");
    assert_eq!(ran().last(), Some(&X::Say("abc".into())));
}

#[test]
fn audit_h8_typing_in_a_dialog_keeps_its_order() {
    let mut app = showing(|any| {
        let asks =
            any.asking.then(|| dialog(field_with_copy(any)).button(X::Done).on_cancel(X::Done));
        col![button(X::Ask)].into_element().dialog(asks)
    });
    app.click(Role::Button, "Ask");
    app.settle();
    app.type_text("abc");
    assert_eq!(ran().last(), Some(&X::Say("abc".into())));
}

#[test]
fn audit_h8_typing_in_a_popover_keeps_its_order() {
    let mut app = showing(|any| {
        col![button(X::Ask).popover(any.asking, |_| X::Done, || field_with_copy(any))]
            .into_element()
    });
    app.click(Role::Button, "Ask");
    app.settle();
    app.type_text("abc");
    assert_eq!(ran().last(), Some(&X::Say("abc".into())));
}
