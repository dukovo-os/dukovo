// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What only the person may ask for does not come in a client's chain, and
//! the client's answer says why.

use serde_json::json;

use super::{Answer, TestApp};
use crate::file::FileRef;
use crate::{
    Commands, Component, Cx, Element, IntoElement, PermissionKind, PermissionRequest,
    PermissionState, SettingsPage, TerminalPane, TerminalState, Text, text,
};

/// A window that shows the screen to others, and what goes with that.
struct Stage;

#[derive(Commands)]
#[commands(component = Stage, prefix = "stage")]
enum StageCommand {
    /// Shows the screen to others.
    #[command(uses("screen.capture"))]
    Show,
    /// Shows it, and fails in its own words without the permission.
    #[command(uses("screen.capture"))]
    Insist,
    /// Whether the screen can be shown.
    #[command(uses("screen.capture"), returns = bool)]
    Try,
    #[command(internal)]
    Heard { state: PermissionState, how: How },
    /// Opens Settings where the permissions are.
    Settings,
    /// Opens the manual.
    Manual,
    /// Shows the last recording in its folder.
    Recording,
    /// Opens Terminal.
    Terminal,
    #[command(internal)]
    TerminalIs(TerminalState),
    /// Opens Settings and says that it is done.
    #[command(returns = u32)]
    SettingsAndCount,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum How {
    Shows,
    Insists,
    Replies,
}

impl Component for Stage {
    type Command = StageCommand;

    fn view(&self) -> Element<StageCommand> {
        text(Text::data("Stage")).into_element()
    }

    fn run(&mut self, command: StageCommand, cx: &mut Cx<Stage>) {
        let mut ask = |how| {
            let request = PermissionRequest::screen_capture().reason(Text::data("So Ben sees it."));
            cx.request_permission(request, move |state| StageCommand::Heard { state, how });
        };
        match command {
            StageCommand::Show => ask(How::Shows),
            StageCommand::Insist => ask(How::Insists),
            StageCommand::Try => ask(How::Replies),
            StageCommand::Heard { state, how: How::Replies } => {
                cx.reply(state == PermissionState::Granted);
            }
            StageCommand::Heard { state: PermissionState::Denied, how: How::Insists } => {
                cx.fail(Text::data("The stage stays dark."));
            }
            StageCommand::Heard { .. } => {}
            StageCommand::Settings => cx.open_settings(SettingsPage::Permissions),
            StageCommand::Manual => cx.open_manual("service.toml(5)"),
            StageCommand::Recording => cx.show_in_folder(&FileRef::at("/homes/ana/call.webm")),
            StageCommand::Terminal => {
                let folder = FileRef::at("/homes/ana");
                cx.open_terminal(&TerminalPane::new(), &folder, StageCommand::TerminalIs);
            }
            StageCommand::TerminalIs(_) => {}
            StageCommand::SettingsAndCount => {
                cx.open_settings(SettingsPage::Permissions);
                cx.reply(1_u32);
            }
        }
    }
}

/// What a client that calls `command` is told, once the person allowed it,
/// and whether that is an error.
fn told(app: &mut TestApp, command: &str) -> (String, bool) {
    let call = app.mcp_call(command, json!({}));
    if app.card().is_some() {
        app.answer_card(Answer::Allow);
    }
    app.settle();
    let result = call.result();
    (result.text().to_owned(), result.is_error())
}

fn stage() -> TestApp {
    TestApp::showing(Stage)
}

const NO_PERMISSION: &str = "The app has no permission for this, and only the person can give it. \
                             Ask them to do this in the app themselves: the system asks them just \
                             after they press something there. If it does not, they can allow it \
                             in Settings.";

#[test]
fn a_client_is_told_why_no_question_no_page_and_no_folder_opened() {
    let mut app = stage();
    let whys = [
        ("stage.show", NO_PERMISSION),
        ("stage.settings", "Settings opens only for what the person does in the app."),
        ("stage.manual", "The manual opens only for what the person does in the app."),
        (
            "stage.recording",
            "A file is shown in its folder only for what the person does in the app.",
        ),
        ("stage.terminal", "Only the person can open Terminal or put a line in it."),
    ];
    for (command, why) in whys {
        let (text, is_error) = told(&mut app, command);
        assert!(text.contains(why) && is_error, "{command}: {text}");
    }
    assert_eq!(app.permissions_asked(), []);
    assert_eq!(app.opened_settings(), []);
    assert!(app.opened_links().is_empty() && app.shown_in_folders().is_empty());
}

#[test]
fn a_client_does_not_learn_that_the_person_said_no_and_has_what_they_gave() {
    let mut app = stage();
    app.set_permission(PermissionKind::ScreenCapture, PermissionState::Denied);
    let (text, is_error) = told(&mut app, "stage.show");
    assert!(text.contains(NO_PERMISSION) && is_error, "{text}");
    app.set_permission(PermissionKind::ScreenCapture, PermissionState::Granted);
    let (text, is_error) = told(&mut app, "stage.show");
    assert!(!is_error, "{text}");
}

#[test]
fn what_the_app_says_itself_goes_before_it() {
    let mut app = stage();
    app.set_permission(PermissionKind::ScreenCapture, PermissionState::Denied);
    let (text, is_error) = told(&mut app, "stage.insist");
    assert!(text.contains("The stage stays dark.") && is_error, "{text}");
    let (text, is_error) = told(&mut app, "stage.try");
    assert!(text.contains("false") && !is_error, "{text}");
    let (text, is_error) = told(&mut app, "stage.settings-and-count");
    assert!(text.contains('1') && !is_error, "{text}");
}
