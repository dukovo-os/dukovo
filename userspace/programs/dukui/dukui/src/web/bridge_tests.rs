// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page reaches of the app through the bridge, and what it is
//! answered.

use serde_json::{Value, json};

use super::*;
use crate::prelude::*;
use crate::testing::{Answer, Role, TestApp, TestWeb};

const PARTNER: &str = "https://partner.example/";
const NONE: &str = "The app offers pages no such command.";

/// A program that shows a partner's page, which may ask for a scan.
struct Scanner {
    page: Shared<WebPage>,
    shelf: Shared<Shelf>,
    has_paper: bool,
    scans: u32,
}

#[derive(Commands)]
enum ScannerCommand {
    /// Scans a code.
    #[command(bridge, confirm, returns = String)]
    ScanCode { kind: String },
    /// Counts the scans, which needs no yes.
    #[command(bridge, returns = u32)]
    Count,
    /// Rings the bell.
    #[command(bridge)]
    Ring,
    /// Throws the scans away by way of a stricter command.
    #[command(bridge)]
    Tidy,
    /// Throws the scans away.
    #[command(destructive)]
    Discard,
    /// Keeps a scan.
    Keep { name: String },
}

impl Component for Scanner {
    type Command = ScannerCommand;

    fn view(&self) -> Element<ScannerCommand> {
        col([
            web_view(&self.page, Text::verbatim("Partner")).into_element().height(Length::Fill),
            text(Text::data(&format!("{} scans", self.scans))).into_element(),
        ])
        .model(&self.shelf)
    }

    fn command_state(&self, command: &ScannerCommand) -> CommandState {
        match command {
            ScannerCommand::Ring if !self.has_paper => {
                CommandState::unavailable(Text::verbatim("There is no paper."))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: ScannerCommand, cx: &mut Cx<Self>) {
        match command {
            ScannerCommand::ScanCode { kind } => {
                self.scans += 1;
                cx.reply(format!("{kind} 4006381333931"));
            }
            ScannerCommand::Count => cx.reply(self.scans),
            ScannerCommand::Ring => {}
            ScannerCommand::Tidy => cx.run_next(ScannerCommand::Discard),
            ScannerCommand::Discard => self.scans = 0,
            ScannerCommand::Keep { .. } => self.scans += 1,
        }
    }
}

/// What the view names beside the page.
struct Shelf;

#[derive(Commands)]
#[commands(model = Shelf)]
enum ShelfCommand {
    /// How many boxes there are.
    #[command(bridge, returns = u32)]
    Boxes,
}

impl Model for Shelf {
    type Command = ShelfCommand;

    fn run(&mut self, command: ShelfCommand, cx: &mut ModelCx<Self>) {
        match command {
            ShelfCommand::Boxes => cx.reply(4_u32),
        }
    }
}

fn scanner() -> TestApp {
    let app = App::new("org.dukovo.scanner").window(|| Scanner {
        page: WebPage::open(WebSource::url(PARTNER).bridge([PARTNER])),
        shelf: Shared::new(Shelf),
        has_paper: false,
        scans: 2,
    });
    let mut app = TestApp::new(app);
    app.set_web(TestWeb::with([(PARTNER, "<title>Partner</title><h1>Codes</h1>")]));
    app.settle();
    app
}

fn send(app: &mut TestApp, id: &str, arguments: &Value) -> Option<Result<Value, String>> {
    app.web_page(0).bridge_send(id, arguments)
}

#[test]
fn a_page_gets_the_reply_of_a_command_that_is_open_to_it() {
    let mut app = scanner();
    assert_eq!(send(&mut app, "scanner.count", &json!({})), Some(Ok(json!(2))));
    assert_eq!(send(&mut app, "shelf.boxes", &json!({})), Some(Ok(json!(4))));
}

#[test]
fn a_page_reaches_nothing_else_and_does_not_hear_what_there_is() {
    let mut app = scanner();
    let none = Some(Err(NONE.to_owned()));
    for (id, arguments) in [
        ("scanner.keep", json!({ "name": "one" })),
        ("scanner.keep", json!({ "nam": "one" })),
        ("scanner.discard", json!({})),
        ("scanner.scan-code", json!({ "kind": 7 })),
        ("scanner.none", json!({})),
        ("dukui-web.reload", json!({})),
    ] {
        assert_eq!(send(&mut app, id, &arguments), none, "{id}");
    }
    app.expect(Role::Label, "2 scans");
}

#[test]
fn a_command_that_can_t_run_now_says_why() {
    let mut app = scanner();
    let why = send(&mut app, "scanner.ring", &json!({}));
    assert_eq!(why, Some(Err("There is no paper.".to_owned())));
}

#[test]
fn a_marked_command_waits_for_a_card_that_names_the_page_each_time() {
    let mut app = scanner();
    for scans in ["3 scans", "4 scans"] {
        assert_eq!(send(&mut app, "scanner.scan-code", &json!({ "kind": "EAN" })), None);
        let card = app.card().expect("a card");
        assert_eq!(card.client.as_deref(), Some("A page in org.dukovo.scanner: partner.example"));
        assert_eq!(card.command, "scanner.scan-code");
        assert!(!card.relaxable);
        app.answer_card(Answer::Allow);
        app.expect(Role::Label, scans);
    }
}

#[test]
fn a_no_to_the_card_is_the_page_s_answer() {
    let mut app = scanner();
    let call = app.web_page(0).bridge_begin("scanner.scan-code", &json!({ "kind": "EAN" }));
    app.answer_card(Answer::Deny);
    assert!(matches!(app.web_page(0).bridge_answer(call), Some(Err(_))));
    app.expect(Role::Label, "2 scans");
}

#[test]
fn the_yes_lets_the_page_have_its_reply() {
    let mut app = scanner();
    let call = app.web_page(0).bridge_begin("scanner.scan-code", &json!({ "kind": "EAN" }));
    assert_eq!(app.web_page(0).bridge_answer(call), None);
    app.answer_card(Answer::Allow);
    assert_eq!(app.web_page(0).bridge_answer(call), Some(Ok(json!("EAN 4006381333931"))));
}

#[test]
fn a_stricter_command_that_the_page_s_reaches_waits_for_a_card_too() {
    let mut app = scanner();
    let call = app.web_page(0).bridge_begin("scanner.tidy", &json!({}));
    assert_eq!(app.card().expect("a card").command, "scanner.discard");
    assert_eq!(app.web_page(0).bridge_answer(call), None);
    app.answer_card(Answer::Allow);
    assert_eq!(app.web_page(0).bridge_answer(call), Some(Ok(Value::Null)));
    app.expect(Role::Label, "0 scans");
}

#[test]
fn a_page_that_goes_takes_its_calls_along() {
    let mut app = scanner();
    app.web_page(0).bridge_begin("scanner.scan-code", &json!({ "kind": "EAN" }));
    assert!(app.card().is_some());
    app.web_page(0).crash();
    assert!(app.card().is_none(), "nobody waits for the answer");
    app.expect(Role::Label, "2 scans");
}
