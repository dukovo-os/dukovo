// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.scroll_to` on a scroll and on a list in an app's window: it moves
//! them to an edge after the views the command rebuilds, as
//! `cx.scroll_into_sight` moves the scroll around what it names to where an
//! offset has that, the wheel moves a scroll by lines, and the pointer drags
//! its bars.

use dukui_platform::PointerKind;

use crate::access::{Action, Role};
use crate::collection::list;
use crate::element::{Element, IntoElement};
use crate::layout::{Arrangement, Edge, Inset, Length, Vector, arrange, scroll};
use crate::testing::{Direction, Modifiers, TestApp};
use crate::{
    Attributes, Commands, Component, Cx, Keys, SetsValue, Text, button, col, dialog, row, text,
    text_field,
};

/// How many lines the pane holds.
const LINES: usize = 100;

#[derive(Clone, Debug, PartialEq)]
enum Pane {
    ScrollTo(Edge),
    ScrollToMissing,
    Sight(usize),
    Open,
    Write(String),
}

impl SetsValue<String> for Pane {
    fn with_value(self, text: String) -> Pane {
        Pane::Write(text)
    }
}

impl Commands for Pane {
    fn id(&self) -> &'static str {
        match self {
            Pane::ScrollTo(_) => "pane.scroll-to",
            Pane::ScrollToMissing => "pane.scroll-to-missing",
            Pane::Sight(_) => "pane.sight",
            Pane::Open => "pane.open",
            Pane::Write(_) => "pane.write",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// Lines of text in a scroll named `pane`, shown once opened.
struct Lines {
    opened: bool,
}

impl Component for Lines {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        if !self.opened {
            return text(Text::verbatim("Closed")).into_element();
        }
        let lines = (0..LINES).map(|line| text(format!("Line {line}")).into_element().id(line));
        scroll(arrange(Arrangement::Col, lines)).id("pane")
    }

    fn run(&mut self, command: Pane, cx: &mut Cx<Lines>) {
        match command {
            Pane::ScrollTo(edge) => cx.scroll_to("pane", edge),
            Pane::ScrollToMissing => cx.scroll_to("nothing", Edge::Top),
            Pane::Sight(line) => cx.scroll_into_sight(line),
            Pane::Open => {
                self.opened = true;
                cx.scroll_to("pane", Edge::Bottom);
            }
            Pane::Write(_) => {}
        }
    }
}

/// Numbered rows in a list named `rows`.
struct Rows {
    ids: Keys<u32>,
}

impl Rows {
    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }
}

impl Component for Rows {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        list(Rows::ids, |_: &Rows, id: &u32| text(format!("Row {id}")).into_element())
            .accessible_name(Text::verbatim("Rows"))
            .id("rows")
    }

    fn run(&mut self, command: Pane, cx: &mut Cx<Rows>) {
        if let Pane::ScrollTo(edge) = command {
            cx.scroll_to("rows", edge);
        }
    }
}

fn pane(opened: bool) -> TestApp {
    let mut app = TestApp::showing(Lines { opened });
    app.resize(300, 200);
    app
}

/// Where the line `number` is in the window, from the window's top.
fn line_top(app: &mut TestApp, number: usize) -> i32 {
    app.find(Role::Label, &format!("Line {number}")).place().expect("the line has a place")[1]
}

/// A page with room round it, of so many lines.
struct Roomy(usize);

impl Component for Roomy {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        let line = |at| text(Text::data(&format!("Line {at}"))).width(Length::Fill);
        let room = Inset::vertical(10.0).horizontal(20.0).bottom(30.0);
        scroll(crate::col((1..=self.0).map(line)).spacing(0.0)).around(room).id("roomy")
    }

    fn run(&mut self, command: Pane, cx: &mut Cx<Roomy>) {
        if let Pane::ScrollTo(edge) = command {
            cx.scroll_to("roomy", edge);
        }
    }
}

