// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The terminal game, key by key. Whole screens are compared with the files
//! in `screens/`; a run with `MEANDER_BLESS=1` writes them anew, to be read
//! before they are taken.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use dukui::i18n::Translations;
use dukui::stored::{self, Turn};
use dukui::time::Date;

use super::app::{App, Due, Key, Page};
use super::input::{Input, keys};
use super::screen::Paint;
use super::{Asked, asked, lines, terminal};
use crate::kept::{Results, UnderWay};
use crate::preferences::Mode;
use crate::rules::{Cell, Direction, Status};

/// A game in a folder of its own, which goes with it.
struct Fixture {
    app: App,
    folder: PathBuf,
}

fn folder() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("meander-text-{}-{number}", std::process::id());
    let path = std::env::temp_dir().join(name);
    fs::create_dir_all(&path).unwrap();
    path
}

fn day() -> Date {
    Date::new(2026, 12, 25).expect("a day")
}

impl Fixture {
    fn new() -> Fixture {
        Fixture::in_folder(folder())
    }

    fn in_folder(folder: PathBuf) -> Fixture {
        let mut app = App::new(folder.clone(), Translations::english(), day(), 1);
        app.resize(80, 24);
        Fixture { app, folder }
    }

    fn press(&mut self, keys: &[Key]) {
        for &key in keys {
            assert!(self.app.key(key), "{key:?} quit");
        }
    }

    fn screen(&self) -> String {
        self.app.draw().to_string()
    }

    fn head(&self) -> Cell {
        self.app.game.as_ref().expect("a game").seen().snakes[0].parts[0].cell
    }

    fn played(&self) -> u64 {
        self.app.game.as_ref().expect("a game").seen().played_ms
    }

    fn status(&self) -> Status {
        self.app.game.as_ref().expect("a game").seen().status
    }

    /// Lets the snake run until something but a move is due.
    fn run_to_the_end(&mut self) {
        while !matches!(self.status(), Status::Over(_)) {
            assert!(self.app.wait().is_some(), "{}", self.screen());
            self.app.tick();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // What a test leaves in the temporary folder is no failure of it.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Compares the screen with the file `screens/NAME.txt`.
fn golden(name: &str, fixture: &Fixture) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/text/screens").join(name);
    let path = path.with_extension("txt");
    let screen = fixture.screen();
    if std::env::var_os("MEANDER_BLESS").is_some() {
        fs::write(&path, &screen).unwrap();
    }
    let kept = fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(screen, kept, "{name}:\n{screen}");
}

const UP: Key = Key::Arrow(Direction::Up);
const DOWN: Key = Key::Arrow(Direction::Down);
const LEFT: Key = Key::Arrow(Direction::Left);
const RIGHT: Key = Key::Arrow(Direction::Right);
const SPACE: Key = Key::Letter(' ');

#[test]
fn the_home_page_offers_the_choices_and_enter_starts() {
    let mut fixture = Fixture::new();
    golden("home", &fixture);
    fixture.press(&[UP, UP, UP, LEFT]);
    assert_eq!(fixture.app.preferences.speed, crate::rules::Speed::Relaxed);
    fixture.press(&[Key::Enter]);
    assert_eq!(fixture.app.page, Page::Play);
    assert_eq!(fixture.app.wait(), None, "the snake waits for the first turn");
    golden("play", &fixture);
    fixture.press(&[UP]);
    assert_eq!(fixture.app.wait(), Some((Due::Move, Duration::from_secs(1) / 6)));
}

#[test]
fn space_pauses_and_escape_keeps_the_game_for_the_next_start() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, UP]);
    fixture.app.tick();
    fixture.press(&[SPACE]);
    assert_eq!(fixture.app.wait(), None);
    golden("paused", &fixture);
    let head = fixture.head();
    fixture.press(&[LEFT, Key::Escape]);
    assert_eq!(fixture.app.page, Page::Home);
    assert!(fixture.screen().contains("[Go on, 0 points]"), "{}", fixture.screen());
    let kept = fixture.folder.clone();
    fixture.app = App::new(folder(), Translations::english(), day(), 1);
    let mut again = Fixture::in_folder(kept);
    again.press(&[Key::Enter]);
    assert_eq!((again.head(), again.app.paused), (head, true));
    // The snake goes up already, and waited for a turn.
    again.press(&[UP]);
    assert!(!again.app.paused && again.app.wait().is_some());
}

#[test]
fn keys_of_the_first_half_second_after_the_end_do_not_start_a_new_game() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, UP]);
    fixture.run_to_the_end();
    assert_eq!(fixture.app.wait(), Some((Due::Settled, Duration::from_millis(500))));
    fixture.press(&[Key::Enter]);
    assert!(matches!(fixture.status(), Status::Over(_)));
    golden("over", &fixture);
    fixture.app.tick();
    fixture.press(&[Key::Enter]);
    assert_eq!(fixture.status(), Status::Waiting);
    assert_eq!(fixture.app.results.unaided.games, 1);
    let kept = stored::read::<Results>(&fixture.folder).unwrap().value;
    assert_eq!(kept.as_ref(), Some(&fixture.app.results));
}

