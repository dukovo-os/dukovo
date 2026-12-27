use dukui::access::Role;
use dukui::gpu::InputEvent;
use dukui::prelude::*;
use dukui::testing::{Ending, TestApp, TestFrame, json};
use serde::Deserialize;

use super::*;
use crate::look::NIGHT;
use crate::rules::{Comet, GROUND, Input, SHIP_Y, STEPS, Shot, WIDTH, stage};

/// A simple player: it goes under the lowest comet and fires all the time.
fn play(game: &mut Game, seconds: u32) {
    for _ in 0..STEPS * seconds {
        let lowest = game.comets.iter().max_by_key(|comet| comet.y);
        let away = lowest.map_or(0, |comet| comet.x - game.ship_x);
        game.step(Input {
            left: away < -40,
            right: away > 40,
            fire: true,
        });
    }
}

#[test]
fn a_thousand_games_keep_the_rules() {
    let mut stages = 0;
    for seed in 0..1000 {
        let mut game = Game::new(seed);
        play(&mut game, 30);
        for comet in &game.comets {
            assert!((0..WIDTH).contains(&comet.x), "seed {seed}: {game:?}");
            assert!(comet.y + comet.radius < GROUND, "seed {seed}: {game:?}");
        }
        assert!((0..WIDTH).contains(&game.ship_x), "seed {seed}: {game:?}");
        assert!(game.score > 0, "seed {seed}: {game:?}");
        stages += game.stage - 1;
    }
    assert!(stages > 1000, "a simple player gets past {stages} stages");
}

#[test]
fn a_game_nobody_plays_ends_with_the_third_ship() {
    let mut game = Game::new(3);
    let mut landed = 0;
    for _ in 0..STEPS * 60 {
        landed += u32::from(!game.step(Input::default()).is_empty());
    }
    assert_eq!((landed, game.ships, game.score), (3, 0, 0));
}

#[test]
fn a_kept_game_goes_on_as_it_would_have() {
    let mut game = Game::new(11);
    play(&mut game, 20);
    let mut kept = Game::deserialize(json!(game)).unwrap();
    play(&mut game, 20);
    play(&mut kept, 20);
    assert_eq!(game, kept);
}

#[test]
fn every_stage_can_be_played_and_none_is_slower_than_the_one_before() {
    for number in 1..100 {
        let (this, next) = (stage(number), stage(number + 1));
        assert!(this.comets > 0 && this.speed > 0 && this.gap >= 300);
        assert!(next.speed >= this.speed, "stage {number}");
    }
}

/// The loop with `game`, in a view 640 wide, a tenth of the sky's units.
fn playing(game: Game) -> TestFrame<World> {
    let mut frame = TestFrame::new(&Table {
        game,
        playing: true,
    });
    frame.resize(Size::new(640.0, 480.0));
    frame
}

#[test]
fn a_held_key_moves_the_ship_and_losing_the_keyboard_pauses() {
    let mut sky = playing(Game::new(1));
    sky.frames(30, [InputEvent::key_down(KeyCode::ArrowLeft)]);
    let report = sky.frames(1, [InputEvent::FocusLost]);
    assert!(matches!(report.sends(), [PlayCommand::Pause]));
    sky.update(&Table {
        game: Game::new(1),
        playing: false,
    });
    let report = sky.frames(1, []);
    let [PlayCommand::Stands(game)] = report.sends() else {
        panic!("a loop that is paused says how its game stands")
    };
    assert!(game.ship_x < WIDTH / 2 - 1000, "{game:?}");
}

#[test]
fn the_sky_looks_as_it_did() {
    let mut game = Game::new(7);
    let comet = |x, y, radius| Comet { x, y, radius };
    game.comets = vec![
        comet(1100, 1700, 270),
        comet(4700, 1200, 170),
        comet(3200, 2450, 270),
    ];
    let shot = |y| Shot { x: 3200, y };
    game.shots = vec![shot(SHIP_Y - 1200), shot(SHIP_Y - 600)];
    // Long enough for the upper shot to break the comet over it.
    let mut sky = playing(game);
    sky.frames(8, []).snapshot("sky");
    sky.set_scheme(Scheme::HighContrast);
    sky.frames(1, []).snapshot("sky-in-high-contrast");
}

/// How bright a color is to the eye, from 0 to 1, as WCAG counts it.
fn brightness(color: Color) -> f32 {
    let [red, green, blue] = color.srgb_channels().map(|channel| match channel {
        ..=0.04045 => channel / 12.92,
        _ => ((channel + 0.055) / 1.055).powf(2.4),
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

#[test]
fn what_is_played_with_stands_out_from_the_sky() {
    // A comet, and the ship, are what a player must not miss.
    let seen = [
        (NIGHT.comet, 4.5),
        (NIGHT.hull, 4.5),
        (NIGHT.wing, 3.0),
        (NIGHT.shot, 3.0),
        (NIGHT.tail, 3.0),
    ];
    // The mist is nowhere thicker than half of its color.
    let misty = Color::mix(NIGHT.sky[1], NIGHT.mist, 0.5);
    for ground in [NIGHT.sky[0], NIGHT.sky[1], misty] {
        for (color, least) in seen {
            let contrast = (brightness(color) + 0.05) / (brightness(ground) + 0.05);
            assert!(contrast >= least, "{color:?} on {ground:?}: {contrast}");
        }
    }
}

fn status(app: &mut TestApp) -> Seen {
    app.query_id("play.status", json!({})).unwrap()
}

#[test]
fn a_game_that_is_left_is_kept_by_the_loop_s_last_frame() {
    let mut app = TestApp::new(super::app());
    app.press_code(KeyCode::Enter);
    app.hold_code(KeyCode::ArrowLeft);
    app.advance_frames(60);
    // Nothing broke or landed yet, so the window knows of no move.
    let mut app = app.restarted(Ending::Quit, super::app());
    app.settle();
    let kept = Shared::<Kept>::of_app();
    assert!(kept.get().game.as_ref().unwrap().ship_x < WIDTH / 2 - 1000);
    app.expect(Role::Button, "Go on");
    app.press_code(KeyCode::Enter);
    app.settle();
    assert!(status(&mut app).playing);
}

#[test]
fn the_last_shot_begins_no_new_game() {
    let mut app = TestApp::new(super::app());
    app.press_code(KeyCode::Enter);
    app.hold_code(KeyCode::Space);
    while !app.has(Role::Heading, "Game over") {
        app.advance_frames(1);
    }
    app.press_code(KeyCode::Enter);
    app.settle();
    app.expect(Role::Heading, "Game over");
    app.advance(HASTY);
    app.press_code(KeyCode::Enter);
    app.settle();
    let now = status(&mut app);
    assert!(now.playing && now.score == 0 && now.best > 0, "{now:?}");
}
