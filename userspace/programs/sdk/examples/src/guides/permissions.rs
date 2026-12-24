// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The permissions guide, by a scanner of codes.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{SettingsPage, system};

use crate::shown;

// ANCHOR: app
#[derive(Default)]
struct Scanner {
    scanning: bool,
}

#[derive(Commands)]
enum ScanCommand {
    /// Starts to read codes.
    #[command(uses("device.camera"))]
    Start,
    /// Goes on once the person answered.
    #[command(internal, uses("device.camera"))]
    Answered(PermissionState),
    /// Opens Scanner's permissions in Settings.
    OpenSettings,
}

impl Component for Scanner {
    type Command = ScanCommand;

    fn view(&self) -> Element<ScanCommand> {
        if system::permission(PermissionKind::Camera) == PermissionState::Denied {
            return col![text(t!("scan-off")), button(ScanCommand::OpenSettings)]
                .padding(Space::Margin);
        }
        col![button(ScanCommand::Start), self.scanning.then(|| text(t!("scan-looking")))]
            .padding(Space::Margin)
    }

    fn run(&mut self, command: ScanCommand, cx: &mut Cx<Self>) {
        match command {
            ScanCommand::Start => match system::permission(PermissionKind::Camera) {
                PermissionState::Granted | PermissionState::GrantedOnce => self.scanning = true,
                PermissionState::Denied => {} // the view says why and offers Settings
                _ => ask(cx),
            },
            ScanCommand::Answered(PermissionState::Granted | PermissionState::GrantedOnce) => {
                self.scanning = true;
            }
            ScanCommand::Answered(_) => {}
            ScanCommand::OpenSettings => cx.open_settings(SettingsPage::Permissions),
        }
    }
}
// ANCHOR_END: app

// ANCHOR: ask
fn ask(cx: &mut Cx<Scanner>) {
    let request = PermissionRequest::camera().reason(t!("scan-why"));
    cx.request_permission(request, ScanCommand::Answered);
}
// ANCHOR_END: ask

#[dukui::preview]
fn app_picture() -> App {
    shown(Scanner::default, 300.0, 120.0)
}

// ANCHOR: test
#[test]
fn a_refusal_offers_settings() {
    let mut app = TestApp::showing(Scanner::default());
    app.click(Role::Button, "Start");
    assert_eq!(app.permission_question().map(|(kind, _)| kind), Some(PermissionKind::Camera));
    app.answer_permission(PermissionState::Denied);
    app.click(Role::Button, "Open Settings");
    assert_eq!(app.opened_settings(), [SettingsPage::Permissions]);
}
// ANCHOR_END: test

#[test]
fn a_permission_already_given_is_not_asked_for() {
    let mut app = TestApp::showing(Scanner::default());
    app.set_permission(PermissionKind::Camera, PermissionState::Granted);
    app.click(Role::Button, "Start");
    assert_eq!(app.permission_question(), None);
    app.expect(Role::Label, "Looking for a code");
}
