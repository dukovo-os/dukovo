// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One folder in the views a file manager has, as a person with only a
//! keyboard and a screen reader uses each: in a wide window, and in the
//! smallest one, of 640 by 480, with text of twice the size in a language
//! that reads from the right.

use std::cell::RefCell;
use std::time::Duration;

use super::table::{table, table_column};
use super::{GridColumns, GridFlow, Selecting, Selection, SelectionChange, grid_list, list};
use crate::access::Role;
use crate::icon::decorative;
use crate::prelude::Align;
use crate::style::Scheme;
use crate::testing::{Direction, TestApp, Variants};
use crate::widget::Length;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Keys, Text, col, row, text,
};

thread_local! {
    static CHOSEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static DONE: RefCell<Vec<Work>> = const { RefCell::new(Vec::new()) };
}

fn chosen() -> Vec<u32> {
    CHOSEN.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Work {
    Choose(SelectionChange<u32>),
    Open(u32),
    Rename(u32, String),
}

impl Commands for Work {
    fn id(&self) -> &'static str {
        match self {
            Work::Choose(_) => "folder.choose",
            Work::Open(_) => "folder.open",
            Work::Rename(..) => "folder.rename",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Large,
    Small,
    List,
    Details,
    Tiles,
    Content,
}

const VIEWS: [View; 6] =
    [View::Large, View::Small, View::List, View::Details, View::Tiles, View::Content];

impl View {
    fn role(self) -> Role {
        match self {
            View::Details => Role::RowHeader,
            View::Content => Role::ListItem,
            _ => Role::GridCell,
        }
    }
}

/// Sixty files: twenty budgets, twenty pictures of a harbor and twenty
/// letters.
struct Folder {
    view: View,
    chosen: Selection<u32>,
}

fn name(file: u32) -> String {
    let kinds = ["Budget {}.ods", "Harbor at dusk {}.jpeg", "Letter {}.odt"];
    kinds[(file / 20) as usize].replace("{}", &(file % 20 + 1).to_string())
}

fn mark(side: f64) -> Element<Work> {
    decorative("folder").width(Length::Fixed(side)).height(Length::Fixed(side))
}

fn fact(words: &'static str) -> Element<Work> {
    text(Text::verbatim(words)).single_line().caption().into_element()
}

// The builders call these with the component, read or not, and give a file
// by reference, which a number is.
#[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]
impl Folder {
    fn show(view: View) -> TestApp {
        DONE.with_borrow_mut(Vec::clear);
        TestApp::showing(Folder { view, chosen: Selection::default() })
    }

    fn files(&self) -> Keys<u32> {
        (0..60).collect()
    }

    fn name(&self, file: &u32) -> Text {
        Text::from(name(*file))
    }

    fn words(&self, file: &u32) -> Element<Work> {
        text(self.name(file)).single_line().into_element()
    }

    fn icon(&self, file: &u32) -> Element<Work> {
        let words = text(self.name(file)).max_lines(2);
        col![mark(96.0), words].align(Align::Center).padding(8.0).into_element()
    }

    fn line(&self, file: &u32) -> Element<Work> {
        row![mark(16.0), self.words(file)].padding(3.0).into_element()
    }

    fn tile(&self, file: &u32) -> Element<Work> {
        row![mark(48.0), col![self.words(file), fact("Document"), fact("48 kB")]].into_element()
    }

    fn entry(&self, file: &u32) -> Element<Work> {
        let words = col![self.words(file), fact("Document")].width(Length::Fill);
        row![mark(32.0), words, fact("48 kB")].into_element()
    }
}

impl Component for Folder {
    type Command = Work;

    fn view(&self) -> Element<Work> {
        CHOSEN.with_borrow_mut(|chosen| *chosen = self.chosen.keys().to_vec());
        macro_rules! files {
            ($files:expr) => {
                $files
                    .selection(&self.chosen, Work::Choose)
                    .on_activate(Work::Open)
                    .edit_row(Folder::name, Work::Rename)
                    .selecting(Selecting::new().by_frame().check_boxes(true))
                    .row_name(Folder::name)
                    .inset(8.0)
                    .accessible_name(Text::verbatim("Files"))
                    .into_element()
            };
        }
        type Cell = fn(&Folder, &u32) -> Element<Work>;
        let grid = |cell: Cell, columns| grid_list(Folder::files, cell).columns(columns);
        match self.view {
            View::Large => files!(grid(Folder::icon, GridColumns::Spread(112.0)).gap(5.0)),
            View::Small => files!(grid(Folder::line, GridColumns::Fill(180.0))),
            View::List => {
                files!(grid(Folder::line, GridColumns::Fill(180.0)).flow(GridFlow::Down))
            }
            View::Tiles => files!(grid(Folder::tile, GridColumns::Fill(220.0)).gap(9.0)),
            View::Content => files!(list(Folder::files, Folder::entry).ruled()),
            View::Details => files!(table(
                Folder::files,
                [
                    table_column(Text::verbatim("Name"), Folder::line),
                    table_column(Text::verbatim("Size"), |_: &Folder, _: &u32| fact("48 kB"))
                        .width(Length::Fixed(90.0))
                        .cell_align(Align::End),
                ]
            )),
        }
    }

    fn run(&mut self, command: Work, _cx: &mut Cx<Folder>) {
        match command {
            Work::Choose(change) => self.chosen.apply(change),
            done => DONE.with_borrow_mut(|all| all.push(done)),
        }
    }
}

/// The windows a person has a folder in: how wide and tall, the size of the
/// text in percent, and which way it reads.
const WINDOWS: [(u32, u32, u32, Direction); 2] =
    [(1_100, 760, 100, Direction::LeftToRight), (640, 480, 200, Direction::RightToLeft)];

/// What the reader reads at the keyboard's place, all of which is in the
/// window.
fn read_in_sight(app: &mut TestApp, (width, height): (u32, u32)) -> String {
    let at = app.focused().expect("something has the focus");
    let [left, top, across, down] = at.place().expect("what has the focus has a place");
    let name = at.text();
    let inside = left >= 0
        && top >= 0
        && left + across <= width.cast_signed()
        && top + down <= height.cast_signed();
    assert!(inside, "{name} at {left}, {top} of {across} by {down} is cut off");
    name
}

#[test]
fn each_view_is_used_with_the_keyboard_alone() {
    for view in VIEWS {
        for (width, height, size, direction) in WINDOWS {
            let what = format!("{view:?} at {width} by {height}");
            let mut app = Folder::show(view);
            app.resize(width, height);
            app.set_text_size(size);
            app.set_direction(direction);
            let mut press = |keys: &str| {
                app.press(keys);
                (read_in_sight(&mut app, (width, height)), chosen())
            };
            let budget = ("Budget 1.ods".to_owned(), vec![0]);
            assert_eq!(press("Home"), budget, "{what}: the first file");
            // The small window has room for one tile in a row.
            let next = match (view, direction) {
                (View::Large | View::Small | View::Tiles, Direction::LeftToRight) => "Right",
                (View::Large, Direction::RightToLeft) => "Left",
                _ => "Down",
            };
            assert_eq!(press(next), ("Budget 2.ods".to_owned(), vec![1]), "{what}: the next");
            assert_eq!(press("L"), ("Letter 1.odt".to_owned(), vec![40]), "{what}: by a letter");
            let last = ("Letter 20.odt".to_owned(), (40..60).collect());
            assert_eq!(press("Shift+End"), last, "{what}: all of a kind");
            assert_eq!(press("Ctrl+Shift+I").1, (0..40).collect::<Vec<_>>(), "{what}: the others");
            assert_eq!(press("Ctrl+A").1.len(), 60, "{what}: all");
            assert_eq!(press("Escape").1, Vec::<u32>::new(), "{what}: none");
            assert_eq!(press("Ctrl+Home").1, Vec::<u32>::new(), "{what}: at the first again");
            // A space soon after a letter goes on with the word to find.
            app.advance(Duration::from_secs(5));
            let mut press = |keys: &str| {
                app.press(keys);
                (read_in_sight(&mut app, (width, height)), chosen())
            };
            assert_eq!(press("Space"), budget, "{what}: chosen where the keyboard is");
            assert_eq!(press("F2").0, "Rename", "{what}: the field for its name");
            app.type_text("Plan");
            app.press("Enter Enter");
            let done = DONE.with_borrow_mut(std::mem::take);
            let renamed = Work::Rename(0, "Plan".to_owned());
            assert_eq!(done, [renamed, Work::Open(0)], "{what}: renamed, then opened");
        }
    }
}

#[test]
fn the_reader_hears_each_file_of_each_view_with_its_place() {
    for view in VIEWS {
        let mut app = Folder::show(view);
        app.resize(1_100, 760);
        app.press("Home");
        let first = app.find(view.role(), "Budget 1.ods");
        assert!(first.is_selected() || view == View::Details, "{view:?}");
        let third = app.find(view.role(), "Budget 3.ods").position();
        if view != View::Details {
            assert_eq!(third, Some((3, 60)), "{view:?}");
        }
        app.check_accessibility();
    }
}

#[test]
fn golden_images_of_each_view_in_the_smallest_window_with_large_text() {
    for view in VIEWS {
        let mut app = Folder::show(view);
        app.resize(640, 480);
        app.press("Home Shift+Right Shift+Down");
        let large = Variants::one(Scheme::HighContrast, 200, Direction::RightToLeft);
        let name = format!("view-{view:?}").to_lowercase();
        app.snapshot_in(&name, large);
    }
}
