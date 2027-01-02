// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tick boxes (`.ticks(..)`) in a list, a table and a tree: pointer, keys,
//! reader, headers, folders and what leaves them alone.

use std::cell::RefCell;

use dukui_platform::{Button, PointerKind};

use super::table::{table, table_column};
use crate::access::{Action, Role};
use crate::layout::Vector;
use crate::testing::{Modifiers, TestApp};
use crate::{
    Attributes, CommandState, Commands, Component, Element, IntoElement, Keys, RowState, Selection,
    SelectionChange, Text, TickState, TreeChildren, col, list, text, tree,
};

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::new(Seen::default());
}

/// What the app holds and was sent.
#[derive(Clone, Debug, Default)]
struct Seen {
    ticked: Vec<u32>,
    chosen: Vec<u32>,
    opened: Vec<u32>,
    /// The keys of each command, as they came.
    sent: Vec<Vec<u32>>,
    /// How often the app was asked for a state.
    asked: usize,
}

fn seen() -> Seen {
    SEEN.with_borrow(Seen::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Choose(SelectionChange<u32>),
    Tick(Keys<u32>, bool),
    Open(u32),
    /// The file goes, as another app takes it away.
    Lose(u32),
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Choose(_) => "file.choose",
            Act::Tick(..) => "file.tick",
            Act::Open(_) => "file.open",
            Act::Lose(_) => "file.lose",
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
enum Shape {
    List,
    Table,
    Sections,
    /// A list whose rows open.
    Opens,
    /// Folder 100 with files 1 to 3, folder 200 with 100 in it and 5, folder
    /// 300, which is not read yet, and file 4 beside them.
    Tree,
}

struct Files {
    shape: Shape,
    ids: Keys<u32>,
    ticked: Vec<u32>,
    chosen: Selection<u32>,
    busy: Option<u32>,
    locked: bool,
}

impl Files {
    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }

    fn sections(&self) -> Vec<(u8, usize)> {
        vec![(0, 2), (1, self.ids.len().saturating_sub(2))]
    }

    #[allow(clippy::unused_self)]
    fn roots(&self) -> Keys<u32> {
        [200, 300, 4].into()
    }

    #[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref, reason = "a tree's shape")]
    fn children(&self, id: &u32) -> TreeChildren<u32> {
        match *id {
            100 => TreeChildren::Keys([1, 2, 3].into()),
            200 => TreeChildren::Keys([100, 5].into()),
            300 => TreeChildren::Loading,
            _ => TreeChildren::None,
        }
    }

    #[allow(clippy::trivially_copy_pass_by_ref, reason = "`.ticks` takes a key by reference")]
    fn state(&self, id: &u32) -> TickState {
        SEEN.with_borrow_mut(|seen| seen.asked += 1);
        self.ticked.contains(id).into()
    }
}

fn name(id: u32) -> Text {
    Text::from(format!("File {id}"))
}

impl Component for Files {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        SEEN.with_borrow_mut(|seen| {
            seen.ticked.clone_from(&self.ticked);
            seen.ticked.sort_unstable();
            seen.chosen = self.chosen.keys().to_vec();
            seen.asked = 0;
        });
        let row = |_: &Files, id: &u32| text(name(*id)).into_element();
        let busy = |files: &Files, id: &u32| {
            if files.busy == Some(*id) {
                RowState::busy(Text::verbatim("Busy"))
            } else {
                RowState::plain()
            }
        };
        let names = Text::verbatim("Files");
        match self.shape {
            Shape::Opens => list(Files::ids, |_: &Files, id: &u32| {
                col![text(name(*id)), text(Text::from(format!("Size {id}")))]
            })
            .selection(&self.chosen, Act::Choose)
            .ticks(Files::state, Act::Tick)
            .on_activate(|_: &Files, id: &u32| Act::Open(*id))
            .letters_act()
            .accessible_name(names),
            Shape::List => list(Files::ids, row)
                .selection(&self.chosen, Act::Choose)
                .row_state(busy)
                .ticks(Files::state, Act::Tick)
                .accessible_name(names),
            Shape::Sections => list(Files::ids, row)
                .selection(&self.chosen, Act::Choose)
                .ticks(Files::state, Act::Tick)
                .sections(Files::sections, |_: &Files, section: &u8| {
                    text(Text::from(format!("Group {section}")))
                })
                .collapsible()
                .accessible_name(names),
            Shape::Table => table(
                Files::ids,
                [table_column(Text::verbatim("Name"), |_: &Files, id: &u32| text(name(*id)))],
            )
            .selection(&self.chosen, Act::Choose)
            .ticks(Files::state, Act::Tick)
            .accessible_name(names),
            Shape::Tree => tree(Files::roots, Files::children, row)
                .selection(&self.chosen, Act::Choose)
                .ticks(Files::state, Act::Tick)
                .accessible_name(names),
        }
    }

    fn command_state(&self, command: &Act) -> CommandState {
        match command {
            Act::Tick(..) if self.locked => CommandState::unavailable(Text::verbatim("Only read")),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Act, _cx: &mut crate::Cx<Files>) {
        match command {
            Act::Choose(change) => self.chosen.apply(change),
            Act::Lose(id) => {
                self.ids = self.ids.iter().copied().filter(|held| *held != id).collect();
            }
            Act::Open(id) => SEEN.with_borrow_mut(|seen| seen.opened.push(id)),
            Act::Tick(keys, on) => {
                SEEN.with_borrow_mut(|seen| seen.sent.push(keys.to_vec()));
                for key in &keys {
                    self.ticked.retain(|held| held != key);
                    if on {
                        self.ticked.push(*key);
                    }
                }
            }
        }
    }
}

fn files(shape: Shape) -> TestApp {
    app(shape, |_| {})
}

/// The app with what `with` says of it.
fn app(shape: Shape, with: impl FnOnce(&mut Files)) -> TestApp {
    SEEN.with_borrow_mut(|seen| *seen = Seen::default());
    let mut files = Files {
        shape,
        ids: (1..=6).collect(),
        ticked: Vec::new(),
        chosen: Selection::default(),
        busy: None,
        locked: false,
    };
    with(&mut files);
    let mut app = TestApp::showing(files);
    app.resize(400, 320);
    app
}

/// The middle of the height of the row or the header named `name`.
fn middle(app: &mut TestApp, name: &str) -> f64 {
    let roles = [Role::ListItem, Role::RowHeader, Role::TreeItem, Role::Heading];
    let role = roles.into_iter().find(|role| app.has(*role, name)).expect("shows");
    let [_, y, _, height] = app.find(role, name).place().expect("shows").map(f64::from);
    y + height / 2.0
}

fn press_box(app: &mut TestApp, label: &str, x: f64) {
    let at = (x, middle(app, label));
    app.press_at(at);
    app.release_at(at);
}

/// Presses the box of the row named `label` with Shift.
fn press_with_shift(app: &mut TestApp, label: &str) {
    let at = (BOXES, middle(app, label));
    let primary = |pressed| PointerKind::Button { button: Button::Primary, pressed };
    app.pointer(PointerKind::Move, at, Modifiers::SHIFT);
    app.pointer(primary(true), at, Modifiers::SHIFT);
    app.pointer(primary(false), at, Modifiers::SHIFT);
    app.settle();
}

/// Presses the box of `from` and takes the pointer over the boxes of
/// `through`, one after another.
fn drag_over(app: &mut TestApp, from: &str, through: &[&str]) {
    let at = (BOXES, middle(app, from));
    app.press_at(at);
    for name in through {
        let at = (BOXES, middle(app, name));
        app.drag_to(at);
    }
    app.release_at(at);
}

/// Where the boxes of rows are across.
const BOXES: f64 = 14.0;

#[test]
fn a_press_on_a_box_ticks_and_chooses_nothing() {
    for shape in [Shape::List, Shape::Table] {
        let mut app = files(shape);
        press_box(&mut app, "File 2", BOXES);
        assert_eq!((seen().ticked, seen().chosen), (vec![2], vec![]), "{shape:?}");
        press_box(&mut app, "File 2", BOXES);
        assert_eq!(seen().ticked, [] as [u32; 0], "{shape:?}");
    }
}

#[test]
fn a_drag_over_boxes_gives_each_the_state_of_the_first() {
    let mut app = files(Shape::List);
    press_box(&mut app, "File 3", BOXES);
    let (first, last) = (middle(&mut app, "File 1"), middle(&mut app, "File 5"));
    app.press_at((BOXES, first));
    app.drag_to((BOXES, last));
    app.release_at((BOXES, last));
    assert_eq!((seen().ticked, seen().chosen), (vec![1, 2, 3, 4, 5], vec![]));
    let there = middle(&mut app, "File 2");
    app.drag_to((BOXES, there));
    assert_eq!(seen().ticked, [1, 2, 3, 4, 5], "the button is up");
}

#[test]
fn shift_and_a_press_tick_from_the_last_box_pressed() {
    let mut app = files(Shape::List);
    press_box(&mut app, "File 2", BOXES);
    press_with_shift(&mut app, "File 5");
    assert_eq!(seen().ticked, [2, 3, 4, 5]);
    assert_eq!(seen().sent, [vec![2], vec![2, 3, 4, 5]], "no key is named twice");
}

#[test]
fn a_drag_and_a_range_over_an_open_header_leave_the_rest_of_its_section() {
    let mut app = files(Shape::Sections);
    drag_over(&mut app, "File 2", &["Group 1", "File 3"]);
    assert_eq!(seen().ticked, [2, 3], "row by row");
    press_box(&mut app, "File 1", BOXES);
    press_with_shift(&mut app, "File 4");
    assert_eq!(seen().ticked, [1, 2, 3, 4], "at once");
    drag_over(&mut app, "File 3", &["Group 1"]);
    assert_eq!(seen().ticked, [1, 2, 4], "a drag up that ends on the header");
}

#[test]
fn a_range_over_a_folded_section_takes_the_rows_that_do_not_show() {
    let mut app = app(Shape::Sections, |files| files.ids = (1..=3).collect());
    app.find(Role::Heading, "Group 1").perform(Action::Collapse);
    drag_over(&mut app, "File 1", &["Group 1"]);
    assert_eq!(seen().ticked, [1, 2, 3]);
}

#[test]
fn a_drag_goes_on_when_the_row_it_was_at_goes() {
    let mut app = files(Shape::List);
    let at = (BOXES, middle(&mut app, "File 2"));
    app.press_at(at);
    app.send_as(Act::Lose(2), crate::Origin::App);
    let next = (BOXES, middle(&mut app, "File 4"));
    app.drag_to(next);
    app.release_at(next);
    assert_eq!(seen().ticked, [2, 4]);
}

#[test]
fn boxes_that_the_app_refuses_stay_and_say_why() {
    let mut app = app(Shape::List, |files| (files.locked, files.ticked) = (true, vec![2]));
    app.announcements();
    press_box(&mut app, "File 1", BOXES);
    assert_eq!((seen().ticked, seen().sent.len()), (vec![2], 0));
    assert_eq!(app.announcements()[0].text, "Only read");
    drag_over(&mut app, "File 3", &["File 4", "File 5"]);
    assert_eq!(app.announcements().len(), 2, "one for each press, none for the rows passed");
    app.snapshot("ticks-list-locked");
}

#[test]
fn rows_that_open_are_ticked_by_space_and_by_an_action_of_their_own() {
    let mut app = files(Shape::Opens);
    app.press("Tab Home Space");
    assert_eq!((seen().ticked, seen().opened), (vec![1], vec![]));
    app.find(Role::ListItem, "File 2").perform(Action::Default);
    assert_eq!((seen().ticked, seen().opened), (vec![1], vec![2]));
    app.find(Role::ListItem, "File 2").perform(Action::Tick);
    app.find(Role::ListItem, "File 1").perform(Action::Tick);
    assert_eq!((seen().ticked, seen().opened), (vec![2], vec![2]));
    let twice = (BOXES, middle(&mut app, "File 3"));
    for _ in 0..2 {
        app.press_at(twice);
        app.release_at(twice);
    }
    assert_eq!(seen().opened, [2], "two presses on a box are no double-click");
}

#[test]
fn a_view_asks_for_no_more_states_than_it_needs() {
    let mut app = app(Shape::Sections, |files| files.ids = (1..=100_000).collect());
    assert!(app.has(Role::Heading, "Group 1"));
    let first = seen().asked;
    assert!((100_000..100_200).contains(&first), "{first} for the first view");
    for _ in 0..20 {
        app.scroll(Role::List, "Files", Vector::new(0.0, 60.0));
    }
    let more = seen().asked - first;
    assert!(more < 200, "{more} more for rows that came into view");
    press_box(&mut app, "Group 1", BOXES + 20.0);
}

#[test]
fn space_ticks_the_chosen_rows_on_unless_all_are() {
    let mut app = files(Shape::List);
    press_box(&mut app, "File 2", BOXES);
    app.press("Tab");
    app.press("Home");
    app.press("Shift+Down Shift+Down");
    assert_eq!(seen().chosen, [1, 2, 3]);
    app.press("Space");
    assert_eq!(seen().ticked, [1, 2, 3]);
    app.press("Space");
    assert_eq!(seen().ticked, [] as [u32; 0]);
    assert_eq!(seen().chosen, [1, 2, 3]);
}

#[test]
fn the_reader_hears_checked_and_not_checked_and_can_tick() {
    let mut app = files(Shape::List);
    assert_eq!(app.find(Role::ListItem, "File 1").description(), "Not checked");
    app.find(Role::ListItem, "File 1").perform(Action::Default);
    assert_eq!(seen().ticked, [1]);
    assert!(app.find(Role::ListItem, "File 1").is_checked());
    drop(app);
    let mut more = files(Shape::Opens);
    let said = more.find(Role::ListItem, "File 1").description();
    assert!(said.starts_with("Not checked") && said.contains("Size 1"), "{said}");
    drop(more);
    let mut more = files(Shape::Sections);
    let said = more.find(Role::Heading, "Group 0").description();
    assert!(said.contains("Not checked") && said.contains("2 items"), "{said}");
}

#[test]
fn a_header_is_partly_checked_when_its_rows_differ_and_ticks_them_all() {
    let mut app = files(Shape::Sections);
    press_box(&mut app, "File 2", BOXES);
    assert!(app.find(Role::Heading, "Group 0").is_partly_checked());
    // The header's box is after its arrow.
    press_box(&mut app, "Group 0", BOXES + 20.0);
    assert_eq!(seen().ticked, [1, 2]);
    assert!(app.find(Role::Heading, "Group 0").is_checked());
    press_box(&mut app, "Group 0", BOXES + 20.0);
    assert_eq!(seen().ticked, [] as [u32; 0]);
    assert!(app.has(Role::ListItem, "File 1"), "the section stays open");
}

#[test]
fn a_folder_stands_for_the_files_under_it_open_or_not() {
    let mut app = files(Shape::Tree);
    // The folder is closed: its files are ticked all the same.
    press_box(&mut app, "File 200", BOXES);
    assert_eq!(seen().ticked, [1, 2, 3, 5]);
    assert!(app.find(Role::TreeItem, "File 200").is_checked());
    assert!(!app.find(Role::TreeItem, "File 200").is_expanded());
    app.press("Tab");
    app.press("Home Right Down Right Down");
    app.press("Space");
    assert_eq!(seen().ticked, [2, 3, 5]);
    assert!(app.find(Role::TreeItem, "File 100").is_partly_checked());
    assert!(app.find(Role::TreeItem, "File 200").is_partly_checked());
    press_box(&mut app, "File 100", BOXES);
    assert_eq!(seen().ticked, [1, 2, 3, 5], "partly turns to on");
}

#[test]
fn a_folder_whose_children_are_not_read_is_ticked_by_its_own_key() {
    let mut app = files(Shape::Tree);
    press_box(&mut app, "File 300", BOXES);
    assert_eq!(seen().ticked, [300]);
    assert!(app.find(Role::TreeItem, "File 300").is_checked());
}

#[test]
fn a_drag_over_an_open_folder_leaves_the_rest_of_it() {
    let mut app = files(Shape::Tree);
    app.press("Tab Home Right Down Right");
    drag_over(&mut app, "File 1", &["File 2"]);
    assert_eq!(seen().ticked, [1, 2]);
    drag_over(&mut app, "File 3", &["File 1", "File 100", "File 200"]);
    assert_eq!(seen().ticked, [1, 2, 3], "5 is in a folder the drag only went over");
    press_box(&mut app, "File 100", BOXES);
    press_with_shift(&mut app, "File 2");
    assert_eq!(seen().ticked, [1, 2], "from the folder's row on, not all that it holds");
}

#[test]
fn a_busy_rows_box_does_nothing() {
    let mut app = app(Shape::List, |files| files.busy = Some(2));
    press_box(&mut app, "File 2", BOXES);
    assert_eq!(seen().sent.len(), 0);
    press_box(&mut app, "File 1", BOXES);
    press_with_shift(&mut app, "File 3");
    assert_eq!(seen().ticked, [1, 3], "a range goes over it too");
}

/// The picture of boxes in all their states: rows under headers, ticked,
/// partly and empty, beside a chosen row, in three schemes, mirrored and
/// with large text.
#[test]
fn golden_tick_boxes_in_their_states() {
    use crate::style::Scheme;
    use crate::testing::{Direction, Variants};
    let mut app = files(Shape::Sections);
    press_box(&mut app, "File 2", BOXES);
    press_box(&mut app, "Group 1", BOXES + 20.0);
    app.click(Role::ListItem, "File 3");
    app.hover(Role::ListItem, "File 5");
    app.snapshot_in("ticks-list", Variants::SCHEMES);
    app.set_direction(Direction::RightToLeft);
    app.set_text_size(200);
    let large = Variants::one(Scheme::Dark, 200, Direction::RightToLeft);
    app.snapshot_in("ticks-list-mirrored-large", large);
}
