// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop of a game: it steps the rules 240 times a second, takes what the
//! hand does, and draws the field, all on the render thread.
//!
//! The window's component gives it a [`Table`]: the game to play and whether
//! it is paused. From then on the loop has the game. It tells the component
//! what counts ([`AppCommand::Counts`]) whenever that changed, and gives it the
//! whole game to keep ([`AppCommand::Stands`]) every ten seconds of play, when
//! a life is lost, at the end, when it pauses, and in its last frame. The
//! component never changes a game while the loop plays it; for a next level
//! or a new game it gives the loop another one.
//!
//! After a pause a ring closes round the ball for a second before anything
//! moves. While the ball lies on the paddle and nobody moves it, nothing is
//! drawn at all.

mod hand;
mod loose;
mod motion;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use dukui::gpu::{CanvasContent, FixedStep, InputEvent, Next, Redraw, RenderFrame, Step};
use dukui::layout::{Path, Point, Vector};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::style::Color;
use dukui::widget::KeyPhase;
use dukui::{FrameTime, TextStyle, Weight};

pub(crate) use self::hand::Controls;
use self::hand::Hand;
use self::motion::{Motion, between};
use crate::app::AppCommand;
use crate::draw::{Easel, Field, Look, Moment, length, placed};
use crate::rules::seen::Seen;
use crate::rules::{Event, Game, Help, STEPS, Status, points_of_a_fall};

/// The steps of play after which the component gets the game to keep.
const KEEP: u32 = STEPS * 10;
/// How long the ring takes to close, in seconds.
const RING: f64 = 1.0;
/// How long the last brick of a wall, or the last ball, is seen to go before
/// the component hears of the end, in seconds.
const LAST: f64 = 0.8;

/// How long frames come late before the loop asks for calm: on a computer
/// that is too slow for all the game draws.
const LATE: Duration = Duration::from_secs(3);

/// What the component gives the loop.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Table {
    /// Another number brings another game.
    pub(crate) number: u64,
    /// The game to play. A loop that plays it already doesn't look at it.
    pub(crate) game: Arc<Game>,
    /// Whether something lies over the field, so that nothing moves.
    pub(crate) paused: bool,
    pub(crate) controls: Controls,
    /// Whether nothing moves but what has to.
    pub(crate) calm: bool,
    /// How much of the view's top the strip has, where it stands on the
    /// picture.
    pub(crate) above: f64,
    /// The help the person plays with now.
    pub(crate) help: Help,
    /// Whether the paddle sends a ball toward the last bricks after a while.
    pub(crate) finds_last: bool,
}

/// Something that begins with the next frame, or began at a time.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Since {
    Next,
    Time(FrameTime),
}

/// The seconds from `then` to `now`.
fn since(now: FrameTime, then: FrameTime) -> f64 {
    (now - then).as_secs_f64()
}

/// The loop.
pub(crate) struct World {
    table: Table,
    game: Game,
    /// The game as the last step left it.
    seen: Seen,
    steps: FixedStep,
    /// The steps since the component got the game.
    unkept: u32,
    /// Whether the component has the game as it is.
    told: bool,
    /// Whether the component waits for the game, and for what counts.
    wanted: bool,
    counts: bool,
    /// How many bricks came loose since the component last heard.
    loose: Option<u32>,
    /// Whether the component was told that frames come late.
    is_late: bool,
    /// Since when the ring closes, before anything moves.
    ring: Option<Since>,
    /// Since when the end is seen.
    ending: Option<FrameTime>,
    hand: Hand,
    motion: Motion,
    easel: Option<Easel>,
}

impl World {
    fn play(table: &Table) -> World {
        let mut game = Game::clone(&table.game);
        let help_changed = game.help() != table.help;
        if help_changed {
            game.set_help(table.help);
        }
        game.set_finds_last(table.finds_last);
        let seen = game.seen();
        World {
            table: table.clone(),
            motion: World::motion_of(&seen),
            // A ball that flew when the game was kept needs a moment to be
            // found again.
            ring: (seen.status == Status::Playing).then_some(Since::Next),
            game,
            seen,
            steps: FixedStep::per_second(STEPS),
            unkept: 0,
            told: true,
            wanted: help_changed,
            counts: false,
            loose: None,
            is_late: false,
            ending: None,
            hand: Hand::default(),
            easel: None,
        }
    }

