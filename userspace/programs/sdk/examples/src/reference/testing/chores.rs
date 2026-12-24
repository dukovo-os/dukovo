// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app under test.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::{Files, subscription};

use crate::shown;

#[derive(Default)]
pub(super) struct Chores {
    pub(super) chores: Vec<String>,
    pub(super) shared: bool,
}

#[derive(Commands)]
pub(super) enum HouseworkCommand {
    /// Adds a chore to the list.
    Add,
    /// Removes every chore.
    #[command(destructive)]
    Clear,
    /// Posts a reminder of the chores.
    Remind,
    /// Signs in to the household's account.
    #[command(uses("network.outbound"))]
    SignIn,
    /// Opens the help of the app in the browser.
    #[command(uses("link.open"))]
    Help,
    /// Saves the list.
    Save,
    #[command(internal)]
    SignedIn(Result<String, Text>),
    #[command(internal)]
    Shared(Result<FileRef, FileError>),
    #[command(internal)]
    Saved(()),
}

impl Chores {
    // ANCHOR: span
    /// `dukovo trace` shows how long the list took, as "chores".
    fn list(&self) -> Element<HouseworkCommand> {
        let _span = dukui::span!("chores");
        col(self.chores.iter().map(|chore| text(chore).key(chore.clone())))
    }
    // ANCHOR_END: span
}

impl Component for Chores {
    type Command = HouseworkCommand;

    fn view(&self) -> Element<HouseworkCommand> {
        col![
            row![
                button(HouseworkCommand::Add),
                button(HouseworkCommand::Clear),
                button(HouseworkCommand::Remind),
            ]
            .spacing(Space::Related),
            row![
                button(HouseworkCommand::SignIn),
                button(HouseworkCommand::Help),
                button(HouseworkCommand::Save),
            ]
            .spacing(Space::Related),
            self.list(),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn subscriptions(&self) -> Subscriptions<HouseworkCommand> {
        let folder = FileRef::at("shared-chores");
        subscriptions![self.shared.then(|| {
            subscription::stream("shared", move || -> Files { folder.children() })
                .map(HouseworkCommand::Shared)
        })]
    }

    fn run(&mut self, command: HouseworkCommand, cx: &mut Cx<Self>) {
        match command {
            HouseworkCommand::Add => {
                self.chores.push(format!("Chore {}", self.chores.len() + 1));
                cx.announce(t!("chores-added"));
            }
            HouseworkCommand::Clear => {
                self.chores.clear();
                cx.show_note(t!("chores-cleared"));
            }
            HouseworkCommand::Remind => {
                cx.notify(Notification::new(t!("chores-reminder")).id("chores"));
            }
            HouseworkCommand::SignIn => {
                if let Ok(url) = Url::parse("https://id.example.org/authorize") {
                    cx.authenticate(url, "org.example.app:/signed-in", HouseworkCommand::SignedIn);
                }
            }
            HouseworkCommand::Help => {
                if let Ok(url) = Url::parse("https://example.org/help") {
                    cx.open_url(&url);
                }
            }
            HouseworkCommand::Save => {
                cx.spawn_blocking(|| (), HouseworkCommand::Saved).latest("save");
            }
            HouseworkCommand::SignedIn(_) | HouseworkCommand::Saved(()) => {}
            HouseworkCommand::Shared(Ok(file)) => self.chores.push(file.name()),
            HouseworkCommand::Shared(Err(_)) => {}
        }
    }
}

#[dukui::preview]
fn test_app_picture() -> App {
    shown(
        || Chores {
            chores: vec!["Water the plants".to_owned(), "Sort the mail".to_owned()],
            shared: false,
        },
        360.0,
        180.0,
    )
}

#[test]
fn a_chore_is_added_by_its_button() {
    let mut app = dukui::testing::TestApp::showing(Chores::default());
    app.click(Role::Button, "Add");
    app.expect(Role::Label, "Chore 1");
}
