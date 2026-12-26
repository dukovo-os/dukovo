// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Addresses, passwords and the sign-in of a web account.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Authentication, UrlError};

use crate::shown;

#[derive(Default)]
struct Account {
    password: Secret,
    signed_in: bool,
    problem: Option<Text>,
}

#[derive(Commands)]
enum AccountCommand {
    /// Types the password.
    #[command(internal)]
    Password(Secret),
    /// Signs in on the service's own page.
    #[command(uses("network.outbound"))]
    SignIn,
    /// Takes what the page answered.
    #[command(internal)]
    Answered(Result<String, Text>),
}

impl Component for Account {
    type Command = AccountCommand;

    fn view(&self) -> Element<AccountCommand> {
        col![
            self.password_row(),
            button(AccountCommand::SignIn),
            self.signed_in.then(|| text(t!("account-done"))),
            self.problem.clone().map(text),
        ]
        .padding(Space::Margin)
    }

    // ANCHOR: Authentication
    // ANCHOR: Url
    fn run(&mut self, command: AccountCommand, cx: &mut Cx<Self>) {
        match command {
            AccountCommand::Password(password) => self.password = password,
            AccountCommand::SignIn => {
                let Ok(page) = Url::parse("https://recipes.example.org/sign-in") else { return };
                let session: Authentication<'_> =
                    cx.authenticate(page, "org.example.recipes", AccountCommand::Answered);
                // No cookies of earlier sessions.
                session.private();
            }
            AccountCommand::Answered(answer) => {
                self.signed_in = answer.is_ok();
                self.problem = answer.err();
            }
        }
    }
    // ANCHOR_END: Url
    // ANCHOR_END: Authentication
}

impl Account {
    // ANCHOR: Secret
    fn password_row(&self) -> impl IntoElement<AccountCommand> {
        password_field(&self.password, AccountCommand::Password)
            .placeholder(t!("account-password-field"))
            .accessible_name(t!("account-password-field"))
    }
    // ANCHOR_END: Secret
}

// ANCHOR: UrlError
/// The host of an address the person typed, or what is wrong with it.
fn host_of(typed: &str) -> Result<String, UrlError> {
    Ok(Url::parse(typed)?.host().to_owned())
}
// ANCHOR_END: UrlError

#[dukui::preview]
fn secret_picture() -> App {
    shown(Account::default, 320.0, 140.0)
}

#[test]
fn a_sign_in_is_answered_by_the_page() {
    let mut app = TestApp::showing(Account::default());
    app.click(Role::Button, "Sign in");
    app.answer_authenticate(Ok("org.example.recipes:/done?code=1"));
    app.expect(Role::Label, "You are signed in");
    assert_eq!(host_of("https://example.org/a"), Ok("example.org".to_owned()));
    assert!(host_of("not an address").is_err());
}