#[test]
fn a_bar_stands_in_the_room_round_the_content_and_moves_none_of_it() {
    let first = |app: &mut TestApp| {
        app.resize(300, 100);
        app.find(Role::Label, "Line 1").place().expect("a place")
    };
    let short = first(&mut TestApp::showing(Roomy(1)));
    assert_eq!([short[0], short[1], short[2]], [20, 10, 260]);
    let mut long = TestApp::showing(Roomy(20));
    assert_eq!(first(&mut long), short, "a bar shows, and nothing has moved");
    // The room below comes after the last line.
    long.run(Pane::ScrollTo(Edge::Bottom));
    let [_, top, _, high] = long.find(Role::Label, "Line 20").place().expect("a place");
    assert_eq!(top + high, 100 - 30);
    long.set_direction(Direction::RightToLeft);
    let [left, _, width, _] = long.find(Role::Label, "Line 20").place().expect("a place");
    assert_eq!((left, width), (20, 260));
}

#[test]
fn cx_scroll_to_moves_a_scroll_to_the_end_it_names() {
    let mut app = pane(true);
    let first = line_top(&mut app, 0);
    assert!(line_top(&mut app, LINES - 1) > 200, "the last line is below the view");
    app.run(Pane::ScrollTo(Edge::Bottom));
    let last = line_top(&mut app, LINES - 1);
    assert!((100..200).contains(&last), "the last line shows at the view's bottom: {last}");
    assert!(line_top(&mut app, 0) < 0, "the first line is above the view");
    app.run(Pane::ScrollTo(Edge::Top));
    assert_eq!(line_top(&mut app, 0), first);
}

#[test]
fn cx_scroll_into_sight_moves_a_scroll_no_farther_than_what_it_names_needs() {
    let mut app = pane(true);
    let first = line_top(&mut app, 0);
    app.run(Pane::Sight(50));
    let shown = line_top(&mut app, 50);
    assert!((100..200).contains(&shown), "it shows at the view's bottom: {shown}");
    app.run(Pane::Sight(48));
    assert_eq!(line_top(&mut app, 50), shown, "what shows already moves nothing");
    app.run(Pane::Sight(LINES));
    assert_eq!(line_top(&mut app, 50), shown, "nothing is called that");
    app.run(Pane::Sight(0));
    assert_eq!(line_top(&mut app, 0), first);
}

#[test]
fn cx_scroll_to_may_name_a_scroll_the_same_command_s_new_view_makes() {
    let mut app = pane(false);
    app.expect(Role::Label, "Closed");
    app.run(Pane::Open);
    let last = line_top(&mut app, LINES - 1);
    assert!((100..200).contains(&last), "the new scroll starts at its end: {last}");
}

#[test]
fn a_name_that_is_no_scroll_moves_nothing_and_breaks_nothing() {
    let mut app = pane(true);
    let before = line_top(&mut app, 3);
    app.run(Pane::ScrollToMissing);
    assert_eq!(line_top(&mut app, 3), before);
}

#[test]
fn an_edge_along_an_axis_the_scroll_lacks_moves_nothing() {
    let mut app = pane(true);
    let before = line_top(&mut app, 3);
    app.run(Pane::ScrollTo(Edge::End));
    assert_eq!(line_top(&mut app, 3), before);
}

#[test]
fn cx_scroll_to_moves_a_list_to_its_end_and_back() {
    let mut app = TestApp::showing(Rows { ids: (1..=1_000).collect() });
    app.resize(300, 200);
    app.expect(Role::ListItem, "Row 1");
    app.run(Pane::ScrollTo(Edge::Bottom));
    app.expect(Role::ListItem, "Row 1000");
    app.expect_none(Role::ListItem, "Row 1");
    app.run(Pane::ScrollTo(Edge::Top));
    app.expect(Role::ListItem, "Row 1");
    app.expect_none(Role::ListItem, "Row 1000");
}

/// Which of the boards [`Board`] shows.
#[derive(Clone, Copy, PartialEq)]
enum Boards {
    /// One scroll that goes both ways.
    Both,
    /// A scroll across, inside a scroll down.
    Nested,
}

/// Thirty rows of thirty cells, or of one row that lies far down.
struct Board(Boards);

