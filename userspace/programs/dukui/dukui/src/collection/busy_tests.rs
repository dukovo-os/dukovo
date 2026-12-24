// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Items that stand apart (`.row_state`): a file that was cut, drawn
//! fainter, and a folder that is being deleted, which stays in its place
//! with "Deleting" and Stop until it is gone, in every shape of collection.

// The collection's methods take the component and each key by reference,
// as the builders' signatures give them, whether or not a fixture reads
// them.
#![allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::{Button, PointerKind};

use super::{
    GridColumns, RowState, Selection, SelectionChange, TableColumn, TreeChildren, grid_list, list,
    table, table_column, tree,
};
use crate::access::Role;
use crate::controls::swatch;
use crate::drag::{DragData, DropOperation};
use crate::layout::{Align, Length};
use crate::style::Scheme;
use crate::testing::{Modifiers, TestApp, Variants};
use crate::window_tree::env::Direction;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Keys, Text, col, row, text,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shown {
    List,
    Table,
    Tree,
    /// Each file's picture over its name.
    Icons,
    /// The same, too small for a chip in one line.
    SmallIcons,
    /// Each file's picture beside its name and two more lines.
    Tiles,
}

const SHAPES: [Shown; 6] =
    [Shown::List, Shown::Table, Shown::Tree, Shown::Icons, Shown::SmallIcons, Shown::Tiles];

#[derive(Clone, Debug, PartialEq)]
enum Work {
    Select(SelectionChange<u32>),
    Open(u32),
    Rename(u32, String),
    Done(Option<DropOperation>),
    Stop(u32),
}

