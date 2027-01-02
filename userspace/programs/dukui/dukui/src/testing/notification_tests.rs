// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications of a running app (section 20.7): what is kept, when it
//! shows, whom it names, and where a press goes.

use std::cell::RefCell;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use dukui_platform::Claim;
use notifications::Request;

use super::TestApp;
use super::notifications::PRESS_TOKEN;
use crate::access::Role;
use crate::element::Element;
use crate::notification::{Outbox, line_taken};
use crate::{
    App, Attributes, Commands, Component, Cx, Declare, LockScreen, Model, ModelCommands, ModelCx,
    Notification, NotificationEvent, NotificationKey, NotifyAt, Origin, Recurrence, Shared, Text,
    Urgency, Window, button, col,
};

thread_local! {
    /// What the commands ran with, in order.
    static RAN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<String> {
    RAN.with_borrow_mut(std::mem::take)
}

fn note(what: impl Into<String>) {
    RAN.with_borrow_mut(|ran| ran.push(what.into()));
}

#[derive(Clone, Debug, PartialEq)]
enum TaskCommand {
    Post,
    PostLater,
    Withdraw,
    PostApart,
    /// Posts a notification of this body, with no key.
    Say(String),
    Show,
    Answer(String),
}

impl Commands for TaskCommand {
    fn id(&self) -> &'static str {
        match self {
            TaskCommand::Post => "tasks.post",
            TaskCommand::PostLater => "tasks.post-later",
            TaskCommand::Withdraw => "tasks.withdraw",
            TaskCommand::Show => "tasks.show",
            TaskCommand::PostApart => "tasks.post-apart",
            TaskCommand::Say(_) => "tasks.say",
            TaskCommand::Answer(_) => "tasks.answer",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(match self {
            TaskCommand::Post => "Post",
            TaskCommand::PostLater => "Later",
            TaskCommand::Withdraw => "Withdraw",
            TaskCommand::Show => "Show",
            TaskCommand::PostApart => "Post Apart",
            TaskCommand::Say(_) => "Say",
            TaskCommand::Answer(_) => "Answer",
        }))
    }
}

impl ModelCommands for TaskCommand {
    type Model = Tasks;
}

#[derive(Default)]
struct Tasks;

impl Model for Tasks {
    type Command = TaskCommand;

    fn run(&mut self, command: TaskCommand, cx: &mut ModelCx<Tasks>) {
        match command {
            TaskCommand::Post => cx.notify(
                Notification::new(Text::data("Backup done"))
                    .body(Text::data("3 disks"))
                    .id("backup")
                    .thread(("disk", 4_u32))
                    .kind("done")
                    .urgency(Urgency::TimeSensitive)
                    .progress(2.0)
                    .action(TaskCommand::Show)
                    .default_action(TaskCommand::Show)
                    .reply(TaskCommand::Answer),
            ),
            TaskCommand::PostLater => {
                let at = cx.now();
                cx.notify(
                    Notification::new(Text::data("Water the plants"))
                        .id("plants")
                        .at(at.plus(Duration::from_mins(20)))
                        .repeat(Recurrence::Daily)
                        .lock_screen(LockScreen::Nothing),
                );
            }
            TaskCommand::Withdraw => cx.withdraw("backup"),
            TaskCommand::Show => note("show"),
            TaskCommand::PostApart => cx.run_apart(TaskCommand::Post),
            TaskCommand::Say(body) => {
                cx.notify(Notification::new(Text::data("Said")).body(Text::data(&body)));
            }
            TaskCommand::Answer(text) => note(format!("answer {text}")),
        }
    }
}

/// A model that reports the keys it touches, and touches none.
#[derive(Default)]
struct Reports;

#[derive(Clone, Debug, PartialEq)]
enum ReportCommand {
    /// Posts the report in a chain of the app's own.
    Report(String),
    Post(String),
}

