// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows wider than the view (`wide.rs`): the long lines of a log, and a table
//! with more columns than the window has room for, whose names stay.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{PointerKind, ScrollPhase};

use super::{
    ColumnLayout, Need, Paged, Selection, SelectionChange, paged_list, table, table_column,
};
use crate::access::{Action, Role};
use crate::controls::{button, text};
use crate::element::{Element, IntoElement};
use crate::layout::{Align, Edge, ScrollPosition, Vector};
use crate::style::Scheme;
use crate::testing::{Modifiers, TestApp, Variants};
use crate::widget::{Direction, Length};
use crate::{Attributes, Commands, Component, Cx, Keys, Text};

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
    /// How many rows were described.
    static DESCRIBED: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Debug, Default)]
struct Seen {
    chosen: Vec<u32>,
    ended: Vec<u32>,
    at: Option<ScrollPosition>,
}

fn seen() -> Seen {
    SEEN.with_borrow(Seen::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Need(Need),
    Choose(SelectionChange<u32>),
    /// Ends the process.
    End(u32),
    Sort,
    Scrolled(ScrollPosition),
    To(Edge),
    Reveal(u64),
    /// Other lines are asked for, all of them short.
    Short,
    /// No row is left.
    Clear,
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Need(_) => "wide.need",
            Act::Choose(_) => "wide.choose",
            Act::End(_) => "wide.end",
            Act::Sort => "wide.sort",
            Act::Scrolled(_) => "wide.scrolled",
            Act::To(_) => "wide.to",
            Act::Reveal(_) => "wide.reveal",
            Act::Short => "wide.short",
            Act::Clear => "wide.clear",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        match self {
            Act::End(id) => Some(format!("End {id}").into()),
            _ => None,
        }
    }
}

/// A log of `has` lines, each of `letters` letters but those before `short`,
/// and twice as many from `longer` on, which read from the left in every
/// language where it `keeps` its direction.
struct Log {
    lines: Paged<Rc<str>>,
    has: u64,
    letters: usize,
    short: u64,
    longer: u64,
    keeps: bool,
}

impl Log {
    fn of(has: u64, letters: usize) -> Log {
        let mut lines = Paged::new();
        lines.set_positions(0..has);
        Log { lines, has, letters, short: 0, longer: u64::MAX, keeps: false }
    }

    /// The log in a window of 400 by 300.
    fn show(self) -> TestApp {
        SEEN.take();
        let mut app = TestApp::showing(self);
        app.resize(400, 300);
        app
    }

    fn line(&self, at: u64) -> Rc<str> {
        let start = format!("Line {at} ok");
        let letters = match at {
            at if at < self.short => 0,
            at if at < self.longer => self.letters,
            _ => 2 * self.letters,
        };
        let rest = " the disk answered late;".chars().cycle();
        start.chars().chain(rest).take(letters.max(start.len())).collect::<String>().into()
    }
}

impl Component for Log {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let line = |_: &Log, line: &Rc<str>| {
            DESCRIBED.set(DESCRIBED.get() + 1);
            text(line.to_string()).mono().single_line()
        };
        let log = paged_list(&self.lines, line)
            .on_need(Act::Need)
            .wide()
            .into_element()
            .id("log")
            .accessible_name(Text::verbatim("Log"));
        if self.keeps { log.keep_direction() } else { log }
    }

    fn run(&mut self, command: Act, cx: &mut Cx<Log>) {
        match command {
            Act::Need(need) => {
                let range = need.range();
                let lines = (range.start..range.end.min(self.has)).map(|at| self.line(at));
                let lines: Vec<_> = lines.collect();
                self.lines.take(&need, lines);
            }
            Act::To(edge) => cx.scroll_to("log", edge),
            Act::Reveal(at) => cx.reveal("log", at),
            Act::Short => {
                self.letters = 0;
                self.lines.ask_anew();
                self.lines.set_positions(0..self.has);
            }
            _ => {}
        }
    }
}

