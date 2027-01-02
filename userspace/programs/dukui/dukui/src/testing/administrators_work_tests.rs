// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A page of settings that has an administrator's work done, with a test's
//! administrator (ADR 1272).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde::Deserializer;

use super::{AdministratorQuestion, TestApp, json};
use crate::access::Role;
use crate::command::uses;
use crate::element::{Element, IntoElement};
use crate::{
    ActsOn, AdministratorPlan, AdministratorsWork, App, Attributes, Carried, CommandState,
    Commands, Component, Cx, Model, ModelCommands, ModelCx, NotAdministered, Origin, Reason,
    ServiceAct, Text, UnlockedPage, Url, button, col, text,
};

#[derive(Default)]
struct Page {
    said: String,
    /// How many commands that say their plan ran.
    ran: usize,
}

#[derive(Clone, Debug, PartialEq)]
enum Set {
    /// Restarts a service, and says in its `uses` that it asks.
    Restart,
    /// The same, and does not say so.
    Quietly,
    /// The same, in a chain of the app's own.
    Later,
    /// Restarts it for a client on the yes to the trusted prompt alone.
    Whole,
    /// The same, and then has another plan done than the one it said.
    Otherwise,
    /// Says a plan, and does not say in its `uses` that it asks.
    Unsaid,
    Came(Result<(), NotAdministered>),
    Found(Result<Vec<AdministratorsWork>, NotAdministered>),
    Stop,
    /// Stops it, and reads something on a thread of its own.
    StopAndRead,
    Read(()),
}

impl Commands for Set {
    fn id(&self) -> &'static str {
        match self {
            Set::Restart => "set.restart",
            Set::Quietly => "set.quietly",
            Set::Later => "set.later",
            Set::Whole => "set.whole",
            Set::Otherwise => "set.otherwise",
            Set::Unsaid => "set.unsaid",
            Set::Came(_) => "set.came",
            Set::Found(_) => "set.found",
            Set::Stop => "set.stop",
            Set::StopAndRead => "set.stop-and-read",
            Set::Read(()) => "set.read",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Set::Restart | Set::Whole | Set::Otherwise => {
                Attributes::new().uses(&[uses::SYSTEM_ELEVATE]).long()
            }
            _ => Attributes::new(),
        }
    }

    fn read_args<'de, D: Deserializer<'de>>(id: &str, _: D) -> Option<Result<Set, D::Error>> {
        [Set::Whole, Set::Otherwise, Set::Unsaid].into_iter().find(|set| set.id() == id).map(Ok)
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Set::Restart => "Restart",
            Set::Quietly => "Quietly",
            Set::Later => "Later",
            Set::Whole => "Whole",
            Set::Otherwise => "Otherwise",
            Set::Unsaid => "Unsaid",
            Set::Stop => "Stop",
            Set::StopAndRead => "Stop and Read",
            Set::Came(_) | Set::Found(_) | Set::Read(()) => return None,
        }))
    }
}

fn plan() -> AdministratorPlan {
    AdministratorPlan::service("sshd", ServiceAct::Restart)
}

impl Component for Page {
    type Command = Set;

    fn start(&self, cx: &mut Cx<Page>) {
        cx.administrators_work(Set::Found);
    }

    fn view(&self) -> Element<Set> {
        let buttons = [Set::Restart, Set::Later, Set::Stop, Set::StopAndRead].map(button);
        let [restart, later, stop, reads] = buttons;
        let ran = text(format!("{} ran", self.ran));
        col![text(self.said.clone()), ran, restart, later, stop, reads].into_element()
    }

    fn acts_on(&self, command: &Set, on: &mut ActsOn) {
        if matches!(command, Set::Whole | Set::Otherwise | Set::Unsaid) {
            on.administrator(plan());
        }
    }

    fn run(&mut self, command: Set, cx: &mut Cx<Page>) {
        if matches!(command, Set::Whole | Set::Otherwise | Set::Unsaid) {
            self.ran += 1;
        }
        match command {
            Set::Restart | Set::Quietly | Set::Whole | Set::Unsaid => {
                cx.as_administrator(plan(), Set::Came).latest("set");
            }
            Set::Otherwise => {
                let other = AdministratorPlan::service("sshd", ServiceAct::Stop);
                cx.as_administrator(other, Set::Came).latest("set");
            }
            Set::Later => cx.run_apart(Set::Quietly),
            Set::Came(Ok(())) => self.said = "Done".into(),
            Set::Came(Err(why)) => self.said = cx.words(&why.reason()),
            Set::Found(Ok(work)) => {
                if let [.., last] = &work[..] {
                    let done = if last.came.is_some() { "ended" } else { "goes on" };
                    self.said = format!("{} found, the last {done}", work.len());
                }
            }
            Set::Found(Err(why)) => self.said = cx.words(&why.reason()),
            Set::Stop => cx.cancel("set"),
            Set::StopAndRead => {
                cx.cancel("set");
                cx.spawn_blocking(|| thread::sleep(Duration::from_millis(50)), Set::Read);
            }
            Set::Read(()) => {}
        }
    }
}

