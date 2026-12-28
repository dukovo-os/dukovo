// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What lists, tables and text controls keep of themselves (section 21.2):
//! the row at the top, the columns' widths, and the cursor, the selection
//! and the scroll, each coming back in the app's next run.

use std::cell::Cell;
use std::fs;
use std::time::Duration;

use dukui_platform::{Button, PointerKind};
use toml::Value;

use super::input::Modifiers;
use super::{Ending, TestApp};
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::layout::{Edge, Vector};
use crate::widget::Length;
use crate::{
    App, Attributes, ColumnLayout, Commands, Component, Cx, Edit, Restore, Secret, Stored, Text,
    TextDocument, TreeChildren, col, grid_list, list, password_field, table, table_column, text,
    text_editor, text_field, tree,
};

thread_local! {
    /// Whether the title the next run restores is the short one, as a
    /// document another program cut.
    static CUT: Cell<bool> = const { Cell::new(false) };
    /// Whether the next run restores a page whose text and rows the app
    /// has yet to read.
    static LATE: Cell<bool> = const { Cell::new(false) };
    /// Whether the next run restores a page without the name that was being
    /// changed on it.
    static SHUT: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Title(String),
    Secret(Secret),
    Body(Edit),
    Layout(ColumnLayout),
    /// Has read what the page shows.
    Load,
    /// Has the name be changed.
    Rename,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Title(_) => "page.title",
            Cmd::Secret(_) => "page.secret",
            Cmd::Body(_) => "page.body",
            Cmd::Layout(_) => "page.layout",
            Cmd::Load => "page.load",
            Cmd::Rename => "page.rename",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(self.id()))
    }
}

impl crate::SetsValue<String> for Cmd {
    fn with_value(self, value: String) -> Cmd {
        Cmd::Title(value)
    }
}

impl crate::SetsValue<Secret> for Cmd {
    fn with_value(self, value: Secret) -> Cmd {
        Cmd::Secret(value)
    }
}

impl crate::SetsValue<Edit> for Cmd {
    fn with_value(self, value: Edit) -> Cmd {
        Cmd::Body(value)
    }
}

/// What a test's one window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shows {
    #[default]
    List,
    NamelessList,
    Log,
    Grid,
    Tree,
    Table,
    AppTable,
    Fields,
    Name,
}

const SHOWS: [Shows; 9] = [
    Shows::List,
    Shows::NamelessList,
    Shows::Log,
    Shows::Grid,
    Shows::Tree,
    Shows::Table,
    Shows::AppTable,
    Shows::Fields,
    Shows::Name,
];

struct Page {
    shows: Shows,
    title: String,
    secret: Secret,
    body: TextDocument,
    rows: Vec<u32>,
    layout: ColumnLayout,
    renames: bool,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct PageSaved {
    shows: u32,
    title: String,
    body: String,
    rows: u32,
}

#[expect(
    clippy::unused_self,
    clippy::trivially_copy_pass_by_ref,
    reason = "the shapes a list's methods have"
)]
impl Page {
    fn new(shows: Shows) -> Page {
        let lines: Vec<String> = (0..200).map(|line| format!("Line {line} of the body")).collect();
        Page {
            shows,
            title: "hello world wide".to_owned(),
            secret: Secret::new("hunter2".to_owned()),
            body: TextDocument::from(lines.join("\n").as_str()),
            rows: (0..500).collect(),
            layout: ColumnLayout::new(),
            renames: true,
        }
    }

    fn rows(&self) -> &[u32] {
        &self.rows
    }

    fn no_children(&self, _: &u32) -> TreeChildren<u32> {
        TreeChildren::None
    }

    fn row(&self, row: &u32) -> Element<Cmd> {
        text(Text::data(&format!("Row {row}"))).into_element()
    }