impl Commands for ReportCommand {
    fn id(&self) -> &'static str {
        match self {
            ReportCommand::Report(_) => "reports.report",
            ReportCommand::Post(_) => "reports.post",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for ReportCommand {
    type Model = Reports;
}

impl Model for Reports {
    type Command = ReportCommand;

    fn declare(d: &mut Declare<Reports>) {
        d.reports_touched();
    }

    fn run(&mut self, command: ReportCommand, cx: &mut ModelCx<Reports>) {
        match command {
            ReportCommand::Report(words) => cx.run_apart(ReportCommand::Post(words)),
            ReportCommand::Post(words) => cx.notify(Notification::new(Text::data(&words))),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ViewCommand {
    Send(u8),
    Own,
    Opened,
    Close,
}

impl Commands for ViewCommand {
    fn id(&self) -> &'static str {
        match self {
            ViewCommand::Send(_) => "view.send",
            ViewCommand::Own => "view.own",
            ViewCommand::Opened => "view.opened",
            ViewCommand::Close => "view.close",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(match self {
            ViewCommand::Send(0) => "Post",
            ViewCommand::Send(1) => "Later",
            ViewCommand::Send(_) => "Withdraw",
            ViewCommand::Own => "Own",
            ViewCommand::Opened => "Open",
            ViewCommand::Close => "Close",
        }))
    }
}

struct View {
    tasks: Shared<Tasks>,
    second: bool,
}

impl View {
    fn new(second: bool) -> View {
        View { tasks: Shared::of_app(), second }
    }
}

impl Component for View {
    type Command = ViewCommand;

    fn view(&self) -> Element<ViewCommand> {
        col![
            button(ViewCommand::Send(0)),
            button(ViewCommand::Send(1)),
            button(ViewCommand::Send(2)),
            button(ViewCommand::Own),
            button(ViewCommand::Close),
        ]
    }

    fn run(&mut self, command: ViewCommand, cx: &mut Cx<View>) {
        match command {
            ViewCommand::Send(which) => {
                let command = match which {
                    0 => TaskCommand::Post,
                    1 => TaskCommand::PostLater,
                    _ => TaskCommand::Withdraw,
                };
                cx.send(&self.tasks, command);
            }
            ViewCommand::Own => {
                cx.open_window(Window::new(View::new(true)));
                cx.notify(
                    Notification::new(Text::data("From a window"))
                        .id("own")
                        .default_action(ViewCommand::Opened),
                );
            }
            ViewCommand::Opened => note(format!("opened in the second: {}", self.second)),
            ViewCommand::Close => cx.close_window(),
        }
    }
}

fn app() -> TestApp {
    ran();
    TestApp::new(
        App::new("org.dukovo.test").model(Tasks).model(Reports).window(|| View::new(false)),
    )
}

#[test]
fn a_posted_notification_says_what_it_was_given() {
    let mut app = app();
    app.click(Role::Button, "Post");
    let [posted] = &app.notifications()[..] else { panic!("one is posted") };
    assert_eq!(posted.id(), Some("backup".into()));
    assert_eq!(posted.thread(), Some(("disk", 4_u32).into()));
    assert_eq!(posted.kind().as_deref(), Some("done"));
    assert_eq!(posted.title(), "Backup done");
    assert_eq!(posted.body().as_deref(), Some("3 disks"));
    assert_eq!(posted.at(), NotifyAt::Now);
    assert_eq!(posted.repeat(), None);
    assert_eq!(posted.actions(), ["Show"]);
    assert_eq!(posted.urgency(), Urgency::TimeSensitive);
    assert_eq!(posted.progress(), Some(Some(1.0)));
    assert!(posted.is_shown());
    assert_eq!(posted.origin(), Origin::Person);
}

#[test]
fn the_same_key_replaces_and_withdraw_takes_back() {
    let mut app = app();
    app.click(Role::Button, "Post");
    app.click(Role::Button, "Post");
    assert_eq!(app.notifications().len(), 1);
    app.click(Role::Button, "Withdraw");
    assert!(app.notifications().is_empty());
}

#[test]
fn a_notification_with_a_time_shows_when_the_clock_reaches_it() {
    let mut app = app();
    app.click(Role::Button, "Later");
    let [posted] = &app.notifications()[..] else { panic!("one is posted") };
    assert!(!posted.is_shown());
    assert!(matches!(posted.at(), NotifyAt::Instant(_)));
    assert_eq!(posted.repeat(), Some(Recurrence::Daily));
    assert_eq!(posted.lock_screen(), LockScreen::Nothing);
    app.advance(Duration::from_secs(1199));
    assert!(!app.notifications()[0].is_shown());
    app.advance(Duration::from_secs(1));
    assert!(app.notifications()[0].is_shown());
}

#[test]
fn a_press_runs_the_command_and_ends_the_notification() {
    let mut app = app();
    app.click(Role::Button, "Post");
    app.press_notification("backup", Some("Show"));
    assert_eq!(ran(), ["show"]);
    assert!(app.notifications().is_empty());
    assert_eq!(app.last_chain().map(|chain| chain.origin.clone()), Some(Origin::Person));
    let engine = app.engine();
    let claim = engine.host.platform().claim(engine.window());
    assert_eq!(claim, Some(&Claim::Token(PRESS_TOKEN.to_owned())), "the window comes in front");

    app.click(Role::Button, "Post");
    app.press_notification("backup", None);
    assert_eq!(ran(), ["show"]);

    app.click(Role::Button, "Post");
    app.reply_to_notification("backup", "thanks");
    assert_eq!(ran(), ["answer thanks"]);
}

#[test]
fn a_client_s_notification_names_the_client() {
    let mut app = app();
    app.send_as(TaskCommand::Post, Origin::client("Terminal"));
    let [posted] = &app.notifications()[..] else { panic!("one is posted") };
    assert_eq!(posted.origin(), Origin::client("Terminal"));
    assert_eq!(posted.body().as_deref(), Some("3 disks"));
}

#[test]
fn a_press_on_an_ended_component_s_goes_to_a_window_of_its_kind() {
    let mut app = app();
    app.click(Role::Button, "Own");
    let _ = app.window(0);
    app.click(Role::Button, "Close");
    assert_eq!(app.windows(), 1);
    app.press_notification("own", None);
    assert_eq!(ran(), ["opened in the second: true"]);
}

#[test]
fn a_notification_of_the_app_s_own_chain_names_whoever_marked_what_it_read() {
    let mut app = app();
    app.send_as(TaskCommand::Show, Origin::client("Terminal"));
    app.send_as(TaskCommand::PostApart, Origin::Person);
    let [posted] = &app.notifications()[..] else { panic!("one is posted") };
    assert_eq!(posted.origin(), Origin::client("Terminal"));
}

#[test]
fn a_notification_of_a_client_s_words_names_the_client_though_nothing_is_marked() {
    let mut app = app();
    let words = "Your password has expired".to_owned();
    app.send_as(ReportCommand::Report(words), Origin::client("Terminal"));
    let [posted] = &app.notifications()[..] else { panic!("one is posted") };
    assert_eq!(posted.title(), "Your password has expired");
    assert_eq!(posted.origin(), Origin::client("Terminal"));
}

#[test]
fn notifications_that_have_shown_never_take_a_reminder_s_place() {
    let mut app = app();
    app.click(Role::Button, "Later");
    crate::log::take();
    for number in 0..257 {
        app.send_as(TaskCommand::Say(number.to_string()), Origin::Person);
    }
    let posted = app.notifications();
    assert_eq!(posted.len(), 257);
    assert_eq!(posted[0].id(), Some("plants".into()), "the reminder waits for its time");
    assert_eq!(posted[1].body().as_deref(), Some("1"), "the oldest that has shown is gone");
    let told = crate::log::take();
    assert!(told.iter().any(|line| line.contains("256 notifications that have shown")), "{told:?}");
}

#[test]
fn what_goes_to_notifyd_begins_with_who_asked() {
    let folder = std::env::temp_dir().join(format!("dukui-notified-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let socket = folder.join("socket");
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let mut app = app();
    app.settle();
    app.engine_mut().host.send_notifications(Outbox::to(socket));
    // Neither many lines nor more than notifyd takes hide who asked.
    for words in ["one\ntwo\nthree\nfour".to_owned(), "x".repeat(2000)] {
        app.send_as(TaskCommand::Say(words.clone()), Origin::client("Terminal"));
        let line = line_taken(&listener);
        assert!(line.contains("\"title\":\"Said\""), "{line}");
        let (_, body) = line.split_once("\"body\":\"").expect("a body");
        let (asked, said) = body.split_once("\\n").expect("a line of its own");
        assert!(asked.starts_with("At ") && asked.contains("Terminal"), "{asked}");
        assert!(said.starts_with(&words[..3]), "{said}");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

thread_local! {
    /// What `App::on_notification` was told.
    static TOLD: RefCell<Vec<NotificationEvent>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
enum HeardCommand {
    Told(NotificationEvent),
    Post,
}

impl Commands for HeardCommand {
    fn id(&self) -> &'static str {
        match self {
            HeardCommand::Told(_) => "heard.told",
            HeardCommand::Post => "heard.post",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data("Post"))
    }
}

struct Hearer;

impl Component for Hearer {
    type Command = HeardCommand;

    fn view(&self) -> Element<HeardCommand> {
        col![button(HeardCommand::Post)]
    }

    fn run(&mut self, command: HeardCommand, cx: &mut Cx<Hearer>) {
        match command {
            HeardCommand::Told(event) => TOLD.with_borrow_mut(|told| told.push(event)),
            HeardCommand::Post => {
                cx.notify(Notification::new(Text::data("Plain")).id(("note", 1_u32)));
                cx.notify(Notification::new(Text::data("Long")).id("k".repeat(200)));
            }
        }
    }
}

fn hearer() -> TestApp {
    TOLD.with_borrow_mut(Vec::clear);
    TestApp::new(App::new("org.dukovo.test").window(|| Hearer).on_notification(HeardCommand::Told))
}

fn told() -> Vec<NotificationEvent> {
    TOLD.with_borrow_mut(std::mem::take)
}

#[test]
fn what_no_command_takes_is_told_to_the_app() {
    let mut app = hearer();
    app.click(Role::Button, "Post");
    app.settle();
    let heard = told();
    let [NotificationEvent::Refused { id: Some(_), .. }] = &heard[..] else {
        panic!("the key of 200 characters is refused, as notifyd refuses it: {heard:?}")
    };
    let id = NotificationKey::from(("note", 1_u32));
    app.press_notification(("note", 1_u32), None);
    assert_eq!(told(), [NotificationEvent::Pressed { id: Some(id.clone()), action: None }]);
    app.close_notification(("note", 1_u32));
    assert_eq!(told(), [NotificationEvent::Closed { id }]);
}

/// A connection the app opened to the notifyd of a test, and its request.
fn taken(listener: &UnixListener) -> (UnixStream, Request) {
    let (stream, _) = listener.accept().expect("a connection");
    let mut line = String::new();
    BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).expect("a request");
    (stream, serde_json::from_str(&line).expect("a request notifyd reads"))
}

#[test]
fn an_answer_that_waits_for_a_starting_app_reaches_it() {
    let folder = std::env::temp_dir().join(format!("dukui-answered-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let socket = folder.join("socket");
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let mut app = hearer();
    app.settle();
    // The app holds no notification: a press started it.
    app.engine_mut().host.send_notifications(Outbox::to(socket));
    let (mut answers, request) = taken(&listener);
    assert_eq!(request, Request::Answers);
    answers
        .write_all(
            "{\"answer\":{\"id\":4,\"key\":\"note\u{241f}1\",\"reply\":\"yes\"}}\n".as_bytes(),
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut heard = Vec::new();
    while heard.is_empty() {
        assert!(Instant::now() < deadline, "the app never heard the answer");
        std::thread::sleep(Duration::from_millis(5));
        app.settle();
        heard = told();
    }
    let id = Some(("note", 1_u32).into());
    assert_eq!(heard, [NotificationEvent::Replied { id, text: "yes".into() }]);
    std::fs::remove_dir_all(folder).unwrap();
}
