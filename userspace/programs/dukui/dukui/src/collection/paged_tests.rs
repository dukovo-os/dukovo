// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows read from elsewhere by position (`paged.rs`, `by_position.rs`): the
//! lines of a log, which answers at once, late, out of order or never.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::time::Duration;

use dukui_platform::{Button, PointerKind};

use super::{Need, Paged, Ranges, paged_list, paged_table, table_column};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::layout::{Edge, Vector};
use crate::style::Scheme;
use crate::testing::{Modifiers, TestApp, Variants};
use crate::widget::Direction;
use crate::{Attributes, Commands, Component, Cx, Text, text};

/// More rows than there are numbers a 32-bit float can tell apart.
const MANY: u64 = 40_000_000;

#[derive(Clone, Debug, PartialEq)]
enum Reads {
    Need(Need),
    /// The answer to the need asked at this place among them.
    Answer(usize),
    /// That it could not be read.
    Refuse(usize),
    Choose(Ranges),
    Open(u64),
    /// The rows are at these positions now.
    Rows(Range<u64>),
    /// Another question is asked.
    Anew,
    GoTo(u64),
}

impl Commands for Reads {
    fn id(&self) -> &'static str {
        match self {
            Reads::Need(_) => "log.need",
            Reads::Answer(_) => "log.answer",
            Reads::Refuse(_) => "log.refuse",
            Reads::Choose(_) => "log.choose",
            Reads::Open(_) => "log.open",
            Reads::Rows(_) => "log.rows",
            Reads::Anew => "log.anew",
            Reads::GoTo(_) => "log.go-to",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

thread_local! {
    /// How many rows were described.
    static DESCRIBED: Cell<usize> = const { Cell::new(0) };
    /// The needs the list sent, in order.
    static NEEDS: RefCell<Vec<Need>> = const { RefCell::new(Vec::new()) };
    static CHOSEN: RefCell<Ranges> = RefCell::new(Ranges::new());
    static OPENED: Cell<Option<u64>> = const { Cell::new(None) };
    /// How many rows the log kept at its last answer.
    static KEPT: Cell<usize> = const { Cell::new(0) };
}

struct Log {
    lines: Paged<String>,
    /// How many lines the place they are read from has.
    has: u64,
    chosen: Ranges,
    /// Whether a need is answered as it comes.
    prompt: bool,
    newest_first: bool,
    table: bool,
}

impl Log {
    /// A log of `rows` lines, whose needs are answered at once.
    fn of(rows: u64) -> Log {
        let mut lines = Paged::new();
        lines.set_positions(0..rows);
        Log {
            lines,
            has: rows,
            chosen: Ranges::new(),
            prompt: true,
            newest_first: false,
            table: false,
        }
    }

    fn slow(self) -> Log {
        Log { prompt: false, ..self }
    }

    fn app(self) -> TestApp {
        NEEDS.take();
        CHOSEN.take();
        OPENED.take();
        let role = if self.table { Role::Table } else { Role::List };
        let mut app = TestApp::showing(self);
        app.resize(300, 200);
        app.expect(role, "Log");
        app
    }

    fn answer(&mut self, need: &Need) {
        let range = need.range();
        let lines = (range.start..range.end.min(self.has)).map(|at| format!("Line {at}"));
        self.lines.take(need, lines);
        KEPT.set(self.lines.kept());
    }
}

fn described(line: &str) -> Element<Reads> {
    DESCRIBED.set(DESCRIBED.get() + 1);
    text(line.to_owned()).into_element()
}

impl Component for Log {
    type Command = Reads;

    fn view(&self) -> Element<Reads> {
        let named = Text::verbatim("Log");
        if self.table {
            let columns = [
                table_column(Text::verbatim("Line"), |_: &Log, line: &String| described(line)),
                table_column(Text::verbatim("Length"), |_: &Log, line: &String| {
                    text(line.len().to_string())
                }),
            ];
            return paged_table(&self.lines, columns)
                .on_need(Reads::Need)
                .selection(&self.chosen, Reads::Choose)
                .accessible_name(named);
        }
        let list = paged_list(&self.lines, |_: &Log, line: &String| described(line))
            .on_need(Reads::Need)
            .selection(&self.chosen, Reads::Choose)
            .on_activate(Reads::Open);
        let list = if self.newest_first { list.last_first().anchor(Edge::Top) } else { list };
        list.accessible_name(named).id("log")
    }

    fn run(&mut self, command: Reads, cx: &mut Cx<Log>) {
        match command {
            Reads::Need(need) => {
                if self.prompt {
                    self.answer(&need);
                }
                NEEDS.with_borrow_mut(|needs| needs.push(need));
            }
            Reads::Answer(at) => self.answer(&NEEDS.with_borrow(|needs| needs[at].clone())),
            Reads::Refuse(at) => self.lines.fail(&NEEDS.with_borrow(|needs| needs[at].clone())),
            Reads::Choose(chosen) => {
                self.chosen = chosen.clone();
                CHOSEN.set(chosen);
            }
            Reads::Open(at) => OPENED.set(Some(at)),
            Reads::Rows(rows) => {
                self.has = rows.end;
                self.lines.set_positions(rows);
            }
            Reads::Anew => self.lines.ask_anew(),
            Reads::GoTo(at) => cx.reveal("log", at),
        }
    }
}

fn needs() -> Vec<Range<u64>> {
    NEEDS.with_borrow(|needs| needs.iter().map(Need::range).collect())
}

/// How many rows say that they are on their way.
fn chosen() -> Vec<Range<u64>> {
    CHOSEN.with_borrow(|chosen| chosen.ranges().to_vec())
}

fn one(range: Range<u64>) -> Vec<Range<u64>> {
    std::iter::once(range).collect()
}

fn coming(app: &mut TestApp) -> usize {
    named(app, "Loading")
}

fn named(app: &mut TestApp, name: &str) -> usize {
    let tree = app.tree();
    let nodes = tree.order().into_iter().filter_map(|id| tree.node(id));
    nodes.filter(|node| node.name == name).count()
}

fn place(app: &mut TestApp, line: u64) -> [i32; 4] {
    app.find(Role::ListItem, &format!("Line {line}")).place().expect("a place")
}

#[test]
fn what_is_in_view_is_asked_for_and_shows_once_it_is_read() {
    let mut app = Log::of(1_000).slow().app();
    assert_eq!(needs(), one(0..64), "a page holds what is in view and what is past it");
    app.expect_none(Role::ListItem, "Line 0");
    assert!(coming(&mut app) > 5);
    app.run(Reads::Answer(0));
    app.expect(Role::ListItem, "Line 0");
    app.expect(Role::ListItem, "Line 5");
    assert_eq!(coming(&mut app), 0);
}

#[test]
fn what_is_in_view_is_asked_for_before_what_is_past_it() {
    let mut app = Log::of(1_000).slow().app();
    app.run(Reads::GoTo(660));
    app.settle();
    let after: Vec<Range<u64>> = needs().split_off(1);
    assert_eq!(after.first(), Some(&(640..704)), "{after:?}");
    assert!(after.contains(&(576..640)), "{after:?}");
}

#[test]
fn answers_come_late_and_out_of_order_and_each_is_put_in_its_place() {
    let mut app = Log::of(MANY).slow().app();
    app.run(Reads::GoTo(MANY / 2));
    app.settle();
    let last = needs().len() - 1;
    for at in (0..=last).rev() {
        app.run(Reads::Answer(at));
    }
    app.expect(Role::ListItem, &format!("Line {}", MANY / 2));
    assert_eq!(coming(&mut app), 0);
}

#[test]
fn an_answer_to_the_question_before_is_dropped() {
    let mut app = Log::of(1_000).slow().app();
    app.run(Reads::Anew);
    app.run(Reads::Rows(0..1_000));
    app.run(Reads::Answer(0));
    app.expect_none(Role::ListItem, "Line 0");
    let last = needs().len() - 1;
    assert!(last > 0, "the new question has needs of its own");
    app.run(Reads::Answer(last));
    app.expect(Role::ListItem, "Line 0");
}

#[test]
fn a_page_that_cannot_be_read_is_asked_for_once_more_and_then_says_so() {
    let mut app = Log::of(1_000).slow().app();
    app.run(Reads::Refuse(0));
    assert_eq!(needs(), [0..64, 0..64]);
    app.expect_none(Role::ListItem, "Could not be read");
    app.run(Reads::Refuse(1));
    assert_eq!(needs().len(), 2, "the person is asked now");
    assert!(named(&mut app, "Could not be read") > 5);
    app.press("Tab Tab Enter");
    assert_eq!(needs(), [0..64, 0..64, 0..64]);
    app.run(Reads::Answer(2));
    app.expect(Role::ListItem, "Line 0");
}

#[test]
fn a_need_without_an_answer_is_sent_again_after_a_while() {
    let mut app = Log::of(1_000).slow().app();
    app.advance(Duration::from_secs(9));
    assert_eq!(needs().len(), 1);
    app.advance(Duration::from_secs(2));
    assert_eq!(needs(), [0..64, 0..64]);
    // One that never answers is asked less and less.
    for _ in 0..600 {
        app.advance(Duration::from_secs(1));
    }
    assert!((4..=7).contains(&needs().len()), "{} in ten minutes", needs().len());
    app.run(Reads::GoTo(900));
    app.settle();
    assert!(needs().last().is_some_and(|need| need.start >= 832), "{:?}", needs());
}

#[test]
fn an_answer_with_too_few_rows_is_one_that_could_not_be_read() {
    let mut lines: Paged<u64> = Paged::new();
    lines.set_positions(0..1_000);
    let need = lines.held().need(1, 64..192, 64..70);
    assert!(lines.take(&need, 64..100));
    assert_eq!((lines.held().tries(64), lines.held().tries(128)), (1, 1));
    assert_eq!(lines.get(99), Some(&99));
    // Too many are no more than were asked for.
    assert!(lines.take(&need, 64..5_000));
    assert_eq!((lines.held().tries(64), lines.held().tries(128)), (0, 0));
    assert_eq!(lines.kept(), 128);
}

#[test]
fn rows_that_fell_away_leave_nothing_behind() {
    let mut lines: Paged<u64> = Paged::new();
    lines.set_positions(0..1_000);
    let need = lines.held().need(1, 0..128, 0..10);
    lines.fail(&need);
    lines.set_positions(100..1_000);
    assert_eq!((lines.held().tries(0), lines.held().tries(64)), (0, 1));
    // An answer for rows of which the first are gone gives those that stay.
    lines.take(&need, 0..128);
    assert_eq!((lines.kept(), lines.get(99), lines.get(100)), (28, None, Some(&100)));
    let (start, end) = (500, 400);
    lines.set_positions(start..end);
    assert!(lines.positions().is_empty() && lines.kept() == 0);
}

#[test]
fn positions_go_to_the_last_that_a_number_has() {
    let mut log = Log::of(0);
    log.has = u64::MAX;
    log.lines.set_positions_so_far(u64::MAX - 1_000..u64::MAX - 1);
    log.lines.push("Line of the end".into());
    log.lines.push("Line of none".into());
    assert_eq!(log.lines.positions().end, u64::MAX);
    let mut app = log.app();
    app.run(Reads::GoTo(u64::MAX));
    app.run(Reads::GoTo(u64::MAX - 1));
    app.settle();
    assert!(needs().iter().all(|need| need.end >= u64::MAX - 1_000), "{:?}", needs());
    app.press("End");
    app.settle();
}

#[test]
fn one_who_reads_rows_that_fall_away_is_at_the_first_there_are() {
    let mut app = Log::of(10_000).app();
    app.run(Reads::GoTo(100));
    app.settle();
    app.run(Reads::Rows(5_000..10_000));
    app.settle();
    app.expect(Role::ListItem, "Line 5000");
}

#[test]
fn what_the_dragged_thumb_flies_over_is_not_asked_for() {
    let mut app = Log::of(MANY).slow().app();
    let before = needs().len();
    let list = app.find(Role::List, "Log").place().expect("a place");
    let x = f64::from(list[0] + list[2]) - 5.0;
    let press = |pressed| PointerKind::Button { button: Button::Primary, pressed };
    app.pointer(press(true), (x, 5.0), Modifiers::NONE);
    for y in 6..100 {
        app.pointer(PointerKind::Move, (x, f64::from(y)), Modifiers::NONE);
        app.advance(Duration::from_millis(16));
    }
    assert_eq!(needs().len(), before);
    app.advance(Duration::from_millis(200));
    let asked = needs().split_off(before);
    assert!((1..=3).contains(&asked.len()), "{asked:?}");
    assert!(asked[0].start > MANY / 4 && asked[0].end < 3 * MANY / 4, "{asked:?}");
    app.pointer(press(false), (x, 99.0), Modifiers::NONE);
}

#[test]
fn a_row_keeps_its_place_and_stays_chosen_as_old_rows_fall_away() {
    let mut app = Log::of(1_000).app();
    app.run(Reads::GoTo(500));
    app.settle();
    app.click(Role::ListItem, "Line 498");
    let at = place(&mut app, 498);
    app.run(Reads::Rows(400..1_000));
    app.settle();
    assert_eq!(place(&mut app, 498), at);
    assert!(app.find(Role::ListItem, "Line 498").is_selected());
    app.press("Down Enter");
    assert_eq!(OPENED.get(), Some(499));
    app.run(Reads::Rows(700..1_000));
    assert!(CHOSEN.with_borrow(Ranges::is_empty), "the row is gone");
}

#[test]
fn all_of_the_rows_are_chosen_as_one_range() {
    let mut app = Log::of(MANY).app();
    app.click(Role::ListItem, "Line 2");
    app.press("Ctrl+A");
    assert_eq!(chosen(), one(0..MANY));
    app.press("End");
    app.settle();
    assert_eq!(chosen(), one(MANY - 1..MANY));
    app.press("Shift+Up Shift+Up");
    assert_eq!(chosen(), one(MANY - 3..MANY));
}

#[test]
fn the_newest_row_shows_first_and_stays_there_as_rows_come() {
    let mut app = Log { newest_first: true, ..Log::of(1_000) }.app();
    let first = place(&mut app, 999);
    assert!(place(&mut app, 998)[1] > first[1]);
    app.run(Reads::Rows(0..1_002));
    app.settle();
    assert_eq!(place(&mut app, 1_001), first);
}

#[test]
fn more_rows_are_asked_for_while_the_end_is_not_known() {
    let mut log = Log::of(100);
    log.lines = Paged::new();
    let mut app = log.app();
    app.click(Role::ListItem, "Line 0");
    for _ in 0..4 {
        app.press("End");
        app.settle();
    }
    app.expect(Role::ListItem, "Line 99");
    assert_eq!(coming(&mut app), 0);
    app.expect_none(Role::ListItem, "Line 100");
}

#[test]
fn rows_far_down_stand_a_row_apart_to_the_pixel() {
    let mut app = Log::of(MANY).app();
    let near = place(&mut app, 3)[1] - place(&mut app, 2)[1];
    app.run(Reads::GoTo(MANY - 10));
    app.settle();
    for line in MANY - 9..MANY - 5 {
        let apart = place(&mut app, line)[1] - place(&mut app, line - 1)[1];
        assert_eq!(apart, near, "at {line}");
    }
}

#[test]
fn a_scroll_through_forty_million_rows_costs_the_rows_in_view_and_keeps_few() {
    let mut app = Log::of(MANY).app();
    app.run(Reads::GoTo(MANY / 3));
    app.settle();
    for _ in 0..100 {
        DESCRIBED.set(0);
        app.scroll(Role::List, "Log", Vector::new(0.0, 190.0));
        assert!(DESCRIBED.get() < 120, "{} rows in one step", DESCRIBED.get());
    }
    for part in 1..100 {
        app.run(Reads::GoTo(MANY / 100 * part));
    }
    assert!(KEPT.get() <= 4_096, "{} rows", KEPT.get());
}

#[test]
fn rows_that_come_that_are_here_and_that_cannot_be_read_in_a_table() {
    let mut app = Log { table: true, ..Log::of(200).slow() }.app();
    app.resize(300, 220);
    app.run(Reads::Answer(0));
    app.scroll(Role::Table, "Log", Vector::new(0.0, 1_120.0));
    app.settle();
    let light = Variants::one(Scheme::Light, 100, Direction::RightToLeft);
    let contrast = Variants::one(Scheme::HighContrast, 200, Direction::LeftToRight);
    app.snapshot("paged-coming");
    app.snapshot_in("paged-coming", light);
    for _ in 0..2 {
        let last = needs().len() - 1;
        app.run(Reads::Refuse(last));
    }
    app.snapshot("paged-unread");
    app.snapshot_in("paged-unread", light);
    // At twice the size few rows are in view: the first is one unread.
    app.run(Reads::GoTo(64));
    app.scroll(Role::Table, "Log", Vector::new(0.0, 100.0));
    app.settle();
    app.snapshot_in("paged-unread", contrast);
}

#[test]
fn a_recording_holds_what_was_chosen() {
    let chosen = Ranges::all(3..9).toggled(5).from(Some(5));
    let written = serde_json::to_string(&chosen).unwrap();
    assert_eq!(serde_json::from_str::<Ranges>(&written).unwrap(), chosen);
    assert_eq!(chosen.ranges(), [3..5, 6..9]);
}

#[test]
fn a_line_that_was_never_read_is_found_by_reading_on_to_it() {
    let mut app = Log::of(1_000).app();
    app.expect_none(Role::ListItem, "Line 700");
    app.expect(Role::ListItem, "Line 700");
}
