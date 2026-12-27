// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop of a game: it moves the snakes when their moves are due, takes
//! the turns, and draws the garden, all on the render thread.
//!
//! The window's component gives it a [`Table`]: the game to play and whether
//! it is paused. From then on the loop has the game, and tells the component
//! how it stands ([`AppCommand::Stands`]) whenever that is worth knowing: a berry
//! eaten, a try lost, the end, every ten seconds of play and at its last
//! frame. The component never changes a game while the loop plays it; for a
//! next maze or a new game it gives the loop another one.
//!
//! A game only moves while the person plays: at its start and after each
//! pause it waits for a turn, and then nothing is drawn at all.

mod motion;
mod steering;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use dukui::gpu::{CanvasContent, FixedStep, InputEvent, Next, Redraw, RenderFrame};
use dukui::prelude::*;
use dukui::style::Token;
use dukui::widget::KeyPhase;
use dukui::{TextStyle, Weight};

use self::motion::Motion;
pub(crate) use self::steering::Steering;
use self::steering::{Swipe, toward};
use crate::app::AppCommand;
use crate::draw::{Contrast, Easel, Field, Gliding, Golden, Look, Moment, Plan};
use crate::rules::seen::Seen;
use crate::rules::{Direction, Event, Game, Help, Player, Status};

/// How many steps the world makes a second.
const STEPS: u32 = 240;
/// What a snake has to have gathered for a move: the rules count moves a
/// second in 256ths.
const MOVE: u32 = STEPS * 256;
/// The steps of play after which the component gets the game to keep.
const KEEP: u32 = STEPS * 10;
/// How long a snake lies where it ran into something before it is back at
/// the start of its maze.
const BUMP: Duration = Duration::from_millis(700);

/// What the component gives the loop.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Table {
    /// Another number brings another game.
    pub(crate) number: u64,
    /// The game to play. A loop that plays it already doesn't look at it.
    pub(crate) game: Arc<Game>,
    /// Whether something lies over the garden, so that no turn counts.
    pub(crate) paused: bool,
    /// Which key steers which snake where.
    pub(crate) steering: Steering,
    /// Whether nothing moves but what has to.
    pub(crate) calm: bool,
    /// How much of the view's top the strip has, where it stands on the
    /// hedge.
    pub(crate) above: f64,
    /// Whether flowers open where a snake ate.
    pub(crate) flowers: bool,
    /// Whether a press in the garden turns the snake.
    pub(crate) presses: bool,
    /// The help the person plays with now.
    pub(crate) help: Help,
    /// Another number asks for the game as it stands.
    pub(crate) asked: u32,
}