/// A table of processes: a name, five amounts, and a button that ends one.
struct Processes {
    ids: Keys<u32>,
    chosen: Selection<u32>,
    layout: ColumnLayout,
    /// How wide the column of names is.
    name: f64,
    /// Whether the app hears of each scroll, and shows the table anew then.
    hears: bool,
}

impl Processes {
    fn new() -> Processes {
        Processes {
            ids: (1..=60).collect(),
            chosen: Selection::default(),
            layout: ColumnLayout::new(),
            name: 120.0,
            hears: true,
        }
    }

    /// The table in a window of 400 by 300.
    fn show(self) -> TestApp {
        SEEN.take();
        let mut app = TestApp::showing(self);
        app.resize(400, 300);
        app
    }

    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }
}

impl Component for Processes {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        SEEN.with_borrow_mut(|seen| seen.chosen = self.chosen.keys().to_vec());
        let name = table_column(Text::verbatim("Name"), |_: &Processes, id: &u32| {
            text(format!("Process {id}")).single_line()
        });
        let mut columns = vec![name.width(Length::Fixed(self.name)).id("name")];
        for (at, title) in ["CPU", "Memory", "Disk", "Network", "Threads"].into_iter().enumerate() {
            let amount =
                move |_: &Processes, id: &u32| text(format!("{}.{at}", id * 7 % 90)).single_line();
            let column = table_column(Text::verbatim(title), amount).width(Length::Fixed(90.0));
            columns.push(column.cell_align(Align::End).id(title));
        }
        let end = |_: &Processes, id: &u32| button(Act::End(*id));
        columns.push(table_column(Text::verbatim("Act"), end).least_width(110.0).id("act"));
        let table = table(Processes::ids, columns)
            .columns(&self.layout, |_| Act::Sort)
            .selection(&self.chosen, Act::Choose)
            .row_name(|_: &Processes, id: &u32| format!("Process {id}"))
            .wide();
        let table = if self.hears { table.on_scroll(Act::Scrolled) } else { table };
        table.into_element().id("log").accessible_name(Text::verbatim("Processes"))
    }

    fn run(&mut self, command: Act, cx: &mut Cx<Processes>) {
        match command {
            Act::Choose(change) => self.chosen.apply(change),
            Act::End(id) => SEEN.with_borrow_mut(|seen| seen.ended.push(id)),
            Act::Scrolled(at) => SEEN.with_borrow_mut(|seen| seen.at = Some(at)),
            Act::To(edge) => cx.scroll_to("log", edge),
            Act::Clear => self.ids = Keys::default(),
            _ => {}
        }
    }
}

/// Where `role` named `name` is: its left edge, its top and its width.
fn place(app: &mut TestApp, role: Role, name: &str) -> (i32, i32, i32) {
    let [left, top, width, _] = app.find(role, name).place().expect("it is placed");
    (left, top, width)
}

/// Where the text of the line `at` begins.
fn line(app: &mut TestApp, at: u64) -> (i32, i32) {
    let start = format!("Line {at} ");
    let [left, top, ..] = app.find_containing(Role::ListItem, &start).place().expect("it shows");
    (left, top)
}

/// Turns the wheel, or moves two fingers where `precise`, over the rows.
fn scroll(app: &mut TestApp, (x, y): (f64, f64), precise: bool, held: Modifiers) {
    let scroll = PointerKind::Scroll { x, y, precise, phase: ScrollPhase::Update };
    app.pointer(PointerKind::Move, (200.0, 150.0), held);
    app.pointer(scroll, (200.0, 150.0), held);
    app.settle();
}

fn press(app: &mut TestApp, at: (f64, f64)) {
    app.press_at(at);
    app.release_at(at);
    app.settle();
}

