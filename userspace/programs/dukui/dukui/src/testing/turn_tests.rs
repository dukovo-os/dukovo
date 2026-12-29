// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app whose window and command in a terminal share its files (ADR 1094):
//! a file written off the UI thread, and the turn that goes from one program
//! to the other.

use super::TestApp;
use crate::access::Role;
use crate::stored::{self, NoTurn, Turn};
use crate::{
    App, Carried, Commands, Component, Cx, Element, FileError, FileErrorKind, Model, ModelCx,
    Shared, Stored, Text, app, col, text,
};

/// What the person chose, which DukUI writes by itself.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "turn-prefs")]
struct Prefs {
    speed: u8,
    sound: bool,
}

#[derive(Commands)]
#[commands(model = Prefs, prefix = "turn-prefs")]
enum PrefsCommand {
    #[command(internal)]
    Speed(u8),
    #[command(internal)]
    Sound(bool),
}

impl Model for Prefs {
    type Command = PrefsCommand;

    fn run(&mut self, command: PrefsCommand, _: &mut ModelCx<Prefs>) {
        match command {
            PrefsCommand::Speed(speed) => self.speed = speed,
            PrefsCommand::Sound(sound) => self.sound = sound,
        }
    }
}

/// The game, which is written when the app says so.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "game")]
struct Game {
    moves: u32,
}

/// The app's side of a game that two programs go on with.
#[derive(Default)]
struct Table {
    turn: Option<Turn>,
    game: Game,
    written: Vec<Result<(), FileError>>,
}

#[derive(Commands)]
#[commands(model = Table, prefix = "turn-table")]
enum TableCommand {
    #[command(internal)]
    Take,
    #[command(internal)]
    Taken(Carried<Result<Turn, NoTurn>>),
    #[command(internal)]
    Move,
    #[command(internal)]
    Written(Result<(), FileError>),
    #[command(internal)]
    LetGo,
}

impl Model for Table {
    type Command = TableCommand;

    fn run(&mut self, command: TableCommand, cx: &mut ModelCx<Table>) {
        match command {
            TableCommand::Take => {
                let folder = app::data_folder();
                let take = move || Carried::new(Turn::take(&folder, "window"));
                cx.spawn_blocking(take, TableCommand::Taken);
            }
            TableCommand::Taken(turn) => {
                self.turn = turn.into_inner().ok();
                cx.read_stored_again();
            }
            TableCommand::Move => {
                self.game.moves += 1;
                let game = self.game.clone();
                cx.write_stored(app::data_folder(), game, TableCommand::Written);
            }
            TableCommand::Written(how) => self.written.push(how),
            TableCommand::LetGo => {
                if let Some(turn) = self.turn.take() {
                    cx.let_go(turn);
                }
            }
        }
    }
}

struct Board {
    prefs: Shared<Prefs>,
}

#[derive(Commands)]
#[commands(prefix = "turn-board")]
enum BoardCommand {}

impl Component for Board {
    type Command = BoardCommand;

    fn view(&self) -> Element<BoardCommand> {
        let Prefs { speed, sound } = *self.prefs.get();
        col![text(Text::data(&format!("Speed {speed}, sound {sound}")))]
    }

    fn run(&mut self, command: BoardCommand, _: &mut Cx<Board>) {
        match command {}
    }
}

fn table_app() -> TestApp {
    TestApp::new(
        App::new("org.dukovo.test")
            .stored::<Prefs>()
            .model(Table::default())
            .window(|| Board { prefs: Shared::of_app() }),
    )
}

fn written(app: &mut TestApp) -> Vec<Result<(), FileError>> {
    app.settle();
    Shared::<Table>::of_app().get().written.clone()
}

#[test]
fn a_value_is_written_off_the_ui_thread_and_its_end_is_a_command() {
    let mut app = table_app();
    app.run(TableCommand::Move);
    assert_eq!(written(&mut app), [Ok(())]);
    let found = stored::read::<Game>(&app.data_folder()).unwrap();
    assert_eq!(found.value, Some(Game { moves: 1 }));

    // Where the file belongs is something that no file takes the place of.
    let file = app.data_folder().join("game.toml");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    app.run(TableCommand::Move);
    assert!(matches!(&written(&mut app)[..], [Ok(()), Err(_)]));
}

#[test]
fn a_file_of_a_newer_version_is_told_and_stays() {
    let mut app = table_app();
    let file = app.data_folder().join("game.toml");
    std::fs::write(&file, "stored-version = 2\nmoves = 90\n").unwrap();
    app.run(TableCommand::Move);
    let [Err(why)] = &written(&mut app)[..] else { panic!("it is not to be written") };
    assert_eq!(why.kind(), FileErrorKind::Newer);
    assert!(std::fs::read_to_string(&file).unwrap().contains("90"));
}

#[test]
fn a_turn_goes_once_everything_that_was_changed_before_is_written() {
    let mut app = table_app();
    let folder = app.data_folder();
    app.run(TableCommand::Take);
    app.settle();
    let taken = Turn::take(&folder, "terminal").unwrap_err();
    assert_eq!(taken, NoTurn::Theirs("window".to_owned()));

    // A stored model waits half a second for its write, and a turn does not.
    app.run(PrefsCommand::Speed(3));
    app.run(TableCommand::Move);
    app.run(TableCommand::LetGo);
    app.settle();
    let _terminal = Turn::take(&folder, "terminal").unwrap();
    assert_eq!(stored::read::<Prefs>(&folder).unwrap().value.unwrap().speed, 3);
    assert_eq!(stored::read::<Game>(&folder).unwrap().value.unwrap().moves, 1);
}

#[test]
fn a_model_takes_what_the_other_program_changed_and_keeps_what_was_changed_here() {
    let mut app = table_app();
    let folder = app.data_folder();
    app.run(PrefsCommand::Speed(1));
    assert_eq!(app.stored::<Prefs>(), Prefs { speed: 1, sound: false });

    // The terminal sets the speed as the window sets the sound.
    stored::write(&folder, &Prefs { speed: 5, sound: false }).unwrap();
    app.run(PrefsCommand::Sound(true));
    let both = Prefs { speed: 5, sound: true };
    assert_eq!(app.stored::<Prefs>(), both);
    app.expect(Role::Label, "Speed 5, sound true");

    // Taking the turn is a reason to look.
    stored::write(&folder, &Prefs { speed: 7, sound: true }).unwrap();
    app.run(TableCommand::Take);
    app.settle();
    app.expect(Role::Label, "Speed 7, sound true");
}
