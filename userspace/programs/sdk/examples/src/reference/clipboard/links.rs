// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Copy and paste, by a list of saved links.

use dukui::access::Role;
use dukui::clipboard::{ClipboardData, PasteError, SECRET_EXPIRY};
use dukui::prelude::*;
use dukui::system::clipboard;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Links {
    saved: Vec<String>,
}

#[derive(Commands)]
enum LinkCommand {
    /// Copies the newest link.
    CopyNewest,
    /// Copies the password of the account.
    CopyPassword,
    /// Pastes a link into the list.
    Add,
    /// Takes what was pasted.
    #[command(internal)]
    Pasted(Result<ClipboardData, PasteError>),
    /// Reads the links the app comes with.
    Import,
    /// Takes the links a task read.
    #[command(internal)]
    Imported(Carried<Vec<String>>),
}

impl Component for Links {
    type Command = LinkCommand;

    fn view(&self) -> Element<LinkCommand> {
        let newest = self.saved.last().map(|link| text(Text::data(link)));
        col![
            text(t!("link-count", count = self.saved.len())),
            newest,
            row![button(LinkCommand::Add), button(LinkCommand::CopyNewest)],
            row![button(LinkCommand::CopyPassword), button(LinkCommand::Import)],
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    // ANCHOR: ClipboardData
    // ANCHOR: PasteError
    fn run(&mut self, command: LinkCommand, cx: &mut Cx<Self>) {
        match command {
            LinkCommand::CopyNewest => {
                let link = self.saved.last().cloned().unwrap_or_default();
                cx.copy(ClipboardData::text(link));
            }
            LinkCommand::CopyPassword => cx.copy(ClipboardData::secret("correct horse")),
            LinkCommand::Add => cx.paste(&[DataKind::Text], LinkCommand::Pasted),
            LinkCommand::Pasted(Ok(data)) => {
                self.saved.extend(data.as_text().map(str::to_owned));
            }
            LinkCommand::Pasted(Err(error)) => {
                cx.show_note(Text::data(&error.to_string()));
            }
            // ANCHOR_END: PasteError
            // ANCHOR_END: ClipboardData
            // ANCHOR: Carried
            LinkCommand::Import => {
                let read = async { vec!["https://example.org/start".to_owned()] };
                cx.spawn(read, LinkCommand::Imported);
            }
            LinkCommand::Imported(links) => self.saved.extend(links.into_inner()),
            // ANCHOR_END: Carried
        }
    }

    // ANCHOR: clipboard
    fn command_state(&self, command: &LinkCommand) -> CommandState {
        match command {
            LinkCommand::Add => clipboard().paste_state(&[DataKind::Text]),
            LinkCommand::CopyNewest if self.saved.is_empty() => {
                CommandState::unavailable(t!("link-none"))
            }
            _ => CommandState::available(),
        }
    }
    // ANCHOR_END: clipboard
}

// ANCHOR: SECRET_EXPIRY
/// What the app says after it copied a password.
fn password_note() -> Text {
    t!("link-password-note", seconds = SECRET_EXPIRY.as_secs())
}
// ANCHOR_END: SECRET_EXPIRY

#[dukui::preview]
fn clipboard_picture() -> App {
    shown(Links::default, 320.0, 160.0)
}

#[test]
fn a_pasted_link_can_be_copied_again() {
    let mut app = TestApp::showing(Links::default());
    app.set_clipboard(&ClipboardData::text("https://example.org"));
    app.click(Role::Button, "Paste link");
    app.settle();
    app.expect(Role::Label, "https://example.org");
    app.click(Role::Button, "Copy newest");
    let copied = app.clipboard().and_then(|data| data.as_text().map(str::to_owned));
    assert_eq!(copied.as_deref(), Some("https://example.org"));
    app.click(Role::Button, "Import links");
    app.settle();
    app.expect(Role::Label, "https://example.org/start");
    assert_ne!(password_note(), t!("link-none"));
}