#[test]
fn shift_turns_the_wheel_sideways_and_fingers_move_the_rows_both_ways_at_once() {
    let mut app = Log::of(1_000, 400).show();
    let (left, top) = line(&mut app, 3);
    scroll(&mut app, (0.0, 1.0), false, Modifiers::SHIFT);
    let (across, down) = line(&mut app, 3);
    assert!(across < left, "{across} from {left}");
    assert_eq!(down, top);
    scroll(&mut app, (0.0, -1.0), false, Modifiers::SHIFT);
    assert_eq!(line(&mut app, 3), (left, top));
    scroll(&mut app, (30.0, 20.0), true, Modifiers::NONE);
    assert_eq!(line(&mut app, 3), (left - 30, top - 20));
    scroll(&mut app, (-90.0, 0.0), true, Modifiers::NONE);
    assert_eq!(line(&mut app, 3), (left, top - 20), "no further than the start");
}

#[test]
fn the_rows_move_as_one_as_far_as_the_widest_seen_goes() {
    let mut app = Log { short: 100, ..Log::of(1_000, 400) }.show();
    scroll(&mut app, (500.0, 0.0), true, Modifiers::NONE);
    assert_eq!(line(&mut app, 3).0, 0, "no line that came near is wider than the view");
    app.run(Act::Reveal(500));
    scroll(&mut app, (100_000.0, 0.0), true, Modifiers::NONE);
    let (far, _) = line(&mut app, 500);
    let width = app.find_containing(Role::ListItem, "Line 500 ").place().map(|place| place[2]);
    assert_eq!(width.map(|width| far + width), Some(400), "the widest ends at the view's end");
    app.run(Act::Reveal(0));
    assert_eq!(line(&mut app, 3).0, far, "a short line is as far across as the others");
    app.run(Act::Short);
    assert_eq!(line(&mut app, 3).0, 0, "other lines have a width of their own");
}

#[test]
fn left_and_right_move_the_rows_and_ctrl_takes_them_to_their_ends() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut app = Log::of(100, 400).show();
        app.set_direction(direction);
        let (on, back) = match direction {
            Direction::LeftToRight => ("Right", "Left"),
            Direction::RightToLeft => ("Left", "Right"),
        };
        let start = line(&mut app, 1).0;
        app.press("Tab");
        app.press(on);
        let step = line(&mut app, 1).0;
        assert!((step - start).abs() > 20, "{direction:?}: from {start} to {step}");
        app.press(back);
        assert_eq!(line(&mut app, 1).0, start, "{direction:?}");
        app.press(&format!("Ctrl+{on}"));
        let end = line(&mut app, 1).0;
        assert!((end - start).abs() > 1_000, "{direction:?}: from {start} to {end}");
        app.press(&format!("Ctrl+{back}"));
        assert_eq!(line(&mut app, 1).0, start, "{direction:?}");
        app.press(&format!("Ctrl+{on}"));
        app.press("End");
        assert!(line(&mut app, 99).0 != start, "{direction:?}: End goes down alone");
        app.press("Home");
        assert_eq!(line(&mut app, 0).0, start, "{direction:?}: the first row from its start");
    }
}

#[test]
fn the_app_scrolls_the_rows_to_their_end_and_hears_where_they_are() {
    let mut app = Processes::new().show();
    app.run(Act::To(Edge::End));
    // A name of 120, five of 90 and one of 110 in a view of 390.
    let at = seen().at.expect("the app hears of it");
    assert_eq!(at.offset(), Vector::new(290.0, 0.0));
    assert_eq!(at.content().width, 690.0);
    app.run(Act::To(Edge::Bottom));
    assert_eq!(seen().at.map(|at| at.offset().x), Some(290.0));
    app.run(Act::To(Edge::Start));
    assert_eq!(seen().at.map(|at| at.offset().x), Some(0.0));
}

#[test]
fn the_bar_under_the_rows_is_dragged_and_pressed() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut app = Processes::new().show();
        app.set_direction(direction);
        let read = |x: f64| if direction == Direction::LeftToRight { x } else { 400.0 - x };
        let across = |app: &mut TestApp| {
            app.settle();
            seen().at.map_or(0.0, |at| at.offset().x)
        };
        // The thumb is 224 long on a track of 390.
        app.press_at((read(20.0), 295.0));
        app.drag_to((read(300.0), 295.0));
        app.release_at((read(300.0), 295.0));
        app.advance(Duration::from_secs(1));
        assert_eq!(across(&mut app), 290.0, "{direction:?}: to the end");
        press(&mut app, (read(3.0), 295.0));
        app.advance(Duration::from_secs(1));
        assert_eq!(across(&mut app), 20.0, "{direction:?}: a page back, less the names");
        assert!(seen().chosen.is_empty(), "{direction:?}: no row is under the bar");
    }
}

