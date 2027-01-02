// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's AI client: what a client is answered, when the person is shown
//! a card and what it says, and that marks outlast a restart.

use std::collections::BTreeMap;

use dukui_actions_protocol::{Ask, By, Client, FromApp, Held, Mark, Wants};
use serde_json::json;

use super::explore::steps_of;
use super::{Answer, Ending, Explore, ShownCard, Step, TestApp};
use crate::actions::memos_app::{MemoCommand, MemoId, Memos, Post, on_screen};
use crate::{App, Commands, Component, Cx, Element, Model, ModelCx, Origin, Shared, Stored};
use crate::{Text, Url, col, queries, text};

fn memos() -> TestApp {
    TestApp::new(on_screen())
}

fn rename(app: &mut TestApp, title: &str) -> super::TestCall {
    app.mcp_call("memo.rename", json!({ "memo": 1, "title": title }))
}

fn title() -> Option<String> {
    Memos::title(1)
}

fn card(app: &mut TestApp) -> ShownCard {
    app.card().expect("a card is open")
}

#[test]
fn a_change_waits_for_a_card_that_names_the_client_and_runs_once_allowed() {
    let mut app = memos();
    let call = rename(&mut app, "Trip");
    assert!(!call.is_done());
    let card = card(&mut app);
    assert_eq!(card.command, "memo.rename");
    assert!(card.client.as_deref().is_some_and(|line| line.starts_with("Test wants ")));
    assert!(card.text.contains("Trip"), "{}", card.text);
    assert!(card.relaxable);
    assert_eq!(title().as_deref(), Some("Plans"));

    app.answer_card(Answer::Allow);
    app.settle();
    let result = call.result();
    assert!(result.is_ok(), "{}", result.text());
    assert_eq!(result.structured().map(|value| &value["done"]), Some(&json!(true)));
    assert_eq!(title().as_deref(), Some("Trip"));
    assert_eq!(app.card(), None);
    assert_eq!(app.cards().len(), 1);
    let chain = app.last_chain().expect("the call began a chain");
    assert_eq!(chain.origin, Origin::client("Test"));
}

#[test]
fn a_denied_change_does_not_run_and_the_client_hears_so() {
    let mut app = memos();
    let call = rename(&mut app, "Trip");
    app.answer_card(Answer::Deny);
    app.settle();
    assert_eq!(call.result().text(), "The person declined.");
    assert!(call.result().is_error());
    assert_eq!(call.result().structured(), None);
    assert_eq!(title().as_deref(), Some("Plans"));
    assert_eq!(app.card(), None);
}

#[test]
fn a_relaxed_command_is_not_asked_about() {
    let mut app = memos();
    app.relax_for_client("Test", "memo.rename");
    let call = rename(&mut app, "Trip");
    app.settle();
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(app.cards(), []);
}

#[test]
fn another_client_s_relaxed_command_is_still_asked_about() {
    let mut app = memos();
    app.relax_for_client("Other", "memo.rename");
    let _call = rename(&mut app, "Trip");
    assert_eq!(card(&mut app).command, "memo.rename");
}

