// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet of Print as a person meets it, and what an app hears from it.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dukui_pdf::read::Pdf;

use crate::prelude::*;
use crate::render::Static;
use crate::testing::{
    DialogKind, Direction, Role, TestApp, TestFolder, Variants, run_as, snapshot_image,
};
use crate::{Attributes, Commands, Origin, TextDocument, print};

thread_local! {
    /// How each print ended.
    static OUTCOMES: RefCell<Vec<PrintOutcome>> = const { RefCell::new(Vec::new()) };
}

fn outcomes() -> Vec<PrintOutcome> {
    OUTCOMES.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Trip,
    Lines(usize),
    Book,
    Wide,
    Nothing,
    Slow,
    Held,
    Twice,
    Printed(PrintOutcome),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Trip => "notes.trip",
            Cmd::Lines(_) => "notes.lines",
            Cmd::Book => "notes.book",
            Cmd::Wide => "notes.wide",
            Cmd::Nothing => "notes.nothing",
            Cmd::Slow => "notes.slow",
            Cmd::Held => "notes.held",
            Cmd::Twice => "notes.twice",
            Cmd::Printed(_) => "notes.printed",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Printed(_) => Attributes::new().internal(),
            _ => Attributes::new().uses(&["print"]),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(match self {
            Cmd::Trip => "Print the trip",
            Cmd::Lines(_) => "Print the lines",
            Cmd::Book => "Print the book",
            Cmd::Wide => "Print the wide one",
            Cmd::Nothing => "Print nothing",
            Cmd::Slow => "Print the slow one",
            Cmd::Held => "Print the held one",
            Cmd::Twice => "Print twice",
            Cmd::Printed(_) => "Printed",
        }))
    }
}

/// A job of so many pages with a line on each.
struct Book(usize);

impl PrintJob for Book {
    fn name(&self) -> Text {
        Text::data("Book")
    }

    fn pages(&self, _paper: &Paper) -> usize {
        self.0
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        let line = paper.layout_text(&format!("Leaf {page}"), &TextStyle::body(), None);
        line.draw(painter, paper.printable().origin, paper.ink(Token::Text));
    }
}

/// Whether the pages of [`Slow`] are being counted, and whether they are.
static COUNTING: AtomicBool = AtomicBool::new(false);
static COUNTED: AtomicBool = AtomicBool::new(false);
/// Lets the count of [`Slow`] end.
static COUNT: AtomicBool = AtomicBool::new(false);

/// A job whose pages take until the test says so to be counted.
struct Slow;

impl PrintJob for Slow {
    fn name(&self) -> Text {
        Text::data("Slow")
    }

    fn pages(&self, _paper: &Paper) -> usize {
        COUNTING.store(true, Ordering::SeqCst);
        wait_for(|| COUNT.load(Ordering::SeqCst));
        COUNTED.store(true, Ordering::SeqCst);
        1
    }

    fn draw(&self, _page: usize, _painter: &mut Painter<'_>, _paper: &Paper) {}
}

/// Whether what needs the pages of [`Held`] waits, as for a drive that does
/// not answer.
static HOLDS: AtomicBool = AtomicBool::new(false);

/// A job of one page, which is there unless the test holds it.
struct Held;

impl PrintJob for Held {
    fn name(&self) -> Text {
        Text::data("Held")
    }

    fn pages(&self, _paper: &Paper) -> usize {
        wait_for(|| !HOLDS.load(Ordering::SeqCst));
        1
    }

