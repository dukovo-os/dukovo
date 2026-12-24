// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid whose names fill a column down and go on in the next one, as the
//! person uses it: how many a column holds, the wheel, the bar, the arrows,
//! the frame, and the same read from right to left.

use std::cell::RefCell;

use dukui_platform::{Button, PointerKind, ScrollPhase};

use crate::access::Role;
use crate::layout::{Edge, ScrollPosition};
use crate::testing::{Direction, Modifiers, TestApp};
use crate::widget::Length;
use crate::{
    Attributes, Commands, Component, Element, GridColumns, GridFlow, IntoElement, Keys, Move,
    Place, Selecting, Selection, SelectionChange, Text, grid_list, text,
};

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::new(Seen::default());
}

#[derive(Clone, Debug, Default)]
struct Seen {
    chosen: Vec<u32>,
    at: Option<ScrollPosition>,
    moved: Option<Move<u32>>,
}

fn seen() -> Seen {
    SEEN.with_borrow(Seen::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Choose(SelectionChange<u32>),
    Scrolled(ScrollPosition),
    Moved(Move<u32>),
    Lower,
    Raise(u32),
    Reveal(u32),
    First(u32),
    ToEnd,
    Rename(u32, String),
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Choose(_) => "name.choose",
            Act::Scrolled(_) => "name.scrolled",
            Act::Moved(_) => "name.moved",
            Act::Lower => "name.lower",
            Act::Raise(_) => "name.raise",
            Act::Reveal(_) => "name.reveal",
            Act::First(_) => "name.first",
            Act::ToEnd => "name.to-end",
            Act::Rename(..) => "name.rename",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// Names, 24 pixels tall in columns at least 150 wide, in a window of 400
/// by 300: two columns of 12 show, or of 12 over a bar's track.
struct Names {
    ids: Keys<u32>,
    chosen: Selection<u32>,
    height: f64,
    /// A name taller than the rest.
    raised: Option<u32>,
    gap: f64,
    inset: f64,
    sections: Option<Vec<(u8, usize)>>,
}

impl Names {
    fn new(count: u32) -> Names {
        Names {
            ids: (1..=count).collect(),
            chosen: Selection::default(),
            height: 24.0,
            raised: None,
            gap: 0.0,
            inset: 0.0,
            sections: None,
        }
    }

    fn show(self) -> TestApp {
        SEEN.with_borrow_mut(|seen| *seen = Seen::default());
        let mut app = TestApp::showing(self);
        app.resize(400, 300);
        app
    }

    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }

    fn sections(&self) -> Vec<(u8, usize)> {
        self.sections.clone().unwrap_or_default()
    }

    // A grid calls its cell with the item by reference, which a number is.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn name(&self, id: &u32) -> Element<Act> {
        let height = if self.raised == Some(*id) { 2.0 * self.height } else { self.height };
        text(format!("Name {id}")).single_line().height(Length::Fixed(height)).into_element()
    }
}

impl Component for Names {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        SEEN.with_borrow_mut(|seen| seen.chosen = self.chosen.keys().to_vec());
        let names = grid_list(Names::ids, Names::name)
            .columns(GridColumns::Fill(150.0))
            .flow(GridFlow::Down)
            .gap(self.gap)
            .inset(self.inset)
            .selection(&self.chosen, Act::Choose)
            .selecting(Selecting::new().by_frame())
            .edit_row(|_: &Names, id: &u32| format!("Name {id}"), Act::Rename)
            .on_scroll(Act::Scrolled);
        let names = if self.sections.is_some() {
            let group = |_: &Names, group: &u8| text(format!("Group {group}"));
            names.sections(Names::sections, group).into_element()
        } else {
            names.reorder(Act::Moved).into_element()
        };
        names.id("names").accessible_name(Text::verbatim("Names"))
    }

    fn run(&mut self, command: Act, cx: &mut crate::Cx<Names>) {
        match command {
            Act::Choose(change) => self.chosen.apply(change),
            Act::Scrolled(at) => SEEN.with_borrow_mut(|seen| seen.at = Some(at)),
            Act::Moved(moved) => SEEN.with_borrow_mut(|seen| seen.moved = Some(moved)),
            Act::Lower => self.height = 16.0,
            Act::Raise(id) => self.raised = Some(id),
            Act::Reveal(id) => cx.reveal("names", id),
            Act::First(id) => cx.scroll_to_row("names", id),
            Act::ToEnd => cx.scroll_to("names", Edge::End),
            Act::Rename(..) => {}
        }
    }
}

