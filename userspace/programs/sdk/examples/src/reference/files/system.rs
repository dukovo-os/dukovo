// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file of the system's that an administrator has saved, by an app that
//! gives a service a longer time to stop.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{AdministratorQuestion, TestApp, TestFile, TestFolder};
use dukui::{
    FileCheck, FileMistake, FileSaving, NeverSaved, NotChecked, NotSaved, SavedAsAdministrator,
};

const SHOP: &str = "service_version = 3\nname = \"shop\"\n";

struct Mender {
    file: FileRef,
    /// What the file is to hold.
    text: String,
    /// How it is saved, once that is known.
    saving: Option<FileSaving>,
    says: Option<Text>,
    saved: Option<SavedAsAdministrator>,
}

#[derive(Commands)]
#[commands(prefix = "mender")]
enum MenderCommand {
    /// Gives the shop a minute to stop.
    Mend,
    /// Has the file be as it was.
    Undo,
    #[command(internal)]
    Read(Result<(FileSaving, Vec<u8>), FileError>),
    #[command(internal)]
    Checked(Result<Vec<FileMistake>, NotChecked>),
    #[command(internal)]
    Written(Result<SavedAsAdministrator, NotSaved>),
}

// ANCHOR: FileCheck
impl Mender {
    /// Has the service manager look at the new text first.
    fn mend(&mut self, cx: &mut Cx<Self>) {
        self.text.push_str("\n[stop]\nwait = 60\n");
        let check = FileCheck::Service("shop".into());
        cx.check_file(check, self.text.clone(), MenderCommand::Checked);
    }

    fn checked(&mut self, found: Result<Vec<FileMistake>, NotChecked>, cx: &mut Cx<Self>) {
        match found {
            Ok(mistakes) if mistakes.is_empty() => {
                cx.save_as_administrator(&self.file, self.text.clone(), MenderCommand::Written);
            }
            Ok(mistakes) => self.says = mistakes.first().map(mistake),
            Err(why) => self.says = Some(not_checked(why)),
        }
    }
}
// ANCHOR_END: FileCheck

// ANCHOR: FileMistake
/// The line, if the program knows it, and what is wrong in its words.
fn mistake(found: &FileMistake) -> Text {
    let words = found.words.as_str();
    match found.line {
        Some(line) => t!("mender-mistake", line = line, words = words),
        None => Text::data(words),
    }
}
// ANCHOR_END: FileMistake

// ANCHOR: NotChecked
/// It says nothing of the text, so the app does not call it wrong.
fn not_checked(why: NotChecked) -> Text {
    match why {
        NotChecked::Busy => t!("mender-busy"),
        _ => t!("mender-not-checked"),
    }
}
// ANCHOR_END: NotChecked

// ANCHOR: NotSaved
/// What the person is told. They know that they said no.
fn not_saved(why: &NotSaved) -> Option<Text> {
    match why {
        NotSaved::Canceled => None,
        NotSaved::Changed => Some(t!("mender-changed")),
        why => Some(why.reason()),
    }
}
// ANCHOR_END: NotSaved

// ANCHOR: FileSaving
/// Reads the file, and how it is saved.
async fn read(file: FileRef) -> Result<(FileSaving, Vec<u8>), FileError> {
    Ok((file.saving().await?, file.read().await?))
}

/// Whether the button can be pressed.
fn may_mend(saving: &FileSaving) -> bool {
    matches!(saving, FileSaving::Freely | FileSaving::AsAdministrator)
}
// ANCHOR_END: FileSaving

// ANCHOR: NeverSaved
/// The file to open instead: a link leads to it.
fn instead(saving: &FileSaving) -> Option<&str> {
    match saving {
        FileSaving::Never(NeverSaved::Link(leads)) => Some(leads),
        _ => None,
    }
}
// ANCHOR_END: NeverSaved

impl Component for Mender {
    type Command = MenderCommand;

    fn start(&self, cx: &mut Cx<Self>) {
        cx.spawn(read(self.file.clone()), MenderCommand::Read);
    }

    fn view(&self) -> Element<MenderCommand> {
        col![
            button(MenderCommand::Mend),
            button(MenderCommand::Undo),
            self.saving.as_ref().and_then(instead).map(|file| text(Text::data(file))),
            self.says.clone().map(text),
        ]
        .padding(Space::Margin)
    }