/// The loop.
pub(crate) struct World {
    table: Table,
    game: Game,
    /// The game as the last move left it.
    seen: Seen,
    plan: Plan,
    /// Whether the snakes go: a turn starts them, a pause and an end stop
    /// them.
    goes: bool,
    steps: FixedStep,
    /// What was gathered for the next move, of [`MOVE`].
    gathered: u32,
    /// The steps since the component got the game.
    unkept: u32,
    /// Whether the component has the game as it is.
    told: bool,
    /// Whether the component waits for the game as it is.
    wanted: bool,
    /// Whether help keeps the snake from the crash that comes next.
    holds: bool,
    /// The last turn each snake took and has not made.
    looks: [Option<Direction>; 2],
    /// A game after a lost try, which shows once the crash was seen.
    next: Option<Seen>,
    motion: Motion,
    swipe: Swipe,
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
        let plan = Plan::of(&seen);
        let shows_whole = seen.tiles.iter().all(Option::is_some);
        World {
            motion: Motion::begin(
                &seen,
                plan.night && shows_whole && seen.status == Status::Waiting,
            ),
            table: table.clone(),
            game,
            plan,
            seen,
            goes: false,
            steps: FixedStep::per_second(STEPS),
            gathered: MOVE,
            unkept: 0,
            told: true,
            wanted: help_changed,
            holds: false,
            looks: [None; 2],
            next: None,
            swipe: Swipe::default(),
            easel: None,
        }
    }

    /// Whether a turn counts now.
    fn listens(&self) -> bool {
        !self.table.paused
            && self.next.is_none()
            && matches!(self.game.status(), Status::Waiting | Status::Playing)
    }

    /// Takes a turn, which also starts a game that waits.
    fn turn(&mut self, player: Player, way: Direction, frame: &mut RenderFrame<AppCommand>) {
        use crate::rules::Turned;
        if !self.listens() {
            return;
        }
        match self.game.turn(player, way) {
            Turned::Taken => self.looks[player as usize] = Some(way),
            // On its way already, which is enough to go on after a pause.
            Turned::Same if self.game.status() == Status::Playing => {}
            Turned::Same | Turned::Back | Turned::Full | Turned::Still => return,
        }
        if !self.goes {
            self.goes = true;
            self.steps.reset();
            self.motion.darken();
            frame.send(AppCommand::Moves);
        }
    }

    /// Does what `event` asks for.
    fn hear(&mut self, event: &InputEvent, frame: &mut RenderFrame<AppCommand>) {
        match event {
            InputEvent::Key(key) if key.phase() == KeyPhase::Down => {
                if let Some((player, way)) = self.table.steering.of(key.code()) {
                    self.turn(player, way, frame);
                }
            }
            InputEvent::Pointer(pointer) if self.table.presses => {
                let Some(field) = self.easel.as_ref().map(Easel::field) else { return };
                let Some(aim) = self.swipe.hear(pointer, field.cell) else { return };
                let head = self.seen.snakes.first().and_then(|snake| snake.parts.first());
                let Some(head) = head else { return };
                let way = toward(aim, field.middle(head.cell), head.heading);
                self.turn(Player::Leaf, way, frame);
            }
            InputEvent::FocusLost if self.goes => {
                self.stand();
                self.tell(frame);
                frame.send(AppCommand::Pause);
            }
            InputEvent::Leaving if !self.told => self.tell(frame),
            _ => {}
        }
    }

    /// Stops the snakes until the next turn.
    fn stand(&mut self) {
        self.goes = false;
        self.steps.reset();
    }

    /// Gives the component the game as it stands.
    fn tell(&mut self, frame: &mut RenderFrame<AppCommand>) {
        (self.told, self.wanted) = (true, false);
        self.unkept = 0;
        let game = Arc::new(self.game.clone());
        frame.send(AppCommand::Stands { number: self.table.number, game });
    }

    /// One step of the world: a move when one is due.
    fn step(&mut self, frame: &mut RenderFrame<AppCommand>) {
        self.unkept += 1;
        self.gathered += self.game.moves_a_second();
        if self.gathered >= MOVE {
            if self.game.status() == Status::Playing {
                self.gathered -= MOVE;
                self.go(frame);
            } else {
                // The last move of a maze, a round or a game has been seen.
                self.stop(frame);
            }
        }
        if self.unkept >= KEEP {
            self.tell(frame);
        }
    }

    /// One move of the snakes, or one that help holds back, and what comes of
    /// it.
    fn go(&mut self, frame: &mut RenderFrame<AppCommand>) {
        let tails = [0, 1].map(|at| self.seen.snakes.get(at).and_then(|s| s.parts.last().copied()));
        let events = self.game.step();
        self.told = false;
        let after = self.game.seen();
        self.motion.hear(&events, frame.shown_at(), tails, &after);
        if events.iter().any(|event| matches!(event, Event::LostLife { .. })) {
            self.next = Some(after);
        } else {
            self.see(after);
        }
        self.holds = !events.contains(&Event::Moved);
        match self.game.status() {
            Status::Playing => {
                if events.contains(&Event::Held) {
                    frame.send(AppCommand::Holds);
                }
                if events.len() > 1 {
                    self.tell(frame);
                }
            }
            // The move that ends a maze, a round or a game is seen first,
            // and a crash is none.
            _ if self.holds => self.stop(frame),
            _ => {}
        }
    }

    /// Stops the snakes where they are, with the last move all done.
    fn stop(&mut self, frame: &mut RenderFrame<AppCommand>) {
        self.stand();
        self.gathered = MOVE;
        self.tell(frame);
    }

    /// Shows the game as `seen` from now on.
    fn see(&mut self, seen: Seen) {
        for (looks, snake) in self.looks.iter_mut().zip(&seen.snakes) {
            let heading = snake.parts.first().map(|head| head.heading);
            *looks = looks.filter(|way| Some(*way) != heading);
        }
        self.seen = seen;
    }

    /// Brings the snake back to the start of its maze, once the crash was
    /// seen.
    fn come_back(&mut self) {
        if let Some(next) = self.next.take() {
            self.looks = [None; 2];
            self.motion = Motion::begin(&next, false);
            self.seen = next;
        }
    }

    /// How much of the move to the cells the rules have is done.
    fn done(&self) -> f64 {
        if self.holds {
            return 1.0;
        }
        if !self.goes {
            return (f64::from(self.gathered) / f64::from(MOVE)).min(1.0);
        }
        let part = self.steps.part() * f64::from(self.game.moves_a_second());
        ((f64::from(self.gathered) + part) / f64::from(MOVE)).min(1.0)
    }

    /// Sets the easel up for the view as it is now.
    fn set_up(&mut self, frame: &RenderFrame<AppCommand>) {
        let theme = frame.theme();
        let look = Look::of(theme.scheme(), || Contrast {
            ground: theme.color(Token::Background),
            ink: theme.color(Token::Text),
            mark: theme.color(Token::Accent),
        });
        let field = Field::new(&self.plan.board, frame.size(), self.table.above, frame.scale());
        if self.easel.as_ref().is_none_or(|easel| !easel.fits(&field, look)) {
            self.easel = Some(Easel::new(field, look));
        }
    }

    fn draw(&self, painter: &mut Painter<'_>, frame: &RenderFrame<AppCommand>, calm: bool) {
        let Some(easel) = &self.easel else { return };
        let (now, done) = (frame.shown_at(), self.done());
        let show = self.motion.show(&self.seen, now, done, calm);
        let snakes: Vec<Gliding<'_>> = self
            .seen
            .snakes
            .iter()
            .enumerate()
            .map(|(at, snake)| Gliding {
                player: snake.player,
                parts: &snake.parts,
                left: show.tails[at],
                done: done + if at == show.bumped { show.nudge } else { 0.0 },
                looks: self.looks[at],
                tongue: show.tongue,
            })
            .collect();
        let gates = self.motion.gates(&self.seen, now, calm);
        let open = if self.table.flowers { self.seen.flowers.len() - show.shut } else { 0 };
        let flowers = &self.seen.flowers[..open];
        easel.draw(
            painter,
            &Moment {
                plan: &self.plan,
                snakes: &snakes,
                berry: show.berry.or(self.seen.berry.map(|cell| (cell, show.berry_grown))),
                golden: show.golden.or(self.seen.golden.map(|golden| Golden {
                    cell: golden.cell,
                    left: (f64::from(golden.left) + 1.0 - done) / f64::from(golden.of.max(1)),
                    grown: show.golden_grown,
                })),
                gates: &gates,
                flowers,
                opened: show.opened,
                dark: show.dark,
            },
        );
        self.points(painter, frame, easel, calm);
    }

    /// The points that rise from where a berry was.
    fn points(
        &self,
        painter: &mut Painter<'_>,
        frame: &RenderFrame<AppCommand>,
        easel: &Easel,
        calm: bool,
    ) {
        let field = easel.field();
        let style =
            TextStyle::body().size((14.0 * field.drawn().max(0.75)) as f32).weight(Weight::Bold);
        for (number, (cell, points, part)) in self.motion.points(frame.shown_at()).enumerate() {
            let words = frame.layout_text(
                &format!("+{}", frame.words(&format::number(points))),
                &style,
                None,
            );
            let rise = if calm { 1.2 } else { 0.9 + 0.6 * part };
            let middle = field.middle(cell) + Vector::new(0.0, -rise * field.cell);
            let at = middle + Vector::new(-words.width() / 2.0, -words.height() / 2.0);
            // It fades in its last third.
            let faded = ((1.0 - part) * 3.0).min(1.0) as f32;
            painter.part(("points", number), |painter| {
                painter.opacity(faded, |painter| {
                    frame.draw_text(painter, &words, at, easel.points());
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
            self.game.set_help(table.help);
            self.wanted = true;
            let seen = self.game.seen();
            match &mut self.next {
                Some(next) => *next = seen,
                None => self.see(seen),
            }
        }
        if table.paused && self.goes {
            self.stand();
            self.wanted = true;
        }
        self.wanted |= table.asked != self.table.asked;
        self.table = table.clone();
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<AppCommand>, painter: &mut Painter<'_>) -> Next {
        let now = frame.shown_at();
        self.set_up(frame);
        self.motion.look_at(now);
        if self.goes {
            for step in self.steps.advance(frame) {
                for event in step.events() {
                    self.hear(event, frame);
                }
                if self.goes {
                    self.step(frame);
                }
            }
            for event in frame.input().events() {
                if *event == InputEvent::Leaving {
                    self.hear(event, frame);
                }
            }
        } else {
            for event in frame.input().events() {
                self.hear(event, frame);
            }
        }
        if self.motion.crash_seen(now) {
            self.come_back();
        }
        if self.motion.glimpse_over(now) {
            self.game.darken();
            let seen = self.game.seen();
            self.see(seen);
            self.wanted = true;
        }
        if self.wanted {
            self.tell(frame);
        }
        let calm = self.table.calm || frame.theme().reduce_motion();
        self.draw(painter, frame, calm);
        if self.goes || self.motion.goes_on(now) { Next::Frame } else { Next::Idle }
    }
}
