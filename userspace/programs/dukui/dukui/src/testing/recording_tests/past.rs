// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app as it was: the inspector's line of time, and the copy of the app
//! that stands still at a step.

use std::cell::RefCell;
use std::rc::Rc;

use dukui_platform::Event;

use super::*;
use crate::access::Action;
use crate::host::{Beside, News};

/// What the inspector asked of the one who shows the app as it was.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Go { step: usize, of: usize },
    End,
    Test { step: usize, text: String },
}

/// One that only writes down what it is asked, and says what it is told to.
#[derive(Clone, Default)]
struct Told {
    asked: Rc<RefCell<Vec<Asked>>>,
    news: Rc<RefCell<Vec<News>>>,
    /// Nothing here writes a test into the app's folder.
    makes_none: bool,
}

impl Beside for Told {
    fn go(&mut self, recording: &Recording, step: usize) {
        self.asked.borrow_mut().push(Asked::Go { step, of: recording.steps() });
    }

    fn end(&mut self) {
        self.asked.borrow_mut().push(Asked::End);
    }

    fn news(&mut self) -> Vec<News> {
        self.news.take()
    }

    fn can_make_tests(&self) -> bool {
        !self.makes_none
    }

    fn make_test(&mut self, recording: &Recording, step: usize) -> Result<(), Text> {
        let text = recording.text().unwrap();
        self.asked.borrow_mut().push(Asked::Test { step, text });
        Ok(())
    }
}

/// The app after three notes, with its inspector open at the commands, and
/// what that asks.
fn inspected() -> (TestApp, Told) {
    let told = Told::default();
    (inspected_with(&told), told)
}

fn inspected_with(told: &Told) -> TestApp {
    let mut app = TestApp::new(ledger());
    app.show();
    app.engine_mut().host.shows_beside(told.clone());
    for what in ["Rent", "Food"] {
        app.run(DeskCommand::Type(what.to_owned()));
        app.run(DeskCommand::Add);
    }
    app.press("Ctrl+Shift+I");
    let _ = app.window(1);
    app.click(Role::Tab, "Commands");
    let _ = app.window(0);
    app.run(DeskCommand::Type("Taxi".to_owned()));
    app.run(DeskCommand::Add);
    let _ = app.window(1);
    look(&mut app);
    app
}

/// Has the inspector look at what there is to see.
fn look(app: &mut TestApp) {
    app.advance(Duration::from_secs(1));
}

/// The title of the `n`th window, without what sets a name in it apart.
fn title(app: &mut TestApp, n: usize) -> String {
    app.window(n).title().replace(['\u{2068}', '\u{2069}'], "")
}

/// The step the line of time says it stands at.
fn stands_at(app: &mut TestApp) -> String {
    app.find(Role::Slider, "Line of time").value()
}

#[test]
fn the_commands_are_a_table_of_every_step_and_the_line_of_time_goes_to_each() {
    let (mut app, told) = inspected();
    let rows = app.find(Role::Table, "Commands").items();
    let step = ["Type", "Add", "Add"];
    assert_eq!(rows[1..], [step, step, step].concat(), "under the headers");
    assert!(stands_at(&mut app).starts_with("Step 9 of 9, "), "{}", stands_at(&mut app));
    app.expect(Role::Label, "Step 9 of 9");
    assert!(told.asked.borrow().is_empty());

    app.click(Role::Button, "Step Back");
    look(&mut app);
    app.expect(Role::Label, "Step 8 of 9");
    app.click(Role::Button, "Step Back");
    look(&mut app);
    // What is told below the table is of the step the line stands at.
    app.expect(Role::Label, "recorded-desk.type");
    app.click(Role::Button, "Step Forward");
    look(&mut app);
    app.expect_none(Role::Label, "recorded-desk.type");
    app.expect(Role::Label, "recorded-desk.add");
    app.find(Role::Slider, "Line of time").perform(Action::Focus);
    app.press("Home");
    look(&mut app);
    app.expect(Role::Label, "Step 1 of 9");
    let go = |step| Asked::Go { step, of: 9 };
    assert_eq!(told.asked.take(), [go(8), go(7), go(8), go(1)]);
    assert!(!app.find(Role::Button, "Step Back").is_enabled());

    app.click(Role::Button, "Back to Now");
    look(&mut app);
    app.expect(Role::Label, "Step 9 of 9");
    assert_eq!(told.asked.take(), [Asked::End]);
    assert!(!app.find(Role::Button, "Back to Now").is_enabled());
    app.expect(Role::Label, "Choose a step to see what it changed.");
}

