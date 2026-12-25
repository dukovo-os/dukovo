// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags in lists, trees, grid lists and tables: the keys a drag takes, the
//! place a drop goes to, the highlight and the preview a drag shows, what
//! a rest over a row does, and what the reader hears.

// The list's methods take the component and each key by reference, as the
// builders' signatures give them, whether or not a fixture reads them.
#![allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::{Button, PointerKind};

use super::{
    Place, Selection, SelectionChange, TreeChildren, grid_list, list, table, table_column, tree,
};
use crate::access::Role;
use crate::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
use crate::layout::Length;
use crate::testing::{Announcement, Modifiers, TestApp};
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Keys, Text, col, text};

/// What a shelf shows its things in.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    List,
    ListOnRows,
    /// A list that asks where a drop goes and has none between its rows.
    ListUnordered,
    Tree,
    Grid,
    Table,
    /// A list with padding around its rows.
    Padded,
}

#[derive(Clone, Debug, PartialEq)]
enum Shelf {
    Select(SelectionChange<u32>),
    Dropped(DropData),
    Done(Option<DropOperation>),
    Sprung(u32),
}

impl Commands for Shelf {
    fn id(&self) -> &'static str {
        match self {
            Shelf::Select(_) => "shelf.select",
            Shelf::Dropped(_) => "shelf.dropped",
            Shelf::Done(_) => "shelf.done",
            Shelf::Sprung(_) => "shelf.sprung",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

thread_local! {
    /// What the shelf was sent, in order.
    static SENT: RefCell<Vec<Shelf>> = const { RefCell::new(Vec::new()) };
    /// The places the shelf was asked to accept.
    static ASKED: RefCell<Vec<Place<u32>>> = const { RefCell::new(Vec::new()) };
}

fn sent() -> Vec<Shelf> {
    SENT.with_borrow(Clone::clone)
}

fn dropped() -> Vec<DropData> {
    let drops = sent().into_iter().filter_map(|command| match command {
        Shelf::Dropped(data) => Some(data),
        _ => None,
    });
    drops.collect()
}

fn sprung() -> Vec<u32> {
    let springs = sent().into_iter().filter_map(|command| match command {
        Shelf::Sprung(row) => Some(row),
        _ => None,
    });
    springs.collect()
}

/// What a shelf's `.accepts` refuses.
#[derive(Clone, Copy, PartialEq)]
enum Refuses {
    Nothing,
    OnRows,
    Everything,
}

/// Five things on a shelf, shown as `shown` says.
struct Shelves {
    shown: Shown,
    selection: Selection<u32>,
    refuses: Refuses,
    /// Whether a note shows above the shelf once something is selected,
    /// as an info bar does.
    noted: bool,
}

const NAMES: [&str; 5] = ["Alpha", "Bravo", "Charlie", "Delta", "Echo"];

impl Shelves {
    fn showing(shown: Shown) -> TestApp {
        Shelves::showing_with(shown, Refuses::Nothing)
    }

    fn showing_with(shown: Shown, refuses: Refuses) -> TestApp {
        Shelves::showing_all(Shelves {
            shown,
            selection: Selection::default(),
            refuses,
            noted: false,
        })
    }

    fn showing_all(shelves: Shelves) -> TestApp {
        SENT.with_borrow_mut(Vec::clear);
        ASKED.with_borrow_mut(Vec::clear);
        let mut app = TestApp::showing(shelves);
        app.resize(420, 320);
        app
    }

    fn things(&self) -> Keys<u32> {
        (1..=5).collect()
    }

    fn roots(&self) -> Keys<u32> {
        Keys::from([1, 2])
    }

    fn children(&self, key: &u32) -> TreeChildren<u32> {
        match key {
            1 => TreeChildren::Keys(Keys::from([3, 4])),
            _ => TreeChildren::None,
        }
    }

    fn name(&self, key: &u32) -> String {
        NAMES[*key as usize - 1].to_owned()
    }

    fn row(&self, key: &u32) -> Element<Shelf> {
        text(self.name(key)).into_element()
    }

    fn cell(&self, key: &u32) -> Element<Shelf> {
        text(self.name(key)).into_element()
    }

    /// What a drag of `keys` carries: the keys themselves.
    fn carry(&self, keys: &Keys<u32>) -> DragData {
        DragData::own(keys.clone()).on_done(Shelf::Done)
    }

    fn allows(&self, offer: &DropOffer) -> Option<DropOperation> {
        let place = offer.place::<u32, ()>();
        ASKED.with_borrow_mut(|asked| asked.push(place.clone()));
        let refused = match self.refuses {
            Refuses::Nothing => false,
            Refuses::OnRows => matches!(place, Place::On(_)),
            Refuses::Everything => true,
        };
        (!refused).then_some(offer.proposed())
    }

    /// Makes the list, tree, grid or table, with its drag options last.
    fn collection(&self) -> Element<Shelf> {
        let kinds = [DataKind::own::<Keys<u32>>(), DataKind::Files];
        match self.shown {
            Shown::Padded => list(Shelves::things, |shelves: &Shelves, key: &u32| shelves.row(key))
                .row_name(|shelves: &Shelves, key: &u32| Text::data(&shelves.name(key)))
                .drag(Shelves::carry)
                .drop(&kinds, Shelf::Dropped)
                .padding(12.0)
                .accessible_name(Text::verbatim("Shelf"))
                .into_element(),
            Shown::List | Shown::ListOnRows | Shown::ListUnordered => {
                let rows = list(Shelves::things, |shelves: &Shelves, key: &u32| shelves.row(key))
                    .selection(&self.selection, Shelf::Select)
                    .row_name(|shelves: &Shelves, key: &u32| Text::data(&shelves.name(key)))
                    .drag(Shelves::carry)
                    .drop(&kinds, Shelf::Dropped);
                // A list that asks `.accepts` is offered drops onto its rows.
                if self.shown == Shown::ListOnRows {
                    return rows
                        .accepts(Shelves::allows)
                        .accessible_name(Text::verbatim("Shelf"))
                        .into_element();
                }
                if self.shown == Shown::ListUnordered {
                    return rows
                        .accepts(Shelves::allows)
                        .unordered_drops()
                        .accessible_name(Text::verbatim("Shelf"))
                        .into_element();
                }
                rows.accessible_name(Text::verbatim("Shelf")).into_element()
            }
            Shown::Tree => tree(Shelves::roots, Shelves::children, Shelves::row)
                .selection(&self.selection, Shelf::Select)
                .drag(Shelves::carry)
                .drop(&kinds, Shelf::Dropped)
                .accepts(Shelves::allows)
                .accessible_name(Text::verbatim("Shelf"))
                .into_element(),
            Shown::Grid => {
                grid_list(Shelves::things, |shelves: &Shelves, key: &u32| shelves.cell(key))
                    .columns(3)
                    .selection(&self.selection, Shelf::Select)
                    .drag(Shelves::carry)
                    .drop(&kinds, Shelf::Dropped)
                    .accepts(Shelves::allows)
                    .accessible_name(Text::verbatim("Shelf"))
                    .into_element()
            }
            Shown::Table => {
                let columns = [table_column(Text::verbatim("Name"), Shelves::cell_of)
                    .width(Length::Fill)
                    .id("name")];
                table(Shelves::things, columns)
                    .row_name(|shelves: &Shelves, key: &u32| Text::data(&shelves.name(key)))
                    .selection(&self.selection, Shelf::Select)
                    .drag(Shelves::carry)
                    .drop(&kinds, Shelf::Dropped)
                    .accessible_name(Text::verbatim("Shelf"))
                    .into_element()
            }
        }
    }

    fn cell_of(&self, key: &u32) -> Element<Shelf> {
        self.cell(key)
    }
}

impl Component for Shelves {
    type Command = Shelf;

    fn view(&self) -> Element<Shelf> {
        if self.noted && !self.selection.is_empty() {
            return col![
                text(Text::verbatim("Header")),
                text(Text::verbatim("Selected")),
                self.collection()
            ]
            .into_element();
        }
        col![text(Text::verbatim("Header")), self.collection()].into_element()
    }

    fn run(&mut self, command: Shelf, _: &mut Cx<Shelves>) {
        if let Shelf::Select(change) = &command {
            self.selection.apply(change.clone());
        }
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}

const ROW: Role = Role::ListItem;

fn primary(pressed: bool) -> PointerKind {
    PointerKind::Button { button: Button::Primary, pressed }
}

/// The row named `name`: its left, top, width and height.
fn place_of(app: &mut TestApp, role: Role, name: &str) -> [f64; 4] {
    let [x, y, width, height] = app.find(role, name).place().expect("the row shows");
    [f64::from(x), f64::from(y), f64::from(width), f64::from(height)]
}

/// Presses on `name` and moves the pointer past the distance that starts a
/// drag, then to `at`; the button stays down.
fn hold(app: &mut TestApp, role: Role, name: &str, at: (f64, f64)) {
    let from = app.middle_of(role, name);
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(primary(true), from, Modifiers::NONE);
    app.pointer(PointerKind::Move, (from.0 + 12.0, from.1 + 12.0), Modifiers::NONE);
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
}

fn release(app: &mut TestApp, at: (f64, f64)) {
    app.pointer(primary(false), at, Modifiers::NONE);
    app.settle();
}

/// The point `fraction` of the way down the row named `name`, a little in
/// from its start.
fn down_row(app: &mut TestApp, role: Role, name: &str, fraction: f64) -> (f64, f64) {
    let [x, y, width, height] = place_of(app, role, name);
    (x + width / 2.0, y + height * fraction)
}

/// Drags `from` and drops it `fraction` of the way down `to`.
fn drag_onto(app: &mut TestApp, from: &str, to: &str, fraction: f64) {
    let at = down_row(app, ROW, to, fraction);
    hold(app, ROW, from, at);
    release(app, at);
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|Announcement { text, .. }| text).collect()
}

fn keys_of(data: &DropData) -> Vec<u32> {
    data.own::<Keys<u32>>().expect("the drop holds the keys").to_vec()
}

#[test]
fn a_row_dragged_alone_carries_its_own_key() {
    let mut app = Shelves::showing(Shown::List);
    drag_onto(&mut app, "Alpha", "Delta", 0.25);
    let drops = dropped();
    assert_eq!(drops.len(), 1, "{:?}", sent());
    assert_eq!(keys_of(&drops[0]), [1]);
}

#[test]
fn a_row_in_the_selection_carries_the_whole_selection() {
    let mut app = Shelves::showing(Shown::List);
    app.click(ROW, "Alpha");
    app.click_with(ROW, "Charlie", Modifiers::CTRL);
    drag_onto(&mut app, "Alpha", "Echo", 0.25);
    assert_eq!(keys_of(&dropped()[0]), [1, 3]);
}

#[test]
fn a_row_outside_the_selection_carries_itself_and_not_the_selection() {
    let mut app = Shelves::showing(Shown::List);
    app.click(ROW, "Alpha");
    app.click(ROW, "Bravo");
    drag_onto(&mut app, "Delta", "Echo", 0.25);
    assert_eq!(keys_of(&dropped()[0]), [4]);
}

#[test]
fn a_drop_in_the_upper_half_of_a_row_goes_before_it() {
    let mut app = Shelves::showing(Shown::List);
    drag_onto(&mut app, "Alpha", "Delta", 0.25);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::Before(4));
}

#[test]
fn a_drop_in_the_lower_half_of_a_row_goes_before_the_next_one() {
    let mut app = Shelves::showing(Shown::List);
    drag_onto(&mut app, "Alpha", "Charlie", 0.75);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::Before(4));
}