#[test]
fn a_small_terminal_says_so_and_the_game_waits_paused_when_it_is_large_again() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, UP]);
    fixture.app.resize(57, 24);
    assert_eq!(fixture.app.wait(), None);
    golden("small", &fixture);
    fixture.app.resize(58, 23);
    assert_eq!(fixture.app.wait(), None);
    fixture.app.resize(58, 24);
    assert_eq!(fixture.app.wait(), None, "nobody was ready for the snake to go on");
    fixture.press(&[SPACE]);
    assert!(fixture.app.wait().is_some());
    golden("narrowest", &fixture);
}

#[test]
fn a_night_maze_shows_for_two_seconds_and_then_gets_dark() {
    let mut fixture = Fixture::new();
    fixture.app.preferences.mode = Mode::Mazes;
    fixture.app.preferences.maze = 16;
    for maze in 1..16 {
        fixture.app.results.maze_cleared(maze, false);
    }
    fixture.press(&[Key::Enter, Key::Enter]);
    let shows_whole = |fixture: &Fixture| {
        let seen = fixture.app.game.as_ref().expect("a game").seen();
        seen.tiles.iter().all(Option::is_some)
    };
    assert!(shows_whole(&fixture));
    assert_eq!(fixture.app.wait(), Some((Due::Dark, Duration::from_secs(2))));
    fixture.app.tick();
    assert!(!shows_whole(&fixture));
    assert_eq!(fixture.app.wait(), None);
}

/// A terminal that closes while the program is stopped wakes it only to end
/// it, and by then the window may have played on.
#[test]
fn a_game_that_was_let_go_at_a_stop_is_not_written_again() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, UP]);
    fixture.app.pause();
    let _window = Turn::take(&fixture.folder, "window").expect("the turn");
    let mut game = UnderWay::read(&fixture.folder).expect("the game was kept");
    game.step();
    stored::write(&fixture.folder, &UnderWay { game: Some(game.clone()) }).unwrap();
    fixture.app.keep();
    assert_eq!(UnderWay::read(&fixture.folder), Some(game));
}

/// The next start then finds the game, and it ends again.
#[test]
fn a_game_whose_results_can_not_be_written_stays_kept() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, UP]);
    fixture.app.keep();
    let kept = UnderWay::read(&fixture.folder).expect("the game is kept");
    // A folder where the file should be is a write that fails.
    fs::create_dir_all(fixture.folder.join("results.toml").join("in-the-way")).unwrap();
    fixture.run_to_the_end();
    assert_eq!(UnderWay::read(&fixture.folder), Some(kept));
}

#[test]
fn a_game_that_goes_on_is_kept_every_ten_seconds() {
    let mut fixture = Fixture::new();
    fixture.app.preferences.edges = crate::rules::Edges::WrapAround;
    fixture.press(&[Key::Enter, UP]);
    let kept = |fixture: &Fixture| {
        UnderWay::read(&fixture.folder).expect("the game is kept").seen().played_ms
    };
    while fixture.played() < 20_100 {
        assert!(kept(&fixture) + 11_000 > fixture.played());
        fixture.app.tick();
        // The write goes on beside the moves, and is over long before the
        // next.
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_statistics_scroll_no_further_than_their_end() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter]);
    let game = fixture.app.game.clone().expect("a game");
    let mut seen = game.seen();
    for score in 1..=20 {
        seen.score = score;
        fixture.app.results.record(&seen, game.choice(), day());
    }
    fixture.press(&[Key::Escape, Key::Letter('s')]);
    fixture.press(&[DOWN; 40]);
    let end = fixture.screen();
    fixture.press(&[UP]);
    assert_ne!(fixture.screen(), end, "the first press up shows");
}

#[test]
fn a_game_in_lines_is_let_go_while_no_line_comes() {
    let folder = folder();
    let (answers, input) = std::io::pipe().unwrap();
    let (began, begins) = std::sync::mpsc::channel();
    let played = folder.clone();
    let playing = std::thread::spawn(move || {
        let mut app = App::new(played, Translations::english(), day(), 1);
        began.send(()).unwrap();
        let mut out = Vec::new();
        lines(&mut app, std::io::BufReader::new(answers), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    });
    begins.recv().unwrap();
    let asks = std::time::Instant::now();
    while Turn::take(&folder, "window").is_err() {
        assert!(asks.elapsed() < Duration::from_secs(10), "nobody let go");
        Turn::ask(&folder, "window").unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(input);
    assert!(playing.join().unwrap().contains("The game was kept for the other place."));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn l_says_where_the_berry_is_until_the_next_turn() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, Key::Letter('l')]);
    assert!(fixture.screen().contains("The berry is "), "{}", fixture.screen());
    assert!(fixture.screen().contains("Ahead: "));
    fixture.press(&[UP]);
    assert!(!fixture.screen().contains("The berry is "));
}