#[test]
fn the_inspector_says_what_came_of_the_second_window() {
    let (mut app, told) = inspected();
    let news = |app: &mut TestApp, what: News| {
        app.click(Role::Button, "Step Back");
        told.news.borrow_mut().push(what);
        look(app);
    };
    news(&mut app, News::Shown { trouble: Some(Text::verbatim("It went another way.")) });
    app.expect(Role::Label, "Step 8 of 9");
    let _ = app.find_containing(Role::Status, "It went another way.");
    news(&mut app, News::Shown { trouble: None });
    app.expect(Role::Label, "Step 7 of 9");
    app.expect_none(Role::Status, "It went another way.");
    news(&mut app, News::Closed);
    app.expect(Role::Label, "Step 9 of 9");
    app.expect(Role::Label, "Choose a step to see what it changed.");
    news(&mut app, News::Failed(Text::verbatim("It ended.")));
    app.expect(Role::Label, "Step 9 of 9");
    let _ = app.find_containing(Role::Status, "It ended.");
    told.asked.take();
    // With the inspector goes its second window.
    app.press("Ctrl+Shift+I");
    assert_eq!(app.windows(), 1);
    assert_eq!(told.asked.take(), [Asked::End]);
}

#[test]
fn what_a_step_changed_is_told_field_by_field() {
    let (mut app, _) = inspected();
    app.click(Role::Cell, "what: \"Taxi\"");
    look(&mut app);
    let _ = app.find_containing(Role::Label, "Ledger.entries");
    let _ = app.find_containing(Role::Label, "2 items became 3");
    let _ = app.find_containing(Role::Label, "at place 3");
    let _ = app.find_containing(Role::Label, "Desk, ");
}

#[test]
#[cfg(not(any(target_os = "macos", windows)))]
fn a_model_is_told_of_however_long_other_programs_have_the_processor() {
    WAITS.set(Duration::from_millis(10));
    let (mut app, _) = inspected();
    app.click(Role::Cell, "what: \"Taxi\"");
    look(&mut app);
    let _ = app.find_containing(Role::Label, "Ledger.entries");
}

#[test]
fn a_test_is_made_of_what_came_up_to_the_step() {
    let (mut app, told) = inspected();
    for _ in 0..5 {
        app.click(Role::Button, "Step Back");
        look(&mut app);
    }
    told.asked.take();
    app.click(Role::Button, "Make a Test of This");
    look(&mut app);
    let asked = told.asked.take();
    let [Asked::Test { step: 4, text }] = &asked[..] else { panic!("{asked:?}") };
    let recording = Recording::parse(text).unwrap();
    drop(app);
    let mut test = TestApp::new(ledger());
    let played = test.replay(&recording);
    assert!(played.is_whole(), "{played}");
    let shows = &state(&mut test)[0];
    assert!(shows.contains("typed: \"Food\"") && shows.contains("Rent"), "{shows}");
}