#[test]
fn a_drop_in_the_lower_half_of_the_last_row_goes_to_the_end() {
    let mut app = Shelves::showing(Shown::List);
    drag_onto(&mut app, "Alpha", "Echo", 0.75);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::End);
}

#[test]
fn a_drop_below_the_rows_goes_to_the_end() {
    let mut app = Shelves::showing(Shown::List);
    let [x, y, _, height] = place_of(&mut app, ROW, "Echo");
    let below = (x + 8.0, y + height + 20.0);
    hold(&mut app, ROW, "Alpha", below);
    release(&mut app, below);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::End);
}

#[test]
fn the_middle_of_a_row_is_on_it_only_where_the_list_asks_accepts() {
    let mut plain = Shelves::showing(Shown::List);
    drag_onto(&mut plain, "Alpha", "Charlie", 0.5);
    assert!(!matches!(dropped()[0].place::<u32, ()>(), Place::On(_)));
    drop(plain);
    let mut folders = Shelves::showing(Shown::ListOnRows);
    drag_onto(&mut folders, "Alpha", "Charlie", 0.5);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::On(3));
}

#[test]
fn the_top_and_bottom_quarters_of_a_row_stay_between_rows_where_a_list_asks_accepts() {
    let mut app = Shelves::showing(Shown::ListOnRows);
    drag_onto(&mut app, "Alpha", "Charlie", 0.1);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::Before(3));
    drag_onto(&mut app, "Alpha", "Charlie", 0.9);
    assert_eq!(dropped()[1].place::<u32, ()>(), Place::Before(4));
}

