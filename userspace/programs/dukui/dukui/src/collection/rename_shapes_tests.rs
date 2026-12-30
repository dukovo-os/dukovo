// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Renaming in place as `.edit_row_with` sets it, in a list, a table, a
//! grid and a tree: how much of the name is selected, what is wrong with it
//! as it is typed, Tab to the next, a dropped draft, and typing to find an
//! item, which shares the list's floating words.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

use super::table::{table, table_column};
use super::{TreeChildren, grid_list, list, row_edit, tree};
use crate::access::Role;
use crate::testing::{Announcement, Modifiers, TestApp};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Keys, Selection,
    SelectionChange, Text, context_menu, menu, text,
};

thread_local! {
    static SENT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static CHOSEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// What the app was asked to do since this was last called, in words.
fn sent() -> Vec<String> {
    SENT.with_borrow_mut(std::mem::take)
}

fn note(words: String) {
    SENT.with_borrow_mut(|sent| sent.push(words));
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Choose(SelectionChange<u32>),
    Rename {
        file: u32,
        name: String,
    },
    /// Opens the field of the file that is chosen, and renames several at
    /// once.
    RenameChosen,
    TakeAway(u32),
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Choose(_) => "file.choose",
            Act::Rename { .. } => "file.rename",
            Act::RenameChosen => "file.rename-chosen",
            Act::TakeAway(_) => "file.take-away",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Act::RenameChosen => Attributes::new().standard("edit.rename"),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        matches!(self, Act::RenameChosen).then(|| Text::verbatim("Rename Chosen"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    List,
    Table,
    Grid,
    Tree,
}

const SHAPES: [Shape; 4] = [Shape::List, Shape::Table, Shape::Grid, Shape::Tree];

struct Files {
    names: BTreeMap<u32, String>,
    chosen: Selection<u32>,
    shape: Shape,
}

impl Files {
    fn new(shape: Shape) -> Files {
        sent();
        let names = ["notes.txt", "Alps", "boat.png", "Budget.ods", "plan"];
        let names = (1..).zip(names.map(str::to_owned)).collect();
        Files { names, chosen: Selection::default(), shape }
    }

    fn ids(&self) -> Keys<u32> {
        self.names.keys().copied().collect()
    }

    // The collections give a method the key by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn name_of(&self, file: &u32) -> Text {
        Text::data(&self.names[file])
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn problem(&self, file: &u32, name: &str) -> Option<Text> {
        if name.contains('/') {
            return Some(Text::verbatim("A name cannot hold /"));
        }
        let taken = self.names.iter().any(|(id, held)| id != file && held == name);
        taken.then(|| Text::verbatim("There is already a file with that name"))
    }

    /// The fifth is a folder, whose name has no ending.
    #[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]
    fn before_ending(&self, file: &u32, name: &str) -> usize {
        name.rfind('.').filter(|_| *file != 5).unwrap_or(name.len())
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn file(&self, id: &u32) -> Element<Act> {
        text(self.name_of(id)).into_element()
    }

    #[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]
    fn inside(&self, _file: &u32) -> TreeChildren<u32> {
        TreeChildren::None
    }
}

impl Component for Files {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        CHOSEN.with_borrow_mut(|chosen| *chosen = self.chosen.keys().to_vec());
        let renaming = || {
            row_edit(Files::name_of, |file, name| Act::Rename { file, name })
                .selects(Files::before_ending)
                .check(Files::problem)
                .tab_goes_on()
                .slow_press(false)
                .by_window()
                // The third file was made a moment ago.
                .on_cancel(|file| (file == 3).then_some(Act::TakeAway(file)))
        };
        let files = Text::verbatim("Files");
        match self.shape {
            Shape::List => list(Files::ids, Files::file)
                .selection(&self.chosen, Act::Choose)
                .edit_row_with(renaming())
                .empty_menu(context_menu![menu::item(Act::RenameChosen)])
                .accessible_name(files)
                .id("files"),
            Shape::Table => table(Files::ids, [table_column(Text::verbatim("Name"), Files::file)])
                .selection(&self.chosen, Act::Choose)
                .edit_row_with(renaming())
                .empty_menu(context_menu![menu::item(Act::RenameChosen)])
                .accessible_name(files)
                .id("files"),
            Shape::Grid => grid_list(Files::ids, Files::file)
                .columns(2)
                .selection(&self.chosen, Act::Choose)
                .edit_row_with(renaming())
                .empty_menu(context_menu![menu::item(Act::RenameChosen)])
                .accessible_name(files)
                .id("files"),
            Shape::Tree => tree(Files::ids, Files::inside, Files::file)
                .selection(&self.chosen, Act::Choose)
                .edit_row_with(renaming())
                .empty_menu(context_menu![menu::item(Act::RenameChosen)])
                .accessible_name(files)
                .id("files"),
        }
        .offer(Act::RenameChosen)
    }

    /// The first file keeps its name.
    fn command_state(&self, command: &Act) -> CommandState {
        match command {
            Act::RenameChosen if self.chosen.contains(&1) => {
                CommandState::unavailable(Text::verbatim("These notes keep their name"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Act, cx: &mut Cx<Files>) {
        match command {
            Act::Choose(change) => self.chosen.apply(change),
            Act::Rename { file, name } => {
                note(format!("{file} is {name}"));
                self.names.insert(file, name);
            }
            Act::RenameChosen => match self.chosen.keys().to_vec()[..] {
                [file] => cx.edit_row("files", file),
                _ => note("all".into()),
            },
            Act::TakeAway(file) => {
                note(format!("{file} is gone"));
                self.names.remove(&file);
            }
        }
    }
}

fn showing(shape: Shape) -> TestApp {
    let mut app = TestApp::showing(Files::new(shape));
    app.resize(400, 200);
    app
}

fn role_in(shape: Shape) -> Role {
    match shape {
        Shape::List => Role::ListItem,
        Shape::Table => Role::RowHeader,
        Shape::Grid => Role::GridCell,
        Shape::Tree => Role::TreeItem,
    }
}

/// Clicks the file named `name` and presses F2.
fn rename(app: &mut TestApp, shape: Shape, name: &str) {
    app.click(role_in(shape), name);
    app.press("F2");
}

/// What the field that renames a file holds.
fn draft(app: &mut TestApp) -> String {
    app.find(Role::TextField, "Rename").value().clone()
}

#[test]
fn a_file_is_renamed_in_every_shape_with_its_ending_kept() {
    for shape in SHAPES {
        let mut app = showing(shape);
        rename(&mut app, shape, "boat.png");
        assert_eq!(draft(&mut app), "boat.png", "{shape:?}");
        app.type_text("ship");
        assert_eq!(draft(&mut app), "ship.png", "{shape:?}");
        app.press("Enter");
        assert_eq!(sent(), ["3 is ship.png"], "{shape:?}");
        app.expect_none(Role::TextField, "Rename");
        app.expect(role_in(shape), "ship.png");
        app.press("F2");
        assert_eq!(draft(&mut app), "ship.png", "the keyboard is on it still: {shape:?}");
    }
}

#[test]
fn the_window_opens_the_field_in_every_shape_whose_empty_part_has_a_menu() {
    for shape in SHAPES {
        let mut app = showing(shape);
        app.right_click_at((390.0, 190.0));
        app.press("Escape");
        app.click(role_in(shape), "boat.png");
        app.run(Act::RenameChosen);
        assert_eq!(draft(&mut app), "boat.png", "{shape:?}");
    }
}

#[test]
fn how_much_of_the_name_is_replaced_goes_by_the_item() {
    for shape in SHAPES {
        let mut app = showing(shape);
        rename(&mut app, shape, "plan");
        app.type_text("site.old");
        app.press("Enter");
        app.press("F2");
        app.type_text("site");
        assert_eq!(draft(&mut app), "site", "{shape:?}");
    }
}

#[test]
fn what_is_wrong_with_a_name_is_said_as_it_is_typed() {
    for shape in SHAPES {
        let mut app = showing(shape);
        rename(&mut app, shape, "plan");
        app.type_text("Alps");
        let taken = "There is already a file with that name";
        assert_eq!(app.find(Role::TextField, "Rename").description(), taken, "{shape:?}");
        let said = app.announcements();
        assert!(said.iter().any(|Announcement { text, .. }| text == taken), "{shape:?}");
        app.press("Enter");
        assert_eq!(draft(&mut app), "Alps", "Enter keeps the field: {shape:?}");
        app.type_text("2");
        assert_eq!(app.find(Role::TextField, "Rename").description(), "", "{shape:?}");
        app.press("Enter");
        assert_eq!(sent(), ["5 is Alps2"], "{shape:?}");
    }
}

#[test]
fn a_reason_floats_and_moves_no_row() {
    let mut app = showing(Shape::List);
    rename(&mut app, Shape::List, "Alps");
    let below = app.find(Role::ListItem, "boat.png").place();
    app.type_text("a/b");
    assert_eq!(app.find(Role::ListItem, "boat.png").place(), below);
}

#[test]
fn tab_renames_and_goes_on_and_shift_tab_goes_back() {
    for shape in SHAPES {
        let mut app = showing(shape);
        rename(&mut app, shape, "Alps");
        app.type_text("Andes");
        app.press("Tab");
        assert_eq!(sent(), ["2 is Andes"], "{shape:?}");
        assert_eq!(draft(&mut app), "boat.png", "{shape:?}");
        assert_eq!(CHOSEN.with_borrow(Clone::clone), [3], "{shape:?}");
        app.press("Shift+Tab");
        assert!(sent().is_empty(), "the name is as it was: {shape:?}");
        assert_eq!(draft(&mut app), "Andes", "{shape:?}");
        app.press("Escape");
        app.click(role_in(shape), "plan");
        app.press("F2");
        app.press("Tab");
        app.expect_none(Role::TextField, "Rename");
    }
}

#[test]
fn a_dropped_draft_is_told() {
    let mut app = showing(Shape::Grid);
    rename(&mut app, Shape::Grid, "Alps");
    app.press("Escape");
    assert!(sent().is_empty(), "its command is none");
    rename(&mut app, Shape::Grid, "boat.png");
    app.type_text("a/b");
    app.click(Role::GridCell, "notes.txt");
    assert_eq!(sent(), ["3 is gone"], "the focus left a name that cannot be");
    app.expect_none(Role::TextField, "Rename");
}

#[test]
fn a_file_that_the_window_does_not_rename_gets_no_field() {
    for shape in SHAPES {
        let mut app = showing(shape);
        rename(&mut app, shape, "notes.txt");
        app.expect_none(Role::TextField, "Rename");
        rename(&mut app, shape, "Alps");
        assert_eq!(draft(&mut app), "Alps", "{shape:?}");
    }
}

#[test]
fn a_slow_press_opens_nothing_and_several_are_the_windows() {
    let mut app = showing(Shape::List);
    app.click(Role::ListItem, "Alps");
    app.advance(Duration::from_secs(1));
    app.click(Role::ListItem, "Alps");
    app.advance(Duration::from_secs(1));
    app.expect_none(Role::TextField, "Rename");
    app.click_with(Role::ListItem, "plan", Modifiers::CTRL);
    app.press("F2");
    app.expect_none(Role::TextField, "Rename");
    assert_eq!(sent(), ["all"]);
}

#[test]
fn typing_finds_a_file_in_every_shape() {
    for shape in SHAPES {
        let mut app = showing(shape);
        app.click(role_in(shape), "notes.txt");
        app.type_text("b");
        assert_eq!(CHOSEN.with_borrow(Clone::clone), [3], "{shape:?}");
        app.type_text("u");
        assert_eq!(CHOSEN.with_borrow(Clone::clone), [4], "{shape:?}");
        app.expect(Role::Label, "bu");
        app.advance(Duration::from_millis(1_100));
        app.expect_none(Role::Label, "bu");
    }
}

#[test]
fn golden_a_refused_name_in_a_list() {
    let mut app = showing(Shape::List);
    rename(&mut app, Shape::List, "Budget.ods");
    app.type_text("Alps");
    for _ in 0..4 {
        app.press("Delete");
    }
    app.snapshot("renaming-refused");
}

#[test]
fn golden_a_name_in_a_grid() {
    let mut app = showing(Shape::Grid);
    rename(&mut app, Shape::Grid, "boat.png");
    app.snapshot("renaming-in-a-grid");
}

#[test]
fn golden_a_word_typed_to_find() {
    let mut app = showing(Shape::Table);
    app.click(Role::RowHeader, "notes.txt");
    app.type_text("Bu");
    app.snapshot("typing-to-find");
}
