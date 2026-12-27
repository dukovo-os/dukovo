// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A board by the pointer and by the keys, from its first press to its end.

use super::*;
use crate::kept::UnderWay;

const MIDDLE: Cell = Cell { x: 4, y: 4 };

/// A Small board with its first clearing.
fn begun() -> TestApp {
    let mut app = waiting(BoardSize::Small);
    press(&mut app, MIDDLE);
    assert_eq!(table(&mut app).status, "playing");
    app
}

/// A closed tile of the board beside an open one.
fn closed(app: &mut TestApp) -> Cell {
    let table = table(app);
    let cells = (0..9).flat_map(|y| (0..9).map(move |x| Cell { x, y }));
    let is_open = |x: u8, y: u8| x < 9 && y < 9 && table.at(Cell { x, y }).is_ascii_digit();
    let mut beside = cells.filter(|&it| table.at(it) == '#').filter(|it| {
        is_open(it.x + 1, it.y) || is_open(it.x.wrapping_sub(1), it.y) || is_open(it.x, it.y + 1)
    });
    beside.next().expect("the board is not cleared")
}

/// Presses a mine of the board, which the kept game knows.
fn lose(app: &mut TestApp, game: &Game) {
    let grid = game.grid();
    let tiles = game.seen().tiles;
    let mine = (0..grid.len())
        .filter(|&at| tiles[at] == crate::rules::seen::Tile::Closed)
        .map(|at| grid.cell(at))
        .find(|&cell| samples::is_mine(game, cell))
        .expect("a mine is there");
    press(app, mine);
    app.settle();
    assert_eq!(table(app).status, "lost");
}

#[test]
fn the_first_start_of_all_opens_on_a_board_and_a_later_one_at_home() {
    let app = TestApp::new(mosaic());
    let folder = app.data_folder();
    let mut app = at_evening(app);
    assert_eq!((status(&mut app).page.as_str(), status(&mut app).seconds), ("board", 0));
    app.expect(
        Role::Label,
        "The first press always opens a clearing. A number counts the mines in the tiles around it.",
    );
    app.press("Escape");
    app.settle();
    assert_eq!(status(&mut app).page, "home");
    assert!(UnderWay::read(&folder).is_none(), "nothing is kept");
    drop(app);

    let app = TestApp::new(mosaic());
    stored::write(&app.data_folder(), &samples::results()).expect("it is written");
    assert_eq!(status(&mut at_evening(app)).page, "home");
}

#[test]
fn the_first_press_opens_a_clearing_and_the_clock_starts() {
    let mut app = waiting(BoardSize::Small);
    app.advance(Duration::from_secs(5));
    assert_eq!(status(&mut app).seconds, 0, "nobody pressed yet");
    press(&mut app, MIDDLE);
    let table = table(&mut app);
    assert_eq!(table.at(MIDDLE), '0');
    assert!(table.count('#') < 72);
    app.advance(Duration::from_secs(5));
    app.settle();
    assert!((4..=5).contains(&status(&mut app).seconds), "{:?}", status(&mut app));
}

#[test]
fn a_right_press_flags_and_flag_mode_swaps_the_two() {
    let mut app = begun();
    let cell = closed(&mut app);
    let at = place(&mut app, cell);
    app.right_click_at(at);
    app.settle();
    assert_eq!((table(&mut app).at(cell), status(&mut app).mines_left), ('F', 9));
    press(&mut app, cell);
    assert_eq!(table(&mut app).at(cell), 'F', "a flag keeps its tile closed");
    app.right_click_at(at);
    app.settle();
    assert_eq!(table(&mut app).at(cell), '#');
    app.run(PreferencesCommand::FlagMode(true));
    app.settle();
    press(&mut app, cell);
    assert_eq!(table(&mut app).at(cell), 'F');
}

#[test]
fn a_press_that_is_dragged_away_does_nothing() {
    let mut app = begun();
    let (cell, before) = (closed(&mut app), table(&mut app));
    let (from, to) = (place(&mut app, cell), place(&mut app, MIDDLE));
    app.press_at(from);
    app.drag_to(to);
    app.release_at(to);
    app.settle();
    assert_eq!(table(&mut app), before);
}