impl Component for Board {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        let cell = |number: usize| text(format!("Cell {number}")).id(number).key(number);
        let row = |row: usize| crate::row((row * 30..row * 30 + 30).map(cell)).key(row);
        match self.0 {
            Boards::Both => scroll(crate::col((0..30).map(row))).both().into_element(),
            Boards::Nested => {
                let above = (0..30).map(|line| text(format!("Line {line}")).key(line));
                scroll(crate::col![crate::col(above), scroll(row(0)).horizontal()]).into_element()
            }
        }
    }

    fn run(&mut self, command: Pane, cx: &mut Cx<Board>) {
        if let Pane::Sight(cell) = command {
            cx.scroll_into_sight(cell);
        }
    }
}

/// Whether the cell `number` lies wholly in a window of 300 by 200.
fn in_sight(app: &mut TestApp, number: usize) -> bool {
    let cell = app.find(Role::Label, &format!("Cell {number}")).place();
    cell.is_some_and(|[x, y, width, height]| {
        x >= 0 && y >= 0 && x + width <= 300 && y + height <= 200
    })
}

#[test]
fn cx_scroll_into_sight_moves_both_ways_and_through_the_scrolls_around_it() {
    // The last cell of the last row, and one far along the row under the
    // lines.
    for (boards, cell) in [(Boards::Both, 899), (Boards::Nested, 29)] {
        let mut app = TestApp::showing(Board(boards));
        app.resize(300, 200);
        app.run(Pane::Sight(cell));
        assert!(in_sight(&mut app, cell), "cell {cell}");
        app.run(Pane::Sight(0));
        assert!(in_sight(&mut app, 0), "back from cell {cell}");
    }
}

/// A mark that an offset has far down and along an area that scrolls: of its
/// own, or of what it is in.
struct Marked {
    around: bool,
    at: Vector,
}

impl Component for Marked {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        let mark = text(Text::verbatim("Mark")).id(0_usize);
        let mark =
            if self.around { crate::col![mark].offset(self.at) } else { mark.offset(self.at) };
        let area = crate::col![mark].width(Length::Fixed(900.0)).height(Length::Fixed(900.0));
        scroll(area).both().into_element()
    }

    fn run(&mut self, command: Pane, cx: &mut Cx<Marked>) {
        if let Pane::Sight(line) = command {
            self.at = Vector::new(line as f64, line as f64);
            cx.scroll_into_sight(0_usize);
        }
    }
}

#[test]
fn cx_scroll_into_sight_goes_to_where_an_offset_has_the_element() {
    for around in [false, true] {
        let mut app = TestApp::showing(Marked { around, at: Vector::default() });
        app.resize(300, 200);
        for place in [700, 350, 0] {
            app.run(Pane::Sight(place));
            let [x, y, width, height] = app.find(Role::Label, "Mark").place().expect("it shows");
            let whole = x >= 0 && y >= 0 && x + width <= 300 && y + height <= 200;
            assert!(whole, "{place}, around: {around}: {x}, {y}");
        }
    }
}

/// A scroll of a button, a list as long as its hundred rows, and another
/// button.
struct Page {
    ids: Keys<u32>,
}

impl Page {
    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }
}

impl Component for Page {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        let rows = list(Page::ids, |_: &Page, id: &u32| text(format!("Row {id}")).into_element());
        let named = |name: &str| button(Pane::Open).content(text(name.to_owned()));
        let rows = rows.accessible_name(Text::verbatim("Rows")).id("rows");
        scroll(crate::col![named("Above"), rows, named("Below")]).id("page")
    }

    fn run(&mut self, command: Pane, cx: &mut Cx<Page>) {
        match command {
            Pane::ScrollTo(edge) => cx.scroll_to("page", edge),
            Pane::Sight(_) => cx.scroll_into_sight("rows"),
            _ => {}
        }
    }
}

/// Where the row `number` of [`Page`] is in the window, from its top.
fn row_top(app: &mut TestApp, number: u32) -> i32 {
    app.find(Role::ListItem, &format!("Row {number}")).place().expect("the row has a place")[1]
}

fn page() -> TestApp {
    let mut app = TestApp::showing(Page { ids: (1..=100).collect() });
    app.resize(300, 200);
    app
}