#[test]
fn a_test_is_saved_of_the_step_that_its_file_is_named_for() {
    let mut app = inspected_with(&Told { makes_none: true, ..Told::default() });
    app.click(Role::Button, "Make a Test of This");
    // The app goes on while the person chooses where the file goes.
    let _ = app.window(0);
    app.run(DeskCommand::Draw);
    let _ = app.window(1);
    look(&mut app);
    let file = app.data_folder().join("step-9.jsonl");
    app.answer_file_chooser([&file]);
    app.settle();
    assert_eq!(Recording::read(&file).unwrap().steps(), 9);
    let copied = app.clipboard().unwrap();
    assert!(copied.as_text().unwrap().contains("fn after_step_9()"));
}

/// The app as it was after `step` of three notes, and the time its steps
/// ran at.
fn shown_at(step: usize) -> TestApp {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Look(true));
    app.advance(Duration::from_secs(3));
    for what in ["Rent", "Food"] {
        app.run(DeskCommand::Type(what.to_owned()));
        app.run(DeskCommand::Add);
    }
    let recording = app.recording();
    drop(app);
    let mut past = TestApp::new(ledger());
    past.stands = true;
    let _ = past.replay_to(&recording, Some(step));
    past
}

#[test]
fn an_app_of_the_past_stands_still_and_says_so() {
    let mut app = shown_at(6);
    app.advance(Duration::from_secs(2));
    // It looked, the clock ticked four times, and a note was typed.
    assert_eq!(title(&mut app, 0), "org.example.ledger: step 6 of 11");
    let _ = app.find_containing(Role::Label, "As it was at ");
    app.expect(Role::Label, "Nothing pressed here changes the app.");
    let stood = state(&mut app);
    assert!(stood[0].contains("ticks: 4"), "{stood:?}");

    // No time goes by for it, nothing pressed or typed reaches it, and
    // nothing of it goes out.
    app.advance(Duration::from_mins(5));
    app.click(Role::TextField, "Note");
    app.type_text("Taxi");
    app.press("Ctrl+N");
    app.run(DeskCommand::Draw);
    app.run(DeskCommand::Another("more".to_owned()));
    assert_eq!(app.windows(), 1);
    assert_eq!(state(&mut app), stood);

    // The inspector opens on it, and shows its steps.
    app.press("Ctrl+Shift+I");
    assert_eq!(app.windows(), 2);
    let _ = app.window(1);
    assert_eq!(title(&mut app, 1), "Inspector: org.example.ledger: step 6 of 11");
    app.click(Role::Tab, "Commands");
    look(&mut app);
    app.expect(Role::Label, "Step 6 of 6");
    assert!(!app.find(Role::Button, "Step Back").is_enabled(), "it has no copy of its own");
    app.press("Ctrl+Shift+I");

    let window = app.engine().window();
    app.engine_mut().host.platform_mut().push(Event::Close(window));
    app.settle();
    assert_eq!(app.windows(), 0);
}

#[test]
fn an_app_of_the_past_waits_for_no_write_as_it_ends() {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Load { fails: false });
    app.settle();
    let recording = app.recording();
    assert_eq!(recording.steps(), 2, "it began and it ended");
    drop(app);
    let mut past = TestApp::new(ledger());
    past.stands = true;
    let _ = past.replay_to(&recording, Some(1));
    let window = past.engine().window();
    past.engine_mut().host.platform_mut().push(Event::Close(window));
    past.settle();
    assert_eq!(past.windows(), 0);
    assert!(!past.engine().host.is_leaving());
}

#[test]
fn a_row_goes_to_its_step_and_the_shown_step_is_the_chosen_row() {
    let (mut app, told) = inspected();
    app.double_click(Role::Cell, "\"Food\"");
    look(&mut app);
    assert_eq!(told.asked.take(), [Asked::Go { step: 4, of: 9 }]);
    app.click(Role::Button, "Step Back");
    look(&mut app);
    let _ = app.find_containing(Role::Label, "Ran before the inspector opened");
}

#[test]
fn a_window_of_the_past_looks_like_its_golden() {
    let mut app = shown_at(6);
    app.resize(400, 160);
    app.snapshot("past-window");
}
