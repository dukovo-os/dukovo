// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A permission asked for where the person needs it, by a shop finder.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::system::permission;
use dukui::testing::TestApp;
use dukui::{ReasonedRequest, SettingsPage};

#[derive(Default)]
struct Shops {
    state: PermissionState,
}

#[derive(Commands)]
enum ShopCommand {
    /// Looks for shops near the person.
    #[command(uses("location"))]
    Near,
    /// Takes the answer to the request.
    #[command(internal)]
    Answered(PermissionState),
    /// Opens Settings, where the person can change their mind.
    Settings,
}

impl Component for Shops {
    type Command = ShopCommand;

    fn view(&self) -> Element<ShopCommand> {
        col![
            button(ShopCommand::Near),
            text(state_line(self.state)),
            (self.state == PermissionState::Denied).then(|| button(ShopCommand::Settings)),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    // ANCHOR: PermissionKind
    fn start(&self, cx: &mut Cx<Self>) {
        // What the person answered before, which asks nothing.
        cx.run_next(ShopCommand::Answered(permission(PermissionKind::Location)));
    }
    // ANCHOR_END: PermissionKind

    // ANCHOR: permission
    // ANCHOR: SettingsPage
    fn run(&mut self, command: ShopCommand, cx: &mut Cx<Self>) {
        match command {
            ShopCommand::Near => cx.request_permission(location(), ShopCommand::Answered),
            ShopCommand::Answered(state) => self.state = state,
            ShopCommand::Settings => cx.open_settings(SettingsPage::Permissions),
        }
    }
    // ANCHOR_END: SettingsPage
    // ANCHOR_END: permission
}

// ANCHOR: ReasonedRequest
fn location() -> ReasonedRequest {
    PermissionRequest::location().reason(t!("shop-why"))
}
// ANCHOR_END: ReasonedRequest

// ANCHOR: PermissionState
fn state_line(state: PermissionState) -> Text {
    match state {
        PermissionState::Granted | PermissionState::GrantedOnce => t!("shop-near"),
        PermissionState::Denied | PermissionState::Restricted => t!("shop-no"),
        _ => t!("shop-not-asked"),
    }
}
// ANCHOR_END: PermissionState

fn shops() -> App {
    App::new("org.example.shops").window(|| Window::new(Shops::default()).size(360.0, 140.0))
}

#[dukui::preview]
fn permission_picture() -> App {
    shops()
}

#[test]
fn a_refusal_offers_settings() {
    let mut app = TestApp::new(shops());
    app.click(Role::Button, "Find shops");
    app.answer_permission(PermissionState::Denied);
    app.click(Role::Button, "Open Settings");
    assert_eq!(app.opened_settings(), [SettingsPage::Permissions]);
}
