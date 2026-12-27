// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The design's rules, each by example, and games played by the thousand.

use dukui::Random;

use super::ball::{Ball, Rest};
use super::bricks::Bricks;
use super::capsule::Capsule;
use super::field::{BALL, HEIGHT, ON_PADDLE, UNIT, WIDTH, middle};
use super::game::ASTRAY;
use super::{
    Brick, Choice, Ending, Event, Floor, Game, Help, Input, Point, Power, Refused, STEPS, Speed,
    Status, Surface, Way,
};
use crate::walls::{CELLS, Cell, Material, Place, Wall, faults, read};

pub(crate) mod busiest;
mod capsules;
mod cost;
mod falls;
mod flight;
mod games;
mod journey;
mod kept;
mod paddle;
pub(crate) mod player;
mod recorded;
mod sweep;

fn at(column: u8, row: u8) -> Cell {
    Cell { column, row }
}

fn wall(rows: &[&str]) -> Wall {
    let rows: String = rows.iter().map(|row| format!("{row}\n")).collect();
    let text = format!("rubble 1\nname: Test\nplace: Summit\n\n{rows}");
    read(text.as_bytes()).unwrap_or_else(|wrong| panic!("{wrong}"))
}

/// A game with a wall of `rows`, whose ball is still to be sent.
fn game(rows: &[&str]) -> Game {
    let choice = Choice::Wall { wall: Box::new(wall(rows)), speed: Speed::Normal };
    Game::new(choice, Help::default(), 1).expect("a good wall")
}

fn level(number: u8) -> Game {
    let choice = Choice::Level { number, speed: Speed::Normal };
    Game::new(choice, Help::default(), 1).expect("a level")
}

fn point(x: i32, y: i32) -> Point {
    Point { x: x * UNIT, y: y * UNIT }
}

/// Lets the first ball fly at `x` and `y`, off upright by `aside` tenths of a
/// degree, up or down.
fn throw(game: &mut Game, (x, y): (i32, i32), aside: i32, up: bool) {
    let way = Way::up(aside);
    let ball = &mut game.balls[0];
    ball.at = point(x, y);
    ball.way = if up { way } else { way.off(false) };
    ball.rest = None;
}

/// Takes `steps` in which the person does nothing, and answers what happened.
fn wait(game: &mut Game, steps: u32) -> Vec<Event> {
    (0..steps).flat_map(|_| game.step(Input::default())).collect()
}

/// Takes steps until `wanted` picks an event, and answers all that happened
/// until then.
fn wait_for(game: &mut Game, wanted: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..60 * STEPS {
        events.extend(game.step(Input::default()));
        if events.iter().any(&wanted) {
            return events;
        }
    }
    panic!("it didn't happen: {events:?}");
}

/// Lets a capsule with `power` fall on the paddle.
fn give(game: &mut Game, power: Power) -> Vec<Event> {
    let on = Point { x: game.paddle.at, y: ON_PADDLE };
    game.capsules = vec![Capsule { number: 1000, power, was: on, at: on }];
    wait(game, 1)
}