    /// The motion of a game that begins or goes on as `seen`. What it said
    /// over a fall that is still under way stands there again.
    fn motion_of(seen: &Seen) -> Motion {
        let mut motion = Motion::begin(seen);
        for fall in &seen.falls {
            let bricks = fall.bricks.len() as u32;
            motion.loosened(fall, bricks, points_of_a_fall(fall.bricks.len()));
        }
        motion
    }

    /// Whether the game can still go on without the person's word.
    fn is_on(&self) -> bool {
        matches!(self.seen.status, Status::Waiting | Status::Playing)
    }

    /// Whether the rules make steps: also for a while after the end, in which
    /// what is loose falls.
    fn goes(&self) -> bool {
        !self.table.paused && self.ring.is_none() && (self.is_on() || self.ending.is_some())
    }

    /// Whether what flies beside the game stands still with it: while it is
    /// paused, and until the ring has closed. What flies at its end lands.
    fn stands(&self) -> bool {
        self.is_on() && (self.table.paused || self.ring.is_some())
    }

    /// Whether nothing moves until the hand does something.
    fn rests(&self, frame: &RenderFrame<AppCommand>) -> bool {
        self.seen.status == Status::Waiting
            && self.seen.falls.is_empty()
            && self.seen.capsules.is_empty()
            && !self.table.controls.steers(frame.input().keys_down())
    }

    /// Does what `event` asks for.
    fn hear(&mut self, event: &InputEvent, frame: &mut RenderFrame<AppCommand>) {
        match event {
            InputEvent::Key(key) if key.phase() == KeyPhase::Down => {
                if self.table.controls.send.contains(&key.code()) {
                    self.hand.send();
                }
            }
            InputEvent::Pointer(pointer) => {
                let Some(easel) = &self.easel else { return };
                let (lock, speed) = (frame.input().pointer_lock(), self.table.controls.mouse_speed);
                self.hand.point(pointer, lock, easel.field(), speed, self.seen.paddle.at);
            }
            InputEvent::FocusLost if !self.table.paused && self.is_on() => {
                self.stand();
                frame.send(AppCommand::Pause);
            }
            InputEvent::Leaving if !self.told => self.wanted = true,
            _ => {}
        }
    }

    /// Stops everything until the component says that it goes on.
    fn stand(&mut self) {
        self.table.paused = true;
        self.ring = None;
        self.wanted |= !self.told;
        self.steps.reset();
        self.hand.rest();
    }

    /// One step of the world.
    fn step(&mut self, step: &Step, frame: &mut RenderFrame<AppCommand>) {
        for event in step.events() {
            self.hear(event, frame);
        }
        if !self.goes() {
            return;
        }
        let input = self.hand.input(&self.table.controls, step.keys_down());
        let events: Vec<Event> = self.game.step(input).collect();
        let before = std::mem::replace(&mut self.seen, self.game.seen());
        self.told = false;
        self.unkept += 1;
        let now = frame.shown_at();
        for event in &events {
            self.motion.hear(event);
            if let Event::Loose { fall, bricks, points } = *event {
                self.loose = Some(self.loose.map_or(bricks, |more| more.max(bricks)));
                if let Some(fall) = self.seen.falls.iter().find(|one| one.number == fall) {
                    self.motion.loosened(fall, bricks, points);
                }
            }
        }
        self.motion.step(&before, &self.seen);
        self.weigh(&before, now);
    }

    /// Says what of the last step the component is to hear, which had the
    /// game as `before`.
    fn weigh(&mut self, before: &Seen, now: FrameTime) {
        let powers = |seen: &Seen| seen.powers.iter().map(|lasts| lasts.power).collect::<Vec<_>>();
        self.counts |= self.seen.score != before.score
            || self.seen.lives != before.lives
            || self.seen.left != before.left
            || self.seen.status != before.status
            || powers(&self.seen) != powers(before);
        self.wanted |= self.seen.lives != before.lives || self.unkept >= KEEP;
        if !self.is_on() && self.ending.is_none() {
            self.ending = Some(now);
        }
    }