/// The left and top edges of the name `id`, while it is described.
fn corner(app: &mut TestApp, id: u32) -> Option<(i32, i32)> {
    let cell = app.find(Role::GridCell, &format!("Name {id}"));
    cell.place().map(|[x, y, ..]| (x, y))
}

/// The middle of the name `id`.
fn middle(app: &mut TestApp, id: u32) -> (f64, f64) {
    let place = app.find(Role::GridCell, &format!("Name {id}")).place();
    let [x, y, width, height] = place.expect("the name shows").map(f64::from);
    (x + width / 2.0, y + height / 2.0)
}

/// Turns the wheel, or moves two fingers where `precise`, over the names.
fn scroll(app: &mut TestApp, x: f64, y: f64, precise: bool) {
    let scroll = PointerKind::Scroll { x, y, precise, phase: ScrollPhase::Update };
    app.pointer(scroll, (100.0, 100.0), Modifiers::NONE);
    app.settle();
}

fn button(app: &mut TestApp, pressed: bool, at: (f64, f64)) {
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    let press = PointerKind::Button { button: Button::Primary, pressed };
    app.pointer(press, at, Modifiers::NONE);
    app.settle();
}

/// Presses at `from`, moves to `to` and lets go.
fn drag(app: &mut TestApp, from: (f64, f64), to: (f64, f64)) {
    button(app, true, from);
    let between = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    app.pointer(PointerKind::Move, between, Modifiers::NONE);
    button(app, false, to);
}

#[test]
fn names_fill_a_column_down_and_go_on_at_the_top_of_the_next() {
    let mut app = Names::new(100).show();
    assert_eq!(corner(&mut app, 1), Some((0, 0)));
    assert_eq!(corner(&mut app, 12), Some((0, 264)), "the last over the bar's track");
    assert_eq!(corner(&mut app, 13), Some((200, 0)), "two columns share the view");
    app.expect_none(Role::GridCell, "Name 100");
}

#[test]
fn a_column_leaves_room_for_the_bar_only_where_there_is_one() {
    // 12 fit in 296 pixels, and 11 over a mouse's bar.
    let shown = |count: u32, precise: bool| {
        let mut app = Names::new(count).show();
        app.resize(400, 296);
        if precise {
            scroll(&mut app, 0.0, 1.0, true);
        }
        corner(&mut app, 12)
    };
    assert_eq!(shown(24, false), Some((0, 264)), "the two columns show whole");
    assert_eq!(shown(25, false), Some((200, 0)));
    assert_eq!(shown(25, true), Some((-1, 264)), "fingers' bar lies over the names");
}

#[test]
fn cx_scroll_to_row_has_the_column_of_the_name_first_in_view() {
    let mut app = Names::new(100).show();
    app.run(Act::First(60));
    assert_eq!(corner(&mut app, 60).map(|(x, _)| x), Some(0));
    app.run(Act::First(3));
    assert_eq!(corner(&mut app, 3), Some((0, 48)));
}

#[test]
fn a_taller_window_holds_more_names_to_a_column_and_keeps_the_first_in_sight() {
    let mut app = Names::new(100).show();
    app.run(Act::Reveal(60));
    let before = corner(&mut app, 60).expect("it shows");
    assert!((0..400).contains(&before.0), "{before:?}");
    app.resize(400, 490);
    assert_eq!(corner(&mut app, 60).map(|(_, y)| y), Some(19 * 24), "20 to a column");
    assert!(corner(&mut app, 60).is_some_and(|(x, _)| (0..400).contains(&x)));
}