#[test]
fn a_thumb_that_is_held_stands_still_while_longer_lines_come_near() {
    let mut app = Log { longer: 500, ..Log::of(1_000, 400) }.show();
    app.press_at((20.0, 295.0));
    app.drag_to((120.0, 295.0));
    app.settle();
    let held = line(&mut app, 3).0;
    assert!(held < -500, "the thumb is held: {held}");
    app.run(Act::Reveal(700));
    app.drag_to((121.0, 295.0));
    app.settle();
    let step = held - line(&mut app, 700).0;
    assert!((1..20).contains(&step), "a pixel of the bar is {step} of the lines");
    app.release_at((121.0, 295.0));
    app.run(Act::To(Edge::End));
    let long = line(&mut app, 700).0;
    assert!(long < 3 * held, "then the longer ones are read to their end: {long}");
}

#[test]
fn a_table_that_loses_its_rows_has_nothing_to_scroll_sideways() {
    let mut app = Processes::new().show();
    app.run(Act::To(Edge::End));
    assert_eq!(seen().at.map(|at| at.offset().x), Some(290.0));
    app.run(Act::Clear);
    let headers = place(&mut app, Role::ColumnHeader, "CPU");
    // Where the bar was, a press moves nothing.
    press(&mut app, (3.0, 295.0));
    assert_eq!(place(&mut app, Role::ColumnHeader, "CPU"), headers);
    assert_eq!(headers.0, 120, "the headers stand at their start");
}

#[test]
fn no_row_is_under_the_bar_and_the_last_ends_above_it() {
    let mut app = Processes::new().show();
    app.click(Role::Row, "Process 1");
    app.press("End");
    let [_, top, _, height] = app.find(Role::Row, "Process 60").place().expect("it shows");
    assert_eq!(top + height, 290);
}

#[test]
fn the_cell_that_names_a_row_and_its_header_stay_while_the_others_pass_under_them() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut app = Processes { hears: false, ..Processes::new() }.show();
        app.set_direction(direction);
        let names = place(&mut app, Role::RowHeader, "Process 2");
        let title = place(&mut app, Role::ColumnHeader, "Name");
        let amount = place(&mut app, Role::ColumnHeader, "Memory");
        let on = if direction == Direction::LeftToRight { 1 } else { -1 };
        scroll(&mut app, (f64::from(100 * on), 0.0), true, Modifiers::NONE);
        assert_eq!(place(&mut app, Role::RowHeader, "Process 2"), names, "{direction:?}");
        assert_eq!(place(&mut app, Role::ColumnHeader, "Name"), title, "{direction:?}");
        let moved = place(&mut app, Role::ColumnHeader, "Memory");
        assert_eq!(moved.0, amount.0 - 100 * on, "{direction:?}");
    }
}

#[test]
fn a_press_finds_the_cell_that_stays_and_not_the_button_that_went_under_it() {
    let mut app = Processes { name: 150.0, ..Processes::new() }.show();
    app.run(Act::To(Edge::End));
    let layout = ColumnLayout::new().order(["act", "name", "CPU", "Memory", "Disk", "Network"]);
    drop(app);
    // The buttons come first, so the names stay over them as they pass.
    let mut app = Processes { layout, ..Processes::new() }.show();
    let (left, top, width) = place(&mut app, Role::Cell, "End 2");
    let middle = (f64::from(left + width / 2), f64::from(top + 5));
    press(&mut app, middle);
    assert_eq!(seen().ended, [2]);
    scroll(&mut app, (60.0, 0.0), true, Modifiers::NONE);
    press(&mut app, middle);
    assert_eq!((seen().ended, seen().chosen), (vec![2], vec![2]), "the press is the row's");
}