#[test]
fn a_finger_that_stays_flags() {
    let mut app = begun();
    let cell = closed(&mut app);
    app.long_press(Role::GridCell, &format!("Row {}, column {}, closed", cell.y + 1, cell.x + 1));
    app.settle();
    assert_eq!(table(&mut app).at(cell), 'F');
}

#[test]
fn a_number_with_its_flags_opens_the_rest_around_it() {
    let game = samples::begun(Size::Small, 5, samples::HERON);
    let mut app = with(Arc::new(game.clone()));
    let grid = game.grid();
    let shown = table(&mut app);
    let closed = |at: usize| {
        let near = grid.around(at).map(|near| grid.cell(near));
        near.filter(|&cell| shown.at(cell) == '#').collect::<Vec<_>>()
    };
    // A number with a safe tile beside it, whose mines all get their flags.
    let number = (0..grid.len())
        .find(|&at| {
            matches!(shown.at(grid.cell(at)), '1'..='8')
                && closed(at).iter().any(|&cell| !samples::is_mine(&game, cell))
        })
        .expect("a number has a safe tile beside it");
    for mine in closed(number).into_iter().filter(|&cell| samples::is_mine(&game, cell)) {
        let at = place(&mut app, mine);
        app.right_click_at(at);
        app.settle();
    }
    let before = table(&mut app);
    press(&mut app, grid.cell(number));
    let after = table(&mut app);
    assert!(after.count('#') < before.count('#'), "{after:?}");
    assert_ne!(after.status, "lost");
}

#[test]
fn a_board_is_played_with_the_keys_alone() {
    let mut app = waiting(BoardSize::Small);
    app.press_code(KeyCode::Home);
    app.press_code(KeyCode::ArrowDown);
    app.press_code(KeyCode::ArrowRight);
    app.press_code(KeyCode::Space);
    app.settle();
    assert_eq!(table(&mut app).status, "playing");
    app.press_code(KeyCode::KeyN);
    app.press_code(KeyCode::KeyF);
    app.settle();
    assert_eq!(status(&mut app).mines_left, 9, "the ring was on a closed tile");
    app.press_code(KeyCode::KeyF);
    app.settle();
    assert_eq!(status(&mut app).mines_left, 10);
    assert!(app.focused().is_some_and(|it| it.has_focus()));
}

#[test]
fn the_key_for_flags_turns_flag_mode_on_for_somebody_at_the_mouse() {
    let mut app = begun();
    app.press_code(KeyCode::KeyF);
    app.settle();
    assert!(app.find(Role::ToggleButton, "Flag mode").is_checked());
}

#[test]
fn a_pause_covers_the_board_and_the_clock_stands() {
    let mut app = begun();
    app.press("P");
    app.settle();
    app.expect(Role::Heading, "Paused");
    assert!(!app.has(Role::GridCell, "Row 5, column 5, clear"), "nothing of it shows");
    let paused = status(&mut app);
    app.advance(Duration::from_secs(20));
    assert_eq!(status(&mut app), paused);
    app.press("P");
    app.settle();
    app.expect_none(Role::Heading, "Paused");
    app.expect(Role::GridCell, "Row 5, column 5, clear");
}

/// Looking away covers nothing: the clock stands, and goes on with the
/// window.
#[test]
fn the_clock_stands_while_nobody_looks() {
    let mut app = begun();
    app.window(0).set_focused(true);
    app.window(0).set_focused(false);
    app.settle();
    let before = status(&mut app).seconds;
    app.advance(Duration::from_secs(20));
    app.settle();
    assert!(status(&mut app).seconds <= before + 1);
    app.expect(Role::GridCell, "Row 5, column 5, clear");
    app.window(0).set_focused(true);
    app.settle();
    app.advance(Duration::from_secs(5));
    app.settle();
    assert!(status(&mut app).seconds >= before + 4, "{:?}", status(&mut app));
}

