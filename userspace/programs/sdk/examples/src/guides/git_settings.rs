// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Git's settings, by an app that signs a letter with the name and the email
//! that the person's commits are by.

use dukui::access::Role;
use dukui::git_settings::{self, Identity, ReadError, Settings};
use dukui::prelude::*;
use dukui::testing::TestApp;

#[derive(Default)]
struct Signature {
    line: Option<String>,
    why_not: Option<Text>,
}

#[derive(Commands)]
enum SignatureCommand {
    /// Signs with the name and email of Git's settings.
    SignWithGit,
    /// Goes on once the person answered.
    #[command(internal)]
    Answered(PermissionState),
    /// Takes what was read.
    #[command(internal)]
    Read(Result<Settings, ReadError>),
}

impl Component for Signature {
    type Command = SignatureCommand;

    fn view(&self) -> Element<SignatureCommand> {
        col![
            button(SignatureCommand::SignWithGit),
            self.line.as_ref().map(|line| text(Text::data(line))),
            self.why_not.clone().map(text),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: SignatureCommand, cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: read
            // From a press:
            SignatureCommand::SignWithGit => {
                let ask = PermissionRequest::git_settings().reason(t!("signature-why"));
                cx.request_permission(ask, SignatureCommand::Answered);
            }
            SignatureCommand::Answered(PermissionState::Granted | PermissionState::GrantedOnce) => {
                cx.spawn(git_settings::read(), SignatureCommand::Read);
            }
            SignatureCommand::Read(Ok(settings)) => {
                let Identity { name, email, .. } = settings.usual;
                self.line = name.zip(email).map(|(name, email)| format!("{name} <{email}>"));
            }
            // ANCHOR_END: read
            SignatureCommand::Read(Err(error)) => self.why_not = Some(error.reason()),
            SignatureCommand::Answered(_) => {}
        }
    }
}

// ANCHOR: test
#[test]
fn a_yes_signs_with_the_name_of_git_s_settings() {
    let mut app = TestApp::showing(Signature::default());
    let mut settings = Settings::default();
    settings.usual.name = Some("Ada".into());
    settings.usual.email = Some("ada@example.org".into());
    app.set_git_settings(settings);
    app.when_asked(PermissionKind::GitSettings, PermissionState::Granted);
    app.click(Role::Button, "Sign with Git");
    app.settle();
    app.expect(Role::Label, "Ada <ada@example.org>");
}
// ANCHOR_END: test

#[test]
fn a_reading_after_the_permission_is_taken_back_is_refused() {
    let mut app = TestApp::showing(Signature::default());
    app.set_permission(PermissionKind::GitSettings, PermissionState::Denied);
    app.run(SignatureCommand::Answered(PermissionState::Granted));
    app.settle();
    app.expect(
        Role::Label,
        "You do not let this app read your name and email from Git’s settings.",
    );
}