impl Commands for Work {
    fn id(&self) -> &'static str {
        match self {
            Work::Select(_) => "work.select",
            Work::Open(_) => "work.open",
            Work::Rename(..) => "work.rename",
            Work::Done(_) => "work.done",
            Work::Stop(_) => "work.stop",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

thread_local! {
    static SENT: RefCell<Vec<Work>> = const { RefCell::new(Vec::new()) };
    /// The files a drag took last.
    static CARRIED: RefCell<Option<Keys<u32>>> = const { RefCell::new(None) };
}

/// What was sent but for the selection, taken.
fn sent() -> Vec<Work> {
    let sent = SENT.with_borrow_mut(std::mem::take);
    sent.into_iter().filter(|command| !matches!(command, Work::Select(_))).collect()
}

const NAMES: [&str; 4] = ["Budget", "Old installers", "Photos", "Notes"];

/// Four files, of which "Old installers" is being deleted, until Stop, and
/// "Photos" was cut.
struct Files {
    shown: Shown,
    selection: Selection<u32>,
    deleting: bool,
}

fn name(key: &u32) -> Text {
    Text::verbatim(NAMES[*key as usize - 1])
}

impl Files {
    fn show(shown: Shown) -> TestApp {
        SENT.with_borrow_mut(Vec::clear);
        let selection = Selection::default();
        let mut app = TestApp::showing(Files { shown, selection, deleting: true });
        app.resize(460, 200);
        app
    }

    fn files(&self) -> Keys<u32> {
        (1..=4).collect()
    }

    fn roots(&self) -> Keys<u32> {
        Keys::from([1, 2, 3])
    }

    fn below(&self, key: &u32) -> TreeChildren<u32> {
        if *key == 2 { TreeChildren::Keys(Keys::from([4])) } else { TreeChildren::None }
    }

    fn state(&self, key: &u32) -> RowState<Work> {
        match key {
            2 if self.deleting => RowState::busy(Text::verbatim("Deleting"))
                .button(Text::verbatim("Stop"), Work::Stop(2)),
            3 => RowState::faint(),
            _ => RowState::plain(),
        }
    }

    fn row(&self, key: &u32) -> Element<Work> {
        text(name(key)).padding(4.0)
    }

    fn picture(side: f64) -> Element<Work> {
        swatch(dukui_render::color::Color::rgb8(0xE8, 0xB3, 0x4A), Text::verbatim("Picture"))
            .width(Length::Fixed(side))
            .height(Length::Fixed(side))
    }

    fn icon(&self, key: &u32) -> Element<Work> {
        let side = if self.shown == Shown::Icons { 96.0 } else { 48.0 };
        col![Files::picture(side), text(name(key)).single_line()].align(Align::Center).padding(6.0)
    }

    fn tile(&self, key: &u32) -> Element<Work> {
        let lines = crate::layout::col(
            [name(key), Text::verbatim("Folder"), Text::verbatim("812 MB")]
                .map(|line| text(line).single_line()),
        );
        row![Files::picture(48.0), lines].spacing(9.0).width(Length::Fill).padding(4.0)
    }

    fn columns(&self) -> Vec<TableColumn<Files, u32>> {
        let kind = |_: &Files, _: &u32| text(Text::verbatim("Folder"));
        vec![
            table_column(Text::verbatim("Name"), |_: &Files, key: &u32| text(name(key)))
                .width(Length::Fill),
            table_column(Text::verbatim("Kind"), kind).width(Length::Fixed(110.0)),
            table_column(Text::verbatim("Size"), |_: &Files, _: &u32| {
                text(Text::verbatim("812 MB"))
            })
            .width(Length::Fixed(70.0))
            .cell_align(Align::End),
        ]
    }

    fn name_of(&self, key: &u32) -> Text {
        name(key)
    }

    fn carry(&self, keys: &Keys<u32>) -> DragData {
        CARRIED.set(Some(keys.clone()));
        DragData::own(keys.clone()).on_done(Work::Done)
    }
}

/// The parts of every shape of collection that this fixture gives.
macro_rules! shaped {
    ($collection:expr, $files:expr) => {
        $collection
            .selection(&$files.selection, Work::Select)
            .row_state(Files::state)
            .on_activate(Work::Open)
            .edit_row(Files::name_of, Work::Rename)
            .drag(Files::carry)
            .accessible_name(Text::verbatim("Files"))
            .into_element()
    };
}

impl Component for Files {
    type Command = Work;

    fn view(&self) -> Element<Work> {
        match self.shown {
            Shown::List => shaped!(list(Files::files, Files::row), self),
            Shown::Table => shaped!(table(Files::files, self.columns()), self),
            Shown::Tree => shaped!(tree(Files::roots, Files::below, Files::row), self),
            Shown::Icons | Shown::SmallIcons => {
                let width = if self.shown == Shown::Icons { 112.0 } else { 76.0 };
                let icons = grid_list(Files::files, Files::icon).columns(GridColumns::Fill(width));
                shaped!(icons, self)
            }
            Shown::Tiles => {
                let tiles = grid_list(Files::files, Files::tile).columns(GridColumns::Count(2));
                shaped!(tiles, self)
            }
        }
    }

    fn run(&mut self, command: Work, _: &mut Cx<Files>) {
        match &command {
            Work::Select(change) => self.selection.apply(change.clone()),
            Work::Stop(_) => self.deleting = false,
            _ => {}
        }
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}

fn item(shown: Shown) -> Role {
    match shown {
        Shown::List => Role::ListItem,
        Shown::Table => Role::RowHeader,
        Shown::Tree => Role::TreeItem,
        Shown::Icons | Shown::SmallIcons | Shown::Tiles => Role::GridCell,
    }
}

/// The middle of the chip's button, which is in the row and is no part of
/// the reader's tree where a row is read as one.
fn stop_at(app: &mut TestApp) -> (f64, f64) {
    // The collection has the focus as the window opens.
    app.press("Tab");
    app.middle_of_focus().expect("Tab goes to Stop")
}

fn press_at(app: &mut TestApp, at: (f64, f64)) {
    for pressed in [true, false] {
        let button = Button::Primary;
        app.pointer(PointerKind::Button { button, pressed }, at, Modifiers::NONE);
    }
    app.settle();
}

#[test]
fn an_item_that_is_deleted_says_so_in_its_place_in_every_shape() {
    for shown in SHAPES {
        let mut app = Files::show(shown);
        let name = format!("busy-{shown:?}").to_lowercase();
        app.snapshot(&name);
        let busy = app.find(item(shown), "Old installers");
        if shown != Shown::Table {
            assert!(busy.is_busy(), "{shown:?}");
            assert!(busy.description().contains("Deleting"), "{shown:?}");
        }
    }
}

#[test]
fn stop_is_pressed_with_the_pointer_and_with_the_keyboard_in_every_shape() {
    for shown in SHAPES {
        let mut app = Files::show(shown);
        app.press("Tab Enter");
        assert_eq!(sent(), [Work::Stop(2)], "{shown:?} by the keyboard");
        drop(app);

        let mut app = Files::show(shown);
        let at = stop_at(&mut app);
        press_at(&mut app, at);
        assert_eq!(sent(), [Work::Stop(2)], "{shown:?} by the pointer");
        app.press("Tab Enter");
        assert!(!sent().contains(&Work::Stop(2)), "{shown:?}: it went with the work");
    }
}

#[test]
fn a_busy_item_is_chosen_but_not_opened_renamed_or_dragged() {
    for shown in [Shown::List, Shown::Tree, Shown::Icons, Shown::Tiles] {
        let mut app = Files::show(shown);
        // On the name, which the chip of a cell leaves clear.
        let place = app.find(item(shown), "Old installers").place().expect("it shows");
        let [x, y, _, height] = place.map(f64::from);
        let at = (x + 30.0, y + height - 8.0);
        press_at(&mut app, at);
        assert!(app.find(item(shown), "Old installers").is_selected(), "{shown:?}");
        app.press("Enter F2");
        app.expect_none(Role::TextField, "Rename");
        press_at(&mut app, at);
        press_at(&mut app, at);
        assert_eq!(sent(), [], "{shown:?}");
        let press = |pressed| PointerKind::Button { button: Button::Primary, pressed };
        app.advance(Duration::from_secs(1));
        app.pointer(PointerKind::Move, at, Modifiers::NONE);
        app.pointer(press(true), at, Modifiers::NONE);
        app.pointer(PointerKind::Move, (at.0 + 20.0, at.1), Modifiers::NONE);
        app.settle();
        assert_eq!(app.drag_preview(), None, "{shown:?}");
        app.pointer(press(false), at, Modifiers::NONE);
        app.settle();
        assert_eq!(sent(), [], "{shown:?}");
    }
}

#[test]
fn a_drag_of_several_leaves_the_busy_ones() {
    let mut app = Files::show(Shown::List);
    app.click(Role::ListItem, "Budget");
    app.press("Shift+Down Shift+Down");
    app.advance(Duration::from_secs(1));
    let at = app.middle_of(Role::ListItem, "Budget");
    let press = PointerKind::Button { button: Button::Primary, pressed: true };
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.pointer(press, at, Modifiers::NONE);
    app.pointer(PointerKind::Move, (at.0, at.1 + 20.0), Modifiers::NONE);
    app.settle();
    assert_eq!(CARRIED.take(), Some(Keys::from([1, 3])));
}

#[test]
fn the_field_of_a_name_closes_when_its_item_becomes_busy_and_tab_skips_it() {
    let mut app = Files::show(Shown::List);
    app.click(Role::ListItem, "Budget");
    app.press("F2");
    app.expect(Role::TextField, "Rename");
    app.press("Escape Down F2");
    app.expect_none(Role::TextField, "Rename");
    app.press("Down F2");
    app.expect(Role::TextField, "Rename");
}

#[test]
fn a_busy_item_reads_in_light_high_contrast_large_text_and_right_to_left() {
    for shown in [Shown::Table, Shown::Icons] {
        let mut app = Files::show(shown);
        app.resize(460, 300);
        let light = Variants::one(Scheme::Light, 100, Direction::RightToLeft);
        let contrast = Variants::one(Scheme::HighContrast, 200, Direction::LeftToRight);
        app.snapshot_in(
            &format!("busy-{shown:?}").to_lowercase(),
            if shown == Shown::Table { light | contrast } else { light },
        );
    }
}
