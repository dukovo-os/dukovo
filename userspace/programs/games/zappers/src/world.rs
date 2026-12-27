// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop of a game: it takes the keys and the pointer, goes on by the
//! rules' steps, 240 a second, and draws the sky, all on the render thread.
//!
//! The window's component gives it a [`Table`]: the game to play and whether
//! it is paused. From then on the loop has the game. In a frame in which
//! something of it changed that stands on the strip or beside the field it
//! sends the [`Counts`], once; it gives the game itself back
//! ([`AppCommand::Stands`]) when a stage or the game ends, when it pauses,
//! every ten seconds of play and at its last frame. The component never
//! changes a game while the loop plays it.
//!
//! After a pause a ring round the ship closes for a second before anything
//! moves. While nothing moves nothing is drawn.

mod counts;
mod effects;
mod steering;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use dukui::gpu::{CanvasContent, FixedStep, InputEvent, Next, Redraw, RenderFrame};
use dukui::layout::{Point, Vector};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::Token;
use dukui::time::FrameTime;
use dukui::widget::KeySet;
use dukui::{TextStyle, Weight};

pub(crate) use self::counts::{Counts, Fight, Runs};
use self::effects::Effects;
use self::steering::Helm;
pub(crate) use self::steering::Steering;
use crate::app::AppCommand;
use crate::draw::{Contrast, Easel, Field, Look, Moment};
use crate::rules::seen::Seen;
use crate::rules::{Event, Game, Help, Status};

/// The seconds of play after which the component gets the game to keep.
const KEEP: u32 = 10;
/// How long the ring closes before a game goes on.
const RING: Duration = Duration::from_secs(1);
/// How long nothing may show before the game pauses.
const AWAY: Duration = Duration::from_secs(1);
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
    pub(crate) steering: Steering,
    /// Whether nothing moves but what the game needs.
    pub(crate) calm: bool,
    /// Whether what is dangerous has a white edge.
    pub(crate) outlines: bool,
    /// The help the person plays with now.
    pub(crate) help: Help,
    /// Another number sends the Zap.
    pub(crate) zaps: u32,
}

/// Whether the world moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Going {
    /// It stands: it is paused, or over.
    Stands,
    /// It goes on once the ring has closed; none until the first frame.
    Soon(Option<FrameTime>),
    Goes,
}

/// The loop.
pub(crate) struct World {
    table: Table,
    game: Game,
    /// The game as the last step left it.
    seen: Seen,
    going: Going,
    steps: FixedStep,
    helm: Helm,
    /// The steps since the component got the game.
    unkept: u32,
    /// Whether the component has the game as it is.
    told: bool,
    /// Whether the component waits for the game as it is.
    wanted: bool,
    /// What the component was told last of what stands beside the field.
    counts: Option<Counts>,
    effects: Effects,
    /// Whether the component was told that frames come late.
    is_late: bool,
    /// When the last frame showed.
    shown: Option<FrameTime>,
    /// The seconds for which the near stars have drifted.
    drifted: f64,
    easel: Option<Easel>,
}

impl World {
    fn play(table: &Table) -> World {
        let mut game = Game::clone(&table.game);
        let help_changed = game.help() != table.help;
        if help_changed {
            game.set_help(table.help);
        }
        let seen = game.seen();
        let begins = seen.played_ms == 0;
        World {
            going: match (table.paused, begins) {
                (true, _) => Going::Stands,
                // A new game begins with the stage's card, which is time
                // enough.
                (false, true) => Going::Goes,
                (false, false) => Going::Soon(None),
            },
            steps: FixedStep::per_second(game.steps_a_second()),
            table: table.clone(),
            game,
            seen,
            helm: Helm::default(),
            unkept: 0,
            told: true,
            wanted: help_changed,
            counts: None,
            effects: Effects::default(),
            is_late: false,
            shown: None,
            drifted: 0.0,
            easel: None,
        }
    }

    /// Takes the help the person plays with from now on.
    fn help(&mut self, help: Help) {
        self.game.set_help(help);
        self.steps = FixedStep::per_second(self.game.steps_a_second());
        self.seen = self.game.seen();
        self.wanted = true;
    }