#[test]
fn accepts_is_asked_the_place_and_a_refusal_drops_nothing() {
    let mut app = Shelves::showing_with(Shown::ListOnRows, Refuses::Everything);
    drag_onto(&mut app, "Alpha", "Charlie", 0.5);
    assert!(ASKED.with_borrow(|asked| asked.contains(&Place::On(3))));
    assert!(dropped().is_empty());
    assert!(sent().contains(&Shelf::Done(None)), "the source is told nothing was dropped");
}

#[test]
fn a_drop_refused_onto_a_row_goes_between_rows_where_the_list_takes_it() {
    // As a file list takes no drop onto a file.
    let mut app = Shelves::showing_with(Shown::ListOnRows, Refuses::OnRows);
    drag_onto(&mut app, "Alpha", "Charlie", 0.4);
    assert!(ASKED.with_borrow(|asked| asked.contains(&Place::On(3))));
    let drops = dropped();
    assert_eq!(drops.len(), 1, "{:?}", sent());
    assert_eq!(drops[0].place::<u32, ()>(), Place::Before(3), "the nearer place between rows");
    drag_onto(&mut app, "Alpha", "Charlie", 0.6);
    assert_eq!(dropped()[1].place::<u32, ()>(), Place::Before(4));
}

/// Whether the whole shelf is marked, to the nearest point.
fn marks_all(app: &mut TestApp) -> bool {
    let shelf = place_of(app, Role::List, "Shelf");
    app.drop_highlight().is_some_and(|mark| {
        let mark = [mark.left(), mark.top(), mark.size.width, mark.size.height];
        mark.iter().zip(shelf).all(|(marked, whole)| (marked - whole).abs() < 1.0)
    })
}

