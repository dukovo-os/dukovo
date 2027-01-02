// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An administrator's work, by a page of Settings for the SSH server.

use dukui::access::Role;
use dukui::command::uses;
use dukui::prelude::*;
use dukui::testing::{AdministratorQuestion, TestApp};
use dukui::{AdministratorPlan, AdministratorsWork, NotAdministered, ServiceAct, UnlockedPage};

#[derive(Default)]
struct Server {
    says: Option<Text>,
}

#[derive(Commands)]
enum ServerCommand {
    /// Starts the server again.
    #[command(uses(uses::SYSTEM_ELEVATE))]
    Restart,
    #[command(internal)]
    Came(Result<(), NotAdministered>),
    #[command(internal)]
    Found(Result<Vec<AdministratorsWork>, NotAdministered>),
}

// ANCHOR: AdministratorPlan
// ANCHOR: ServiceAct
/// The system's question is made of this, and nothing else is done.
fn restart() -> AdministratorPlan {
    AdministratorPlan::service("sshd", ServiceAct::Restart)
}
// ANCHOR_END: ServiceAct
// ANCHOR_END: AdministratorPlan

// ANCHOR: NotAdministered
/// What the person is told. They know that they said no.
fn not_done(why: &NotAdministered) -> Option<Text> {
    match why {
        NotAdministered::Canceled => None,
        why => Some(why.reason()),
    }
}
// ANCHOR_END: NotAdministered

// ANCHOR: AdministratorsWork
/// Whether the server is being started again, as a window before this asked.
fn goes_on(work: &[AdministratorsWork]) -> bool {
    work.iter().any(|work| work.plan == restart() && work.came.is_none())
}
// ANCHOR_END: AdministratorsWork

impl Component for Server {
    type Command = ServerCommand;

    fn start(&self, cx: &mut Cx<Self>) {
        cx.administrators_work(ServerCommand::Found);
    }

    fn view(&self) -> Element<ServerCommand> {
        col![button(ServerCommand::Restart), self.says.clone().map(text)].padding(Space::Margin)
    }

    fn run(&mut self, command: ServerCommand, cx: &mut Cx<Self>) {
        match command {
            ServerCommand::Restart => {
                cx.as_administrator(restart(), ServerCommand::Came);
            }
            ServerCommand::Came(Ok(())) => self.says = Some(t!("server-restarted")),
            ServerCommand::Came(Err(why)) => self.says = not_done(&why),
            ServerCommand::Found(Ok(work)) if goes_on(&work) => {
                self.says = Some(t!("server-goes-on"));
            }
            ServerCommand::Found(_) => {}
        }
    }
}

/// A page of settings for everyone, which opens locked.
#[derive(Default)]
struct Clock {
    page: Option<UnlockedPage>,
}

#[derive(Commands)]
enum ClockCommand {
    /// Has an administrator unlock the page.
    #[command(uses(uses::SYSTEM_ELEVATE), not_scriptable)]
    Unlock,
    #[command(internal)]
    Unlocked(Carried<Result<UnlockedPage, NotAdministered>>),
    /// Locks the page.
    Lock,
}

// ANCHOR: UnlockedPage
impl Clock {
    fn unlock(&self, cx: &mut Cx<Self>) {
        cx.unlock_page("date-and-time", |page| ClockCommand::Unlocked(Carried::new(page)));
    }

    /// Keeps the page unlocked until the system locks it, or this drops it.
    fn unlocked(&mut self, page: UnlockedPage, cx: &mut Cx<Self>) {
        cx.spawn(page.locked(), |()| ClockCommand::Lock).latest("page");
        self.page = Some(page);
    }
}
// ANCHOR_END: UnlockedPage

impl Component for Clock {
    type Command = ClockCommand;

    fn view(&self) -> Element<ClockCommand> {
        let is_open = self.page.is_some();
        button(if is_open { ClockCommand::Lock } else { ClockCommand::Unlock }).into_element()
    }

    fn run(&mut self, command: ClockCommand, cx: &mut Cx<Self>) {
        match command {
            ClockCommand::Unlock => self.unlock(cx),
            ClockCommand::Unlocked(page) => {
                if let Ok(page) = page.into_inner() {
                    self.unlocked(page, cx);
                }
            }
            ClockCommand::Lock => self.page = None,
        }
    }
}

fn app() -> TestApp {
    TestApp::new(App::new("org.example.server").window(Server::default))
}

#[test]
fn a_page_stays_unlocked_until_its_button_or_the_system_locks_it() {
    let mut app = TestApp::new(App::new("org.example.clock").window(Clock::default));
    for lock in [|app: &mut TestApp| app.click(Role::Button, "Lock"), TestApp::lock_page] {
        app.click(Role::Button, "Change these settings…");
        let page = AdministratorQuestion::Page("date-and-time".into());
        assert_eq!(app.administrator_question(), Some(page));
        app.answer_page(Ok(()));
        assert!(app.is_page_unlocked());
        lock(&mut app);
        app.expect(Role::Button, "Change these settings…");
        assert!(!app.is_page_unlocked());
    }
}

#[test]
fn the_server_starts_again_once_an_administrator_says_yes() {
    let mut app = app();
    app.click(Role::Button, "Restart the server");
    let asked = AdministratorQuestion::Plan { plan: restart(), client: None };
    assert_eq!(app.administrator_question(), Some(asked));
    app.answer_plan(Ok(()));
    app.expect(Role::Label, "The server runs again.");
}

#[test]
fn a_no_says_nothing_and_another_reason_is_said() {
    assert_eq!(not_done(&NotAdministered::Canceled), None);
    let mut app = app();
    app.click(Role::Button, "Restart the server");
    app.answer_plan(Err(NotAdministered::NotAdministrator));
    app.expect(Role::Label, "Only an administrator can change this.");
}

#[test]
fn a_window_that_opens_later_says_that_the_work_goes_on() {
    let mut app = app();
    app.set_administrators_work(vec![AdministratorsWork { plan: restart(), came: None }]);
    app.expect(Role::Label, "The server is starting again.");
}
