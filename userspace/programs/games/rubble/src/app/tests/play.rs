// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game by the keys: it waits, flies, pauses by every way out, and comes
//! to its end.

use dukui::SystemEvent;

use super::*;
use crate::app::words;
use crate::kept::UnderWay;
use crate::rules::Game;

/// Lets every ball fall until the game is over.
fn lose(app: &mut TestApp) {
    for _ in 0..200 {
        if app.has(Role::Heading, "Game over") || app.has(Role::Heading, "A best game") {
            return;
        }
        app.press_code(KeyCode::Space);
        app.advance(Duration::from_millis(250));
    }
    panic!("the balls never fell: {:?}", status(app));
}

#[test]
fn the_first_start_of_all_opens_on_a_game_and_a_later_one_at_home() {
    let app = TestApp::new(rubble());
    let folder = app.data_folder();
    let mut app = at_evening(app);
    let waits = status(&mut app);
    assert_eq!((waits.page.as_str(), waits.paused), ("field", true));
    assert_eq!(waits.wall.as_deref(), Some("Level 1 · First Arch"));
    app.expect(
        Role::Label,
        "Break the bricks that hold the wall up, and the rest comes down by itself.",
    );
    app.press("Escape");
    app.settle();
    let home = status(&mut app);
    assert_eq!((home.page.as_str(), home.game), ("home", None), "it never began");
    let kept = stored::read::<UnderWay>(&folder).expect("the file can be read").value;
    assert!(kept.is_none_or(|kept| kept.game.is_none()), "nothing is kept");
    drop(app);

    let app = TestApp::new(rubble());
    stored::write(&app.data_folder(), &samples::results()).expect("it is written");
    assert_eq!(status(&mut at_evening(app)).page, "home");
}

#[test]
fn enter_starts_the_chosen_level_and_the_ball_waits_to_be_sent() {
    let mut app = with_walls(Mode::Journey);
    app.press("Enter");
    app.settle();
    let waits = status(&mut app);
    assert_eq!((waits.page.as_str(), waits.paused), ("field", true));
    assert_eq!(waits.wall.as_deref(), Some("Level 8 · Keystone"));
    app.expect(Role::Heading, "Space or a press sends the ball");
    app.advance(Duration::from_secs(5));
    assert_eq!(status(&mut app), waits, "nothing goes on by itself");
    app.press_code(KeyCode::Space);
    app.advance(Duration::from_millis(400));
    assert!(!status(&mut app).paused);
    app.expect_none(Role::Heading, "Space or a press sends the ball");
}

