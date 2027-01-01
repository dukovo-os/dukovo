// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop, driven a frame at a time with no window.

use dukui::gpu::PointerLock;
use dukui::layout::Size;
use dukui::style::Scheme;
use dukui::testing::TestFrame;
use dukui::widget::{KeyCode, PointerButton};

use super::*;
use crate::app::samples;
use crate::preferences::Preferences;
use crate::rules::tests::player::{Hands, Player};
use crate::rules::{Choice, Ending, HEIGHT, Input, Place, STEPS, Speed, Steer, WIDTH};

mod cost;

const FRAME: Duration = Duration::from_nanos(16_666_667);
const VIEW: Size = Size { width: 760.0, height: 590.0 };

fn table(game: Game) -> Table {
    let keys = Preferences::default().keys;
    Table {
        number: 1,
        help: game.help(),
        game: Arc::new(game),
        paused: false,
        steering: Steering { keys, mouse: 1.0, holds: true },
        calm: false,
        outlines: false,
        zaps: 0,
    }
}

fn world(table: &Table) -> TestFrame<World> {
    let mut world = TestFrame::new(table);
    world.resize(VIEW);
    world.frame([], FRAME);
    world
}

/// The first stage alone, once its card is gone.
fn begun() -> Game {
    let mut game = samples::game(samples::alone(1));
    for _ in 0..crate::rules::OPENING {
        game.step(Input::default()).for_each(drop);
    }
    game
}

/// The world of a game that goes on, with the ring closed.
fn goes_on(change: impl FnOnce(&mut Table)) -> TestFrame<World> {
    let mut table = table(begun());
    change(&mut table);
    let mut world = world(&table);
    world.frame([], RING);
    world.frame([], FRAME);
    assert_eq!(world.content().going, Going::Goes);
    world
}

fn ship(world: &TestFrame<World>) -> Place {
    world.content().seen.ship.expect("the ship is there").at.place
}

/// The game in what a frame sent, if it sent one.
fn told(sends: &[AppCommand]) -> Option<Arc<Game>> {
    sends.iter().rev().find_map(|send| match send {
        AppCommand::Stands { game, .. } => Some(game.clone()),
        _ => None,
    })
}

#[test]
fn a_new_game_begins_with_its_card_and_one_from_before_with_the_ring() {
    let mut new = world(&table(samples::game(samples::alone(1))));
    assert_eq!(new.content().going, Going::Goes);
    assert!(new.frame([], FRAME).next() == Next::Frame && new.content().seen.opening);

    let mut before = world(&table(begun()));
    let stood = before.content().seen.played_ms;
    before.frames(58, []);
    assert_eq!(before.content().seen.played_ms, stood, "nothing moves until the ring is closed");
    before.frames(10, []);
    assert!(before.content().seen.played_ms > stood);
}

#[test]
fn a_window_that_loses_the_keyboard_and_the_key_for_it_pause() {
    for event in [InputEvent::FocusLost, InputEvent::key_down(KeyCode::KeyP)] {
        let mut world = goes_on(|_| ());
        let left = world.frame([event.clone()], FRAME);
        let sends = left.sends();
        assert!(sends.iter().any(|send| matches!(send, AppCommand::Pause)), "{event:?}");
        assert!(told(sends).is_some());
        let at = world.content().seen.played_ms;
        let still = world.frame([], Duration::from_secs(5));
        assert!(still.next() == Next::Idle && still.sends().is_empty());
        assert_eq!(world.content().seen.played_ms, at);
    }
}

#[test]
fn a_game_that_nobody_saw_for_a_while_pauses() {
    let mut world = goes_on(|_| ());
    let before = world.content().seen.played_ms;
    let hidden = world.frame([], Duration::from_secs(5));
    assert!(hidden.sends().iter().any(|send| matches!(send, AppCommand::Pause)));
    assert_eq!(world.content().seen.played_ms, before);
}

#[test]
fn the_ship_goes_as_far_as_a_mouse_that_is_held() {
    let mut world = goes_on(|table| table.steering.mouse = 0.5);
    world.set_pointer_lock(PointerLock::Held);
    let from = ship(&world);
    let unit = world.content().easel.as_ref().expect("a frame was drawn").field().unit();
    let by = Vector::new(-60.0 * unit, 0.0);
    world.frame([InputEvent::pointer_moved_by(by)], FRAME);
    world.frames(60, []);
    let moved = ship(&world).x - from.x;
    assert!((moved + 30 * Place::UNIT).abs() <= 2, "{moved} at half the speed");
    // However far it goes, the ship stays in the field and comes back at
    // once.
    world.frame([InputEvent::pointer_moved_by(Vector::new(-1.0e9, 0.0))], FRAME);
    world.frames(120, []);
    let edge = ship(&world).x;
    world.frame([InputEvent::pointer_moved_by(Vector::new(20.0 * unit, 0.0))], FRAME);
    world.frames(60, []);
    assert!(ship(&world).x > edge && edge >= 0);
}