fn asked(client: Option<&str>) -> Option<AdministratorQuestion> {
    Some(AdministratorQuestion::Plan { plan: plan(), client: client.map(str::to_owned) })
}

#[test]
fn a_web_page_and_a_client_that_did_not_say_so_have_nobody_asked() {
    let page = Origin::page(&Url::parse("https://example.org").unwrap());
    for (command, origin) in [
        (Set::Restart, page.clone()),
        (Set::Quietly, page),
        (Set::Quietly, Origin::client("Terminal")),
    ] {
        let mut app = TestApp::showing(Page::default());
        app.send_as(command.clone(), origin);
        app.settle();
        assert_eq!(app.administrator_question(), None, "{command:?}");
        app.expect(Role::Label, "This app cannot change this.");
    }
}

#[test]
fn a_command_that_nobody_pressed_for_has_nobody_asked() {
    let mut app = TestApp::showing(Page::default());
    app.click(Role::Button, "Later");
    app.settle();
    assert_eq!(app.administrator_question(), None);
    app.expect(Role::Label, "The system could not ask you just now. Try again.");
}

#[test]
fn the_question_about_a_clients_call_names_the_client() {
    let mut app = TestApp::showing(Page::default());
    app.send_as(Set::Restart, Origin::client("Terminal"));
    app.settle();
    assert_eq!(app.administrator_question(), asked(Some("Terminal")));
    app.answer_plan(Err(NotAdministered::Canceled));
    app.expect(Role::Label, "Nothing was changed.");
}

#[test]
fn a_client_whose_command_says_its_plan_leads_to_the_trusted_prompt_alone() {
    let mut app = TestApp::showing(Page::default());
    let call = app.mcp_call("set.whole", json!({}));
    assert_eq!(app.administrator_question(), asked(Some("Test")));
    app.expect(Role::Label, "0 ran");
    assert!(!call.is_done());
    app.answer_plan(Ok(()));
    app.expect(Role::Label, "Done");
    assert_eq!(app.administrator_question(), None, "it is asked once");
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(app.cards(), []);
}

#[test]
fn after_a_no_at_the_trusted_prompt_the_command_does_not_run() {
    for (answer, heard) in [
        (NotAdministered::Canceled, "The person declined."),
        (NotAdministered::NotNow, "The system could not ask you just now. Try again."),
        (NotAdministered::NotAdministrator, "Only an administrator can change this."),
        (NotAdministered::Failed("no sshd".into()), "This was not changed: no sshd"),
    ] {
        let mut app = TestApp::showing(Page::default());
        let call = app.mcp_call("set.whole", json!({}));
        app.answer_plan(Err(answer));
        app.expect(Role::Label, "0 ran");
        assert_eq!(call.result().text(), heard);
    }
}

#[test]
fn the_trusted_prompt_goes_with_the_call_of_a_client_that_gives_it_up() {
    let mut app = TestApp::showing(Page::default());
    let call = app.mcp_call("set.whole", json!({}));
    assert_eq!(app.administrator_question(), asked(Some("Test")));
    call.cancel();
    app.settle();
    assert_eq!(app.administrator_question(), None);
    app.expect(Role::Label, "0 ran");
}

/// What an app does for a client with no window open.
#[derive(Default)]
struct Services {
    /// Whether the service is as the command would have it.
    is_so: Rc<Cell<bool>>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Serve {
    Restart,
    Came(Result<(), String>),
}

impl Commands for Serve {
    fn id(&self) -> &'static str {
        match self {
            Serve::Restart => "serve.restart",
            Serve::Came(_) => "serve.came",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Serve::Restart => Attributes::new().uses(&[uses::SYSTEM_ELEVATE]).long(),
            Serve::Came(_) => Attributes::new().internal(),
        }
    }

    fn read_args<'de, D: Deserializer<'de>>(id: &str, _: D) -> Option<Result<Serve, D::Error>> {
        (id == "serve.restart").then_some(Ok(Serve::Restart))
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Restart"))
    }
}

impl ModelCommands for Serve {
    type Model = Services;
}

impl Model for Services {
    type Command = Serve;