#[test]
fn names_that_become_lower_or_taller_are_set_in_columns_anew_at_once() {
    let mut app = Names::new(100).show();
    app.run(Act::Lower);
    assert_eq!(corner(&mut app, 18), Some((0, 272)), "18 of 16 pixels over the track");
    assert_eq!(corner(&mut app, 19), Some((200, 0)));
    app.run(Act::Raise(2));
    assert_eq!(corner(&mut app, 9), Some((0, 256)), "all as tall as the tallest");
    assert_eq!(corner(&mut app, 10), Some((200, 0)));
}

#[test]
fn a_wheel_s_notch_moves_the_names_by_a_column_and_fingers_by_what_they_say() {
    let mut app = Names::new(100).show();
    scroll(&mut app, 0.0, 1.0, false);
    assert_eq!(corner(&mut app, 13), Some((0, 0)));
    assert_eq!(seen().at.map(|at| at.offset().x), Some(200.0), "the app hears how far across");
    scroll(&mut app, 0.0, -1.0, false);
    assert_eq!(corner(&mut app, 1), Some((0, 0)));
    scroll(&mut app, 30.0, 0.0, true);
    assert_eq!(corner(&mut app, 1), Some((-30, 0)));
    scroll(&mut app, 0.0, 20.0, false);
    // Nine columns, of which two show: the last holds four.
    assert_eq!(corner(&mut app, 97), Some((200, 0)), "no further than the last column");
}

#[test]
fn the_arrows_follow_the_names_down_the_columns_and_go_beside() {
    let mut app = Names::new(30).show();
    app.click(Role::GridCell, "Name 11");
    app.press("Down");
    app.press("Down");
    assert_eq!(seen().chosen, [13], "from the foot of a column to the top of the next");
    app.press("Up");
    assert_eq!(seen().chosen, [12]);
    app.press("Right");
    assert_eq!(seen().chosen, [24]);
    app.press("Right");
    assert_eq!(seen().chosen, [30], "the last column is shorter");
    app.press("Down");
    app.press("Right");
    assert_eq!(seen().chosen, [30], "there is no name after the last");
    app.press("Left");
    app.press("Shift+Up");
    assert_eq!(seen().chosen, [17, 18]);
    app.press("Home");
    app.press("Left");
    app.press("Up");
    assert_eq!(seen().chosen, [1]);
}

#[test]
fn the_keyboard_s_name_is_scrolled_to() {
    let mut app = Names::new(100).show();
    app.click(Role::GridCell, "Name 1");
    app.press("End");
    assert_eq!(seen().chosen, [100]);
    assert_eq!(corner(&mut app, 100), Some((200, 72)));
    app.press("PageUp");
    assert_eq!(seen().chosen, [76], "two columns back");
    app.press("Home");
    assert_eq!((seen().chosen, corner(&mut app, 1)), (vec![1], Some((0, 0))));
    app.run(Act::ToEnd);
    assert_eq!(corner(&mut app, 100), Some((200, 72)));
}

#[test]
fn an_arrow_starts_from_what_is_chosen_or_at_the_first_name() {
    let mut app = Names::new(30).show();
    app.press("Tab");
    app.press("Right");
    assert_eq!(seen().chosen, [1]);
    drop(app);
    let mut chosen = Selection::default();
    chosen.select(14);
    let mut app = Names { chosen, ..Names::new(30) }.show();
    app.press("Tab");
    app.press("Up");
    assert_eq!(seen().chosen, [13]);
}

#[test]
fn from_right_to_left_the_columns_run_the_other_way() {
    let mut app = Names::new(100).show();
    app.set_direction(Direction::RightToLeft);
    assert_eq!(corner(&mut app, 1), Some((200, 0)));
    assert_eq!(corner(&mut app, 13), Some((0, 0)));
    app.click(Role::GridCell, "Name 14");
    assert_eq!(seen().chosen, [14]);
    app.press("Right");
    assert_eq!(seen().chosen, [2], "the column at the right comes before");
    app.press("Left");
    app.press("Left");
    assert_eq!((seen().chosen, corner(&mut app, 26)), (vec![26], Some((0, 24))));
    app.press("Home");
    scroll(&mut app, 0.0, 1.0, false);
    assert_eq!(corner(&mut app, 13), Some((200, 0)), "a wheel moves on whatever the side");
    scroll(&mut app, 30.0, 0.0, true);
    assert_eq!(corner(&mut app, 13), Some((170, 0)), "fingers move them where they go");
}