    fn command_state(&self, command: &MenderCommand) -> CommandState {
        let can = match command {
            MenderCommand::Mend => self.saving.as_ref().is_some_and(may_mend),
            MenderCommand::Undo => self.saved.is_some(),
            _ => true,
        };
        if can {
            CommandState::available()
        } else {
            CommandState::unavailable(t!("mender-not-now"))
        }
    }

    fn run(&mut self, command: MenderCommand, cx: &mut Cx<Self>) {
        match command {
            MenderCommand::Mend => self.mend(cx),
            MenderCommand::Checked(found) => self.checked(found, cx),
            // ANCHOR: SavedAsAdministrator
            MenderCommand::Written(Ok(saved)) => {
                self.says = Some(t!("mender-saved", name = saved.file().name()));
                self.saved = Some(saved);
            }
            MenderCommand::Undo => {
                if let Some(saved) = self.saved.take() {
                    cx.undo_as_administrator(&saved, MenderCommand::Written);
                }
            }
            // ANCHOR_END: SavedAsAdministrator
            MenderCommand::Written(Err(why)) => self.says = not_saved(&why),
            MenderCommand::Read(Ok((saving, bytes))) => {
                self.saving = Some(saving);
                self.text = String::from_utf8_lossy(&bytes).into_owned();
            }
            MenderCommand::Read(Err(why)) => self.says = Some(why.reason()),
        }
    }
}

fn mender(file: FileRef) -> Mender {
    Mender { file, text: String::new(), saving: None, says: None, saved: None }
}

fn app() -> App {
    let shop = || mender(FileRef::at("/etc/shop.toml"));
    App::new("org.example.mender").window(shop).opens_files(|file| Window::new(mender(file)))
}

/// The app with a file that is saved as `saving` says.
fn opened(saving: FileSaving) -> (TestApp, TestFolder, TestFile) {
    let mut app = TestApp::new(app());
    let folder = app.test_folder();
    let file = folder.file("shop.toml", SHOP).is_saved_by(saving);
    app.open_files([&file]);
    app.settle();
    (app, folder, file)
}

#[test]
fn an_administrator_has_the_file_saved_and_takes_it_back() {
    let (mut app, _folder, file) = opened(FileSaving::AsAdministrator);
    app.click(Role::Button, "Give it a minute to stop");
    app.answer_check(Ok(Vec::new()));
    app.settle();
    // ANCHOR: AdministratorQuestion
    let Some(AdministratorQuestion::Save(asked_of, text)) = app.administrator_question() else {
        panic!("nobody is asked");
    };
    assert_eq!(asked_of.name(), "shop.toml");
    assert!(text.ends_with(b"wait = 60\n"));
    // ANCHOR_END: AdministratorQuestion
    app.answer_administrator(Ok(()));
    app.settle();
    app.expect(Role::Label, "shop.toml is saved.");
    assert!(file.bytes().ends_with(b"wait = 60\n"));
    app.click(Role::Button, "Undo");
    app.answer_administrator(Ok(()));
    app.settle();
    assert_eq!(file.bytes(), SHOP.as_bytes());
}

#[test]
fn a_mistake_is_said_with_its_line_and_nothing_is_saved() {
    let (mut app, _folder, file) = opened(FileSaving::AsAdministrator);
    app.click(Role::Button, "Give it a minute to stop");
    let words = "at most 30".to_owned();
    app.answer_check(Ok(vec![FileMistake { line: Some(5), column: None, words }]));
    app.settle();
    app.expect(Role::Label, "Line 5: at most 30");
    assert_eq!(file.bytes(), SHOP.as_bytes());
}

#[test]
fn a_link_leads_to_another_file_and_a_no_says_nothing() {
    let link = NeverSaved::Link("/etc/web.toml".into());
    let (mut app, ..) = opened(FileSaving::Never(link));
    app.expect(Role::Label, "/etc/web.toml");
    assert!(!app.find(Role::Button, "Give it a minute to stop").is_enabled());
    assert_eq!(not_saved(&NotSaved::Canceled), None);
    assert_ne!(not_checked(NotChecked::Busy), not_checked(NotChecked::Failed));
}