#[test]
fn where_the_pointer_can_not_be_held_the_ship_goes_under_it() {
    let mut world = goes_on(|_| ());
    world.set_pointer_lock(PointerLock::Refused);
    let field = *world.content().easel.as_ref().expect("a frame was drawn").field();
    let to = Place { x: WIDTH / 4, y: HEIGHT * 9 / 10 };
    world.frame([InputEvent::pointer_moved(field.at(to))], FRAME);
    world.frames(90, []);
    let there = ship(&world);
    assert!((there.x - to.x).abs() < Place::UNIT && (there.y - to.y).abs() < Place::UNIT);
}

/// The finger hides what is under it, so the ship flies above it.
#[test]
fn a_finger_has_the_ship_above_it_which_fires_and_a_second_one_zaps() {
    let mut world = world(&with_the_zap());
    world.frame([], RING);
    world.frame([], FRAME);
    let field = world.content().easel.as_ref().expect("a frame was drawn").field();
    let at = field.at(Place { x: WIDTH / 4, y: HEIGHT * 7 / 8 });
    let touches = InputEvent::pointer_down(at + Vector::new(0.0, 64.0)).by_finger(1);
    world.frame([touches], FRAME);
    world.frames(60, []);
    let there = ship(&world);
    assert!((there.x - WIDTH / 4).abs() < 2 * Place::UNIT, "{there:?}");
    assert!((there.y - HEIGHT * 7 / 8).abs() < 2 * Place::UNIT, "{there:?}");
    assert!(!world.content().seen.bolts.is_empty(), "it fires while the finger is down");
    let zap = world.content().seen.zap;
    world.frame([InputEvent::pointer_down(at).by_finger(2)], FRAME);
    world.frames(2, []);
    assert!(world.content().seen.zap < zap);
}

/// The finger that sent the Zap lies somewhere else, and may stay there as
/// the first one is lifted to go on from another place.
#[test]
fn a_second_finger_never_gets_the_ship() {
    let mut world = goes_on(|_| ());
    let field = *world.content().easel.as_ref().expect("a frame was drawn").field();
    let at = field.at(Place { x: WIDTH / 4, y: HEIGHT * 7 / 8 }) + Vector::new(0.0, 64.0);
    let other = field.at(Place { x: WIDTH * 7 / 8, y: HEIGHT * 7 / 8 });
    world.frame([InputEvent::pointer_down(at).by_finger(1)], FRAME);
    world.frame([InputEvent::pointer_down(other).by_finger(2)], FRAME);
    world.frames(60, []);
    let there = ship(&world);
    world.frame([InputEvent::pointer_up(at).by_finger(1)], FRAME);
    world.frame([InputEvent::pointer_moved(other).by_finger(2)], FRAME);
    world.frames(60, []);
    assert_eq!(ship(&world), there, "it waits where it was left");
    world.frame([InputEvent::pointer_down(at).by_finger(3)], FRAME);
    world.frame([InputEvent::pointer_moved(other).by_finger(3)], FRAME);
    world.frames(60, []);
    assert!(ship(&world).x > there.x, "a finger that comes down anew has it");
}

/// The hand is still on the way from the plate's button, or takes the mouse
/// up again, and nobody sees where the ship would go.
#[test]
fn what_the_mouse_does_until_the_ring_is_closed_does_not_move_the_ship() {
    let table = table(begun());
    let mut world = world(&table);
    let stood = ship(&world);
    world.frame([InputEvent::pointer_moved(Point::new(20.0, 560.0))], FRAME);
    world.set_pointer_lock(PointerLock::Held);
    world.frame([InputEvent::pointer_moved_by(Vector::new(-200.0, 0.0))], FRAME);
    world.frame([], RING);
    world.frames(30, []);
    assert_eq!(world.content().going, Going::Goes);
    assert_eq!(ship(&world), stood);
    world.frame([InputEvent::pointer_moved_by(Vector::new(-20.0, 0.0))], FRAME);
    world.frames(30, []);
    assert!(ship(&world).x < stood.x);
}