#[test]
fn a_loss_is_explained_and_can_be_gone_on_from() {
    let game = samples::played(Size::Small, 5, samples::HERON, 0.5, 10);
    let mut app = with(Arc::clone(&game));
    lose(&mut app, &game);
    app.expect(Role::Heading, "That one was a mine");
    let told = app.query_id::<Option<Reason>>("mosaic.why", json!({})).expect("it answers");
    let told = told.expect("the reason is found");
    assert!(told.says.len() >= 2 && !told.numbers.is_empty(), "{told:?}");
    app.advance(Duration::from_secs(1));
    app.click(Role::Button, "Go on anyway");
    app.settle();
    let on = status(&mut app);
    assert!(on.says.contains(&"A mine went off, and you went on.".to_owned()), "{on:?}");
    clear(&mut app, 10);
    app.settle();
    let status = status(&mut app);
    assert!(status.says[0].starts_with("The board is cleared."), "{status:?}");
    assert_eq!(results(&app).all().won, 0, "it is no win");
    assert_eq!(results(&app).pictures.len(), 1);
}

/// The reason for a loss as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
struct Reason {
    says: Vec<String>,
    numbers: Vec<Spot>,
    safe: Vec<Spot>,
}

#[derive(Clone, Debug, PartialEq, QueryValue)]
struct Spot {
    row: u8,
    column: u8,
}

#[test]
fn a_cleared_board_shows_its_picture_and_enter_starts_the_next() {
    let mut app = begun();
    app.announcements();
    clear(&mut app, 10);
    app.settle();
    app.advance(Duration::from_secs(2));
    app.settle();
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert!(said.iter().any(|it| it.starts_with("The board is cleared.")), "{said:?}");
    assert_eq!(results(&app).all().won, 1);
    app.expect(Role::Button, "New board");
    app.press("Enter");
    app.settle();
    assert_eq!(table(&mut app).status, "waiting");
}

/// With Calm the picture is in its place at once.
#[test]
fn calm_leaves_out_the_light_that_spreads() {
    let mut app = begun();
    app.run(PreferencesCommand::Effects(Effects::Calm));
    clear(&mut app, 10);
    app.expect(Role::Button, "New board");
}

#[test]
fn a_board_of_over_a_minute_is_not_lost_without_a_question() {
    let mut app = with(samples::played(Size::Small, 5, samples::HERON, 0.5, 100));
    let kept = table(&mut app);
    app.press("Ctrl+N");
    app.settle();
    app.click(Role::Button, "Go on with it");
    app.settle();
    assert_eq!(table(&mut app), kept);
    app.press("Ctrl+N");
    app.settle();
    app.click(Role::Button, "New board");
    app.settle();
    assert_eq!(table(&mut app).status, "waiting");
}

#[test]
fn todays_board_has_its_clearing_open() {
    let mut app = app();
    app.click(Role::Button, "Today’s board");
    app.settle();
    let table = table(&mut app);
    assert_eq!((table.rows.len(), table.status.as_str()), (16, "waiting"));
    assert!(table.count('0') > 0);
    assert_eq!(status(&mut app).game.as_deref(), Some("Today’s board"));
}

/// The key that starts a board over asks as the one for a new board does:
/// it gives up as much.
#[test]
fn starting_a_board_of_over_a_minute_over_asks_first() {
    let mut app = with(samples::played(Size::Small, 5, samples::HERON, 0.5, 100));
    let kept = table(&mut app);
    app.press("Ctrl+R");
    app.settle();
    app.expect(Role::Button, "Go on with it");
    app.click(Role::Button, "Go on with it");
    app.settle();
    assert_eq!(table(&mut app), kept);
    app.hold("Ctrl+R", 3);
    app.press("Ctrl+R");
    app.settle();
    app.expect(Role::Button, "Go on with it");
    app.click(Role::Button, "Start this board again");
    app.settle();
    let status = status(&mut app);
    assert!(status.says.contains(&"This board was started again.".to_owned()), "{status:?}");
}

/// The day's board that is under way is gone on with, not laid anew.
#[test]
fn a_days_board_that_is_under_way_goes_on() {
    let mut app = app();
    app.click(Role::Button, "Today’s board");
    app.settle();
    let safe = table(&mut app).safe(40);
    press(&mut app, safe[0]);
    let kept = table(&mut app);
    app.press("Escape");
    app.settle();
    app.click(Role::Button, "Today’s board");
    app.settle();
    assert_eq!(table(&mut app), kept);
}