    fn table(&self) -> crate::Table<Page, u32> {
        let cell = |_: &Page, row: &u32| text(Text::data(&format!("Row {row}")));
        let size = |_: &Page, row: &u32| text(Text::data(&format!("{row} B")));
        table(
            Page::rows,
            [
                table_column(Text::verbatim("Name"), cell).id("name"),
                table_column(Text::verbatim("Size"), size).id("size").width(Length::Fixed(80.0)),
            ],
        )
    }
}

impl Component for Page {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        match self.shows {
            Shows::List => list(Page::rows, Page::row).id("rows").into_element(),
            Shows::NamelessList => list(Page::rows, Page::row).into_element(),
            Shows::Log => list(Page::rows, Page::row).anchor(Edge::Bottom).id("log").into_element(),
            Shows::Grid => grid_list(Page::rows, Page::row).id("icons").into_element(),
            Shows::Tree => {
                tree(Page::rows, Page::no_children, Page::row).id("files").into_element()
            }
            Shows::Table => self.table().id("table").into_element(),
            Shows::AppTable => {
                self.table().columns(&self.layout, Cmd::Layout).id("table").into_element()
            }
            Shows::Fields => col![
                text_field(&self.title, Cmd::Title)
                    .accessible_name(Text::verbatim("Title"))
                    .id("title"),
                password_field(&self.secret, Cmd::Secret)
                    .accessible_name(Text::verbatim("Password"))
                    .id("password"),
                text_editor(&self.body, Cmd::Body)
                    .accessible_name(Text::verbatim("Body"))
                    .id("body"),
            ]
            .into_element(),
            Shows::Name => {
                let name = self.renames.then(|| {
                    text_field(&self.title, Cmd::Title)
                        .selected()
                        .accessible_name(Text::verbatim("Name"))
                        .id("name")
                });
                col![text(Text::verbatim("A page")), name].into_element()
            }
        }
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Page>) {
        match command {
            Cmd::Title(title) => self.title = title,
            Cmd::Secret(secret) => self.secret = secret,
            Cmd::Body(edit) => drop(self.body.apply(edit)),
            Cmd::Layout(layout) => self.layout = layout,
            Cmd::Load => {
                let read = Page::new(self.shows);
                (self.title, self.rows) = (read.title, read.rows);
            }
            Cmd::Rename => {
                self.renames = true;
                cx.focus("name");
            }
        }
    }
}

impl Restore for Page {
    type Saved = PageSaved;

    fn name(&self) -> String {
        "page".to_owned()
    }

    fn save(&self) -> PageSaved {
        let shows = SHOWS.iter().position(|shows| *shows == self.shows).unwrap_or(0);
        PageSaved {
            shows: u32::try_from(shows).unwrap_or(0),
            title: self.title.clone(),
            body: self.body.to_string(),
            rows: u32::try_from(self.rows.len()).unwrap_or(0),
        }
    }

    fn restore(saved: PageSaved) -> Page {
        let mut page = Page::new(SHOWS[saved.shows as usize]);
        page.title = if CUT.get() { "hé".to_owned() } else { saved.title };
        page.body = TextDocument::from(saved.body.as_str());
        page.rows = (0..saved.rows).collect();
        page.renames = !SHUT.get();
        if LATE.get() {
            page.title.clear();
            page.rows.clear();
        }
        page
    }
}

/// The app whose window shows `shows`.
fn app(shows: Shows) -> App {
    let window = move || Page::new(shows);
    App::new("org.example.pages").window(window).restores::<Page>()
}

fn showing(shows: Shows) -> TestApp {
    let mut test = TestApp::new(app(shows));
    test.settle();
    test
}

fn again(test: TestApp, shows: Shows) -> TestApp {
    let mut test = test.restarted(Ending::SignOut, app(shows));
    test.settle();
    test
}

/// Where the element of `role` named `name` is, down the window.
fn top(test: &mut TestApp, role: Role, name: &str) -> i32 {
    test.find(role, name).place().expect("the element is laid out")[1]
}