#[test]
fn a_game_pauses_by_every_way_out_and_goes_on_only_by_the_persons_word() {
    type Out = (&'static str, fn(&mut TestApp));
    let outs: [Out; 7] = [
        ("p", |app| app.press("P")),
        ("another window", |app| app.window(0).set_focused(false)),
        ("sleep", |app| app.run(AppCommand::HappenedAround(SystemEvent::Sleep))),
        ("lock", |app| app.run(AppCommand::HappenedAround(SystemEvent::Left))),
        ("the pointer let go", |app| app.run(AppCommand::Hold(false))),
        ("the statistics", |app| app.run(AppCommand::ShowStatistics)),
        ("the guide", |app| app.run(AppCommand::HowToPlay)),
    ];
    for (name, out) in outs {
        let mut app = flying();
        out(&mut app);
        app.settle();
        assert!(app.has(Role::Heading, "Paused"), "{name}");
        let paused = status(&mut app);
        app.window(0).set_focused(true);
        app.advance(Duration::from_secs(20));
        assert_eq!(status(&mut app), paused, "{name}: it goes on by itself");
    }
}

#[test]
fn after_go_on_a_ring_closes_for_a_second_before_the_ball_flies() {
    let mut app = flying();
    app.press("P");
    app.expect(Role::Heading, "Paused");
    app.press("Enter");
    app.expect_none(Role::Heading, "Paused");
    app.advance(Duration::from_millis(800));
    assert!(status(&mut app).paused, "the ring still closes");
    app.advance(Duration::from_millis(400));
    assert!(!status(&mut app).paused, "the ball flies");
}

#[test]
fn how_to_send_the_ball_is_told_no_more_once_it_flew() {
    let mut app = at_evening(TestApp::new(rubble()));
    app.expect(Role::Heading, "Space or a press sends the ball");
    app.press_code(KeyCode::Space);
    app.advance(Duration::from_millis(400));
    app.press("P");
    app.expect(Role::Heading, "Paused");
    app.press("Enter");
    app.advance(Duration::from_millis(500));
    assert!(status(&mut app).paused, "the ring still closes");
    app.expect_none(Role::Heading, "Space or a press sends the ball");
}

#[test]
fn a_game_waits_while_the_window_server_is_gone_and_goes_on_after_it() {
    let mut app = flying();
    app.advance(Duration::from_secs(1));
    let before = status(&mut app);
    app.end_window_server();
    app.start_window_server();
    app.window(0).set_focused(true);
    app.settle();
    app.expect(Role::Heading, "Paused");
    let paused = status(&mut app);
    assert_eq!((&paused.game, paused.score, paused.paused), (&before.game, before.score, true));
    app.press("Enter");
    app.advance(Duration::from_millis(1_200));
    assert!(!status(&mut app).paused, "the ball flies on");
}

#[test]
fn a_press_beside_the_plate_goes_on() {
    let mut app = flying();
    app.press("P");
    app.press_at((12.0, 300.0));
    app.release_at((12.0, 300.0));
    app.expect_none(Role::Heading, "Paused");
}

#[test]
fn escape_shows_home_and_the_game_waits_there() {
    let mut app = flying();
    app.press("Escape");
    app.settle();
    let home = status(&mut app);
    assert_eq!((home.page.as_str(), home.paused), ("home", true));
    app.expect(Role::Label, "Your game waits just as you left it.");
    app.press("Enter");
    assert_eq!(status(&mut app).page, "field");
}

#[test]
fn a_game_is_lost_after_three_balls_and_no_hasty_key_begins_another() {
    let mut app = flying();
    app.announcements();
    lose(&mut app);
    let over = status(&mut app);
    app.press("Enter");
    assert_eq!(status(&mut app), over, "it came too soon");
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    let last = said.iter().filter(|line| *line == "The last ball is lost.").count();
    assert_eq!(last, 1, "{said:?}");
    app.advance(Duration::from_millis(600));
    app.press("Enter");
    app.settle();
    let again = status(&mut app);
    assert_eq!((again.score, again.page.as_str()), (0, "field"));
    app.expect_none(Role::Heading, "Game over");
}

#[test]
fn help_is_offered_once_after_three_quick_losses() {
    let mut app = app();
    for lost in 0..4 {
        app.press("Enter");
        app.settle();
        assert_eq!(app.has(Role::Heading, "Three quick ones. Want some help?"), lost == 3);
        lose(&mut app);
        app.advance(Duration::from_millis(600));
    }
}

#[test]
fn a_level_is_played_whole_and_the_next_one_is_reached() {
    let mut app = app();
    // A ground that sends the ball back plays by itself.
    app.run(PreferencesCommand::SolidGround(true));
    app.run(PreferencesCommand::Speed(crate::rules::Speed::Fast));
    app.press("Enter");
    app.press_code(KeyCode::Space);
    for second in 0..900 {
        if app.has(Role::Button, "Next level") {
            break;
        }
        // The paddle goes about, so that no way repeats for ever.
        let way = if second % 4 < 2 { KeyCode::ArrowLeft } else { KeyCode::ArrowRight };
        app.press_code(way);
        // A ball that was caught waits for it.
        app.press_code(KeyCode::Space);
        app.advance(Duration::from_secs(1));
    }
    app.expect(Role::Heading, "Level 1 cleared");
    app.advance(Duration::from_millis(600));
    app.press("Enter");
    app.settle();
    let next = status(&mut app);
    assert_eq!(next.wall.as_deref(), Some("Level 2 · Steps · with help"));
    app.press("Escape");
    app.settle();
    assert!(app.has(Role::RadioButton, "Level 2 · Steps"));
}

#[test]
fn a_game_of_over_a_minute_is_not_lost_without_a_question() {
    let mut app = with_walls(Mode::Journey);
    app.run(BookCommand::Keep(samples::kept(samples::played(65))));
    app.settle();
    let kept = status(&mut app);
    app.press("Ctrl+N");
    app.settle();
    app.click(Role::Button, "Go on with it");
    app.settle();
    let now = status(&mut app);
    assert_eq!((now.score, now.page.as_str()), (kept.score, "field"));
    app.press("Ctrl+N");
    app.settle();
    app.click(Role::Button, "New game");
    app.settle();
    assert_eq!(status(&mut app).score, 0);
}

#[test]
fn help_marks_the_game_at_once_and_the_mark_stays() {
    let mut app = flying();
    app.run(PreferencesCommand::WidePaddle(true));
    app.advance(Duration::from_millis(200));
    assert!(status(&mut app).helped);
    app.run(PreferencesCommand::WidePaddle(false));
    app.advance(Duration::from_millis(200));
    assert!(status(&mut app).helped);
}

#[test]
fn a_level_that_is_not_reached_can_not_be_chosen() {
    let mut app = app();
    assert!(app.find(Role::RadioButton, "Level 1 · First Arch").is_checked());
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app).wall.as_deref(), Some("Level 1 · First Arch"));
    app.run(PreferencesCommand::Level(5));
    app.press("Escape");
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app).wall.as_deref(), Some("Level 1 · First Arch"));
}