    /// Hands the component what it waits for.
    fn tell(&mut self, frame: &mut RenderFrame<AppCommand>) {
        let number = self.table.number;
        // The end is told once it was seen, or when this is the last frame.
        let leaves = frame.input().events().contains(&InputEvent::Leaving);
        let is_shown = self.ending.is_none() || leaves;
        if std::mem::take(&mut self.counts) && is_shown {
            let (seen, loose) = (Arc::new(self.seen.clone()), self.loose.take());
            frame.send(AppCommand::Counts { number, seen, loose });
        }
        if self.wanted && is_shown {
            (self.wanted, self.told, self.unkept) = (false, true, 0);
            let game = Arc::new(self.game.clone());
            frame.send(AppCommand::Stands { number, game });
        }
    }

    /// Lets the time go by that the ring and the end take.
    fn wait(&mut self, frame: &mut RenderFrame<AppCommand>) {
        let now = frame.shown_at();
        if self.ending.is_some_and(|began| since(now, began) >= LAST) {
            self.ending = None;
            (self.counts, self.wanted) = (true, true);
        }
        match self.ring {
            Some(Since::Next) if !self.table.paused => self.ring = Some(Since::Time(now)),
            Some(Since::Time(began)) if since(now, began) >= RING => {
                self.ring = None;
                self.steps.reset();
                self.hand.rest();
                frame.send(AppCommand::Moves);
            }
            _ => {}
        }
    }

    /// Sets the easel up for the view as it is now.
    fn set_up(&mut self, frame: &RenderFrame<AppCommand>) {
        let theme = frame.theme();
        let look = Look::of(theme.scheme(), |token| theme.color(token));
        let field = Field::new(frame.size(), self.table.above, frame.scale());
        let width = length(self.seen.paddle.width);
        match &mut self.easel {
            Some(easel) if easel.fits(&field, look) => easel.set_paddle(width),
            easel => *easel = Some(Easel::new(field, look, width)),
        }
    }

    fn draw(&self, painter: &mut Painter<'_>, frame: &RenderFrame<AppCommand>, calm: bool) {
        let Some(easel) = &self.easel else { return };
        let seen = &self.seen;
        // What stands is where the last step left it.
        let part = if self.goes() { self.steps.part() } else { 1.0 };
        let show = self.motion.show(seen, part, calm);
        let capsules: Vec<_> = seen
            .capsules
            .iter()
            .map(|one| (one.power, between(placed(one.was), placed(one.at), part)))
            .collect();
        let (was, at) = (length(seen.paddle.was), length(seen.paddle.at));
        easel.draw(
            painter,
            &Moment {
                place: seen.place,
                bricks: &seen.bricks,
                heap: &show.heap,
                loose: &show.loose,
                clouds: &show.clouds,
                bursts: &show.bursts,
                splinters: &show.splinters,
                capsules: &capsules,
                balls: &show.balls,
                paddle: (was + (at - was) * part, length(seen.paddle.width)),
            },
        );
        self.words(painter, frame, easel, calm);
        if let (Some(ring), Some(ball)) = (self.ring, show.balls.first()) {
            let gone = match ring {
                Since::Time(began) => since(frame.shown_at(), began) / RING,
                Since::Next => 0.0,
            };
            close_in(painter, frame, easel, ball.at, gone);
        }
    }

    /// The words over a fall, and the points of a capsule.
    fn words(
        &self,
        painter: &mut Painter<'_>,
        frame: &RenderFrame<AppCommand>,
        easel: &Easel,
        calm: bool,
    ) {
        let unit = easel.field().unit().max(0.6);
        for (number, (said, part)) in self.motion.said().enumerate() {
            let loose = said.bricks.map(|bricks| frame.words(&t!("loose", bricks = bricks)));
            let points = format!("+{}", frame.words(&format::number(said.points)));
            let rise = if calm { 0.0 } else { 26.0 * part };
            let mut top = easel.field().at(said.at + Vector::new(0.0, -rise));
            // It fades in its last third.
            let faded = ((1.0 - part) * 3.0).min(1.0) as f32;
            painter.part(("said", number), |painter| {
                painter.opacity(faded, |painter| {
                    let loose = loose.iter().map(|words| (words, 22.0));
                    for (words, size) in loose.chain([(&points, 16.0)]) {
                        let style = TextStyle::body().size((size * unit) as f32);
                        let words = frame.layout_text(words, &style.weight(Weight::Bold), None);
                        let widest = easel.field().view.width - words.width() - 8.0;
                        let left = (top.x - words.width() / 2.0).min(widest).max(8.0);
                        let at = Point::new(left, top.y);
                        // A dark edge, which any brick behind them lets read.
                        let dark = Color::rgb8(0, 0, 0).with_alpha(0.6);
                        frame.draw_text(painter, &words, at + Vector::new(0.0, 1.5), dark);
                        frame.draw_text(painter, &words, at, easel.look().words());
                        top.y += words.height();
                    }
                });
            });
        }
    }
}