#[test]
fn a_press_on_a_list_in_a_scroll_moves_nothing_under_the_pointer() {
    let mut app = page();
    app.run(Pane::ScrollTo(Edge::Bottom));
    let there = row_top(&mut app, 99);
    assert!((0..200).contains(&there), "{there}");
    app.click(Role::ListItem, "Row 99");
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("Row 99"));
    assert_eq!(row_top(&mut app, 99), there);
}

#[test]
fn what_tab_gives_the_focus_to_scrolls_into_sight() {
    let mut app = page();
    app.press("Shift+Tab");
    let button = app.focused().expect("the button after the list has the focus");
    assert_eq!(button.value(), "Below");
    let there = button.place().expect("it has a place")[1];
    assert!((0..200).contains(&there), "{there}");
}

#[test]
fn what_fills_the_view_is_in_sight_wherever_it_starts() {
    let mut app = page();
    app.press("Shift+Tab");
    app.run(Pane::ScrollTo(Edge::Bottom));
    app.find(Role::ListItem, "Row 50").perform(Action::Focus);
    let there = row_top(&mut app, 50);
    assert!((0..200).contains(&there), "the row the reader went to shows: {there}");
    app.run(Pane::Sight(0));
    assert_eq!(row_top(&mut app, 50), there);
}

/// Lines in a scroll that runs across, or both ways where they are many.
struct Wide {
    lines: usize,
}

impl Component for Wide {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        let line = |line: usize| {
            let words = (0..30).map(|at| text(format!("Word {line}.{at}")).into_element());
            arrange(Arrangement::Row, words)
        };
        let lines = arrange(Arrangement::Col, (0..self.lines).map(line));
        if self.lines == 1 { scroll(lines).horizontal() } else { scroll(lines).both() }
            .into_element()
    }

    fn run(&mut self, _: Pane, _: &mut Cx<Wide>) {}
}

/// Where the word `number` of the line `line` is in the window.
fn word(app: &mut TestApp, line: usize, number: usize) -> [i32; 4] {
    app.find(Role::Label, &format!("Word {line}.{number}")).place().expect("the word has a place")
}

#[test]
fn the_thumb_takes_the_content_along_and_a_press_on_the_track_goes_a_page() {
    let mut app = pane(true);
    let first = line_top(&mut app, 0);
    app.press_at((295.0, 6.0));
    app.drag_to((295.0, 100.0));
    let halfway = line_top(&mut app, LINES / 2);
    assert!((0..200).contains(&halfway), "the middle of it shows: {halfway}");
    // The pointer leaves the bar and goes past its end.
    app.drag_to((200.0, 400.0));
    let last = line_top(&mut app, LINES - 1);
    assert!((100..200).contains(&last), "the end shows: {last}");
    app.release_at((200.0, 400.0));
    app.pointer(PointerKind::Move, (295.0, 6.0), Modifiers::NONE);
    app.settle();
    assert_eq!(line_top(&mut app, LINES - 1), last, "the thumb was let go");
    app.press_at((295.0, 6.0));
    app.release_at((295.0, 6.0));
    assert_eq!(line_top(&mut app, LINES - 1), last + 200, "a page toward the press");
    app.press_at((295.0, 6.0));
    app.release_at((295.0, 6.0));
    assert_eq!(line_top(&mut app, LINES - 1), last + 400);
    app.press_at((100.0, 6.0));
    app.release_at((100.0, 6.0));
    assert_eq!(line_top(&mut app, LINES - 1), last + 400, "the content is no bar");
    app.run(Pane::ScrollTo(Edge::Top));
    assert_eq!(line_top(&mut app, 0), first);
}

#[test]
fn the_thumb_of_a_bar_across_runs_from_where_reading_does() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        for lines in [1, 60] {
            let mut app = TestApp::showing(Wide { lines });
            app.set_direction(direction);
            app.resize(300, 200);
            // How far from the side that reading starts at.
            let from = |x: f64| if direction == Direction::RightToLeft { 300.0 - x } else { x };
            // The down bar's track takes the start of a bar across that
            // begins on its side.
            let top = word(&mut app, 0, 0)[1];
            app.press_at((from(20.0), 195.0));
            app.drag_to((from(320.0), 150.0));
            app.release_at((from(320.0), 150.0));
            let [x, y, width, _] = word(&mut app, 0, 29);
            let (left, right) = (f64::from(x), f64::from(x + width));
            assert!(left >= 0.0 && right <= 300.0, "{direction:?}, {lines}: {left} to {right}");
            assert_eq!(y, top, "the bar across moves nothing down");
            app.press_at((from(20.0), 195.0));
            app.release_at((from(20.0), 195.0));
            let paged = f64::from(word(&mut app, 0, 29)[0]);
            assert!((from(paged) - from(left)) > 200.0, "a page back: {paged} after {left}");
        }
    }
}