#[test]
fn starting_a_level_again_asks_before_a_game_of_over_a_minute_is_lost() {
    let mut app = with_walls(Mode::Journey);
    app.run(BookCommand::Keep(samples::kept(samples::played(65))));
    app.settle();
    app.press("Enter");
    app.press("P");
    app.settle();
    let kept = status(&mut app);
    app.press("Ctrl+R");
    app.settle();
    assert_eq!(status(&mut app).score, kept.score);
    app.click(Role::Button, "Go on with it");
    app.settle();
    assert_eq!(status(&mut app).score, kept.score);
    app.press("Ctrl+R");
    app.settle();
    app.click(Role::Button, "New game");
    app.settle();
    assert_eq!(status(&mut app).score, 0);
}

#[test]
fn a_game_that_is_over_is_not_under_way_again_by_a_change_of_help() {
    let mut app = flying();
    lose(&mut app);
    app.advance(Duration::from_millis(600));
    app.run(PreferencesCommand::WidePaddle(true));
    app.advance(Duration::from_millis(200));
    app.press("Escape");
    app.settle();
    app.expect_none(Role::Label, "Your game waits just as you left it.");
    assert_eq!(status(&mut app).game, None);
}

#[test]
fn a_level_that_is_left_right_after_its_last_brick_is_cleared_all_the_same() {
    let mut app = app();
    let mut game = samples::cleared();
    assert_eq!(game.status(), crate::rules::Status::Cleared);
    game.mark_helped();
    app.press("Enter");
    app.press("Escape");
    app.settle();
    let number = 2;
    app.run(AppCommand::Stands { number, game: Arc::new(game) });
    app.settle();
    assert!(app.has(Role::RadioButton, "Level 9 · Row Houses"));
    app.run(PreferencesCommand::Level(9));
    app.settle();
    assert!(app.find(Role::RadioButton, "Level 9 · Row Houses").is_checked());
}

#[test]
fn a_pause_that_comes_as_the_ring_closes_holds() {
    let mut app = flying();
    app.press("P");
    app.run(AppCommand::Moves);
    app.advance(Duration::from_secs(3));
    app.expect(Role::Heading, "Paused");
    assert!(status(&mut app).paused);
}

#[test]
fn a_lost_wall_is_not_read_as_a_cleared_one() {
    let read = |game: &Game| words::said(&words::field(&game.seen()));
    assert!(read(&samples::lost()).ends_with("The last ball is lost."));
    assert!(read(&samples::cleared()).ends_with("The wall is cleared."));
}

#[test]
fn escape_pauses_in_full_screen_and_then_leaves_it() {
    let mut app = flying();
    app.press("F11");
    app.settle();
    assert!(app.window(0).is_full_screen());
    assert!(!status(&mut app).paused, "the game goes on over the whole screen");
    app.press("Escape");
    app.settle();
    assert!(status(&mut app).paused);
    assert!(app.window(0).is_full_screen(), "a second Escape leaves it");
    app.press("Escape");
    app.settle();
    let now = status(&mut app);
    assert!(now.paused && !app.window(0).is_full_screen());
    assert_eq!(now.page, "field", "a third goes home");
}

#[test]
fn a_double_press_on_a_level_plays_it() {
    let mut app = with_walls(Mode::Journey);
    app.click(Role::RadioButton, "Level 5 · Viaduct");
    app.advance(Duration::from_secs(1));
    app.click(Role::RadioButton, "Level 5 · Viaduct");
    app.settle();
    app.expect(Role::Label, "Level 5 of 24");
    app.advance(Duration::from_secs(1));
    app.double_click(Role::RadioButton, "Level 9 · Row Houses");
    app.settle();
    app.expect(Role::Label, "Level 5 of 24");
    app.double_click(Role::RadioButton, "Level 3 · The Lintel");
    app.settle();
    assert_eq!(status(&mut app).wall.as_deref(), Some("Level 3 · The Lintel"));
}
