// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to an app's own data, by a baker's notebook.

use std::io::{self, Write};
use std::process::{Command, Stdio};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

// ANCHOR: older
/// The settings as version 1 of the app wrote them.
#[derive(Stored, Clone, Default)]
#[stored(name = "baking")]
struct BakingV1 {
    /// The oven's heat in degrees Fahrenheit.
    oven: u32,
}
// ANCHOR_END: older

// ANCHOR: newer
#[derive(Settings, Stored, Clone, Default)]
#[stored(name = "baking", version = 2, migrate = Baking::from_v1)]
struct Baking {
    /// The oven's heat in degrees Celsius.
    #[setting(range = 0..=300)]
    oven: u32,
    /// How many loaves go in at once. New in version 2.
    #[setting(range = 0..=12)]
    loaves: u32,
}

impl Baking {
    fn from_v1(old: BakingV1) -> Baking {
        Baking { oven: old.oven.saturating_sub(32) * 5 / 9, loaves: 1 }
    }
}
// ANCHOR_END: newer

// ANCHOR: secret
/// Keeps the code of the person's account in their keyring.
fn keep_code(code: &Secret) -> io::Result<()> {
    let mut keyring =
        Command::new("keyring").args(["set", "club"]).stdin(Stdio::piped()).spawn()?;
    // Leaving the block closes the input, which ends the secret.
    if let Some(mut input) = keyring.stdin.take() {
        input.write_all(code.expose_secret().as_bytes())?;
    }
    if keyring.wait()?.success() { Ok(()) } else { Err(io::ErrorKind::PermissionDenied.into()) }
}

/// The code kept before. None where there is none, or the keyring is locked.
fn kept_code() -> Option<Secret> {
    let found = Command::new("keyring").args(["get", "club"]).output().ok()?;
    let code = String::from_utf8(found.stdout).ok()?;
    found.status.success().then(|| Secret::new(code))
}
// ANCHOR_END: secret

struct Notebook {
    baking: Shared<Baking>,
    typed: String,
    problem: Option<FileError>,
    code: Secret,
    is_member: bool,
}

#[derive(Commands)]
#[commands(prefix = "loaf", uses(BakingCommand))]
enum NotebookCommand {
    /// What went well with a loaf, as the person types it.
    #[command(view)]
    SetNote(String),
    /// Keeps the note of today's loaf.
    Keep,
    #[command(internal)]
    Kept(Result<(), FileError>),
    #[command(internal)]
    SetCode(Secret),
    /// Stays a member of the bakers' club on this computer.
    Join,
    #[command(internal)]
    Joined(bool),
}

impl Component for Notebook {
    type Command = NotebookCommand;

    fn start(&self, cx: &mut Cx<Self>) {
        cx.spawn_blocking(|| kept_code().is_some(), NotebookCommand::Joined);
    }

    fn view(&self) -> Element<NotebookCommand> {
        let baking = self.baking.get();
        col![
            form![
                stepper(baking.oven, BakingCommand::Oven),
                stepper(baking.loaves, BakingCommand::Loaves),
                text_field(&self.typed, NotebookCommand::SetNote),
                password_field(&self.code, NotebookCommand::SetCode)
                    .accessible_name(t!("loaf-code")),
            ],
            self.problem.as_ref().map(|problem| text(problem.reason())),
            self.is_member.then(|| text(t!("loaf-member"))),
            row![button(NotebookCommand::Keep).primary(), button(NotebookCommand::Join)],
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: NotebookCommand, cx: &mut Cx<Self>) {
        match command {
            NotebookCommand::SetNote(note) => self.typed = note,
            // ANCHOR: own_file
            NotebookCommand::Keep => {
                let name = format!("{}.txt", system::today());
                let file = FileRef::at(app::data_folder().join(name));
                let note = self.typed.clone();
                cx.spawn(async move { file.write(note).await }, NotebookCommand::Kept);
            }
            NotebookCommand::Kept(kept) => self.problem = kept.err(),
            // ANCHOR_END: own_file
            NotebookCommand::SetCode(code) => self.code = code,
            NotebookCommand::Join => {
                let code = self.code.clone();
                cx.spawn_blocking(move || keep_code(&code).is_ok(), NotebookCommand::Joined);
            }
            NotebookCommand::Joined(is_member) => self.is_member = is_member,
        }
    }
}

fn notebook() -> App {
    App::new("org.example.baking").stored::<Baking>().window(|| {
        let notebook = Notebook {
            baking: Shared::of_app(),
            typed: String::new(),
            problem: None,
            code: Secret::default(),
            is_member: false,
        };
        Window::new(notebook).size(420.0, 280.0)
    })
}

// ANCHOR: test
#[test]
fn settings_of_version_1_come_forward() {
    let mut app = TestApp::new(notebook());
    app.set_stored(BakingV1 { oven: 450 });
    app.expect(Role::SpinButton, "Loaves at once");
    let baking = app.stored::<Baking>();
    assert_eq!((baking.oven, baking.loaves), (232, 1));
}
// ANCHOR_END: test

#[test]
fn a_note_is_a_file_of_its_day() {
    let mut app = TestApp::new(notebook());
    app.click(Role::TextField, "Note");
    app.type_text("More salt");
    app.click(Role::Button, "Keep");
    app.settle();
    let mut files = std::fs::read_dir(app.data_folder()).unwrap().map(|file| file.unwrap().path());
    let note = files.find(|file| file.extension().is_some_and(|end| end == "txt")).unwrap();
    assert_eq!(std::fs::read_to_string(note).unwrap(), "More salt");
}

/// On a Dukovo, where the program `keyring` is.
#[dukui::test(machine)]
fn the_code_stays_in_the_keyring(app: &mut dukui::testing::MachineApp) {
    app.click(Role::TextField, "Code");
    app.type_text("rye-and-spelt");
    app.click(Role::Button, "Join");
    app.expect(Role::Label, "You are a member of the club.");
}