#[test]
fn a_list_in_no_order_of_the_person_s_takes_a_drop_on_a_row_or_as_a_whole() {
    let mut app = Shelves::showing(Shown::ListUnordered);
    drag_onto(&mut app, "Alpha", "Charlie", 0.1);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::On(3), "to the row's very edge");
    let at = down_row(&mut app, ROW, "Echo", 1.5);
    hold(&mut app, ROW, "Alpha", at);
    assert!(marks_all(&mut app), "below the rows");
    release(&mut app, at);
    assert_eq!(dropped()[1].place::<u32, ()>(), Place::End);
}

#[test]
fn an_unordered_list_takes_a_drop_as_a_whole_where_a_row_does_not() {
    // As a folder of files takes one held over a file.
    let mut app = Shelves::showing_with(Shown::ListUnordered, Refuses::OnRows);
    let at = down_row(&mut app, ROW, "Charlie", 0.4);
    hold(&mut app, ROW, "Alpha", at);
    assert!(marks_all(&mut app));
    release(&mut app, at);
    assert!(ASKED.with_borrow(|asked| asked.contains(&Place::On(3))));
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::End);
}

#[test]
fn a_tree_drops_on_a_row_and_between_rows() {
    let mut app = Shelves::showing(Shown::Tree);
    app.click(Role::TreeItem, "Alpha");
    app.press("Right");
    let at = down_row(&mut app, Role::TreeItem, "Bravo", 0.5);
    hold(&mut app, Role::TreeItem, "Charlie", at);
    release(&mut app, at);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::On(2));
}