#[test]
fn a_key_takes_the_ship_from_the_mouse_and_gives_it_back_by_the_next_move() {
    let mut world = goes_on(|_| ());
    world.set_pointer_lock(PointerLock::Held);
    let from = ship(&world);
    world.frame([InputEvent::pointer_moved_by(Vector::new(-200.0, 0.0))], FRAME);
    world.frame([InputEvent::key_down(KeyCode::KeyD)], FRAME);
    world.frames(30, []);
    assert!(ship(&world).x > from.x, "the key goes to the right");
    world.frame([InputEvent::key_up(KeyCode::KeyD)], FRAME);
    world.frame([], FRAME);
    let stands = ship(&world);
    world.frames(20, []);
    assert_eq!(ship(&world), stands, "the mouse's old place is forgotten");
}

#[test]
fn one_press_fires_until_the_next_where_the_person_wants_it_so() {
    let bolts = |world: &TestFrame<World>| world.content().seen.bolts.len();
    let press =
        [InputEvent::key_down(KeyCode::Space), InputEvent::key_up(KeyCode::Space).after(FRAME / 2)];

    let mut holds = goes_on(|_| ());
    holds.frame(press.clone(), FRAME);
    holds.frames(90, []);
    assert_eq!(bolts(&holds), 0, "it fires only while the key is held");

    let mut world = goes_on(|table| table.steering.holds = false);
    world.frame(press.clone(), FRAME);
    world.frames(20, []);
    assert!(bolts(&world) > 0, "it goes on firing");
    world.frame(press, FRAME);
    world.frames(90, []);
    assert_eq!(bolts(&world), 0);
}

/// A game whose Zap is full, with drones for it.
fn with_the_zap() -> Table {
    let is_full = |game: &Game| {
        let seen = game.seen();
        seen.zap == seen.zap_full && seen.status == Status::Playing && seen.drones.len() > 6
    };
    let choice = Choice::Stages { from: 14, speed: Speed::Normal };
    let game = samples::played_from(17, choice, is_full);
    assert!(is_full(&game), "another seed has such a moment");
    table(Game::clone(&game))
}

#[test]
fn a_key_the_other_button_and_the_strip_send_the_zap() {
    let table = with_the_zap();
    let at = Point::new(300.0, 300.0);
    let sends = [
        vec![InputEvent::key_down(KeyCode::KeyX)],
        vec![InputEvent::button_down(PointerButton::Secondary, at)],
        Vec::new(),
    ];
    for (number, events) in sends.into_iter().enumerate() {
        let mut world = world(&table);
        world.frame([], RING);
        world.frame([], FRAME);
        if events.is_empty() {
            world.update(&Table { zaps: 1, ..table.clone() });
        }
        world.frame(events, FRAME);
        world.frame([], FRAME);
        let seen = &world.content().seen;
        assert!(seen.zap < seen.zap_full, "way {number}");
    }
}

/// The bolt with the lights and the splinters where drones were, the points
/// it won, and the shots it burned gone.
#[test]
fn a_zap_leaps_from_drone_to_drone() {
    let table = with_the_zap();
    for (scheme, name) in [(Scheme::Dark, "zap"), (Scheme::HighContrast, "zap-high-contrast")] {
        let mut world = world(&table);
        world.set_scheme(scheme);
        world.frame([], RING);
        world.frame([], FRAME);
        world.frame([InputEvent::key_down(KeyCode::KeyX)], FRAME);
        world.frame([], Duration::from_millis(70)).snapshot(name);
    }
}

#[test]
fn the_component_gets_the_game_every_ten_seconds_and_as_the_view_goes() {
    let mut world = goes_on(|table| {
        // Nothing can happen to it.
        table.help = Help { nothing_hits: true, ..Help::default() };
    });
    let mut kept = Vec::new();
    for _ in 0..25 * 60 {
        kept.extend(told(world.frame([], FRAME).sends()));
    }
    let every = u64::from(KEEP) * 1000;
    let times: Vec<u64> = kept.iter().map(|game| game.seen().played_ms).collect();
    assert_eq!(times.len(), 2, "{times:?}");
    assert!(times[1] - times[0] >= every - 20 && times[1] - times[0] <= every + 20, "{times:?}");
    let last = told(world.frame([InputEvent::Leaving], FRAME).sends()).expect("it is given back");
    assert!(last.seen().played_ms > times[1]);
}

