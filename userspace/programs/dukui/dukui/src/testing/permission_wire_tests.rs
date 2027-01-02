// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A permission is asked for through the window server, after what the
//! person does alone, and the app hears what it says of each.

use std::cell::RefCell;

use dukui_platform::Event;
use dukui_platform::permissions::{Outcome, Permission, State};

use self::Meeting::{Control, Share, Told};
use super::TestApp;
use crate::access::Role;
use crate::permission::{Asker, PermissionService, Permissions, SystemService};
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Origin, PermissionKind,
    PermissionRequest, PermissionState, Text, button, col, system, text,
};

const SCREEN: &str = "screen.capture";
const CONTROL: &str = "input.control";

thread_local! {
    static HEARD: RefCell<Vec<(&'static str, PermissionState)>> = const { RefCell::new(Vec::new()) };
}

fn heard() -> Vec<(&'static str, PermissionState)> {
    HEARD.take()
}

#[derive(Clone, Debug, PartialEq)]
enum Meeting {
    /// Shares the screen, for this reason.
    Share(&'static str),
    Control,
    Told(&'static str, PermissionState),
}

impl Commands for Meeting {
    fn id(&self) -> &'static str {
        match self {
            Share(_) => "meeting.share",
            Control => "meeting.control",
            Told(..) => "meeting.told",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(self.id()))
    }
}

struct Call {
    why: &'static str,
}

impl Component for Call {
    type Command = Meeting;

    fn view(&self) -> Element<Meeting> {
        let screen = format!("{:?}", system::permission(PermissionKind::ScreenCapture));
        col![text(Text::data(&screen)), button(Share(self.why)), button(Control)].into_element()
    }

    fn run(&mut self, command: Meeting, cx: &mut Cx<Call>) {
        let why = |why: &str| Text::data(why);
        match command {
            Share(reason) => {
                let request = PermissionRequest::screen_capture().reason(why(reason));
                cx.request_permission(request, |state| Told(SCREEN, state));
            }
            Control => {
                let request = PermissionRequest::input_control().reason(why("Ben helps you."));
                cx.request_permission(request, |state| Told(CONTROL, state));
            }
            Told(name, state) => HEARD.with_borrow_mut(|heard| heard.push((name, state))),
        }
    }
}

/// The app, as it runs on a Dukovo that has said nothing yet.
fn meeting(why: &'static str) -> TestApp {
    heard();
    let mut app = TestApp::showing(Call { why });
    app.settle();
    app.engine_mut().host.runtime_mut().permissions = Permissions::new(Box::new(SystemService));
    app
}

/// What the window server was asked, each with its reason.
fn asked(app: &mut TestApp) -> Vec<(String, String)> {
    app.engine_mut().host.platform_mut().permissions_asked().to_vec()
}

fn question(name: &str, why: &str) -> (String, String) {
    (name.to_owned(), why.to_owned())
}

/// The window server says that `name` stands at `state`.
fn stands(app: &mut TestApp, name: &str, state: State) {
    says(app, [Permission::Stands { permission: name.into(), state }]);
}

/// The window server says that the question for `name` came to `outcome`.
fn came_to(app: &mut TestApp, name: &str, outcome: Outcome) {
    says(app, [Permission::Answered { permission: name.into(), outcome }]);
}

fn says<const N: usize>(app: &mut TestApp, told: [Permission; N]) {
    let platform = app.engine_mut().host.platform_mut();
    told.into_iter().for_each(|told| platform.push(Event::Permission(told)));
    app.settle();
}

/// `name` was decided at `state`, as the window server tells it.
fn decided(app: &mut TestApp, name: &str, state: State) {
    let permission = || name.to_owned();
    let stands = Permission::Stands { permission: permission(), state };
    let answered = Permission::Answered { permission: permission(), outcome: Outcome::Decided };
    says(app, [stands, answered]);
}

#[test]
fn a_press_asks_the_window_server_and_each_answer_reaches_the_app() {
    let answers = [
        (State::Granted, PermissionState::Granted),
        (State::GrantedOnce, PermissionState::GrantedOnce),
        (State::Denied, PermissionState::Denied),
    ];
    for (said, state) in answers {
        let mut app = meeting("So Ben sees it.");
        app.click(Role::Button, "meeting.share");
        assert_eq!(asked(&mut app), [question(SCREEN, "So Ben sees it.")]);
        assert_eq!(heard(), [], "nobody answered yet");
        decided(&mut app, SCREEN, said);
        assert_eq!(heard(), [(SCREEN, state)]);
        app.find(Role::Label, &format!("{state:?}"));
        // Asked once: from then on the app hears where it stands.
        app.click(Role::Button, "meeting.share");
        assert_eq!(asked(&mut app).len(), 1);
        assert_eq!(heard(), [(SCREEN, state)]);
    }
}

#[test]
fn a_question_that_was_not_put_reads_not_asked_and_the_next_press_asks_again() {
    let mut app = meeting("So Ben sees it.");
    for outcome in [Outcome::NotNow, Outcome::NoApp] {
        app.click(Role::Button, "meeting.share");
        came_to(&mut app, SCREEN, outcome);
        assert_eq!(heard(), [(SCREEN, PermissionState::NotAsked)], "{outcome:?}");
    }
    assert_eq!(asked(&mut app).len(), 2);
}

#[test]
fn nothing_but_the_person_s_own_command_asks() {
    for origin in [Origin::App, Origin::client("Terminal")] {
        let mut app = meeting("So Ben sees it.");
        app.send_as(Share("So Ben sees it."), origin.clone());
        app.settle();
        assert_eq!(asked(&mut app), [], "{origin:?}");
        assert_eq!(heard(), [(SCREEN, PermissionState::NotAsked)], "{origin:?}");
    }
}

#[test]
fn what_is_taken_back_while_the_app_runs_is_read_at_once() {
    let mut app = meeting("So Ben sees it.");
    stands(&mut app, SCREEN, State::Granted);
    app.find(Role::Label, "Granted");
    stands(&mut app, SCREEN, State::Denied);
    app.find(Role::Label, "Denied");
    // A name of a later system is none of the app's.
    stands(&mut app, "screen.glasses", State::Granted);
    assert_eq!(heard(), [], "nothing asked");
}

#[test]
fn questions_go_one_at_a_time_and_an_answer_is_for_its_own() {
    let mut app = meeting("So Ben sees it.");
    app.click(Role::Button, "meeting.share");
    app.click(Role::Button, "meeting.control");
    assert_eq!(asked(&mut app), [question(SCREEN, "So Ben sees it.")]);
    came_to(&mut app, CONTROL, Outcome::Decided);
    assert_eq!(heard(), [], "nothing was asked for control");
    decided(&mut app, SCREEN, State::Denied);
    assert_eq!(heard(), [(SCREEN, PermissionState::Denied)]);
    assert_eq!(asked(&mut app)[1..], [question(CONTROL, "Ben helps you.")]);
    came_to(&mut app, CONTROL, Outcome::NotNow);
    assert_eq!(heard(), [(CONTROL, PermissionState::NotAsked)]);
}

#[test]
fn a_reason_goes_as_one_line_of_no_more_than_the_window_server_quotes() {
    const LONG: &str = "So\nBen \u{202e}sees it, and sees it, and sees it, and sees it, and sees \
                        it, and sees it, and sees it, and sees it, and sees it, and sees it, and \
                        sees it, and sees it, and sees it, and sees it, and sees it, and sees it, \
                        and sees it, and sees it, and sees it, and sees it, and sees it, and sees \
                        it, and sees it, and sees it, and sees it, and sees it, and sees it, and \
                        sees it, and sees it, and sees it, and sees it, and sees it, and sees it.";
    let mut app = meeting(LONG);
    app.click(Role::Button, "meeting.share");
    let (_, reason) = asked(&mut app).remove(0);
    assert!(LONG.len() > 400 && reason.len() <= 400, "{} bytes", reason.len());
    assert!(reason.starts_with("So Ben \\u{202e}sees it"), "{reason}");
}

#[test]
#[should_panic(expected = "with an empty reason")]
fn an_empty_reason_is_the_app_s_bug_and_not_sent() {
    meeting(" \n").click(Role::Button, "meeting.share");
}

#[test]
#[should_panic(expected = "permission_wire_tests.rs")]
fn a_permission_that_the_manifest_does_not_name_is_told_by_the_line_that_asks() {
    let mut app = meeting("So Ben sees it.");
    app.click(Role::Button, "meeting.control");
    came_to(&mut app, CONTROL, Outcome::Undeclared);
}

#[test]
fn a_window_server_that_ends_leaves_no_question_open() {
    let mut app = meeting("So Ben sees it.");
    app.click(Role::Button, "meeting.share");
    app.end_window_server();
    app.settle();
    assert_eq!(heard(), [(SCREEN, PermissionState::NotAsked)]);
    app.start_window_server();
    app.settle();
    app.click(Role::Button, "meeting.share");
    // The new one was asked nothing before.
    assert_eq!(asked(&mut app), [question(SCREEN, "So Ben sees it.")]);
    decided(&mut app, SCREEN, State::Granted);
    assert_eq!(heard(), [(SCREEN, PermissionState::Granted)]);
}

#[test]
fn what_nothing_of_the_system_asks_for_is_answered_as_it_stands() {
    let _app = meeting("So Ben sees it.");
    assert_eq!(system::permission(PermissionKind::Notifications), PermissionState::Granted);
    for kind in [PermissionKind::Camera, PermissionKind::Fonts] {
        assert_eq!(system::permission(kind), PermissionState::NotAsked);
        assert_eq!(SystemService.asker(kind), Asker::Nobody, "{kind:?} would ask for nothing");
    }
}

#[test]
fn each_kind_has_the_name_that_a_manifest_gives_it() {
    for kind in PermissionKind::ALL {
        assert_eq!(PermissionKind::of_name(kind.name()), Some(kind));
    }
    assert_eq!(PermissionKind::ScreenCapture.name(), SCREEN);
    assert_eq!(PermissionKind::InputControl.name(), CONTROL);
    assert_eq!(PermissionKind::of_name("screen"), None);
}