#[test]
fn a_frame_chooses_the_names_it_touches_in_each_column() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut app = Names { gap: 8.0, ..Names::new(12) }.show();
        app.set_direction(direction);
        // Nine to a column, 196 wide: three in the second.
        let (from, to) = (middle(&mut app, 12), middle(&mut app, 2));
        let under = (from.0, from.1 + 40.0);
        drag(&mut app, under, (to.0, to.1 + 20.0));
        assert_eq!(seen().chosen, [3, 4, 12], "{direction:?}");
        drag(&mut app, (from.0, from.1 + 200.0), (from.0, from.1 + 180.0));
        assert!(seen().chosen.is_empty(), "{direction:?}: nothing is there");
    }
}

#[test]
fn the_thumb_and_the_track_of_the_bar_under_the_names_scroll_them() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut app = Names::new(100).show();
        app.set_direction(direction);
        let read = |x: f64| if direction == Direction::LeftToRight { x } else { 400.0 - x };
        // Nine columns of 200, two in sight: a thumb 89 long.
        drag(&mut app, (read(20.0), 295.0), (read(20.0 + 311.2), 295.0));
        let left =
            |start: i32| if direction == Direction::LeftToRight { start } else { 200 - start };
        assert_eq!(corner(&mut app, 97), Some((left(200), 0)), "{direction:?}");
        button(&mut app, true, (read(5.0), 295.0));
        button(&mut app, false, (read(5.0), 295.0));
        assert_eq!(corner(&mut app, 61), Some((left(0), 0)), "{direction:?}: a page back");
    }
}

#[test]
fn a_name_is_put_over_or_under_another_and_moved_by_alt_and_an_arrow() {
    let mut app = Names { gap: 8.0, ..Names::new(30) }.show();
    let (from, to) = (middle(&mut app, 2), middle(&mut app, 12));
    drag(&mut app, from, (to.0, to.1 - 8.0));
    assert_eq!(seen().moved, Some(Move { keys: [2].into(), to: Place::Before(12) }));
    app.advance(std::time::Duration::from_secs(1));
    app.click(Role::GridCell, "Name 12");
    let mut moved = |keys: &str| {
        app.press(keys);
        seen().moved.map(|moved| moved.to)
    };
    assert_eq!(moved("Alt+Up"), Some(Place::Before(11)));
    assert_eq!(moved("Alt+Down"), Some(Place::Before(14)));
    assert_eq!(moved("Alt+Left"), Some(Place::Before(3)), "nine to a column");
    assert_eq!(moved("Alt+Right"), Some(Place::Before(22)));
}

#[test]
fn renaming_moves_no_column() {
    let mut app = Names::new(100).show();
    app.click(Role::GridCell, "Name 5");
    app.press("F2");
    assert_eq!(corner(&mut app, 12), Some((0, 264)));
    assert_eq!(corner(&mut app, 13), Some((200, 0)));
}

#[test]
fn the_reader_hears_each_name_s_place_among_all_of_them() {
    let mut app = Names::new(100).show();
    assert_eq!(app.find(Role::GridCell, "Name 13").position(), Some((13, 100)));
}

#[test]
fn in_sections_the_columns_are_as_tall_as_a_section_needs_and_the_arrows_follow_them() {
    let mut app = Names { sections: Some(vec![(0, 5), (1, 25)]), ..Names::new(30) }.show();
    let first = corner(&mut app, 1).expect("it shows");
    assert_eq!(corner(&mut app, 3), Some((0, first.1 + 48)), "three rows of two");
    assert_eq!(corner(&mut app, 4), Some((195, first.1)));
    app.click(Role::GridCell, "Name 3");
    app.press("Down");
    assert_eq!(seen().chosen, [4]);
    app.press("Down");
    app.press("Down");
    assert_eq!(seen().chosen, [6], "on to the next section's first");
    app.press("Up");
    assert_eq!(seen().chosen, [5], "and back to the last of the one above");
    app.press("End");
    assert_eq!(seen().chosen, [30]);
    app.press("Left");
    assert_eq!(seen().chosen, [17]);
}