    /// Takes `event`.
    fn hear(&mut self, event: &InputEvent, frame: &mut RenderFrame<AppCommand>) {
        match event {
            _ if self.going != Going::Stands
                && (*event == InputEvent::FocusLost || self.table.steering.is_pause(event)) =>
            {
                self.pause(frame);
            }
            InputEvent::Leaving if !self.told => self.tell(frame),
            _ => {
                let Some(field) = self.easel.as_ref().map(Easel::field) else { return };
                let ship = self.seen.ship.map(|ship| ship.at.place);
                let lock = frame.input().pointer_lock();
                self.helm.hear(event, &self.table.steering, (field, lock), ship);
            }
        }
    }

    /// Whether what has just happened stands still with the world: while it
    /// is paused, and until the ring has closed. What is seen of the end of a
    /// game goes on over it.
    fn effects_stand(&self) -> bool {
        self.going != Going::Goes && !matches!(self.seen.status, Status::Over(_))
    }

    /// Stops the world.
    fn stand(&mut self) {
        self.going = Going::Stands;
        self.steps.reset();
        self.helm.let_go();
    }

    /// Pauses the game, which the component hears.
    fn pause(&mut self, frame: &mut RenderFrame<AppCommand>) {
        self.stand();
        self.tell(frame);
        frame.send(AppCommand::Pause);
    }

    /// Gives the component the game as it stands.
    fn tell(&mut self, frame: &mut RenderFrame<AppCommand>) {
        (self.told, self.wanted) = (true, false);
        self.unkept = 0;
        let game = Arc::new(self.game.clone());
        frame.send(AppCommand::Stands { number: self.table.number, game });
    }

    /// One step of the world, in which the keys of `down` are down.
    fn step(&mut self, down: &KeySet, frame: &RenderFrame<AppCommand>) {
        let input = self.helm.input(&self.table.steering, down);
        self.told = false;
        self.unkept += 1;
        for event in self.game.step(input) {
            self.effects.hear(&event, frame);
            match event {
                Event::LostShip { .. } | Event::ShipBack => self.helm.another_ship(),
                Event::Cleared { .. } => self.wanted = true,
                Event::Ended(_) => {
                    self.wanted = true;
                    self.stand();
                }
                _ => {}
            }
        }
        if self.unkept >= KEEP * self.game.steps_a_second() {
            self.wanted = true;
        }
    }

    /// Goes on by the time since the last frame.
    fn go(&mut self, frame: &mut RenderFrame<AppCommand>) {
        for step in self.steps.advance(frame) {
            for event in step.events() {
                self.hear(event, frame);
            }
            if self.going == Going::Goes {
                self.step(step.keys_down(), frame);
            }
        }
        // The end comes after the last step.
        if frame.input().events().contains(&InputEvent::Leaving) {
            self.hear(&InputEvent::Leaving, frame);
        }
        self.seen = self.game.seen();
    }

    /// Tells the component what stands on the strip and beside the field, if
    /// it is no longer what it was.
    fn count(&mut self, frame: &mut RenderFrame<AppCommand>) {
        let goes = self.going == Going::Goes;
        let counts = Counts::of(&self.seen, goes, self.counts.as_ref());
        if self.counts.as_ref() != Some(&counts) {
            frame.send(AppCommand::Counts(self.table.number, counts.clone()));
        }
        self.counts = Some(counts);
    }

    /// Sets the easel up for the view as it is now.
    fn set_up(&mut self, frame: &RenderFrame<AppCommand>) {
        let theme = frame.theme();
        let look = Look::of(theme.scheme(), || Contrast {
            ground: theme.color(Token::Background),
            ink: theme.color(Token::Text),
            mark: theme.color(Token::Accent),
        });
        let field = Field::new(frame.size(), frame.scale());
        let (outlines, boss) = (self.table.outlines, self.seen.boss.as_ref());
        let fits = |easel: &Easel| easel.fits(&field, look, outlines, boss);
        if !self.easel.as_ref().is_some_and(fits) {
            self.easel = Some(Easel::new(field, look, outlines, boss));
        }
    }