#[test]
fn a_drop_past_the_last_row_of_a_folder_goes_on_the_folder() {
    let mut app = Shelves::showing(Shown::Tree);
    app.click(Role::TreeItem, "Alpha");
    app.press("Right");
    let at = down_row(&mut app, Role::TreeItem, "Delta", 0.9);
    hold(&mut app, Role::TreeItem, "Bravo", at);
    release(&mut app, at);
    // Before Bravo, the next row, would be beside Alpha, not in it.
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::On(1));
    let heard = said(&mut app);
    assert!(heard.iter().any(|words| words == "Moved 1 item to Alpha"), "{heard:?}");
}

#[test]
fn a_cell_in_the_selection_carries_the_whole_selection() {
    let mut app = Shelves::showing(Shown::Grid);
    app.click(Role::GridCell, "Alpha");
    app.click_with(Role::GridCell, "Charlie", Modifiers::CTRL);
    let to = app.middle_of(Role::GridCell, "Bravo");
    hold(&mut app, Role::GridCell, "Alpha", to);
    release(&mut app, to);
    assert_eq!(keys_of(&dropped()[0]), [1, 3]);
    let heard = said(&mut app);
    assert!(heard.iter().any(|words| words == "Moved 2 items to Bravo"), "{heard:?}");
}

#[test]
fn a_drop_on_a_grid_cell_is_on_the_item_in_it() {
    let mut app = Shelves::showing(Shown::Grid);
    let to = app.middle_of(Role::GridCell, "Bravo");
    hold(&mut app, Role::GridCell, "Echo", to);
    release(&mut app, to);
    let drops = dropped();
    assert_eq!(drops.len(), 1, "{:?}", sent());
    assert_eq!(drops[0].place::<u32, ()>(), Place::On(2));
    assert_eq!(keys_of(&drops[0]), [5]);
}

#[test]
fn a_table_drags_and_drops_its_rows_as_a_list_does() {
    let mut app = Shelves::showing(Shown::Table);
    let at = down_row(&mut app, Role::Row, "Charlie", 0.25);
    hold(&mut app, Role::Row, "Alpha", at);
    release(&mut app, at);
    let drops = dropped();
    assert_eq!(drops.len(), 1, "{:?}", sent());
    assert_eq!(keys_of(&drops[0]), [1]);
    assert_eq!(drops[0].place::<u32, ()>(), Place::Before(3));
}

#[test]
fn the_reader_hears_the_count_the_move_and_a_cancel() {
    let mut app = Shelves::showing(Shown::List);
    app.click(ROW, "Alpha");
    app.click_with(ROW, "Bravo", Modifiers::CTRL);
    said(&mut app);
    drag_onto(&mut app, "Alpha", "Echo", 0.25);
    let heard = said(&mut app);
    assert!(heard.iter().any(|words| words == "Dragging 2 items"), "{heard:?}");
    assert!(heard.iter().any(|words| words.starts_with("Moved 2 items to")), "{heard:?}");
    let away = app.middle_of(Role::Label, "Header");
    hold(&mut app, ROW, "Alpha", away);
    release(&mut app, away);
    let heard = said(&mut app);
    assert!(heard.iter().any(|words| words == "Drag canceled"), "{heard:?}");
}

#[test]
fn escape_cancels_with_the_reader_hearing_it() {
    let mut app = Shelves::showing(Shown::List);
    let at = down_row(&mut app, ROW, "Delta", 0.25);
    hold(&mut app, ROW, "Alpha", at);
    said(&mut app);
    app.press("Escape");
    release(&mut app, at);
    assert!(dropped().is_empty());
    assert!(said(&mut app).iter().any(|words| words == "Drag canceled"));
    assert_eq!(app.drag_outcome(), Some(None));
}

#[test]
fn a_press_below_the_rows_never_becomes_a_drag() {
    let mut app = Shelves::showing(Shown::List);
    let [x, y, _, height] = place_of(&mut app, ROW, "Echo");
    let empty = (x + 8.0, y + height + 30.0);
    app.pointer(PointerKind::Move, empty, Modifiers::NONE);
    app.pointer(primary(true), empty, Modifiers::NONE);
    app.pointer(PointerKind::Move, (empty.0, empty.1 + 40.0), Modifiers::NONE);
    app.pointer(primary(false), (empty.0, empty.1 + 40.0), Modifiers::NONE);
    app.settle();
    assert_eq!(app.drag_outcome(), None, "no drag began");
}