/// A page of lines under a button, beside a narrow column of buttons, with a
/// field at the foot, and a dialog over all that once it is `asked`.
struct Beside {
    asked: bool,
}

impl Component for Beside {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        let named = |name: String| {
            let shown = text(name.clone());
            button(Pane::Open).content(shown).accessible_name(name)
        };
        let lines = (0..LINES).map(|line| text(format!("Line {line}")).into_element());
        let aside = (0..LINES).map(|line| named(format!("Aside {line}")));
        let columns = row![
            scroll(arrange(Arrangement::Col, aside)).width(Length::Fixed(90.0)),
            scroll(arrange(Arrangement::Col, lines)).width(Length::Fill),
        ];
        let field = text_field("", Pane::Write).accessible_name(Text::verbatim("Words"));
        let page = col![named("Back".into()), columns.height(Length::Fill), field];
        let asks = || {
            let words = text(Text::verbatim("Really?"));
            dialog(words).answer(Text::verbatim("Yes"), Pane::Open)
        };
        page.dialog(self.asked.then(asks))
    }

    fn run(&mut self, _: Pane, _: &mut Cx<Beside>) {
        self.asked = !self.asked;
    }
}

fn beside() -> TestApp {
    let mut app = TestApp::showing(Beside { asked: false });
    app.resize(400, 300);
    app
}

#[test]
fn a_key_that_nothing_takes_scrolls_the_largest_page() {
    let mut app = beside();
    assert!(app.find(Role::Button, "Back").has_focus());
    let first = line_top(&mut app, 0);
    app.press("PageDown");
    let paged = first - line_top(&mut app, 0);
    assert!((150..250).contains(&paged), "most of what shows: {paged}");
    app.press("Down");
    assert!(first - line_top(&mut app, 0) > paged);
    app.press("Up PageUp");
    assert_eq!(line_top(&mut app, 0), first);
    app.press("End");
    let last = line_top(&mut app, LINES - 1);
    assert!((first..300).contains(&last), "the end shows: {last}");
    app.press("Home");
    assert_eq!(line_top(&mut app, 0), first);
    let aside = app.find(Role::Button, "Aside 0").place().expect("it has a place")[1];
    assert!((aside - first).abs() < 20, "the column beside it stays");
}

#[test]
fn a_key_scrolls_what_is_around_the_keyboard_first_and_a_field_keeps_its_own() {
    let mut app = beside();
    let (first, aside) = (line_top(&mut app, 0), |app: &mut TestApp| {
        app.find(Role::Button, "Aside 0").place().expect("it has a place")[1]
    });
    let began = aside(&mut app);
    app.press("Tab PageDown");
    assert!(aside(&mut app) < began - 100);
    assert_eq!(line_top(&mut app, 0), first);
    // At its end it goes no further, and the page does.
    app.press("End PageDown");
    assert!(line_top(&mut app, 0) < first);

    app.press("Home");
    app.click(Role::TextField, "Words");
    app.press("PageUp PageUp");
    assert_eq!(line_top(&mut app, 0), first);
    app.press("End Down");
    assert_eq!(line_top(&mut app, 0), first);
    app.press("PageDown");
    assert!(line_top(&mut app, 0) < first, "a field of one line has no pages");
}

#[test]
fn a_key_in_a_dialog_scrolls_nothing_under_it() {
    let mut app = beside();
    let first = line_top(&mut app, 0);
    app.press("space");
    app.expect(Role::Label, "Really?");
    app.press("PageDown End");
    app.click(Role::Button, "Yes");
    assert_eq!(line_top(&mut app, 0), first);
}