#[test]
fn a_query_is_answered_with_no_card_and_its_value_unwrapped() {
    let mut app = memos();
    let call = app.mcp_call("memo.titles", json!({}));
    app.settle();
    assert_eq!(call.result().structured(), Some(&json!(["Plans", "Bread"])));
    assert_eq!(call.result().text(), r#"{"value":["Plans","Bread"]}"#);
    assert_eq!(app.cards(), []);
}

#[test]
fn a_view_command_is_not_asked_about() {
    let mut app = memos();
    let call = app.mcp_call("page.zoom", json!({}));
    app.settle();
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(app.cards(), []);
}

#[test]
fn a_destructive_command_is_asked_about_however_relaxed() {
    let mut app = memos();
    app.relax_for_client("Test", "post.empty-tray");
    let _call = app.mcp_call("post.empty-tray", json!({}));
    assert!(!card(&mut app).relaxable);
}

#[test]
fn a_stricter_command_that_a_call_reaches_has_a_card_of_its_own() {
    let mut app = memos();
    app.relax_for_client("Test", "memo.file");
    let call = app.mcp_call("memo.file", json!({ "memo": 1 }));
    let held = card(&mut app);
    assert_eq!((held.command.as_str(), held.relaxable), ("post.empty-tray", false));
    app.answer_card(Answer::Allow);
    app.settle();
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(app.cards().len(), 1);
}

#[test]
fn a_held_command_the_person_refuses_does_not_run() {
    let mut app = memos();
    app.relax_for_client("Test", "memo.file");
    let call = app.mcp_call("memo.file", json!({ "memo": 1 }));
    app.answer_card(Answer::Deny);
    app.settle();
    assert!(call.result().is_error());
    assert_eq!(Shared::<Post>::of_app().get().ran, 0);
}

#[test]
fn cards_are_shown_one_at_a_time_the_oldest_first() {
    let mut app = memos();
    let (first, second) = (rename(&mut app, "Trip"), rename(&mut app, "Songs"));
    assert_eq!(app.cards().len(), 1);
    assert!(card(&mut app).text.contains("Trip"));
    // The app's own work takes its turn apart from the client's.
    app.hear_app(FromApp::Marks { left: vec![mark(1)], ended: Vec::new() });
    app.hear_app(ask(1, None, vec![1]));
    app.hear_app(ask(2, None, vec![1]));
    assert_eq!(app.cards().len(), 2);
    app.answer_card(Answer::Deny);
    assert!(first.result().is_error() && !second.is_done());
    let clients: Vec<bool> = app.cards().iter().map(|card| card.client.is_some()).collect();
    assert_eq!(clients, [true, false, true]);
}

fn mark(number: u64) -> Mark {
    Mark {
        number,
        item: "Trip".to_owned(),
        by: By::Client { name: "Test".to_owned() },
        action: "memo.rename".to_owned(),
        at: 0,
    }
}

/// What the app says to have the person asked whether it may send what
/// `marks` are on.
fn ask(ask: u64, follows: Option<u64>, marks: Vec<u64>) -> FromApp {
    let held = Held::Marked { wants: Wants::Send, address: None, marks };
    FromApp::Ask(Ask { ask, follows, held })
}

#[test]
fn no_card_is_about_a_mark_or_a_call_that_the_service_does_not_know() {
    let mut app = memos();
    assert_eq!(app.card(), None);
    app.hear_app(FromApp::Marks { left: vec![mark(1)], ended: Vec::new() });
    app.hear_app(ask(1, None, vec![1, 2]));
    app.hear_app(ask(2, None, Vec::new()));
    let client = |number| Client { number, name: "Test".to_owned(), app: None, key: "7f".into() };
    let link = |ask, client, call| {
        let held = Held::Link { client, call, address: "https://example.org/".to_owned() };
        FromApp::Ask(Ask { ask, follows: None, held })
    };
    let _call = rename(&mut app, "Trip");
    app.answer_card(Answer::Allow);
    app.hear_app(link(3, client(1), 2));
    app.hear_app(link(4, client(2), 1));
    assert_eq!(app.cards().len(), 1, "the call's own");
    app.hear_app(link(5, client(1), 1));
    assert_eq!(card(&mut app).text, "https://example.org/");
}

#[test]
fn a_card_that_changes_at_each_yes_is_not_asked_for_without_end() {
    let mut app = memos();
    assert_eq!(app.card(), None);
    app.hear_app(FromApp::Marks { left: vec![mark(1)], ended: Vec::new() });
    for number in 1..=10 {
        app.hear_app(ask(number, (number > 1).then_some(number - 1), vec![1]));
        if app.card().is_none() {
            break;
        }
        app.answer_card(Answer::Allow);
    }
    assert_eq!(app.cards().len(), 4, "the first and three after a yes");
}

#[test]
fn a_service_that_starts_again_knows_none_of_the_calls_of_before() {
    let mut app = memos();
    app.relax_for_client("Test", "memo.file");
    let first = app.mcp_call("memo.file", json!({ "memo": 1 }));
    assert_eq!(card(&mut app).command, "post.empty-tray");
    app.restart_service();
    app.settle();
    assert!(first.result().is_error());
    assert_eq!(app.card(), None, "what the call held was refused");

    // This one has the number of the first.
    let second = app.mcp_call("memo.file", json!({ "memo": 1 }));
    assert_eq!(card(&mut app).command, "post.empty-tray");
    app.answer_card(Answer::Allow);
    app.settle();
    assert!(second.result().is_ok(), "{}", second.result().text());
    assert_eq!(Shared::<Post>::of_app().get().ran, 1);
}

#[test]
fn a_restart_ends_the_calls_that_were_open() {
    let mut app = memos();
    let call = rename(&mut app, "Trip");
    let mut app = app.restarted(Ending::Quit, on_screen());
    assert_eq!(app.card(), None);
    assert_eq!(call.result().text(), "The app stopped.");
}

#[test]
fn a_command_that_cannot_run_answers_with_the_app_s_reason() {
    let mut app = memos();
    app.relax_for_client("Test", "post.send");
    let call = app.mcp_call("post.send", json!({}));
    app.settle();
    assert_eq!(call.result().text(), "There is no network.");
}

#[test]
fn a_command_for_the_person_alone_is_not_offered() {
    let mut app = memos();
    let call = app.mcp_call("memo.locked", json!({}));
    assert!(call.result().text().starts_with("No app or action by that name"));
}

#[test]
fn a_call_that_is_given_up_ends_the_work_it_started() {
    let mut app = memos();
    app.relax_for_client("Test", "memo.import");
    let call = app.mcp_call("memo.import", json!({}));
    assert!(!call.is_done());
    assert!(!call.progress().is_empty());
    call.cancel();
    app.settle();
    assert_eq!(call.result().text(), "The app stopped this work.");
    assert_eq!(Memos::title(9), None);
}

// The work is asked about, and the test still fails for it: the command that
// left the mark does not say that what it changes can be sent.
#[test]
#[should_panic(expected = "leaves it out of its `uses`")]
fn work_that_meets_a_client_s_mark_has_a_card_that_names_the_change() {
    let mut app = memos();
    app.relax_for_client("Test", "memo.rename");
    let _call = rename(&mut app, "Trip");
    app.settle();
    let (runtime, _) = app.runtime();
    let share = MemoCommand::Share { memo: MemoId(1) };
    runtime.send(Memos::address(), Box::new(share), Origin::App);
    let card = card(&mut app);
    assert_eq!((card.command.as_str(), card.client.as_deref()), ("memo.rename", None));
    assert!(card.text.contains("Trip, which Test changed through"), "{}", card.text);
    app.answer_card(Answer::Allow);
    assert_eq!(Shared::<Post>::of_app().get().ran, 1);
}

#[derive(Stored, Clone, Debug, Default)]
#[stored(name = "outbox")]
struct Outbox {
    drafts: BTreeMap<u64, String>,
    sent: u32,
}

#[derive(Commands)]
#[commands(model = Outbox, prefix = "outbox")]
enum OutboxCommand {
    /// Writes a draft.
    #[command(local)]
    Write { draft: u64, text: String },
    /// Sends a draft, as the person or a timer does.
    #[command(uses("network.outbound"))]
    Send { draft: u64 },
    /// Opens the outbox's help.
    #[command(view, uses("link.open"))]
    Help,
}

impl Model for Outbox {
    type Command = OutboxCommand;

    fn declare(d: &mut crate::Declare<Outbox>) {
        d.reports_touched().queries();
    }

    fn run(&mut self, command: OutboxCommand, cx: &mut ModelCx<Outbox>) {
        match command {
            OutboxCommand::Write { draft, text } => {
                self.drafts.insert(draft, text);
                cx.touched(draft);
            }
            OutboxCommand::Send { draft } => {
                cx.sending_from(&Shared::<Outbox>::of_app(), &draft);
                self.sent += 1;
            }
            OutboxCommand::Help => {
                cx.open_url(&Url::parse("https://help.example/outbox").expect("an address"));
            }
        }
    }
}

#[queries]
impl Outbox {
    /// Every draft's text, which is the person's own.
    #[query(sensitive)]
    fn all(&self) -> Vec<String> {
        self.drafts.values().cloned().collect()
    }

    /// The text of a draft, which is the person's own.
    #[query(sensitive)]
    fn read(&self, draft: u64) -> Option<String> {
        self.drafts.get(&draft).cloned()
    }
}

struct Window;

#[derive(Commands)]
#[commands(component = Window, prefix = "outbox-window")]
enum WindowCommand {
    /// Does nothing.
    #[command(view)]
    Look,
}

impl Component for Window {
    type Command = WindowCommand;

    fn view(&self) -> Element<WindowCommand> {
        col![text(Text::verbatim("Outbox"))]
    }

    fn run(&mut self, WindowCommand::Look: WindowCommand, _cx: &mut Cx<Window>) {}
}

fn outbox() -> App {
    let app = App::new("org.example.outbox").stored::<Outbox>();
    app.window(|| crate::window::Window::new(Window))
}

#[test]
fn a_query_of_the_person_s_own_content_waits_for_a_card() {
    let mut app = TestApp::new(outbox());
    app.run(OutboxCommand::Write { draft: 3, text: "Friday".into() });
    let call = app.mcp_call("outbox.read", json!({ "draft": 3 }));
    let card = card(&mut app);
    assert!(card.client.as_deref().is_some_and(|line| line.contains("read from")));
    assert!(card.relaxable && !call.is_done());
    app.answer_card(Answer::Allow);
    app.settle();
    assert_eq!(call.result().structured(), Some(&json!("Friday")));
}

#[test]
#[should_panic(expected = "leaves it out of its `uses`")]
fn a_restart_keeps_a_client_s_mark_and_tells_it_again() {
    let mut app = TestApp::new(outbox());
    app.relax_for_client("Test", "outbox.write");
    let _call = app.mcp_call("outbox.write", json!({ "draft": 3, "text": "Plans" }));
    app.settle();
    let mut app = app.restarted(Ending::Quit, outbox());
    assert_eq!(app.marks::<Outbox>().len(), 1);
    let (runtime, _) = app.runtime();
    let to = crate::ids::Address::Model(Shared::<Outbox>::of_app().id());
    runtime.send(to, Box::new(OutboxCommand::Send { draft: 3 }), Origin::App);
    let card = card(&mut app);
    assert_eq!(card.command, "outbox.write");
    assert!(card.text.contains("which Test changed through"), "{}", card.text);
    app.answer_card(Answer::Allow);
    app.settle();
}

#[test]
fn a_random_run_asks_queries_by_their_ids_and_answers_their_cards() {
    let mut app = TestApp::new(outbox());
    let (failure, steps) = steps_of(&mut app, Explore::steps(60).seed(2).client(100));
    assert_eq!(failure, None);
    let asks = |step: &Step| matches!(step, Step::Query { id, .. } if id == "outbox.all");
    assert!(steps.iter().any(asks), "{steps:?}");
    assert!(steps.iter().any(|step| matches!(step, Step::Answer(_))), "{steps:?}");
}

/// Says which app it is called for, after work of its own.
struct Guests;

#[derive(Commands)]
#[commands(model = Guests, prefix = "guest")]
enum GuestCommand {
    /// Says which app the caller is.
    #[command(view, returns = String)]
    Ask,
    /// The work is done.
    #[command(internal)]
    Worked(u32),
}

impl Model for Guests {
    type Command = GuestCommand;

    fn run(&mut self, command: GuestCommand, cx: &mut ModelCx<Guests>) {
        match command {
            GuestCommand::Ask => drop(cx.spawn(async { 1_u32 }, GuestCommand::Worked)),
            GuestCommand::Worked(_) => {
                let app = cx.client_app().map(|app| format!("{} by {}", app.id, app.key));
                cx.reply(app.unwrap_or_default());
            }
        }
    }
}

#[test]
fn a_command_knows_which_app_the_client_is_however_many_steps_away() {
    let app = App::new("org.example.guests").model(Guests);
    let mut app = TestApp::new(app.window(|| crate::window::Window::new(Window)));
    let mut said = |of: Option<(&str, &str)>| {
        app.client_is_app(of);
        let call = app.mcp_call("guest.ask", json!({}));
        app.settle();
        call.result().structured().cloned()
    };
    assert_eq!(said(None), Some(json!("")));
    assert_eq!(said(Some(("org.example.agent", "K"))), Some(json!("org.example.agent by K")));
}

/// Values that need a question each time are asked about each time, also after
/// the person chose that the command need not be.
#[test]
fn a_call_that_its_values_make_stricter_is_asked_about_each_time() {
    let mut app = memos();
    app.relax_for_client("Test", "memo.rename");
    rename(&mut app, "Plain");
    assert_eq!(app.card(), None);
    rename(&mut app, "Diary");
    assert!(!card(&mut app).relaxable);
}