#[test]
fn files_dropped_from_outside_arrive_at_the_row_they_are_over() {
    let mut app = Shelves::showing(Shown::List);
    app.drop_files((ROW, "Charlie"), &["/tmp/a.txt", "/tmp/b.txt"]);
    let drops = dropped();
    assert_eq!(drops.len(), 1, "{:?}", sent());
    // The middle of a row in a list that does not ask goes after it.
    assert_eq!(drops[0].place::<u32, ()>(), Place::Before(4));
    let files = drops[0].files().expect("the drop holds the files");
    assert_eq!(files, ["/tmp/a.txt", "/tmp/b.txt"].map(crate::FileRef::at));
    assert_eq!(drops[0].own::<Keys<u32>>(), None, "a drag from outside holds no keys");
}

#[test]
fn the_drop_line_and_the_dragged_row_show_in_a_golden_image() {
    let mut app = Shelves::showing(Shown::List);
    app.click(ROW, "Alpha");
    app.click_with(ROW, "Bravo", Modifiers::CTRL);
    let at = down_row(&mut app, ROW, "Delta", 0.25);
    hold(&mut app, ROW, "Alpha", at);
    app.settle();
    app.snapshot("collection-drag-between-rows");
    release(&mut app, at);
}

#[test]
fn the_row_outline_shows_where_a_drop_on_a_row_goes() {
    let mut app = Shelves::showing(Shown::ListOnRows);
    let at = down_row(&mut app, ROW, "Charlie", 0.5);
    hold(&mut app, ROW, "Alpha", at);
    app.settle();
    app.snapshot("collection-drag-on-a-row");
    release(&mut app, at);
}

#[test]
fn a_rest_on_a_collapsed_branch_expands_it_after_600_ms_and_not_before() {
    let mut app = Shelves::showing(Shown::Tree);
    let at = down_row(&mut app, Role::TreeItem, "Alpha", 0.5);
    hold(&mut app, Role::TreeItem, "Bravo", at);
    assert!(!app.find(Role::TreeItem, "Alpha").is_expanded());
    app.advance(Duration::from_millis(550));
    assert!(!app.find(Role::TreeItem, "Alpha").is_expanded(), "550 ms is not a rest");
    app.advance(Duration::from_millis(150));
    assert!(app.find(Role::TreeItem, "Alpha").is_expanded());
    release(&mut app, at);
}

/// A list whose rows spring open a command when a drag rests on them.
struct Springs;

impl Springs {
    fn things(&self) -> Keys<u32> {
        (1..=3).collect()
    }

    fn row(&self, key: &u32) -> Element<Shelf> {
        let key = *key;
        text(NAMES[key as usize - 1].to_owned())
            .spring_loaded(move || Shelf::Sprung(key))
            .into_element()
    }

    fn carry(&self, keys: &Keys<u32>) -> DragData {
        DragData::own(keys.clone())
    }
}

impl Component for Springs {
    type Command = Shelf;

    fn view(&self) -> Element<Shelf> {
        list(Springs::things, |springs: &Springs, key: &u32| springs.row(key))
            .drag(Springs::carry)
            .drop(&[DataKind::own::<Keys<u32>>()], Shelf::Dropped)
            .accessible_name(Text::verbatim("Springs"))
            .into_element()
    }

    fn run(&mut self, command: Shelf, _: &mut Cx<Springs>) {
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}

#[test]
fn a_rest_on_a_spring_loaded_row_sends_its_command_once_after_600_ms() {
    SENT.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Springs);
    app.resize(300, 200);
    let over = down_row(&mut app, Role::ListItem, "Charlie", 0.5);
    hold(&mut app, Role::ListItem, "Alpha", over);
    app.advance(Duration::from_millis(500));
    assert!(sprung().is_empty(), "500 ms is not a rest");
    app.advance(Duration::from_millis(300));
    assert_eq!(sprung(), [3]);
    app.advance(Duration::from_millis(2_000));
    assert_eq!(sprung(), [3], "a rest springs once");
    release(&mut app, over);
}