#[test]
fn a_new_game_over_a_long_one_asks_first() {
    let mut fixture = Fixture::new();
    fixture.app.preferences.edges = crate::rules::Edges::WrapAround;
    fixture.press(&[Key::Enter, UP]);
    // Round and round, clear of itself.
    while fixture.played() <= 60_000 {
        fixture.app.tick();
    }
    let played = fixture.played();
    fixture.press(&[Key::Escape, UP, Key::Enter]);
    golden("give-up", &fixture);
    fixture.press(&[Key::Escape]);
    assert_eq!(fixture.played(), played);
    fixture.press(&[Key::Enter, Key::Enter]);
    assert_eq!(fixture.played(), 0);
}

#[test]
fn the_mazes_page_starts_no_maze_beyond_the_highest_reached() {
    let mut fixture = Fixture::new();
    fixture.app.preferences.mode = Mode::Mazes;
    fixture.app.results.maze_cleared(1, false);
    fixture.press(&[Key::Enter]);
    golden("mazes", &fixture);
    fixture.press(&[DOWN, DOWN, DOWN, RIGHT, Key::Enter]);
    assert_eq!(fixture.app.preferences.maze, 2);
    assert!(fixture.screen().contains("Maze 2, tries 3, 0 of 12"), "{}", fixture.screen());
}

#[test]
fn a_day_of_the_last_seven_can_be_made_up() {
    let mut fixture = Fixture::new();
    fixture.app.preferences.mode = Mode::Today;
    fixture.press(&[Key::Enter]);
    golden("today", &fixture);
    fixture.press(&[LEFT; 9]);
    assert_eq!(fixture.app.page, Page::Today(7));
    fixture.press(&[Key::Enter]);
    let choice = fixture.app.game.as_ref().expect("a game").choice();
    assert_eq!(choice, crate::rules::Choice::Today { day: day().plus_days(-7) });
}

#[test]
fn the_letters_turn_leaf_and_the_arrows_river_and_the_game_kept_before_stays() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, UP]);
    fixture.app.tick();
    let solo = fixture.head();
    fixture.press(&[Key::Escape]);
    fixture.app.preferences.mode = Mode::Two;
    fixture.press(&[UP, Key::Enter]);
    fixture.press(&[Key::Letter('s'), DOWN]);
    fixture.app.tick();
    golden("two", &fixture);
    while !matches!(fixture.status(), Status::Over(_)) {
        match fixture.status() {
            Status::RoundOver(_) => fixture.press(&[Key::Enter]),
            // The first turn of either starts both.
            Status::Waiting => fixture.press(&[Key::Letter('s')]),
            _ => fixture.app.tick(),
        }
    }
    fixture.app.tick();
    fixture.press(&[Key::Escape]);
    assert_eq!(fixture.head(), solo);
}

#[test]
fn statistics_and_keys_are_pages_of_their_own() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, UP]);
    fixture.run_to_the_end();
    fixture.press(&[Key::Escape, Key::Letter('s')]);
    golden("statistics", &fixture);
    fixture.press(&[DOWN, Key::Escape, Key::Letter('?')]);
    golden("keys", &fixture);
    fixture.press(&[Key::Escape]);
    assert_eq!(fixture.app.page, Page::Home);
    assert!(!fixture.app.key(Key::Letter('q')));
}

#[test]
fn the_game_is_in_one_place_and_can_be_brought_over() {
    let folder = folder();
    let window = Turn::take(&folder, "window").expect("the turn");
    let mut fixture = Fixture::in_folder(folder);
    golden("elsewhere", &fixture);
    fixture.press(&[Key::Enter]);
    assert_eq!(Turn::asked(&fixture.folder).as_deref(), Some("terminal"));
    fixture.app.second();
    assert!(fixture.screen().contains("Asking for the game"));
    window.let_go();
    fixture.app.second();
    assert_eq!(fixture.app.page, Page::Home);
    // And away again.
    fixture.press(&[Key::Enter, UP]);
    Turn::ask(&fixture.folder, "window").unwrap();
    fixture.app.second();
    assert!(fixture.screen().contains("This game goes on in a window"), "{}", fixture.screen());
    assert!(Turn::take(&fixture.folder, "window").is_ok());
}