    fn draw(&self, painter: &mut Painter<'_>, frame: &RenderFrame<AppCommand>, calm: bool) {
        let Some(easel) = &self.easel else { return };
        let glimpses = self.effects.glimpses();
        let part = if self.going == Going::Goes { self.steps.part() } else { 1.0 };
        easel.draw(
            painter,
            &Moment {
                seen: &self.seen,
                part,
                drifted: self.drifted,
                joined: self.effects.joined_at(calm),
                gold: self.effects.gold,
                glimpses: &glimpses,
                calm,
            },
        );
        self.points(painter, frame, easel, calm);
        if let (Going::Soon(Some(from)), Some(ship)) = (self.going, &self.seen.ship) {
            let left = 1.0 - (frame.shown_at() - from).as_secs_f64() / RING.as_secs_f64();
            let field = easel.field();
            let at = field.at(ship.at.place);
            if calm {
                // One second is left all the while.
                let style = TextStyle::body().size(34.0).weight(Weight::Semibold);
                let words = frame.layout_text(&frame.words(&format::number(1_u32)), &style, None);
                let above = Vector::new(-words.width() / 2.0, -(48.0 * field.unit() + 44.0));
                let color = easel.look().points();
                frame.draw_text(painter, &words, at + above, color);
            } else {
                easel.ring(painter, at, left);
            }
        }
    }

    /// The points that rise from where they were won.
    fn points(
        &self,
        painter: &mut Painter<'_>,
        frame: &RenderFrame<AppCommand>,
        easel: &Easel,
        calm: bool,
    ) {
        let field = easel.field();
        let (unit, within) = (field.unit(), field.place());
        let style =
            TextStyle::body().size((14.0 * unit).clamp(11.0, 26.0) as f32).weight(Weight::Bold);
        for (number, (words, place, part)) in self.effects.points().enumerate() {
            let words = frame.layout_text(words, &style, None);
            let rise = if calm { 14.0 } else { 14.0 + 22.0 * part };
            let middle = field.at(place) + Vector::new(0.0, -rise * unit);
            // They stay in the field, so that none is cut off.
            let most = (within.right() - words.width() - 4.0).max(within.origin.x);
            let at = Point::new(
                (middle.x - words.width() / 2.0).clamp(within.origin.x + 4.0_f64.min(most), most),
                (middle.y - words.height() / 2.0).max(2.0),
            );
            // They fade in their last third.
            let faded = ((1.0 - part) * 3.0).min(1.0) as f32;
            painter.part(("points", number), |painter| {
                painter.opacity(faded, |painter| {
                    frame.draw_text(painter, &words, at, easel.look().points());
                });
            });
        }
    }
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
            self.help(table.help);
        }
        if table.paused && self.going != Going::Stands {
            self.stand();
            self.wanted = true;
        }
        if !table.paused && self.table.paused && !matches!(self.seen.status, Status::Over(_)) {
            self.going = Going::Soon(None);
        }
        if table.zaps != self.table.zaps {
            self.helm.zap();
        }
        self.table = table.clone();
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<AppCommand>, painter: &mut Painter<'_>) -> Next {
        let now = frame.shown_at();
        let calm = self.table.calm || frame.theme().reduce_motion();
        if !calm && !self.is_late && frame.late_for() >= LATE {
            self.is_late = true;
            frame.send(AppCommand::FramesLate);
        }
        self.set_up(frame);
        if self.counts.is_none() && self.seen.status == Status::Cleared {
            let gold = self.seen.brought.is_some_and(|brought| brought.none_lost > 0);
            self.effects.joined(gold);
        }
        if !self.effects_stand() {
            self.effects.pass(frame.since_last());
        }
        if let Going::Soon(from) = &mut self.going {
            let from = *from.get_or_insert(now);
            if now - from >= RING {
                self.going = Going::Goes;
                self.steps.reset();
                self.helm.goes_on(frame.input().pointer_lock());
            }
        }
        // Without a frame for so long nobody saw the field: the window was
        // hidden, or the computer was away.
        let was_away = self.shown.replace(now).is_some_and(|last| now - last > AWAY);
        if self.going == Going::Goes && was_away {
            self.pause(frame);
        }
        if self.going == Going::Goes {
            self.go(frame);
            if !calm {
                self.drifted += frame.since_last().as_secs_f64();
            }
        } else {
            for event in frame.input().events() {
                self.hear(event, frame);
            }
        }
        self.count(frame);
        if self.wanted {
            self.tell(frame);
        }
        // Another boss may have come with the last steps.
        self.set_up(frame);
        self.draw(painter, frame, calm);
        let flies = self.effects.goes_on() && !self.effects_stand();
        let moves = self.going != Going::Stands || flies;
        if moves { Next::Frame } else { Next::Idle }
    }
}