#[test]
fn moving_to_another_row_starts_the_rest_again() {
    SENT.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Springs);
    app.resize(300, 200);
    let first = down_row(&mut app, Role::ListItem, "Bravo", 0.5);
    hold(&mut app, Role::ListItem, "Alpha", first);
    app.advance(Duration::from_millis(500));
    let second = down_row(&mut app, Role::ListItem, "Charlie", 0.5);
    app.pointer(PointerKind::Move, second, Modifiers::NONE);
    app.settle();
    app.advance(Duration::from_millis(500));
    assert!(sprung().is_empty(), "the rest began again on the second row");
    app.advance(Duration::from_millis(300));
    assert_eq!(sprung(), [3]);
    release(&mut app, second);
}

#[test]
fn a_drop_on_a_grid_cell_in_another_column_is_on_the_item_in_it() {
    let mut app = Shelves::showing(Shown::Grid);
    let to = app.middle_of(Role::GridCell, "Alpha");
    hold(&mut app, Role::GridCell, "Echo", to);
    let outline = app.drop_highlight().expect("the cell is outlined");
    let [x, _, width, _] = place_of(&mut app, Role::GridCell, "Alpha");
    assert!((outline.left() - x).abs() < 1.0 && outline.width() <= width + 1.0, "{outline:?}");
    release(&mut app, to);
    assert_eq!(dropped()[0].place::<u32, ()>(), Place::On(1));
}

#[test]
fn a_grid_cell_dragged_alone_is_previewed_alone() {
    let mut app = Shelves::showing(Shown::Grid);
    let to = app.middle_of(Role::GridCell, "Alpha");
    hold(&mut app, Role::GridCell, "Echo", to);
    let preview = app.drag_preview().expect("the drag shows its preview");
    let [_, _, width, _] = place_of(&mut app, Role::GridCell, "Echo");
    assert!(preview.width() <= width + 1.0, "{preview:?} is the cell, not its row");
    release(&mut app, to);
}

#[test]
fn files_dropped_on_a_grid_read_right_to_left_land_on_the_cell_under_them() {
    let mut app = Shelves::showing(Shown::Grid);
    app.set_direction(crate::window_tree::env::Direction::RightToLeft);
    app.drop_files((Role::GridCell, "Alpha"), &["/tmp/a.txt", "/tmp/b.txt"]);
    let drops = dropped();
    assert_eq!(drops.len(), 1, "{:?}", sent());
    assert_eq!(drops[0].place::<u32, ()>(), Place::On(1));
    assert_eq!(drops[0].operation(), DropOperation::Copy);
}

#[test]
fn a_selection_larger_than_ten_thousand_rows_is_dragged_whole() {
    SENT.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Many { selection: Selection::default() });
    app.resize(300, 200);
    app.click(ROW, "Row 1");
    app.press("Ctrl+A");
    let below = app.middle_of(ROW, "Row 3");
    hold(&mut app, ROW, "Row 1", below);
    release(&mut app, below);
    let drops = dropped();
    assert_eq!(drops.len(), 1, "{:?}", sent().len());
    assert_eq!(keys_of(&drops[0]).len(), MANY as usize);
    let heard = said(&mut app);
    assert!(heard.iter().any(|words| words == "Dragging 10,001 items"), "{heard:?}");
}

#[test]
fn a_press_whose_selection_shows_a_note_above_the_list_still_drags_its_row() {
    let shown = Shown::List;
    let noted =
        Shelves { shown, selection: Selection::default(), refuses: Refuses::Nothing, noted: true };
    let mut app = Shelves::showing_all(noted);
    let from = app.middle_of(ROW, "Alpha");
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(primary(true), from, Modifiers::NONE);
    app.settle();
    app.expect(Role::Label, "Selected");
    app.pointer(PointerKind::Move, (from.0, from.1 + 12.0), Modifiers::NONE);
    let at = down_row(&mut app, ROW, "Delta", 0.25);
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    release(&mut app, at);
    let drops = dropped();
    assert_eq!(drops.len(), 1, "{:?}", sent());
    assert_eq!(keys_of(&drops[0]), [1]);
}