fn width(test: &mut TestApp, name: &str) -> i32 {
    test.find(Role::ColumnHeader, name).place().expect("the header shows")[2]
}

/// What the window keeps of its elements, as it is saved.
fn kept(test: &mut TestApp) -> crate::keep::Place {
    test.engine_mut().host.shown_mut().tree_mut().place()
}

/// Drags the end edge of the header named `name` by `by` pixels.
fn resize_column(test: &mut TestApp, name: &str, by: f64) {
    let [left, top, width, height] =
        test.find(Role::ColumnHeader, name).place().expect("the header shows");
    let edge = (f64::from(left + width) - 2.0, f64::from(top + height / 2));
    let press = |pressed| PointerKind::Button { button: Button::Primary, pressed };
    test.pointer(PointerKind::Move, edge, Modifiers::NONE);
    test.pointer(press(true), edge, Modifiers::NONE);
    test.pointer(PointerKind::Move, (edge.0 + by, edge.1), Modifiers::NONE);
    test.pointer(press(false), (edge.0 + by, edge.1), Modifiers::NONE);
    test.settle();
}

#[test]
fn a_list_a_grid_list_and_a_tree_come_back_with_the_same_row_at_the_top() {
    // A cell or a row in sight after scrolling, and not before it.
    for (shows, role, name) in [
        (Shows::List, Role::ListItem, "Row 103"),
        (Shows::Grid, Role::GridCell, "Row 48"),
        (Shows::Tree, Role::TreeItem, "Row 103"),
    ] {
        let mut test = showing(shows);
        let by = if shows == Shows::Grid { 700.0 } else { 2_010.0 };
        test.scroll(role, "Row 3", Vector::new(0.0, by));
        test.settle();
        let before = kept(&mut test).elements;
        let row = before.values().find_map(|kept| kept.rows).expect("rows are kept");
        assert!(row.row > 10, "{shows:?} is scrolled: {row:?}");
        let at = top(&mut test, role, name);

        let mut test = again(test, shows);
        assert_eq!(top(&mut test, role, name), at, "{shows:?}");
        assert_eq!(kept(&mut test).elements, before, "{shows:?}");
    }
}

#[test]
fn a_list_without_an_id_keeps_nothing() {
    let mut test = showing(Shows::NamelessList);
    let first = top(&mut test, Role::ListItem, "Row 0");
    test.scroll(Role::ListItem, "Row 3", Vector::new(0.0, 2_000.0));
    test.settle();
    assert!(kept(&mut test).elements.is_empty());
    let mut test = again(test, Shows::NamelessList);
    assert_eq!(top(&mut test, Role::ListItem, "Row 0"), first);
}

#[test]
fn a_list_that_follows_its_end_stays_there_and_one_scrolled_up_comes_back() {
    let mut test = showing(Shows::Log);
    let last = top(&mut test, Role::ListItem, "Row 499");
    assert!(kept(&mut test).elements.values().all(|kept| kept.rows.is_none()));
    let mut test = again(test, Shows::Log);
    assert_eq!(top(&mut test, Role::ListItem, "Row 499"), last);

    test.scroll(Role::ListItem, "Row 495", Vector::new(0.0, -2_000.0));
    test.settle();
    let before = kept(&mut test).elements;
    let mut test = again(test, Shows::Log);
    assert_eq!(kept(&mut test).elements, before);
    test.expect_none(Role::ListItem, "Row 499");
}

