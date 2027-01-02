// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A permission asked for where the person needs it, by a shop finder.

use dukui::ReasonedRequest;
use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

struct Shops;

#[derive(Commands)]
enum ShopCommand {
    /// Looks for shops near the person.
    #[command(uses("location"))]
    Near,
    /// Hears the answer, which the view reads by itself.
    #[command(internal)]
    Answered(PermissionState),
    /// Opens Settings, where the person can change their mind.
    Settings,
}

impl Component for Shops {
    type Command = ShopCommand;

    // ANCHOR: permission
    // ANCHOR: PermissionKind
    fn view(&self) -> Element<ShopCommand> {
        // Asks nothing, and follows what the person changes in Settings.
        let state = system::permission(PermissionKind::Location);
        col![
            button(ShopCommand::Near),
            text(state_line(state)),
            (state == PermissionState::Denied).then(|| button(ShopCommand::Settings)),
        ]
        .padding(Space::Margin)
    }
    // ANCHOR_END: PermissionKind
    // ANCHOR_END: permission

    // ANCHOR: SettingsPage
    fn run(&mut self, command: ShopCommand, cx: &mut Cx<Self>) {
        match command {
            ShopCommand::Near => cx.request_permission(location(), ShopCommand::Answered),
            ShopCommand::Answered(_) => {}
            ShopCommand::Settings => cx.open_settings(SettingsPage::Permissions),
        }
    }
    // ANCHOR_END: SettingsPage
}

// ANCHOR: ReasonedRequest
fn location() -> ReasonedRequest {
    PermissionRequest::location().reason(t!("shop-why"))
}
// ANCHOR_END: ReasonedRequest

// ANCHOR: PermissionState
fn state_line(state: PermissionState) -> Text {
    match state {
        PermissionState::Granted | PermissionState::GrantedOnce => t!("shop-looking"),
        PermissionState::Denied | PermissionState::Restricted => t!("shop-no"),
        _ => t!("shop-not-asked"),
    }
}
// ANCHOR_END: PermissionState

// ANCHOR: VerifyRequest
// ANCHOR: Verified
/// Shows the person's saved addresses once the system has confirmed them.
#[allow(dead_code, reason = "the reference shows how to ask; the shops keep nothing secret")]
fn show_addresses(cx: &mut Cx<Shops>) {
    let request = VerifyRequest::new(t!("shop-why"));
    cx.verify_person(request, |said| match said {
        Verified::Yes => ShopCommand::Near,
        Verified::Canceled | Verified::Unavailable(_) => ShopCommand::Settings,
    });
}
// ANCHOR_END: Verified
// ANCHOR_END: VerifyRequest

fn shops() -> App {
    App::new("org.example.shops").window(|| Window::new(Shops).size(360.0, 140.0))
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
    app.expect(Role::Label, "Location is off for this app.");
    app.click(Role::Button, "Open settings");
    assert_eq!(app.opened_settings(), [SettingsPage::Permissions]);
}