#[test]
fn without_color_every_thing_still_has_a_shape_of_its_own() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter]);
    let screen = fixture.app.draw();
    let mut plain = Vec::new();
    terminal::write(&mut plain, None, &screen, false).unwrap();
    let plain = String::from_utf8(plain).unwrap();
    // Every color is set with a code of the 38 family.
    assert!(!plain.contains("\x1b[38;"), "{plain:?}");
    let mut colored = Vec::new();
    terminal::write(&mut colored, None, &screen, true).unwrap();
    assert!(String::from_utf8(colored).unwrap().contains("\x1b[38;5;2m"));
    assert_eq!(screen.glyph(1, 0).paint, Paint::Plain);
}

#[test]
fn a_console_with_no_second_screen_is_left_empty() {
    let mut out = Vec::new();
    terminal::leave(&mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    let (before, after) = out.split_once("\x1b[?1049l").unwrap();
    assert!(before.contains("\x1b[2J\x1b[1;1H") && after.is_empty(), "{out:?}");
}

#[test]
fn only_what_changed_is_written() {
    let mut fixture = Fixture::new();
    let before = fixture.app.draw();
    let mut same = Vec::new();
    terminal::write(&mut same, Some(&before), &before, false).unwrap();
    assert_eq!(same, b"\x1b[0m");
    fixture.press(&[UP]);
    let mut changed = Vec::new();
    terminal::write(&mut changed, Some(&before), &fixture.app.draw(), false).unwrap();
    assert!(changed.len() > same.len() && changed.len() < 200, "{changed:?}");
}

#[test]
fn a_game_in_lines_moves_when_told_and_is_marked_as_helped() {
    let mut fixture = Fixture::new();
    let input = "new\nup\n\n3\nwhere\nfrobnicate\nstatistics\nquit\nup\n";
    let mut out = Vec::new();
    lines(&mut fixture.app, input.as_bytes(), &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.starts_with("Meander, in lines."), "{out}");
    assert!(out.contains("The snake waits for your first turn."), "{out}");
    assert!(out.contains("There is no such command."));
    assert!(out.trim_end().ends_with("The game is kept."), "{out}");
    assert!(!out.contains('\u{2068}'));
    let seen = fixture.app.game.as_ref().expect("a game").seen();
    assert!(seen.helped);
    // One move up, one on, and three.
    assert_eq!(seen.snakes[0].parts[0].cell.y, 10 - 5, "{out}");
}

#[test]
fn a_game_in_lines_runs_to_its_end_and_says_how() {
    let mut fixture = Fixture::new();
    let mut said = Vec::new();
    for line in ["new", "up", "40", "status"] {
        said.extend(fixture.app.command(line).0);
    }
    let said = said.join("\n");
    assert!(said.contains("You ran into the wall."), "{said}");
    assert_eq!(fixture.app.results.helped.games, 1);
}

#[test]
fn the_bytes_of_the_terminal_are_keys_also_when_they_come_apart() {
    let mut bytes = b"w\x1b[A\x1bOB\r \x03\x1a\xc3\x1b[".to_vec();
    let got = keys(&mut bytes, true);
    let key = Input::Key;
    let letter = |letter| Input::Key(Key::Letter(letter));
    assert_eq!(
        got,
        [
            letter('w'),
            key(UP),
            key(DOWN),
            key(Key::Enter),
            letter(' '),
            Input::Quit,
            Input::Suspend
        ]
    );
    assert_eq!(bytes, b"\x1b[");
    bytes.push(b'D');
    assert_eq!(keys(&mut bytes, true), [key(LEFT)]);
    bytes.push(0x1b);
    assert_eq!(keys(&mut bytes, true), []);
    assert_eq!(keys(&mut bytes, false), [key(Key::Escape)]);
    assert!(bytes.is_empty());
}

#[test]
fn a_game_that_stops_for_a_while_waits_paused() {
    let mut fixture = Fixture::new();
    fixture.press(&[Key::Enter, UP]);
    fixture.app.pause();
    assert_eq!((fixture.app.paused, fixture.app.wait()), (true, None));
}

#[test]
fn an_argument_nobody_knows_is_an_error_with_a_hint() {
    let of = |arguments: &[&str]| asked(arguments.iter().map(|one| (*one).to_owned()));
    assert_eq!(of(&["--text", "--seed", "7"]), Ok(Asked::Play { plain: false, seed: Some(7) }));
    assert_eq!(of(&["--plain"]), Ok(Asked::Play { plain: true, seed: None }));
    assert_eq!(of(&["--help", "--nonsense"]), Ok(Asked::Help));
    assert_eq!(of(&["--version"]), Ok(Asked::Version));
    let words = Translations::english();
    for arguments in [&["--colour"][..], &["--seed"], &["--seed", "x"]] {
        let why = words.format_plain(&of(arguments).expect_err("refused"));
        assert!(why.ends_with("Type meander --help."), "{why}");
    }
}