/// The ring that closes round the ball at `at`, `gone` of the way, or the
/// second that is left for whoever wants less motion.
fn close_in(
    painter: &mut Painter<'_>,
    frame: &RenderFrame<AppCommand>,
    easel: &Easel,
    at: Point,
    gone: f64,
) {
    let (at, unit) = (easel.field().at(at), easel.field().unit());
    let color = easel.look().words();
    painter.part("ring", |painter| {
        if frame.theme().reduce_motion() {
            let style = TextStyle::body().size((30.0 * unit) as f32).weight(Weight::Bold);
            let words = frame.layout_text(&frame.words(&format::number(1_u32)), &style, None);
            let by = Vector::new(-words.width() / 2.0, -18.0 * unit - words.height());
            frame.draw_text(painter, &words, at + by, color);
            return;
        }
        let ring = arc(at, 28.0 * unit, gone.clamp(0.0, 1.0));
        painter.stroke(&ring, color, &StrokeStyle::new(3.0 * unit));
    });
}

/// The part of a ring from its top on, clockwise.
fn arc(middle: Point, radius: f64, part: f64) -> Path {
    let at = |part: f64| {
        let angle = part * std::f64::consts::TAU;
        middle + Vector::new(angle.sin() * radius, -angle.cos() * radius)
    };
    let mut path = Path::new();
    path.move_to(at(0.0));
    // Two arcs, since one can't go more than half way round.
    for end in [part / 2.0, part] {
        path.arc_to(Vector::new(radius, radius), 0.0, false, true, at(end));
    }
    path
}

impl CanvasContent for World {
    type Input = Table;
    type Command = AppCommand;

    fn new(table: &Table) -> World {
        World::play(table)
    }

    fn update(&mut self, table: &Table) -> Redraw {
        if table.number != self.table.number {
            let easel = self.easel.take();
            *self = World { easel, ..World::play(table) };
            return Redraw::Yes;
        }
        if table.help != self.table.help {
            self.game.set_help(table.help);
            self.seen = self.game.seen();
            self.wanted = true;
        }
        self.game.set_finds_last(table.finds_last);
        if table.paused && !self.table.paused {
            self.stand();
        } else if !table.paused && self.table.paused {
            self.ring = (self.seen.status == Status::Playing).then_some(Since::Next);
        }
        self.table = table.clone();
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<AppCommand>, painter: &mut Painter<'_>) -> Next {
        self.set_up(frame);
        // The frame in which the ring closes still belongs to it.
        let stood = self.stands();
        self.wait(frame);
        if !stood && !self.stands() {
            self.motion.pass(frame.since_last().as_secs_f64());
        }
        if self.goes() {
            for step in self.steps.advance(frame) {
                self.step(&step, frame);
            }
        } else {
            for event in frame.input().events() {
                self.hear(event, frame);
            }
            // What was pressed while nothing moved sends no ball later.
            self.hand.rest();
        }
        if !self.told && frame.input().events().contains(&InputEvent::Leaving) {
            self.wanted = true;
        }
        self.set_up(frame);
        self.tell(frame);
        let calm = self.table.calm || frame.theme().reduce_motion();
        if !calm && !self.is_late && frame.late_for() >= LATE {
            self.is_late = true;
            frame.send(AppCommand::FramesLate);
        }
        self.draw(painter, frame, calm);
        let moves = self.goes() && !self.rests(frame);
        let flies = self.motion.goes_on() && !self.stands();
        if moves || flies || self.ring.is_some() { Next::Frame } else { Next::Idle }
    }
}
