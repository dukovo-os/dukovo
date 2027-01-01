// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The permissions guide, by a teacher's app that shows its screen to a
//! class.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

// ANCHOR: app
#[derive(Default)]
struct Lesson {
    sharing: bool,
}

#[derive(Commands)]
enum LessonCommand {
    /// Shows the class what is on the teacher's screen.
    #[command(uses("screen.capture"))]
    Share,
    /// Goes on once the person answered.
    #[command(internal, uses("screen.capture"))]
    Answered(PermissionState),
    /// Opens Lesson's permissions in Settings.
    OpenSettings,
}

impl Component for Lesson {
    type Command = LessonCommand;

    fn view(&self) -> Element<LessonCommand> {
        if system::permission(PermissionKind::ScreenCapture) == PermissionState::Denied {
            return col![text(t!("lesson-off")), button(LessonCommand::OpenSettings)]
                .padding(Space::Margin);
        }
        col![button(LessonCommand::Share), self.sharing.then(|| text(t!("lesson-sharing")))]
            .padding(Space::Margin)
    }

    fn run(&mut self, command: LessonCommand, cx: &mut Cx<Self>) {
        match command {
            LessonCommand::Share => ask(cx),
            LessonCommand::Answered(PermissionState::Granted | PermissionState::GrantedOnce) => {
                self.sharing = true;
            }
            // After a no, the view says so and offers Settings. After "not
            // now", the button is there for the next press.
            LessonCommand::Answered(_) => {}
            LessonCommand::OpenSettings => cx.open_settings(SettingsPage::Permissions),
        }
    }
}
// ANCHOR_END: app

// ANCHOR: ask
fn ask(cx: &mut Cx<Lesson>) {
    let request = PermissionRequest::screen_capture().reason(t!("lesson-why"));
    cx.request_permission(request, LessonCommand::Answered);
}
// ANCHOR_END: ask

// ANCHOR: verify
#[allow(dead_code, reason = "the guide shows how to ask; the lesson keeps nothing secret")]
fn confirm(cx: &mut Cx<Lesson>) {
    let request =
        VerifyRequest::new(t!("lesson-confirm")).within(std::time::Duration::from_secs(60));
    cx.verify_person(request, |said| match said {
        Verified::Yes => LessonCommand::Share,
        Verified::Canceled | Verified::Unavailable(_) => LessonCommand::OpenSettings,
    });
}
// ANCHOR_END: verify

/// A window that shows where more is said of it.
struct Signposts;

#[derive(Commands)]
#[commands(prefix = "signposts")]
enum SignpostCommand {
    /// Opens a page of each kind.
    #[command(internal)]
    Open,
}

impl Component for Signposts {
    type Command = SignpostCommand;

    fn view(&self) -> Element<SignpostCommand> {
        text(t!("lesson-off")).into_element()
    }

    fn run(&mut self, command: SignpostCommand, cx: &mut Cx<Self>) {
        let SignpostCommand::Open = command;
        // ANCHOR: pages
        cx.open_settings("date-and-time");
        cx.open_manual("service.toml(5)");
        cx.open_help("backups");
        cx.open_tool("monitor");
        // ANCHOR_END: pages
    }
}

#[test]
fn each_page_is_opened_as_a_link() {
    let mut app = TestApp::showing(Signposts);
    app.run(SignpostCommand::Open);
    let opened = app.opened_links();
    let opened: Vec<&str> = opened.iter().map(|link| link.url().as_str()).collect();
    let pages = ["settings://date-and-time", "manual://5/service.toml", "manual://help/backups"];
    assert_eq!(opened, [&pages[..], &["tool://monitor"]].concat());
}

#[dukui::preview]
fn app_picture() -> App {
    shown(Lesson::default, 300.0, 120.0)
}

// ANCHOR: test
#[test]
fn a_yes_shares_the_screen() {
    let mut app = TestApp::showing(Lesson::default());
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::GrantedOnce);
    app.click(Role::Button, "Show my screen");
    app.expect(Role::Label, "The class sees your screen.");
}

#[test]
fn a_no_offers_settings() {
    let mut app = TestApp::showing(Lesson::default());
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::Denied);
    app.click(Role::Button, "Show my screen");
    app.click(Role::Button, "Open settings");
    assert_eq!(app.opened_settings(), [SettingsPage::Permissions]);
}

#[test]
fn a_question_put_off_is_asked_again_at_the_next_press() {
    let mut app = TestApp::showing(Lesson::default());
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::NotAsked);
    app.click(Role::Button, "Show my screen");
    app.click(Role::Button, "Show my screen");
    let why = "Your class sees the window that you pick.".to_owned();
    let asked = (PermissionKind::ScreenCapture, why);
    assert_eq!(app.permissions_asked(), [asked.clone(), asked]);
}
// ANCHOR_END: test

#[test]
fn a_permission_already_given_is_not_asked_for() {
    let mut app = TestApp::showing(Lesson::default());
    app.set_permission(PermissionKind::ScreenCapture, PermissionState::Granted);
    app.click(Role::Button, "Show my screen");
    assert_eq!(app.permissions_asked(), []);
    app.expect(Role::Label, "The class sees your screen.");
}
