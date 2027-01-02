// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command that carries a [`Secret`] and has a label: what is typed goes
//! to the component and nowhere else, whoever asks for it.

use serde_json::json;

use super::{Role, TestApp};
use crate::{
    App, CommandState, Commands, Component, Cx, Element, IntoElement, Secret, Text, col,
    password_field, text,
};

/// A window that opens a disk.
#[derive(Default)]
struct Vault {
    typed: Secret,
    open: bool,
}

#[derive(Commands)]
#[commands(component = Vault, prefix = "vault")]
enum VaultCommand {
    /// Takes what is typed as the passphrase of a disk.
    Type {
        /// The disk.
        disk: String,
        #[value]
        passphrase: Secret,
    },
    /// Opens a disk.
    Unlock { disk: String, passphrase: Secret },
    /// Closes the disk.
    Lock,
    /// Closes it and would open it again.
    Close,
    #[command(internal)]
    Told(Option<Secret>),
}

const DISK: &str = "Backup";

impl Component for Vault {
    type Command = VaultCommand;

    fn view(&self) -> Element<VaultCommand> {
        col![
            password_field(&self.typed, |passphrase| VaultCommand::Type {
                disk: DISK.to_owned(),
                passphrase
            })
            .on_submit(VaultCommand::Unlock {
                disk: DISK.to_owned(),
                passphrase: self.typed.clone()
            }),
            text(Text::data(&format!(
                "typed {}, open {}",
                self.typed.expose_secret().len(),
                self.open
            ))),
        ]
        .into_element()
    }

    fn command_state(&self, command: &VaultCommand) -> CommandState {
        match command {
            VaultCommand::Type { .. } if self.open => {
                CommandState::unavailable(Text::data("The disk is open."))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: VaultCommand, cx: &mut Cx<Vault>) {
        match command {
            VaultCommand::Type { passphrase, .. } => self.typed = passphrase,
            VaultCommand::Unlock { passphrase, .. } => {
                self.open = passphrase.expose_secret() == "hunter2";
                self.typed = Secret::default();
                cx.undo(VaultCommand::Lock);
            }
            VaultCommand::Lock => self.open = false,
            VaultCommand::Close => cx.undo(VaultCommand::Unlock {
                disk: DISK.to_owned(),
                passphrase: Secret::new("hunter2"),
            }),
            VaultCommand::Told(_) => {}
        }
    }
}

fn vault() -> TestApp {
    TestApp::new(App::new("org.example.vault").window(Vault::default))
}

fn typed(app: &mut TestApp, words: &str) {
    app.click(Role::PasswordField, "Passphrase for Backup");
    app.type_text(words);
}

#[test]
fn a_password_field_is_named_by_its_commands_label_and_can_be_unavailable() {
    let mut app = vault();
    typed(&mut app, "hunter2");
    app.expect(Role::Label, "typed 7, open false");
    app.press("Enter");
    app.expect(Role::Label, "typed 0, open true");
    let field = app.find(Role::PasswordField, "Passphrase for Backup");
    assert!(!field.is_enabled());
    assert_eq!(field.reason(), "The disk is open.");
}

#[test]
fn a_client_is_told_to_have_the_person_type_it_and_changes_nothing() {
    let mut app = vault();
    typed(&mut app, "hunter");
    let given = [
        json!({}),
        json!({ "disk": DISK }),
        json!({ "disk": DISK, "passphrase": "hunter2" }),
        json!({ "passphrase": { "text": "hunter2" } }),
    ];
    for id in ["vault.type", "vault.unlock"] {
        for given in given.clone() {
            let call = app.mcp_call(id, given);
            assert_eq!(app.card(), None, "the person is asked nothing");
            app.settle();
            let result = call.result();
            assert!(result.is_error());
            assert_eq!(
                result.text(),
                "Only the person gives what this takes, such as a password. Ask them to type it in \
                 the app's window."
            );
        }
    }
    app.expect(Role::Label, "typed 6, open false");
}

#[test]
fn the_palette_does_not_list_it() {
    let mut app = vault();
    typed(&mut app, "hunter2");
    app.press("Ctrl+Shift+P");
    for words in ["Passphrase", "Unlock", "Backup", "hunter2"] {
        app.type_text(words);
        assert!(!app.has(Role::ListItem, "Passphrase for Backup"));
        app.press("Enter");
        app.press("Ctrl+a");
    }
    app.press("Escape");
    app.expect(Role::Label, "typed 7, open false");
}

#[test]
fn a_recording_keeps_an_empty_one() {
    let mut app = vault();
    typed(&mut app, "hunter2");
    app.press("Enter");
    app.expect(Role::Label, "typed 0, open true");
    app.run(VaultCommand::Told(Some(Secret::new("hunter2"))));
    let recording = app.recording();
    drop(app);
    let text = recording.text().unwrap();
    for id in ["vault.type", "vault.unlock", "vault.told"] {
        assert!(text.contains(id), "{text}");
    }
    assert!(!text.contains("hunter") && !text.contains("\"h\""), "{text}");
    let mut again = vault();
    assert!(again.replay(&recording).is_whole());
    again.expect(Role::Label, "typed 0, open false");
}

#[test]
fn an_undo_step_is_named_by_the_command_without_its_secret() {
    let mut app = vault();
    typed(&mut app, "hunter2");
    app.press("Enter");
    assert_eq!(app.undo_names(), ["Undo Unlock Backup"]);
    app.press("Ctrl+z");
    app.expect(Role::Label, "typed 0, open false");
    let command =
        VaultCommand::Unlock { disk: DISK.to_owned(), passphrase: Secret::new("hunter2") };
    let named = crate::context::name_of(&command);
    let kept = named.as_any().downcast_ref::<VaultCommand>();
    let empty = VaultCommand::Unlock { disk: DISK.to_owned(), passphrase: Secret::default() };
    assert_eq!(kept, Some(&empty));
}

#[test]
#[should_panic(expected = "vault.unlock carries a secret, so no undo step takes it")]
fn an_undo_step_takes_no_secret() {
    vault().run(VaultCommand::Close);
}

#[test]
fn an_internal_command_that_holds_a_secret_says_so() {
    assert!(VaultCommand::Told(None).attributes().secret);
    assert!(!VaultCommand::Lock.attributes().secret);
}