/// A day's board that was cleared is known: clearing it again is no second
/// win and no best time.
#[test]
fn a_days_board_cleared_before_counts_once() {
    let mut app = app();
    for _ in 0..2 {
        app.run(AppCommand::NewToday);
        app.settle();
        clear(&mut app, 40);
        app.advance(Duration::from_secs(2));
        app.settle();
        assert_eq!(table(&mut app).status, "won");
        app.run(AppCommand::GoHome);
        app.settle();
    }
    assert_eq!(results(&app).all().won, 1);
}

/// A board that its first clearing clears is won again as soon as it is
/// started over, and has the plate of a win.
#[test]
fn a_board_cleared_by_its_first_press_can_be_started_again() {
    let size = Size::Custom { columns: 5, rows: 5, mines: 3 };
    let going = std::sync::atomic::AtomicBool::new(false);
    let first = Cell { x: 0, y: 0 };
    let cleared = |number: &u64| {
        let mut game = Game::new(size, crate::rules::Kind::Any, *number, 0);
        game.lay(first, &going);
        game.open(first);
        game.status() == crate::rules::Status::Won
    };
    let number = (0..5_000).find(cleared).expect("such a board is met now and then");
    let mut app = with(Arc::new(Game::new(size, crate::rules::Kind::Any, number, 0)));
    press(&mut app, first);
    assert_eq!(table(&mut app).status, "won");
    app.advance(Duration::from_secs(2));
    app.settle();
    app.run(AppCommand::StartAgain);
    app.settle();
    assert_eq!(table(&mut app).status, "won");
    app.expect(Role::Button, "New board");
}

/// The clock of a board that nobody looked at stands after the computer
/// woke, too.
#[test]
fn waking_the_computer_is_no_look_at_the_board() {
    let mut app = begun();
    app.window(0).set_focused(true);
    app.window(0).set_focused(false);
    app.settle();
    let before = status(&mut app).seconds;
    app.sleep(Duration::from_secs(60));
    app.settle();
    app.advance(Duration::from_secs(20));
    app.settle();
    assert!(status(&mut app).seconds <= before + 1, "{:?}", status(&mut app));
}

/// A pause stays a pause while the person is asked about another board.
#[test]
fn a_question_over_a_paused_board_does_not_uncover_it() {
    let mut app = with(samples::played(Size::Small, 5, samples::HERON, 0.5, 100));
    app.press("P");
    app.press("Ctrl+N");
    app.settle();
    app.expect(Role::Button, "Go on with it");
    assert!(status(&mut app).paused);
}

/// In a window too small for sixteen pixels a tile the board scrolls, and
/// the ring stays in sight.
#[test]
fn a_large_board_in_a_small_window_scrolls_with_the_ring() {
    let mut app = waiting(BoardSize::Large);
    app.resize(320, 260);
    app.settle();
    app.press_code(KeyCode::End);
    app.settle();
    app.advance(Duration::from_secs(1));
    let at = place(&mut app, Cell { x: 29, y: 8 });
    assert!((0.0..320.0).contains(&at.0) && (0.0..260.0).contains(&at.1), "{at:?}");
}

/// The time of a press on a Large board with every tile told to a screen
/// reader. It is measured in a release build:
/// `cargo test --release -- --ignored --nocapture press_on_a_large`.
#[test]
#[ignore = "a measurement"]
fn a_press_on_a_large_board_is_quick() {
    let game = samples::begun(Size::Large, 3, samples::MOON_BAY);
    let mut app = with(Arc::new(game));
    app.resize(1024, 610);
    app.settle();
    let mut times = Vec::new();
    for _ in 0..60 {
        let Some(&cell) = table(&mut app).safe(99).first() else { break };
        let at = place(&mut app, cell);
        app.press_at(at);
        let began = std::time::Instant::now();
        app.release_at(at);
        app.has(Role::GridCell, "Row 1, column 1, closed");
        times.push(began.elapsed());
        app.settle();
    }
    times.sort_unstable();
    let (count, worst) = (times.len(), times[times.len() - 1]);
    println!("{count} presses, median {:?}, worst {worst:?}", times[count / 2]);
    assert!(times[count / 2] < Duration::from_millis(8));
}