#[test]
fn names_that_would_take_more_than_half_of_the_view_go_with_the_rest() {
    let mut app = Processes { name: 250.0, ..Processes::new() }.show();
    let (left, ..) = place(&mut app, Role::RowHeader, "Process 2");
    scroll(&mut app, (100.0, 0.0), true, Modifiers::NONE);
    assert_eq!(place(&mut app, Role::RowHeader, "Process 2").0, left - 100);
}

#[test]
fn what_gets_the_focus_out_of_view_is_brought_beside_the_names() {
    let mut app = Processes::new().show();
    let end = place(&mut app, Role::Cell, "End 1").0;
    assert!(end > 400, "it is out of view at {end}");
    app.click(Role::Row, "Process 1");
    app.press("Tab");
    // The cell has 8 beside its button, which ends where the view does.
    let (left, top, _) = place(&mut app, Role::Cell, "End 1");
    assert!((300..320).contains(&left), "from {left}");
    press(&mut app, (380.0, f64::from(top + 10)));
    assert_eq!(seen().ended, [1]);
    app.find(Role::ColumnHeader, "CPU").perform(Action::Focus);
    let (left, _, width) = place(&mut app, Role::ColumnHeader, "CPU");
    assert_eq!((left, width), (120, 90), "beside the names, which stay");
}

#[test]
fn every_column_keeps_its_width_and_shares_what_is_left_in_a_wide_view() {
    let mut app = Processes::new().show();
    assert_eq!(place(&mut app, Role::ColumnHeader, "Act").2, 110);
    app.resize(1_000, 300);
    assert_eq!(place(&mut app, Role::ColumnHeader, "Act").2, 420);
    app.check_accessibility();
}

#[test]
fn a_hundred_thousand_lines_of_two_thousand_letters_scroll_within_a_frame_s_time() {
    let mut app = Log::of(100_000, 2_000).show();
    app.run(Act::Reveal(50_000));
    app.scroll(Role::List, "Log", Vector::new(0.0, 30.0));
    let times = app.frame_times(|app| {
        for step in 0..12 {
            DESCRIBED.set(0);
            let by = Vector::new(if step % 2 == 0 { 300.0 } else { -120.0 }, 60.0);
            app.scroll(Role::List, "Log", by);
            assert!(DESCRIBED.get() < 100, "{} rows in one step", DESCRIBED.get());
        }
    });
    // A debug build is far slower than a release one, which the speed gate
    // holds to 12 ms.
    let slowest = times.build_p99();
    assert!(slowest < Duration::from_millis(250), "a frame took {slowest:?}");
}

#[test]
fn a_long_line_draws_the_letters_in_view_and_no_more() {
    let mut app = Log::of(1_000, 2_000).show();
    scroll(&mut app, (4_000.0, 0.0), true, Modifiers::NONE);
    let layers = app.scroll_layers();
    let long = layers[0].content.bytes();
    drop(app);
    let mut app = Log::of(1_000, 100).show();
    let short = app.scroll_layers()[0].content.bytes();
    assert!(long < 2 * short, "{long} bytes for lines of 2,000 letters, {short} for 100");
}

#[test]
fn long_rows_in_both_ways_of_reading_and_each_scheme() {
    let variants = [
        Variants::one(Scheme::Dark, 100, Direction::LeftToRight),
        Variants::one(Scheme::Light, 100, Direction::RightToLeft),
        Variants::one(Scheme::HighContrast, 200, Direction::LeftToRight),
    ];
    for variant in variants {
        let mut app = Processes::new().show();
        app.click(Role::Row, "Process 3");
        app.run(Act::To(Edge::End));
        app.snapshot_in("wide-table", variant);
        drop(app);
        let mut app = Log { keeps: true, ..Log::of(1_000, 200) }.show();
        app.press("Tab");
        app.press("Down");
        app.press("Right");
        app.snapshot_in("wide-log", variant);
    }
}