    fn command_state(&self, _: &Serve) -> CommandState {
        if self.is_so.get() {
            CommandState::unavailable(Text::verbatim("It is so."))
        } else {
            CommandState::available()
        }
    }

    fn acts_on(&self, command: &Serve, on: &mut ActsOn) {
        if *command == Serve::Restart {
            on.administrator(plan());
        }
    }

    fn run(&mut self, command: Serve, cx: &mut ModelCx<Services>) {
        match command {
            Serve::Restart => {
                cx.as_administrator(plan(), |came| {
                    Serve::Came(came.map_err(|why| why.reason().in_english()))
                });
            }
            Serve::Came(Ok(())) => {}
            Serve::Came(Err(why)) => cx.fail(Text::data(&why)),
        }
    }
}

#[test]
fn a_model_has_an_administrators_work_done_for_a_client_with_no_window() {
    let services = Services::default();
    let app = App::new("org.dukovo.test").model(services).window(Page::default);
    let mut app = TestApp::new(app);
    let call = app.mcp_call("serve.restart", json!({}));
    assert_eq!(app.administrator_question(), asked(Some("Test")));
    app.answer_plan(Ok(()));
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(app.administrator_question(), None, "it is asked once");
    let call = app.mcp_call("serve.restart", json!({}));
    app.answer_plan(Err(NotAdministered::Canceled));
    assert_eq!(call.result().text(), "The person declined.");
}

/// The command's state says by then that nothing is left to do, which is what
/// the client asked for and no refusal.
#[test]
fn a_command_runs_after_its_plan_is_done_though_nothing_is_left_to_do() {
    let services = Services::default();
    let is_so = Rc::clone(&services.is_so);
    let app = App::new("org.dukovo.test").model(services).window(Page::default);
    let mut app = TestApp::new(app);
    let call = app.mcp_call("serve.restart", json!({}));
    is_so.set(true);
    app.answer_plan(Ok(()));
    assert!(call.result().is_ok(), "{}", call.result().text());
    let call = app.mcp_call("serve.restart", json!({}));
    assert_eq!(call.result().text(), "It is so.");
    assert_eq!(app.administrator_question(), None);
}

#[test]
#[should_panic(expected = "a plan that is not the one its `acts_on` said")]
fn a_command_that_has_another_plan_done_than_it_said_is_a_fault_of_the_apps() {
    let mut app = TestApp::showing(Page::default());
    app.mcp_call("set.otherwise", json!({}));
    app.answer_plan(Ok(()));
}

#[test]
#[should_panic(expected = "its `uses` do not name system.elevate")]
fn a_command_that_says_a_plan_and_not_that_it_asks_is_a_fault_of_the_apps() {
    let mut app = TestApp::showing(Page::default());
    app.mcp_call("set.unsaid", json!({}));
}

#[test]
fn a_person_who_presses_for_a_command_that_says_its_plan_is_asked_as_ever() {
    let mut app = TestApp::showing(Page::default());
    app.send_as(Set::Whole, Origin::Person);
    app.settle();
    assert_eq!(app.administrator_question(), asked(None));
    app.answer_plan(Ok(()));
    app.expect(Role::Label, "Done");
}

#[test]
fn the_app_hears_each_answer() {
    let mut app = TestApp::showing(Page::default());
    for (answer, said) in [
        (Ok(()), "Done"),
        (Err(NotAdministered::Canceled), "Nothing was changed."),
        (Err(NotAdministered::NotNow), "The system could not ask you just now. Try again."),
        (
            Err(NotAdministered::PersonOnly),
            "An AI client cannot change this. Change it here yourself.",
        ),
        (Err(NotAdministered::NotAdministrator), "Only an administrator can change this."),
        (Err(NotAdministered::NotAllowed), "This app cannot change this."),
        (Err(NotAdministered::Gone), "The system did not answer, so this may not have changed."),
        (Err(NotAdministered::Failed("no sshd".into())), "This was not changed: no sshd"),
        (
            Err(NotAdministered::Partly("no clock".into())),
            "Only a part of this was changed: no clock",
        ),
    ] {
        app.click(Role::Button, "Restart");
        assert_eq!(app.administrator_question(), asked(None), "{said}");
        app.answer_plan(answer);
        app.expect(Role::Label, said);
        assert_eq!(app.administrator_question(), None, "it is answered once");
    }
}

#[test]
fn a_question_goes_with_the_task_that_waits_for_it() {
    let mut app = TestApp::showing(Page::default());
    app.click(Role::Button, "Restart");
    assert_eq!(app.administrator_question(), asked(None));
    app.click(Role::Button, "Stop");
    assert_eq!(app.administrator_question(), None);
}