    fn draw(&self, _page: usize, _painter: &mut Painter<'_>, _paper: &Paper) {}
}

/// Waits until `done`, ten seconds at most.
fn wait_for(mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() && began.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Presses Save in the chooser and turns the app's loop until the sheet has
/// its answer, without waiting for the writing.
fn save_in_the_chooser(app: &mut TestApp) {
    app.settle();
    app.click(Role::Button, "Save");
    wait_for(|| {
        app.announcements();
        app.open_dialog() == Some(DialogKind::Print)
    });
}

/// Three pages, as a page of notes comes out.
fn trip() -> print::View {
    let says = |words: &'static str| text(Text::data(words));
    print::View::new(move |_: &Paper| {
        let way = "Take the old road along the river. It is slower and there is a bakery. ";
        let mut shown: Vec<Element<Static>> = vec![
            says("Lake trip").display().into_element(),
            says("Leave Friday after four. Bring the blue tent.").into_element(),
            says("To pack").heading().into_element(),
            col![says("- Duke's bed"), says("- The small stove"), says("- A map, the paper one")]
                .into_element(),
            says("Who drives").heading().into_element(),
            says("Dana there, me back.").into_element(),
            says("The way").heading().into_element(),
        ];
        shown.extend((0..24).map(|_| text(way.repeat(6)).into_element()));
        col(shown)
    })
}

struct Notes {
    lines: usize,
}

impl Component for Notes {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![
            text(Text::data("Leave Friday after four. Bring the blue tent.")),
            button(Cmd::Trip),
            button(Cmd::Lines(self.lines)),
            button(Cmd::Book),
            button(Cmd::Wide),
            button(Cmd::Nothing),
            // Each only for its test, so the window behind the sheet is as drawn.
            (self.lines == 1).then(|| button(Cmd::Slow)),
            (self.lines == 2).then(|| button(Cmd::Held)),
            button(Cmd::Twice),
        ]
        .window_title(Text::data("Lake trip.md"))
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Notes>) {
        match command {
            Cmd::Trip => cx.print(trip(), Cmd::Printed),
            Cmd::Lines(count) => {
                let lines =
                    (1..=count).map(|line| format!("Line {line}")).collect::<Vec<_>>().join("\n");
                let job = print::Text::new(&TextDocument::from(lines)).name(Text::data("Lines"));
                cx.print(job, Cmd::Printed);
            }
            Cmd::Wide => {
                let wide = |_: &Paper| text(Text::data("Wide")).width(Length::Fixed(1248.0));
                cx.print(print::View::new(wide), Cmd::Printed);
            }
            Cmd::Book => cx.print(Book(5000), Cmd::Printed),
            Cmd::Nothing => cx.print(Book(0), Cmd::Printed),
            Cmd::Slow => cx.print(Slow, Cmd::Printed),
            Cmd::Held => cx.print(Held, Cmd::Printed),
            Cmd::Twice => {
                cx.print(trip(), Cmd::Printed);
                cx.print(trip(), Cmd::Printed);
            }
            Cmd::Printed(outcome) => {
                OUTCOMES.with_borrow_mut(|outcomes| outcomes.push(outcome));
            }
        }
    }
}

/// The app in a window with room for the whole sheet, and a home folder.
fn notes(lines: usize) -> (TestApp, TestFolder) {
    OUTCOMES.with_borrow_mut(Vec::clear);
    let window = move || Notes { lines };
    let mut app = TestApp::new(App::new("org.example.notes").window(window));
    app.resize(1232, 690);
    let home = app.test_folder();
    app.set_home(home.path());
    (app, home)
}

fn open(app: &mut TestApp, button: &str) {
    app.click(Role::Button, button);
    app.settle();
    assert_eq!(app.open_dialog(), Some(DialogKind::Print));
}

/// Chooses `value` of the choice called `label`.
fn choose(app: &mut TestApp, label: &str, value: &str) {
    app.click(Role::ComboBox, label);
    app.settle();
    app.click(Role::ListItem, value);
    app.settle();
}

/// Saves under the name the chooser offers and gives the file's pages.
fn saved(app: &mut TestApp, home: &TestFolder, name: &str) -> Pdf {
    app.click(Role::Button, "Save…");
    app.settle();
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    app.click(Role::Button, "Save");
    app.settle();
    assert_eq!(app.open_dialog(), None);
    Pdf::read(&std::fs::read(home.path().join(name)).expect("the PDF is there"))
}

#[test]
fn the_pages_are_shown_and_saved_as_a_pdf_beside_the_window_s_name() {
    let (mut app, home) = notes(0);
    open(&mut app, "Print the trip");
    app.expect(Role::Image, "Page 1 of 3");
    assert_eq!(app.find(Role::List, "Pages").items().len(), 3);
    let file = saved(&mut app, &home, "Lake trip.pdf");
    assert_eq!((file.pages(), file.title().as_deref()), (3, Some("Lake trip.md")));
    assert_eq!(file.lines(0)[0], "Lake trip");
    assert_eq!(outcomes(), [PrintOutcome::Printed]);
}

#[test]
fn escape_cancels_and_so_does_the_button() {
    let (mut app, _home) = notes(0);
    open(&mut app, "Print the trip");
    app.press("Escape");
    app.settle();
    assert_eq!(app.open_dialog(), None);
    open(&mut app, "Print the trip");
    app.click(Role::Button, "Cancel");
    app.settle();
    assert_eq!(outcomes(), [PrintOutcome::Canceled, PrintOutcome::Canceled]);
}

#[test]
fn the_keyboard_turns_the_pages_and_saves() {
    let (mut app, _home) = notes(0);
    open(&mut app, "Print the trip");
    assert!(app.find(Role::Button, "Save…").has_focus());
    app.press("PageDown");
    app.press("PageDown");
    app.settle();
    app.expect(Role::Image, "Page 3 of 3");
    assert!(!app.find(Role::Button, "Next page").is_enabled());
    app.press("Ctrl+Home");
    app.settle();
    assert_eq!(app.find(Role::Button, "Previous page").reason(), "This is the first page.");
    app.press("Enter");
    app.settle();
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    app.press("Escape");
    app.settle();
    assert_eq!(app.open_dialog(), Some(DialogKind::Print), "the sheet waits under the chooser");
}

#[test]
fn what_the_person_chooses_is_what_is_saved() {
    let (mut app, home) = notes(200);
    open(&mut app, "Print the lines");
    choose(&mut app, "Pages", "Some of them");
    app.type_text("2-3, 5");
    choose(&mut app, "On a sheet", "2 pages");
    app.click(Role::CheckBox, "Page numbers");
    app.settle();
    app.expect(Role::Image, "Sheet 1 of 2");
    let file = saved(&mut app, &home, "Lines.pdf");
    assert_eq!(file.pages(), 2);
    let size = file.size(0);
    assert!(size.0 > size.1, "two pages lie side by side");
    assert_eq!(file.lines(0)[0], "Line 41");
    assert_eq!(file.lines(1)[0], "Line 161");
    assert_eq!(file.lines(1).last().map(String::as_str), Some("Line 200"), "no page has a number");
}

#[test]
fn a_page_wider_than_the_paper_says_how_small_it_is_printed() {
    let (mut app, _home) = notes(0);
    open(&mut app, "Print the wide one");
    app.expect(Role::Label, "It is wider than the paper, so it is printed at 50% of its size.");
}

#[test]
fn a_job_without_pages_cannot_be_saved() {
    let (mut app, _home) = notes(0);
    open(&mut app, "Print nothing");
    assert_eq!(app.find(Role::Button, "Save…").reason(), "There is nothing to print.");
    app.press("Enter");
    app.settle();
    assert_eq!(app.open_dialog(), Some(DialogKind::Print));
}

#[test]
fn save_asks_where_while_the_pages_are_still_counted() {
    let (mut app, _home) = notes(1);
    app.click(Role::Button, "Print the slow one");
    wait_for(|| {
        // Looking for what was said turns the app's loop, and waits for no task.
        app.announcements();
        COUNTING.load(Ordering::SeqCst)
    });
    app.click(Role::Button, "Save…");
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    assert!(!COUNTED.load(Ordering::SeqCst), "Save waited for the count");
    COUNT.store(true, Ordering::SeqCst);
}

#[test]
fn a_stop_that_comes_too_late_does_not_say_that_nothing_was_saved() {
    let (mut app, home) = notes(0);
    open(&mut app, "Print the trip");
    app.click(Role::Button, "Save…");
    save_in_the_chooser(&mut app);
    let file = home.path().join("Lake trip.pdf");
    wait_for(|| file.exists());
    // The task has ended and the sheet has not heard it yet.
    std::thread::sleep(Duration::from_millis(100));
    app.press("Escape");
    app.settle();
    assert_eq!(outcomes(), [PrintOutcome::Printed]);
}

#[test]
fn a_stopped_save_says_so_and_leaves_no_file() {
    let (mut app, home) = notes(0);
    open(&mut app, "Print the book");
    app.click(Role::Button, "Save…");
    save_in_the_chooser(&mut app);
    app.press("Escape");
    app.settle();
    app.expect(Role::Label, "Stopped. Nothing was saved.");
    assert!(!home.path().join("Book.pdf").exists());
    assert_eq!(app.open_dialog(), Some(DialogKind::Print), "the sheet stays");
}

#[test]
fn a_second_escape_closes_the_sheet_while_the_saving_waits_for_a_drive() {
    let (mut app, home) = notes(2);
    open(&mut app, "Print the held one");
    app.click(Role::Button, "Save…");
    app.settle();
    HOLDS.store(true, Ordering::SeqCst);
    save_in_the_chooser(&mut app);
    app.press("Escape");
    assert!(app.announcements().iter().any(|said| said.text.starts_with("Stopping.")));
    assert_eq!(app.open_dialog(), Some(DialogKind::Print), "it waits for the answer");
    app.press("Escape");
    assert_eq!(app.open_dialog(), None);
    assert_eq!(outcomes(), [PrintOutcome::Canceled]);
    HOLDS.store(false, Ordering::SeqCst);
    app.settle();
    assert!(!home.path().join("Held.pdf").exists());
}

#[test]
fn page_numbers_are_dimmed_with_the_reason_where_there_is_no_margin_for_them() {
    let (mut app, _home) = notes(0);
    open(&mut app, "Print the trip");
    choose(&mut app, "Margins", "None");
    let numbers = app.find(Role::CheckBox, "Page numbers");
    assert_eq!(numbers.reason(), "With no margins there is no room for page numbers.");
}

#[test]
fn pages_past_the_last_are_not_saved_and_the_sheet_says_how_many_there_are() {
    let (mut app, _home) = notes(100);
    open(&mut app, "Print the lines");
    choose(&mut app, "Pages", "Some of them");
    app.type_text("9-99");
    app.settle();
    assert_eq!(app.find(Role::Button, "Save…").reason(), "The document has 3 pages.");
}

#[test]
fn a_window_has_one_sheet_at_a_time() {
    let (mut app, _home) = notes(0);
    open(&mut app, "Print twice");
    assert_eq!(outcomes(), [PrintOutcome::Canceled], "the second is answered at once");
    app.answer_print(PrintOutcome::Printed);
    assert_eq!(outcomes(), [PrintOutcome::Canceled, PrintOutcome::Printed]);
}

#[test]
fn a_test_sees_what_an_app_prints() {
    let (mut app, _home) = notes(100);
    open(&mut app, "Print the lines");
    let dialog = app.print_dialog();
    assert_eq!(dialog.name(), "Lines");
    assert_eq!(dialog.pages(&Paper::LETTER), 3);
    assert_eq!(dialog.pages(&Paper::LETTER.landscape()), 4);
    app.answer_print(PrintOutcome::Canceled);
    open(&mut app, "Print the trip");
    let dialog = app.print_dialog();
    assert_eq!(dialog.name(), "Lake trip.md", "a job without a name is called as its window");
    snapshot_image("printed_page", &dialog.render(0));
}

#[test]
fn a_client_s_print_opens_no_sheet() {
    let mut notes = Notes { lines: 0 };
    let client = Origin::client("Terminal");
    let effects = run_as(client, &mut notes, Cmd::Trip);
    assert_eq!(effects.sent::<Cmd>(), [Cmd::Printed(PrintOutcome::Canceled)]);
    let effects = run_as(Origin::Person, &mut notes, Cmd::Trip);
    assert_eq!(effects.permissions(), ["print"]);
}

#[test]
fn a_print_of_five_thousand_pages_draws_what_is_looked_at() {
    let (mut app, _home) = notes(0);
    open(&mut app, "Print the book");
    app.expect(Role::Image, "Page 1 of 5,000");
    app.press("Ctrl+End");
    app.settle();
    app.expect(Role::Image, "Page 5,000 of 5,000");
    let rows = app.find(Role::List, "Pages").items();
    assert!(rows.len() < 30, "the strip has the pages in sight alone: {}", rows.len());
}

#[test]
fn the_sheet_looks_as_drawn() {
    let (mut app, _home) = notes(0);
    open(&mut app, "Print the trip");
    let looks = Variants::SCHEMES
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft));
    app.snapshot_in("print_sheet", looks);
}

#[test]
fn a_file_is_called_as_its_document_without_the_ending() {
    let named = |title| super::file_name(title);
    assert_eq!(named("Lake trip.md").as_deref(), Some("Lake trip"));
    assert_eq!(named("Version 1.2").as_deref(), Some("Version 1.2"), "a number is no ending");
    assert_eq!(named("Dr. Lee").as_deref(), Some("Dr. Lee"));
    assert_eq!(named("In/out").as_deref(), Some("In-out"));
    assert_eq!(named(" . "), None);
}
