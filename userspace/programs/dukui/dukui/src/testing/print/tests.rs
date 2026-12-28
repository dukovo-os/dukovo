// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet of Print while its file is written, and when something else
//! than the person ends it.

use std::cell::RefCell;
use std::fs;
use std::thread;
use std::time::Duration;

use crate::prelude::*;
use crate::test_gate::Gate;
use crate::testing::{DialogKind, Role, TestApp, TestFolder};
use crate::{Attributes, Commands, Origin};

thread_local! {
    /// How each print ended.
    static OUTCOMES: RefCell<Vec<PrintOutcome>> = const { RefCell::new(Vec::new()) };
    /// Opens for the last pages to be drawn.
    static GATE: RefCell<Gate> = RefCell::default();
}

fn outcomes() -> Vec<PrintOutcome> {
    OUTCOMES.with_borrow(Clone::clone)
}

/// How many pages the book has, and how many of them are drawn at once.
const PAGES: usize = 300;
const QUICK: usize = 200;

/// A book whose last pages wait for the gate.
struct Book(Gate);

impl PrintJob for Book {
    fn name(&self) -> Text {
        Text::verbatim("")
    }

    fn pages(&self, _paper: &Paper) -> usize {
        PAGES
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        if page >= QUICK {
            self.0.wait();
        }
        let line = paper.layout_text(&format!("Leaf {page}"), &TextStyle::body(), None);
        line.draw(painter, paper.printable().origin, paper.ink(Token::Text));
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Print,
    Printed(PrintOutcome),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Print => "shelf.print",
            Cmd::Printed(_) => "shelf.printed",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Print => Attributes::new().uses(&["print"]),
            Cmd::Printed(_) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Print"))
    }
}

struct Shelf;

impl Component for Shelf {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![button(Cmd::Print)].window_title(Text::verbatim("Shelf"))
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Shelf>) {
        match command {
            Cmd::Print => cx.print(Book(GATE.with_borrow(Gate::clone)), Cmd::Printed),
            Cmd::Printed(outcome) => {
                OUTCOMES.with_borrow_mut(|outcomes| outcomes.push(outcome));
            }
        }
    }
}

fn shelf() -> (TestApp, TestFolder) {
    OUTCOMES.with_borrow_mut(Vec::clear);
    GATE.set(Gate::default());
    let mut app = TestApp::new(App::new("org.example.shelf").window(|| Shelf));
    app.resize(1000, 700);
    let home = app.test_folder();
    app.set_home(home.path());
    (app, home)
}

/// Prints the book and saves it, up to the pages that wait.
fn begin_to_save(app: &mut TestApp) {
    app.click(Role::Button, "Print");
    app.settle();
    app.click(Role::Button, "Save…");
    app.settle();
    app.click(Role::Button, "Save");
    // The writing does not end, so the app cannot settle.
    for _ in 0..1000 {
        app.show();
        if app.open_dialog() == Some(DialogKind::Print) {
            app.show();
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("the file is not being written");
}

fn files(home: &TestFolder) -> Vec<String> {
    let entries = fs::read_dir(home.path()).unwrap();
    entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
}

#[test]
fn a_stopped_save_leaves_no_file_and_keeps_the_sheet() {
    let (mut app, home) = shelf();
    begin_to_save(&mut app);
    app.expect(Role::ProgressBar, "Saving");
    assert!(!app.find(Role::ComboBox, "Paper").is_enabled(), "what is written has its choices");
    app.click(Role::Button, "Stop");
    GATE.with_borrow(Gate::open);
    app.settle();
    assert_eq!(app.open_dialog(), Some(DialogKind::Print));
    app.expect(Role::Label, "Stopped. Nothing was saved.");
    assert_eq!((files(&home), outcomes()), (Vec::new(), Vec::new()));
    app.click(Role::Button, "Save…");
    app.settle();
    app.click(Role::Button, "Save");
    app.settle();
    assert_eq!(
        (files(&home), outcomes()),
        (vec!["Shelf.pdf".to_owned()], vec![PrintOutcome::Printed])
    );
}

#[test]
fn escape_ends_the_writing_first_and_then_the_sheet() {
    let (mut app, home) = shelf();
    begin_to_save(&mut app);
    app.press("Escape");
    GATE.with_borrow(Gate::open);
    app.settle();
    assert_eq!(app.open_dialog(), Some(DialogKind::Print));
    app.press("Escape");
    app.settle();
    assert_eq!((files(&home), outcomes()), (Vec::new(), vec![PrintOutcome::Canceled]));
}

#[test]
fn a_file_that_cannot_be_written_is_told_on_the_sheet() {
    let (mut app, home) = shelf();
    begin_to_save(&mut app);
    fs::remove_dir_all(home.path()).unwrap();
    GATE.with_borrow(Gate::open);
    app.settle();
    assert_eq!(app.open_dialog(), Some(DialogKind::Print), "the person can save it elsewhere");
    assert!(app.find(Role::Button, "Save…").is_enabled());
    assert_eq!(outcomes(), []);
    fs::create_dir(home.path()).unwrap();
}

#[test]
fn a_client_s_chain_opens_no_sheet_and_is_answered() {
    let (mut app, _home) = shelf();
    app.send_as(Cmd::Print, Origin::client("Terminal"));
    app.settle();
    assert_eq!((app.open_dialog(), outcomes()), (None, vec![PrintOutcome::Canceled]));
    let chain = app.last_chain().expect("the client's chain");
    assert_eq!(chain.canceled_dialogs, [DialogKind::Print]);
}

#[test]
fn a_closed_window_ends_its_sheet() {
    let (mut app, _home) = shelf();
    app.click(Role::Button, "Print");
    app.settle();
    app.window(0).close();
    assert_eq!((app.windows(), outcomes()), (0, Vec::new()), "nobody is left to answer");
}