#[test]
fn the_insertion_line_of_a_padded_list_starts_where_its_rows_do() {
    let mut app = Shelves::showing(Shown::Padded);
    let at = down_row(&mut app, ROW, "Delta", 0.25);
    hold(&mut app, ROW, "Alpha", at);
    let line = app.drop_highlight().expect("the line shows");
    let [x, y, ..] = place_of(&mut app, ROW, "Delta");
    assert!((line.left() - x).abs() < 1.0, "{line:?} starts at the row's {x}");
    assert!((line.top() + line.height() / 2.0 - y).abs() < 1.5, "{line:?} at the row's {y}");
    release(&mut app, at);
}

#[test]
fn the_outline_of_a_row_partly_out_of_view_shows_only_where_the_row_does() {
    let mut app = Shelves::showing(Shown::ListOnRows);
    let [_, y, _, height] = place_of(&mut app, ROW, "Echo");
    // The window ends halfway down Echo.
    let bottom = y + height / 2.0;
    app.resize(420, bottom.round() as u32);
    let at = down_row(&mut app, ROW, "Echo", 0.4);
    hold(&mut app, ROW, "Alpha", at);
    let outline = app.drop_highlight().expect("the row is outlined");
    assert!(outline.top() + outline.height() <= bottom.round() + 0.5, "{outline:?}");
    release(&mut app, at);
}

#[test]
fn a_drop_onto_a_row_is_read_as_going_to_that_row() {
    let mut app = Shelves::showing(Shown::ListOnRows);
    said(&mut app);
    drag_onto(&mut app, "Alpha", "Charlie", 0.5);
    let heard = said(&mut app);
    assert!(heard.iter().any(|words| words == "Moved 1 item to Charlie"), "{heard:?}");
}

#[test]
fn a_ctrl_drag_of_a_selected_row_copies_the_whole_selection_and_keeps_it() {
    let mut app = Shelves::showing(Shown::List);
    app.click(ROW, "Alpha");
    app.click_with(ROW, "Charlie", Modifiers::CTRL);
    let from = app.middle_of(ROW, "Alpha");
    let at = down_row(&mut app, ROW, "Echo", 0.25);
    app.pointer(PointerKind::Move, from, Modifiers::CTRL);
    app.pointer(primary(true), from, Modifiers::CTRL);
    app.pointer(PointerKind::Move, (from.0, from.1 + 12.0), Modifiers::CTRL);
    app.pointer(PointerKind::Move, at, Modifiers::CTRL);
    app.pointer(primary(false), at, Modifiers::CTRL);
    app.settle();
    let drops = dropped();
    assert_eq!(keys_of(&drops[0]), [1, 3]);
    assert_eq!(drops[0].operation(), DropOperation::Copy);
    assert!(app.find(ROW, "Alpha").is_selected(), "the press left the selection as it was");
}

/// How many rows `Many` lists.
const MANY: u32 = 10_001;

/// A list of more rows than a drag once took.
struct Many {
    selection: Selection<u32>,
}

impl Many {
    fn rows(&self) -> Keys<u32> {
        (1..=MANY).collect()
    }

    fn row(&self, key: &u32) -> Element<Shelf> {
        text(format!("Row {key}")).into_element()
    }

    fn carry(&self, keys: &Keys<u32>) -> DragData {
        DragData::own(keys.clone())
    }
}

impl Component for Many {
    type Command = Shelf;

    fn view(&self) -> Element<Shelf> {
        list(Many::rows, |many: &Many, key: &u32| many.row(key))
            .selection(&self.selection, Shelf::Select)
            .row_name(|_: &Many, key: &u32| Text::data(&format!("Row {key}")))
            .drag(Many::carry)
            .drop(&[DataKind::own::<Keys<u32>>()], Shelf::Dropped)
            .accessible_name(Text::verbatim("Many"))
            .into_element()
    }

    fn run(&mut self, command: Shelf, _: &mut Cx<Many>) {
        if let Shelf::Select(change) = &command {
            self.selection.apply(change.clone());
        }
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}
