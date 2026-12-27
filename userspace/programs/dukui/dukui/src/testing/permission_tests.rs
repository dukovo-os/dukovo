// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Permissions (section 20.4): their states in a view, the question the
//! person is asked, and the chains that never ask.

use std::cell::RefCell;

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::permission::{NoService, Permissions};
use crate::url::Url;
use crate::{
    App, Attributes, Commands, Component, Cx, Declare, Model, ModelCommands, ModelCx, Origin,
    PermissionKind, PermissionRequest, PermissionState, SettingsPage, Shared, Text, button, col,
    system, text,
};

thread_local! {
    /// The states the answers gave, each with the origin of its chain and
    /// what asked.
    static ANSWERED: RefCell<Vec<(&'static str, PermissionState, Origin)>> =
        const { RefCell::new(Vec::new()) };
}

fn answered() -> Vec<(&'static str, PermissionState, Origin)> {
    ANSWERED.with_borrow_mut(std::mem::take)
}

fn note(what: &'static str, state: PermissionState, origin: &Origin) {
    ANSWERED.with_borrow_mut(|answered| answered.push((what, state, origin.clone())));
}

/// Items a client may add, and a model that asks too.
#[derive(Default)]
struct Board;

#[derive(Clone, Debug, PartialEq)]
enum Pin {
    Add(u32),
    Locate,
    Located(PermissionState),
}

impl Commands for Pin {
    fn id(&self) -> &'static str {
        match self {
            Pin::Add(_) => "board.add",
            Pin::Locate => "board.locate",
            Pin::Located(_) => "board.located",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for Pin {
    type Model = Board;
}

impl Model for Board {
    type Command = Pin;

    fn declare(d: &mut Declare<Board>) {
        d.reports_touched();
    }

    fn run(&mut self, command: Pin, cx: &mut ModelCx<Board>) {
        match command {
            Pin::Add(item) => cx.touched(item),
            Pin::Locate => cx.request_permission(
                PermissionRequest::location()
                    .reason(Text::verbatim("Pins the note where you are.")),
                Pin::Located,
            ),
            Pin::Located(state) => note("location", state, &cx.origin().clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Scan {
    Start,
    Listen,
    /// Sends the item's photo, asking for the camera on the way.
    SendItem(u32),
    Settings,
    /// Opens a page of Settings and one of the manual.
    Pages,
    Answered(PermissionState),
    Listened(PermissionState),
}

impl Commands for Scan {
    fn id(&self) -> &'static str {
        match self {
            Scan::Start => "scan.start",
            Scan::Listen => "scan.listen",
            Scan::SendItem(_) => "scan.send-item",
            Scan::Settings => "scan.settings",
            Scan::Pages => "scan.pages",
            Scan::Answered(_) => "scan.answered",
            Scan::Listened(_) => "scan.listened",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(self.id()))
    }
}

struct Scanner;

impl Component for Scanner {
    type Command = Scan;

    fn view(&self) -> Element<Scan> {
        let camera = format!("Camera {:?}", system::permission(PermissionKind::Camera));
        col![
            text(Text::data(&camera)),
            button(Scan::Start),
            button(Scan::Listen),
            button(Scan::Settings),
        ]
        .into_element()
    }

    fn run(&mut self, command: Scan, cx: &mut Cx<Scanner>) {
        let camera =
            || PermissionRequest::camera().reason(Text::verbatim("Scanner reads the code."));
        match command {
            Scan::Start => cx.request_permission(camera(), Scan::Answered),
            Scan::Listen => cx.request_permission(
                PermissionRequest::microphone().reason(Text::verbatim("Scanner hears the code.")),
                Scan::Listened,
            ),
            Scan::SendItem(item) => {
                cx.sending_from(&Shared::<Board>::of_app(), &item);
                cx.request_permission(camera(), Scan::Answered);
            }
            Scan::Settings => cx.open_settings(SettingsPage::Permissions),
            Scan::Pages => {
                cx.open_settings("apps/documents");
                cx.open_manual("service.toml(5)");
            }
            Scan::Answered(state) => note("camera", state, &cx.origin().clone()),
            Scan::Listened(state) => note("microphone", state, &cx.origin().clone()),
        }
    }
}

fn scanner() -> TestApp {
    answered();
    let app = App::new("org.example.scanner").model(Board).window(|| Scanner);
    let mut test = TestApp::new(app);
    test.settle();
    test
}

fn question(kind: PermissionKind, reason: &str) -> Option<(PermissionKind, String)> {
    Some((kind, reason.to_owned()))
}

fn camera_question() -> Option<(PermissionKind, String)> {
    question(PermissionKind::Camera, "Scanner reads the code.")
}

#[test]
fn a_view_that_reads_a_permission_is_built_again_when_it_changes() {
    let mut test = scanner();
    test.find(Role::Label, "Camera NotAsked");
    for state in [PermissionState::Granted, PermissionState::Denied, PermissionState::Restricted] {
        test.set_permission(PermissionKind::Camera, state);
        test.find(Role::Label, &format!("Camera {state:?}"));
    }
    assert!(answered().is_empty(), "nothing asked");
}

#[test]
fn a_request_asks_with_the_apps_reason_and_the_answer_is_the_persons_chain() {
    let mut test = scanner();
    assert_eq!(test.permission_question(), None);
    test.click(Role::Button, "scan.start");
    assert_eq!(test.permission_question(), camera_question());
    assert!(answered().is_empty(), "no answer yet");
    test.answer_permission(PermissionState::GrantedOnce);
    assert_eq!(test.permission_question(), None);
    assert_eq!(answered(), [("camera", PermissionState::GrantedOnce, Origin::Person)]);
    test.find(Role::Label, "Camera GrantedOnce");
}

#[test]
fn the_keyboard_asks_and_the_person_is_asked_only_while_not_asked() {
    let mut test = scanner();
    test.press("Enter");
    assert_eq!(test.permission_question(), camera_question());
    test.answer_permission(PermissionState::Denied);
    answered();
    test.press("Enter");
    assert_eq!(test.permission_question(), None, "an app cannot nag");
    assert_eq!(answered(), [("camera", PermissionState::Denied, Origin::Person)]);
}

#[test]
fn a_question_put_off_answers_not_asked_and_is_asked_again() {
    let mut test = scanner();
    test.click(Role::Button, "scan.start");
    test.answer_permission(PermissionState::NotAsked);
    assert_eq!(answered(), [("camera", PermissionState::NotAsked, Origin::Person)]);
    test.click(Role::Button, "scan.start");
    assert_eq!(test.permission_question(), camera_question());
}

#[test]
fn one_question_is_asked_at_a_time_and_one_answer_serves_every_request_of_its_kind() {
    let mut test = scanner();
    test.click(Role::Button, "scan.start");
    test.click(Role::Button, "scan.listen");
    test.click(Role::Button, "scan.start");
    assert_eq!(test.permission_question(), camera_question());
    test.answer_permission(PermissionState::Granted);
    let granted = ("camera", PermissionState::Granted, Origin::Person);
    assert_eq!(answered(), [granted.clone(), granted]);
    let microphone = question(PermissionKind::Microphone, "Scanner hears the code.");
    assert_eq!(test.permission_question(), microphone);
    test.answer_permission(PermissionState::Denied);
    assert_eq!(answered(), [("microphone", PermissionState::Denied, Origin::Person)]);
}

#[test]
fn a_change_in_settings_answers_what_waits_and_leaves_the_other_question_open() {
    let mut test = scanner();
    test.click(Role::Button, "scan.start");
    test.click(Role::Button, "scan.listen");
    test.set_permission(PermissionKind::Microphone, PermissionState::Granted);
    assert_eq!(answered(), [("microphone", PermissionState::Granted, Origin::Person)]);
    assert_eq!(test.permission_question(), camera_question());
    test.set_permission(PermissionKind::Camera, PermissionState::Restricted);
    assert_eq!(answered(), [("camera", PermissionState::Restricted, Origin::Person)]);
    assert_eq!(test.permission_question(), None);
}

#[test]
fn a_client_and_a_page_are_answered_at_once_and_nothing_is_asked() {
    let page = Origin::page(&Url::parse("https://example.org/").expect("an address"));
    for origin in [Origin::client("Terminal"), page] {
        let mut test = scanner();
        test.send_as(Scan::Start, origin.clone());
        test.settle();
        assert_eq!(test.permission_question(), None);
        assert_eq!(answered(), [("camera", PermissionState::NotAsked, origin)]);
    }
}

#[test]
fn a_chain_of_the_apps_own_that_met_a_clients_mark_is_not_asked_for() {
    let mut test = scanner();
    test.send_as(Pin::Add(5), Origin::client("Terminal"));
    test.send_as(Scan::SendItem(5), Origin::App);
    test.settle();
    assert_eq!(test.permission_question(), None);
    assert_eq!(answered(), [("camera", PermissionState::NotAsked, Origin::App)]);

    test.send_as(Scan::SendItem(6), Origin::App);
    test.settle();
    assert_eq!(test.permission_question(), camera_question(), "an item no client touched");
    test.answer_permission(PermissionState::Granted);
    assert_eq!(
        answered(),
        [("camera", PermissionState::Granted, Origin::App)],
        "the answer goes on in the chain that asked"
    );
}

#[test]
fn a_model_asks_too() {
    let mut test = scanner();
    test.send_as(Pin::Locate, Origin::Person);
    test.settle();
    let location = question(PermissionKind::Location, "Pins the note where you are.");
    assert_eq!(test.permission_question(), location);
    test.answer_permission(PermissionState::Granted);
    assert_eq!(answered(), [("location", PermissionState::Granted, Origin::Person)]);
}

#[test]
fn settings_is_asked_for_at_the_page_named() {
    let mut test = scanner();
    assert!(test.opened_settings().is_empty());
    test.click(Role::Button, "scan.settings");
    assert_eq!(test.opened_settings(), [SettingsPage::Permissions]);
    let opened = test.opened_links();
    let opened: Vec<_> = opened.iter().map(|link| link.url().as_str()).collect();
    assert_eq!(opened, ["settings://permissions"]);
}

#[test]
fn a_page_of_settings_and_one_of_the_manual_open_as_links_do_but_not_for_a_client() {
    let mut test = scanner();
    test.run(Scan::Pages);
    let pages = |test: &mut TestApp| -> Vec<String> {
        test.opened_links().iter().map(|link| link.url().as_str().to_owned()).collect()
    };
    let both = ["settings://apps/documents", "manual://5/service.toml"];
    assert_eq!(pages(&mut test), both);
    test.send_as(Scan::Pages, Origin::client("Terminal"));
    test.settle();
    assert_eq!(pages(&mut test), both, "a client opens none");
}

#[test]
#[should_panic(expected = "no permission question is open")]
fn answering_when_nothing_is_asked_fails_the_test() {
    scanner().answer_permission(PermissionState::Granted);
}

#[test]
fn with_no_service_that_asks_notifications_are_granted_and_the_rest_answer_not_asked() {
    let mut test = scanner();
    test.engine_mut().host.runtime_mut().permissions = Permissions::new(Box::new(NoService));
    assert_eq!(system::permission(PermissionKind::Notifications), PermissionState::Granted);
    for kind in [PermissionKind::Camera, PermissionKind::Fonts] {
        assert_eq!(system::permission(kind), PermissionState::NotAsked);
    }
    test.click(Role::Button, "scan.start");
    assert_eq!(answered(), [("camera", PermissionState::NotAsked, Origin::Person)]);
    assert_eq!(test.permission_question(), None);
}
