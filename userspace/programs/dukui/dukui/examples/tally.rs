// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The points of a card evening, counted in a window or in a terminal, and
//! its tests (with the `testing` feature), as the handbook's page on what an
//! app keeps has them. Its messages are in `i18n/en-US/tally.ftl`, and the
//! records of its commands in `commands/tally.toml` and
//! `commands/tally-window.toml`.

#![forbid(unsafe_code)]

use std::path::Path;

// ANCHOR: value
use dukui::i18n::Translations;
use dukui::prelude::*;
use dukui::stored::{self, Folder, NoTurn, Turn};

/// The most rounds an evening has.
const ROUNDS_MOST: usize = 1_000;

/// The points of each round.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "tally", at_most = 64 << 10, yesterday, check = Tally::is_sound)]
struct Tally {
    rounds: Vec<u32>,
}

impl Tally {
    /// Whether the app could have written this: a person can edit the file.
    fn is_sound(&self) -> bool {
        self.rounds.len() <= ROUNDS_MOST
    }

    fn add(&mut self, points: u32) {
        self.rounds.truncate(ROUNDS_MOST - 1);
        self.rounds.push(points);
    }
}
// ANCHOR_END: value

// ANCHOR: terminal
/// `tally 12` in a terminal: counts a round and says how many there are.
fn count_in_terminal(folder: &Path, points: u32) -> Result<Text, FileError> {
    let _turn = match Turn::take(folder, "terminal") {
        Ok(turn) => turn,
        Err(NoTurn::Theirs(who)) => return Ok(t!("tally-elsewhere", place = who)),
        Err(NoTurn::Failed(why)) => return Err(why),
    };
    let found = stored::read::<Tally>(folder)?;
    let mut tally = found.value.unwrap_or_default();
    tally.add(points);
    stored::write(folder, &tally)?;
    let count = tally.rounds.len();
    Ok(match found.set_aside {
        None => t!("tally-rounds", count = count),
        Some(name) => t!("tally-damaged", count = count, name = name),
    })
}
// ANCHOR_END: terminal

// ANCHOR: window
/// The tally in the app with the window.
#[derive(Default)]
struct Desk {
    folder: Folder,
    tally: Tally,
    /// What went wrong the last time.
    failed: Option<FileError>,
}

#[derive(Commands)]
#[commands(model = Desk, prefix = "tally")]
enum DeskCommand {
    /// Counts a round.
    Add(u32),
    /// Has the terminal let go of the tally.
    BringHere,
    /// A file in the folder changed.
    #[command(internal)]
    Look,
    #[command(internal)]
    Asked(Option<String>),
    #[command(internal)]
    Opened(Carried<(Folder, Tally)>),
    #[command(internal)]
    Written(Result<(), FileError>),
}

impl Desk {
    /// Opens the folder, or asks the terminal for it where `asks`.
    fn open(asks: bool, cx: &mut ModelCx<Desk>) {
        let path = app::data_folder();
        let open = move || {
            let mut folder = Folder::open(path, "window");
            if asks {
                folder.ask();
            }
            let tally = folder.read().unwrap_or_default();
            (folder, tally)
        };
        cx.spawn_blocking(open, DeskCommand::Opened).latest("open");
    }
}

impl Model for Desk {
    type Command = DeskCommand;

    fn start(&self, cx: &mut ModelCx<Desk>) {
        Desk::open(false, cx);
    }

    fn subscriptions(&self) -> Subscriptions<DeskCommand> {
        // A program that asks changes a name in the folder, and so does one
        // that lets go because it was asked.
        subscriptions![watch(FileRef::at(app::data_folder()), |_| DeskCommand::Look)]
    }