#[test]
fn a_question_is_gone_before_the_threads_of_tasks_come_to_the_one_that_was_canceled() {
    let mut app = TestApp::showing(Page::default());
    app.click(Role::Button, "Restart");
    assert_eq!(app.administrator_question(), asked(None));
    // There are at most two of them. Each does nothing else for a while.
    let (held, holds) = mpsc::channel();
    let ends: Vec<_> = (0..2)
        .map(|_| {
            let (end, ended) = mpsc::channel::<()>();
            let held = held.clone();
            crate::pool::spawn_async(async move {
                let _ = held.send(());
                let _ = ended.recv();
            });
            end
        })
        .collect();
    holds.recv().unwrap();
    if crate::pool::cpu_count() >= 8 {
        holds.recv().unwrap();
    }
    // The test waits for what is read, and not for the threads.
    app.click(Role::Button, "Stop and Read");
    assert_eq!(app.administrator_question(), None);
    drop(ends);
}

#[test]
fn a_window_finds_the_work_that_one_before_it_began() {
    let mut app = TestApp::showing(Page::default());
    let of = |came| AdministratorsWork { plan: plan(), came };
    app.set_administrators_work(vec![of(Some(Ok(()))), of(None)]);
    app.settle();
    app.expect(Role::Label, "2 found, the last goes on");
}

/// A page that opens locked.
#[derive(Default)]
struct Locked {
    page: Option<UnlockedPage>,
    said: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Lock {
    Open,
    Close,
    Opened(Carried<Result<UnlockedPage, NotAdministered>>),
    Ended,
}

impl Commands for Lock {
    fn id(&self) -> &'static str {
        match self {
            Lock::Open => "lock.open",
            Lock::Close => "lock.close",
            Lock::Opened(_) => "lock.opened",
            Lock::Ended => "lock.ended",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Lock::Open => Attributes::new().uses(&[uses::SYSTEM_ELEVATE]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Lock::Open => "Change these settings",
            Lock::Close => "Lock",
            Lock::Opened(_) | Lock::Ended => return None,
        }))
    }
}

impl Component for Locked {
    type Command = Lock;

    fn view(&self) -> Element<Lock> {
        let lock = if self.page.is_some() { Lock::Close } else { Lock::Open };
        col![text(self.said.clone()), button(lock)].into_element()
    }

    fn run(&mut self, command: Lock, cx: &mut Cx<Locked>) {
        match command {
            Lock::Open => {
                cx.unlock_page("date-and-time", |page| Lock::Opened(Carried::new(page)));
            }
            Lock::Close => self.page = None,
            Lock::Opened(page) => match page.into_inner() {
                Ok(page) => {
                    cx.spawn(page.locked(), |()| Lock::Ended).latest("page");
                    self.page = Some(page);
                }
                Err(why) => self.said = cx.words(&why.reason()),
            },
            Lock::Ended => self.page = None,
        }
    }
}

fn unlocked() -> TestApp {
    let mut app = TestApp::showing(Locked::default());
    app.click(Role::Button, "Change these settings");
    let question = AdministratorQuestion::Page("date-and-time".into());
    assert_eq!(app.administrator_question(), Some(question));
    assert!(!app.is_page_unlocked(), "nobody said yes yet");
    app.answer_page(Ok(()));
    assert!(app.is_page_unlocked());
    app
}

#[test]
fn a_page_is_unlocked_until_the_app_drops_it_or_the_system_locks_it() {
    let mut app = unlocked();
    app.click(Role::Button, "Lock");
    app.settle();
    assert!(!app.is_page_unlocked());
    app.expect(Role::Button, "Change these settings");
    drop(app);
    let mut app = unlocked();
    app.lock_page();
    app.expect(Role::Button, "Change these settings");
}

#[test]
fn a_page_that_nobody_unlocks_stays_locked_and_says_why() {
    let mut app = TestApp::showing(Locked::default());
    app.click(Role::Button, "Change these settings");
    app.answer_page(Err(NotAdministered::Canceled));
    app.expect(Role::Label, "Nothing was changed.");
    app.expect(Role::Button, "Change these settings");
    assert!(!app.is_page_unlocked());
}

#[test]
fn a_clients_call_and_a_web_page_unlock_no_page() {
    let page = Origin::page(&Url::parse("https://example.org").unwrap());
    let person_only = "An AI client cannot change this. Change it here yourself.";
    for (origin, said) in
        [(Origin::client("Terminal"), person_only), (page, "This app cannot change this.")]
    {
        let mut app = TestApp::showing(Locked::default());
        app.send_as(Lock::Open, origin);
        app.settle();
        assert_eq!(app.administrator_question(), None);
        app.expect(Role::Label, said);
    }
}