#[test]
fn a_game_is_told_once_as_a_stage_is_cleared_and_once_at_its_end() {
    let is_near = |game: &Game| {
        let seen = game.seen();
        seen.stars.iter().filter(|star| !star.lit).count() == 1
    };
    let game = samples::played(samples::alone(1), is_near);
    let mut world = world(&Table {
        help: Help { fire_by_itself: true, ..game.help() },
        ..table(Game::clone(&game))
    });
    world.frame([], RING);
    let mut told_of = Vec::new();
    let mut way = 0_u32;
    for _ in 0..60 * 60 {
        // To and fro under the last drone.
        way += 1;
        let (press, let_go) = if way % 80 < 40 {
            (KeyCode::KeyA, KeyCode::KeyD)
        } else {
            (KeyCode::KeyD, KeyCode::KeyA)
        };
        let events = way
            .is_multiple_of(40)
            .then(|| [InputEvent::key_up(let_go), InputEvent::key_down(press)]);
        let frame = world.frame(events.into_iter().flatten(), FRAME);
        told_of.extend(told(frame.sends()).map(|game| game.status()));
        if matches!(world.content().seen.status, Status::Over(_)) && frame.next() == Next::Idle {
            break;
        }
    }
    let ends = told_of.iter().filter(|status| matches!(status, Status::Over(_))).count();
    assert_eq!(ends, 1, "{told_of:?}");
    assert!(matches!(told_of.last(), Some(Status::Over(Ending::Cleared | Ending::Lost))));
}

#[test]
fn a_frame_sends_the_counts_only_as_they_change_and_once() {
    let mut world = goes_on(|_| ());
    let mut sent = 0;
    for _ in 0..300 {
        let frame = world.frame([], FRAME);
        let counts =
            frame.sends().iter().filter(|send| matches!(send, AppCommand::Counts(..))).count();
        assert!(counts <= 1, "{counts} at once");
        sent += counts;
    }
    assert!(sent < 60, "{sent} of 300 frames");
}

#[test]
fn help_acts_on_the_game_under_way_at_once() {
    let mut world = goes_on(|_| ());
    let table = world.content().table.clone();
    let help = Help { speed: 60, ..Help::default() };
    world.update(&Table { help, ..table });
    assert!(told(world.frame([], FRAME).sends()).is_some_and(|game| game.seen().helped));
    let before = world.content().seen.played_ms;
    world.frames(60, []);
    let steps = world.content().game.steps_a_second();
    assert!(steps < STEPS && world.content().seen.played_ms > before);
}

#[test]
fn a_calm_sky_stands_still_and_a_full_one_drifts() {
    let mut full = goes_on(|_| ());
    full.frames(30, []);
    assert!(full.content().drifted > 0.3);
    let mut calm = goes_on(|table| table.calm = true);
    let mut reduced = goes_on(|_| ());
    reduced.set_reduce_motion(true);
    let before = reduced.content().drifted;
    calm.frames(30, []);
    reduced.frames(30, []);
    assert_eq!((calm.content().drifted, reduced.content().drifted), (0.0, before));
}

/// The keys that do what `input` says.
fn keys_of(input: Input) -> Vec<KeyCode> {
    let Steer::Keys { x, y, .. } = input.steer else { return vec![KeyCode::Space] };
    let ways = [
        (x < 0, KeyCode::ArrowLeft),
        (x > 0, KeyCode::ArrowRight),
        (y < 0, KeyCode::ArrowUp),
        (y > 0, KeyCode::ArrowDown),
        (input.zap, KeyCode::KeyX),
        (true, KeyCode::Space),
    ];
    ways.into_iter().filter(|way| way.0).map(|way| way.1).collect()
}

/// The rules' own test player flies with the keys, a frame at a time, from
/// the first star past the first boss.
#[test]
fn a_game_is_flown_with_the_keys_through_its_first_stages() {
    let mut world = world(&table(samples::game(samples::STAGES)));
    let mut player = Player::new(Hands::Practiced, 7);
    let mut down: Vec<KeyCode> = Vec::new();
    let mut cleared = Vec::new();
    for _ in 0..60 * 60 * 8 {
        let keys = keys_of(player.plays(&world.content().game));
        let up = down.iter().filter(|key| !keys.contains(key)).map(|key| InputEvent::key_up(*key));
        let press =
            keys.iter().filter(|key| !down.contains(key)).map(|key| InputEvent::key_down(*key));
        let events: Vec<InputEvent> = up.chain(press).collect();
        let frame = world.frame(events, FRAME);
        down = keys;
        if let Some(game) = told(frame.sends()).filter(|game| game.status() == Status::Cleared) {
            cleared.push(game.seen().stage);
        }
        if world.content().seen.stage == 6 || matches!(world.content().seen.status, Status::Over(_))
        {
            break;
        }
    }
    assert_eq!(cleared, [1, 2, 3, 4, 5], "{:?}", world.content().counts);
}