    fn command_state(&self, command: &DeskCommand) -> CommandState {
        match (command, self.folder.elsewhere()) {
            (DeskCommand::Add(_), Some(who)) => {
                CommandState::unavailable(t!("tally-elsewhere", place = who))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: DeskCommand, cx: &mut ModelCx<Desk>) {
        match command {
            DeskCommand::Add(points) => {
                self.tally.add(points);
                if let Some(folder) = self.folder.writable() {
                    cx.write_stored(folder, self.tally.clone(), DeskCommand::Written);
                }
            }
            DeskCommand::BringHere => Desk::open(true, cx),
            DeskCommand::Look if self.folder.has_turn() => {
                let folder = app::data_folder();
                cx.spawn_blocking(move || Turn::asked(&folder), DeskCommand::Asked).latest("asked");
            }
            DeskCommand::Look => Desk::open(false, cx),
            DeskCommand::Asked(who) => {
                if let Some(turn) = who.and_then(|who| self.folder.hand_over(&who)) {
                    // It goes once every round is on the disk.
                    cx.let_go(turn);
                }
            }
            // One that waited behind the opening that has the turn now.
            DeskCommand::Opened(_) if self.folder.has_turn() => {}
            DeskCommand::Opened(opened) => (self.folder, self.tally) = opened.into_inner(),
            DeskCommand::Written(how) => self.failed = how.err(),
        }
    }
}
// ANCHOR_END: window

/// The app's window.
struct TallyWindow {
    desk: Shared<Desk>,
}

/// The window has no commands of its own.
#[derive(Commands)]
#[commands(prefix = "tally-window", uses(DeskCommand))]
enum WindowCommand {}

impl Component for TallyWindow {
    type Command = WindowCommand;

    fn view(&self) -> Element<WindowCommand> {
        let desk = self.desk.get();
        if let Some(who) = desk.folder.elsewhere() {
            let where_it_is = text(t!("tally-elsewhere", place = who));
            return col![where_it_is, button(DeskCommand::BringHere)];
        }
        let failed = desk.failed.as_ref().or(desk.folder.refused());
        let failed = failed.map(|why| text(why.reason()));
        let rounds = &desk.tally.rounds;
        let damaged = desk.folder.set_aside().first().map(|aside| {
            text(t!("tally-damaged", count = rounds.len(), name = aside.name.as_str()))
        });
        let sum: u32 = rounds.iter().sum();
        col![text(t!("tally-sum", sum = sum)), button(DeskCommand::Add(10)), damaged, failed]
    }

    fn run(&mut self, command: WindowCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

const ID: &str = "org.example.tally";

fn tally() -> App {
    App::new(ID).model(Desk::default()).window(|| TallyWindow { desk: Shared::of_app() })
}

// ANCHOR: main
fn main() -> dukui::Result {
    let Some(points) = std::env::args().nth(1) else { return tally().launch() };
    let said = match points.parse() {
        Ok(points) => count_in_terminal(&app::data_folder_of(ID)?, points)?,
        Err(_) => t!("tally-no-points", said = points),
    };
    println!("{}", Translations::of_person().format_plain(&said));
    Ok(())
}
// ANCHOR_END: main

#[cfg(all(test, feature = "testing"))]
mod tests {
    use dukui::testing::{Role, TestApp};

    use super::*;

    /// What `tally 5` prints.
    fn five_more(folder: &Path) -> String {
        let said = count_in_terminal(folder, 5).expect("the folder can be written");
        Translations::english().format_plain(&said)
    }

    // ANCHOR: test
    /// Lets the app see what changed in its folder.
    fn look(app: &mut TestApp) {
        app.run(DeskCommand::Look);
        app.settle();
    }

    #[test]
    fn the_terminal_goes_on_with_what_the_window_counted() {
        let mut app = TestApp::new(tally());
        app.settle();
        app.click(Role::Button, "Count 10");
        app.settle();
        let folder = app.data_folder();
        assert_eq!(five_more(&folder), "The tally is open in the window.");

        Turn::ask(&folder, "terminal").expect("the folder can be written");
        look(&mut app);
        app.expect(Role::Label, "The tally is open in the terminal.");
        assert_eq!(five_more(&folder), "2 rounds are counted.");

        app.click(Role::Button, "Bring It Here");
        app.settle();
        app.expect(Role::Label, "15 points");
    }
    // ANCHOR_END: test

    #[test]
    fn a_folder_that_is_opened_twice_at_once_stays_the_window_s() {
        let mut app = TestApp::new(tally());
        app.settle();
        Turn::ask(&app.data_folder(), "terminal").expect("the folder can be written");
        look(&mut app);
        app.run(DeskCommand::Look);
        app.run(DeskCommand::BringHere);
        app.settle();
        app.expect(Role::Label, "0 points");
    }

    #[test]
    fn a_tally_that_is_damaged_is_set_aside_in_the_terminal_too() {
        let app = TestApp::new(tally());
        let folder = app.data_folder();
        std::fs::write(folder.join("tally.toml"), "rounds = 3").expect("the folder is there");
        let said = five_more(&folder);
        assert!(said.ends_with("It is kept as tally.damaged.toml."), "{said}");
        assert!(folder.join("tally.damaged.toml").exists());
    }

    #[test]
    fn the_window_says_that_a_tally_was_damaged() {
        let mut app = TestApp::new(tally());
        std::fs::write(app.data_folder().join("tally.toml"), "rounds = 3").expect("it is there");
        app.settle();
        app.expect(Role::Label, "0 points");
        let kept = "0 rounds are counted. The tally before it was damaged. It is kept as \
                    tally.damaged.toml.";
        app.expect(Role::Label, kept);
    }
}