/// Rewrites every whole number of a place in `value` as `whole`, and
/// every other as `other`.
fn spoil(value: &mut Value, whole: i64, other: f64) {
    match value {
        Value::Table(table) => {
            for (key, value) in table.iter_mut() {
                match key.as_str() {
                    "row" | "anchor" | "cursor" => *value = Value::Integer(whole),
                    "into" | "across" | "down" | "width" => *value = Value::Float(other),
                    _ => spoil(value, whole, other),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| spoil(item, whole, other)),
        _ => {}
    }
}

#[test]
fn numbers_no_list_table_or_text_can_take_do_no_harm() {
    let numbers = [(-5, f64::NAN), (i64::MIN, -1e300), (i64::MAX, 1e300), (7, f64::INFINITY)];
    for shows in [Shows::List, Shows::Table, Shows::Fields] {
        for (whole, other) in numbers {
            let mut test = showing(shows);
            match shows {
                Shows::Table => resize_column(&mut test, "Name", -40.0),
                Shows::Fields => {
                    test.find(Role::TextField, "Title").perform(Action::SetSelection(2..5));
                }
                _ => test.scroll(Role::ListItem, "Row 3", Vector::new(0.0, 400.0)),
            }
            test.settle();
            let mut test = test.restarted(Ending::Quit, app(shows));
            let places = test.data_folder().join(".dukui").join("places.toml");
            let text = fs::read_to_string(&places).expect("written");
            let mut read = Value::Table(text.parse().expect("TOML"));
            spoil(&mut read, whole, other);
            let spoiled = toml::to_string(&read).expect("the places are a table");
            assert_ne!(spoiled, text, "{shows:?} keeps a number");
            fs::write(&places, spoiled).expect("the test writes its own file");
            test.settle();
            assert_eq!(test.windows(), 1, "{shows:?} {whole} {other}");
            for kept in kept(&mut test).elements.values() {
                if let Some(text) = kept.text {
                    assert!(text.scroll.down.is_finite(), "{text:?}");
                }
                if let Some(rows) = kept.rows {
                    assert!((0..500).contains(&rows.row) && rows.into.is_finite(), "{rows:?}");
                }
            }
        }
    }
}

#[test]
fn places_wait_for_text_and_rows_the_app_reads_after_it_starts() {
    let mut test = showing(Shows::Fields);
    test.find(Role::TextField, "Title").perform(Action::Focus);
    test.find(Role::TextField, "Title").perform(Action::SetSelection(6..11));
    test.settle();
    LATE.set(true);
    let mut test = again(test, Shows::Fields);
    LATE.set(false);
    test.send_as(Cmd::Load, crate::Origin::App);
    test.settle();
    test.type_text("X");
    assert_eq!(test.find(Role::TextField, "Title").value(), "hello X wide");
    drop(test);

    let mut test = showing(Shows::List);
    test.scroll(Role::ListItem, "Row 3", Vector::new(0.0, 2_010.0));
    test.settle();
    let at = top(&mut test, Role::ListItem, "Row 103");
    LATE.set(true);
    let mut test = again(test, Shows::List);
    LATE.set(false);
    test.send_as(Cmd::Load, crate::Origin::App);
    test.settle();
    assert_eq!(top(&mut test, Role::ListItem, "Row 103"), at);
}

#[test]
fn a_table_comes_back_with_the_widths_the_person_gave_its_columns() {
    let mut test = showing(Shows::Table);
    let (name, size) = (width(&mut test, "Name"), width(&mut test, "Size"));
    assert!(kept(&mut test).elements["\"table\""].columns.is_none(), "nothing changed yet");
    resize_column(&mut test, "Name", -100.0);
    let narrowed = width(&mut test, "Name");
    assert!(narrowed < name - 50);
    let columns = kept(&mut test).elements["\"table\""].columns.clone().expect("columns");
    assert_eq!(columns.columns.keys().collect::<Vec<_>>(), ["\"name\""]);

    let mut test = again(test, Shows::Table);
    assert_eq!(width(&mut test, "Name"), narrowed);
    assert_eq!(width(&mut test, "Size"), size, "a column nobody sized is as declared");
}

#[test]
fn a_table_whose_app_keeps_the_layout_keeps_no_columns_of_its_own() {
    let mut test = showing(Shows::AppTable);
    resize_column(&mut test, "Name", -100.0);
    assert!(kept(&mut test).elements["\"table\""].columns.is_none());
}

#[test]
fn a_table_comes_back_scrolled_to_its_row() {
    let mut test = showing(Shows::Table);
    test.scroll(Role::RowHeader, "Row 3", Vector::new(0.0, 2_010.0));
    test.settle();
    let before = kept(&mut test).elements;
    assert!(before["\"table\""].rows.expect("rows").row > 10);
    let mut test = again(test, Shows::Table);
    assert_eq!(kept(&mut test).elements, before);
}

#[test]
fn a_field_and_an_editor_come_back_with_their_selection_and_scroll() {
    let mut test = showing(Shows::Fields);
    test.find(Role::TextField, "Body").perform(Action::Focus);
    test.press("Ctrl+End");
    test.settle();
    test.find(Role::TextField, "Title").perform(Action::Focus);
    test.find(Role::TextField, "Title").perform(Action::SetSelection(6..11));
    test.settle();
    let before = kept(&mut test).elements;
    let body = before["\"body\""].text.expect("the editor's place");
    assert!(body.cursor > 0 && body.scroll.down > 0.0, "{body:?}");
    let title = before["\"title\""].text.expect("the field's place");
    assert_eq!((title.anchor, title.cursor), (6, 11));

    let mut test = again(test, Shows::Fields);
    assert_eq!(kept(&mut test).elements, before);
    test.type_text("X");
    assert_eq!(test.find(Role::TextField, "Title").value(), "hello X wide");
}

#[test]
fn a_name_that_is_changed_anew_is_all_selected_whatever_the_last_run_kept() {
    // One that is still being changed goes on where the person was.
    for (is_shut, typed) in [(false, "hello X wide"), (true, "X")] {
        let mut test = showing(Shows::Name);
        test.find(Role::TextField, "Name").perform(Action::Focus);
        test.find(Role::TextField, "Name").perform(Action::SetSelection(6..11));
        test.settle();
        SHUT.set(is_shut);
        let mut test = again(test, Shows::Name);
        SHUT.set(false);
        if is_shut {
            test.run(Cmd::Rename);
            test.settle();
        }
        test.type_text("X");
        assert_eq!(test.find(Role::TextField, "Name").value(), typed);
    }
}

#[test]
fn a_secret_field_keeps_nothing() {
    let mut test = showing(Shows::Fields);
    test.find(Role::PasswordField, "Password").perform(Action::Focus);
    test.press("End");
    test.settle();
    let place = kept(&mut test);
    assert!(!place.elements.contains_key("\"password\""), "{place:?}");
}

#[test]
fn a_selection_past_the_text_or_inside_a_character_goes_to_the_one_before() {
    for (selection, typed) in [(2..2, "hXé"), (11..16, "héX"), (0..2, "Xé")] {
        let mut test = showing(Shows::Fields);
        test.find(Role::TextField, "Title").perform(Action::Focus);
        test.find(Role::TextField, "Title").perform(Action::SetSelection(selection.clone()));
        test.settle();
        CUT.set(true);
        let mut test = again(test, Shows::Fields);
        CUT.set(false);
        test.type_text("X");
        assert_eq!(test.find(Role::TextField, "Title").value(), typed, "{selection:?}");
    }
}

#[test]
fn places_stay_across_a_window_server_that_ends_without_any_file() {
    let mut test = showing(Shows::List);
    test.scroll(Role::ListItem, "Row 3", Vector::new(0.0, 2_010.0));
    test.settle();
    let before = kept(&mut test).elements;
    let host = &mut test.engine_mut().host;
    host.platform_mut().end_server();
    host.wait(std::time::Instant::now()).expect("the app goes on without a window server");
    test.settle();
    test.engine_mut().host.platform_mut().start_server();
    test.advance(Duration::from_secs(1));
    test.settle();
    assert_eq!(kept(&mut test).elements, before);
}
