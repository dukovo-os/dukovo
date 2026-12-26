// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Copy and paste, by a list of saved links.

use dukui::access::Role;
use dukui::clipboard::{ClipboardData, PasteError, SECRET_EXPIRY};
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Links {
    saved: Vec<String>,
    problem: Option<Text>,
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
    /// Reads the links of the app's own file.
    Import,
    /// Takes the text a task read.
    #[command(internal)]
    Imported(Carried<std::io::Result<String>>),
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
            self.problem.clone().map(text),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: LinkCommand, cx: &mut Cx<Self>) {
        self.problem = None;
        match command {
            // ANCHOR: ClipboardData
            LinkCommand::CopyNewest => {
                if let Some(link) = self.saved.last() {
                    cx.copy(ClipboardData::text(link.clone()));
                }
            }
            LinkCommand::CopyPassword => {
                cx.copy(ClipboardData::secret("correct horse"));
                cx.show_note(password_note());
            }
            LinkCommand::Add => cx.paste(&[DataKind::Text], LinkCommand::Pasted),
            LinkCommand::Pasted(Ok(data)) => {
                self.saved.extend(data.as_text().map(str::to_owned));
            }
            // ANCHOR_END: ClipboardData
            LinkCommand::Pasted(Err(error)) => self.problem = Some(paste_problem(error)),
            // ANCHOR: Carried
            LinkCommand::Import => {
                let file = app::data_folder().join("links.txt");
                // A command can be cloned and an `io::Error` cannot, so `Carried` holds it.
                let read = || Carried::new(std::fs::read_to_string(file));
                cx.spawn_blocking(read, LinkCommand::Imported);
            }
            LinkCommand::Imported(read) => match read.into_inner() {
                Ok(text) => self.saved.extend(text.lines().map(str::to_owned)),
                Err(error) => self.problem = Some(FileError::from(error).reason()),
            },
            // ANCHOR_END: Carried
        }
    }

    // ANCHOR: clipboard
    fn command_state(&self, command: &LinkCommand) -> CommandState {
        match command {
            LinkCommand::Add => system::clipboard().paste_state(&[DataKind::Text]),
            LinkCommand::CopyNewest if self.saved.is_empty() => {
                CommandState::unavailable(t!("link-none"))
            }
            _ => CommandState::available(),
        }
    }
    // ANCHOR_END: clipboard
}

// ANCHOR: PasteError
/// Why nothing was pasted, in words for the person.
fn paste_problem(error: PasteError) -> Text {
    match error {
        PasteError::NothingFits => t!("link-paste-empty"),
        PasteError::TooLarge => t!("link-paste-large"),
        _ => t!("link-paste-failed"),
    }
}
// ANCHOR_END: PasteError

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
}

#[test]
fn links_are_imported_from_the_app_s_file() -> std::io::Result<()> {
    let mut app = TestApp::showing(Links::default());
    std::fs::create_dir_all(app.data_folder())?;
    std::fs::write(app.data_folder().join("links.txt"), "https://example.org/start\n")?;
    app.click(Role::Button, "Import links");
    app.settle();
    app.expect(Role::Label, "https://example.org/start");
    Ok(())
}

#[test]
fn a_paste_that_fails_says_why() {
    let mut app = TestApp::showing(Links::default());
    app.run(LinkCommand::Pasted(Err(PasteError::TooLarge)));
    app.expect(Role::Label, "The text on the clipboard is too long.");
}
