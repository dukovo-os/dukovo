// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Games page: a court with a ball and a paddle, which a loop of its own
//! steps and draws, and cards that the pointer takes from one place to the
//! other. The handbook's page on games says how each is made.

use std::time::Duration;

use dukui::gpu::*;
use dukui::prelude::*;
use dukui::style::Border;
use dukui::widget::Key;

use crate::code::LookCommand;

use super::shown;

/// The court, and in its units half the paddle's length and half the ball's.
const COURT: Size = Size::new(120.0, 40.0);
const PADDLE: f64 = 7.0;
const BALL: f64 = 1.5;
/// Where the paddle's face is, which a ball that comes back meets.
const FACE: f64 = 5.0;
const STEPS: u32 = 240;

/// How many cards there are, which are numbered from 1, and how large one is
/// shown.
const CARDS: u8 = 6;
const CARD: Size = Size::new(48.0, 64.0);

/// Where a card lies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Side {
    #[default]
    Hand,
    Table,
}

#[derive(Default)]
pub struct Games {
    playing: bool,
    hits: u32,
    cards: [Side; CARDS as usize],
    /// Which cards lie on their faces.
    turned: [bool; CARDS as usize],
    /// The card in the person's hand.
    held: Option<u8>,
    /// The letter that jumps: J until the person takes another.
    jump: Option<String>,
    /// How many notes a finger left.
    notes: u32,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum GamesCommand {
    /// Plays the game, or pauses it.
    #[command(view)]
    SetPlaying(bool),
    /// The ball met the paddle.
    #[command(internal)]
    Hit,
    /// The ball went past the paddle.
    #[command(internal)]
    Missed,
    /// Plays a card of the hand, or takes it back from the table.
    PlayCard(u8),
    /// Turns a card over, or up again.
    TurnCard(u8),
    /// Plays all cards, or takes them all back.
    PlayAll,
    /// The pointer took a card.
    #[command(internal)]
    Lift(u8),
    /// The pointer let go of it.
    #[command(internal)]
    PutDown(Panned),
    /// Puts the jump on another letter.
    #[command(internal)]
    JumpBy(String),
    /// Leaves a note.
    AddNote,
    /// Leaves a note where a finger rests.
    #[command(internal)]
    NoteAt(Point),
    /// Takes the notes away.
    ClearNotes,
}

impl Component for Games {
    type Command = GamesCommand;

    fn view(&self) -> Element<GamesCommand> {
        col![
            shown(
                t!("caption-game"),
                col![
                    game_canvas::<Court>(self.playing)
                        .describe(t!("games-court", hits = self.hits))
                        .height(Length::Fixed(200.0)),
                    toggle(self.playing, GamesCommand::SetPlaying),
                    text(t!("games-keys")),
                ],
            ),
            shown(
                t!("caption-cards"),
                col![
                    self.side(Side::Table),
                    self.side(Side::Hand),
                    text(t!("games-points", points = self.points())).rolling(),
                    button(GamesCommand::PlayAll),
                ]
                .width(Length::Fill),
            )
            .width(Length::Fill),
            shown(
                t!("caption-next-key"),
                next_keys(text(t!("games-jump", key = self.jump.as_deref().unwrap_or("J"))))
                    .on_keys(|pressed| match pressed.key() {
                        Key::Character(typed) => Some(GamesCommand::JumpBy(typed.to_uppercase())),
                        _ => None,
                    })
                    .into_element(),
            ),
            shown(
                t!("caption-finger"),
                wrap![
                    button(GamesCommand::AddNote)
                        .gesture(long_press_at(GamesCommand::NoteAt))
                        .context_menu(context_menu![menu::item(GamesCommand::ClearNotes)]),
                    text(t!("games-notes", count = self.notes)),
                ],
            ),
        ]
    }

    fn run(&mut self, command: GamesCommand, _cx: &mut Cx<Games>) {
        match command {
            GamesCommand::SetPlaying(playing) => self.playing = playing,
            GamesCommand::Hit => self.hits += 1,
            GamesCommand::Missed => (self.playing, self.hits) = (false, 0),
            GamesCommand::PlayCard(card) => {
                let side = self.side_of(card);
                *side = side.other();
            }
            GamesCommand::TurnCard(card) => {
                let turned = &mut self.turned[usize::from(card) - 1];
                *turned = !*turned;
            }
            GamesCommand::PlayAll => self.cards = [self.cards[0].other(); CARDS as usize],
            GamesCommand::Lift(card) => self.held = Some(card),
            GamesCommand::PutDown(panned) => {
                if let (Some(card), Some(side)) = (self.held.take(), panned.over()) {
                    *self.side_of(card) = side;
                }
            }
            GamesCommand::JumpBy(letter) => self.jump = Some(letter),
            GamesCommand::AddNote | GamesCommand::NoteAt(_) => self.notes += 1,
            GamesCommand::ClearNotes => self.notes = 0,
        }
    }
}

impl Side {
    fn other(self) -> Side {
        match self {
            Side::Hand => Side::Table,
            Side::Table => Side::Hand,
        }
    }
}

impl Games {
    fn side_of(&mut self, card: u8) -> &mut Side {
        &mut self.cards[usize::from(card) - 1]
    }

    /// What the cards on the table count: each a hundred times its number.
    fn points(&self) -> u32 {
        let on_table = (1..=u32::from(CARDS)).zip(self.cards);
        on_table.filter(|(_, lies)| *lies == Side::Table).map(|(card, _)| card * 100).sum()
    }

    /// The cards on one side, onto which another can be put down.
    fn side(&self, side: Side) -> Element<GamesCommand> {
        let here = (1..=CARDS).zip(self.cards).filter(|(_, lies)| *lies == side);
        row(here.map(|(card, _)| self.card(card)))
            .landing(side)
            .padding(Space::Related)
            .width(Length::Fill)
            .height(Length::Fixed(CARD.height + 16.0))
            .border(Border::Normal)
    }

    /// A card, which a click or the keyboard plays and the pointer takes. A
    /// finger that rests on it turns it over, and so does its menu.
    fn card(&self, card: u8) -> Element<GamesCommand> {
        let turned = self.turned[usize::from(card) - 1];
        let face = if turned { "?".to_owned() } else { card.to_string() };
        button(GamesCommand::PlayCard(card))
            .content(text(Text::data(&face)).display())
            .width(Length::Fixed(CARD.width))
            .height(Length::Fixed(CARD.height))
            .gesture(pan().on_start(GamesCommand::Lift(card)).on_end(GamesCommand::PutDown))
            .gesture(long_press(GamesCommand::TurnCard(card)))
            .context_menu(context_menu![menu::item(GamesCommand::TurnCard(card))])
            .lifted(self.held == Some(card))
            .transition_id(card)
            .animate(Motion::Medium)
            .stagger(Duration::from_millis(40))
    }
}

/// The loop, which has the game's whole world.
struct Court {
    playing: bool,
    steps: FixedStep,
    ball: Point,
    /// How far the ball goes in a step.
    way: Vector,
    /// The middle of the paddle, from the top.
    paddle: f64,
}

impl CanvasContent for Court {
    type Input = bool;
    type Command = GamesCommand;

    fn new(playing: &bool) -> Court {
        Court {
            playing: *playing,
            steps: FixedStep::per_second(STEPS),
            ball: Point::new(COURT.width / 2.0, COURT.height / 2.0),
            way: Vector::new(-0.2, 0.03),
            paddle: COURT.height / 2.0,
        }
    }

    fn update(&mut self, playing: &bool) -> Redraw {
        self.playing = *playing;
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<GamesCommand>, painter: &mut Painter) -> Next {
        let fit = FieldFit::inside(COURT, frame.size());
        if self.playing {
            for step in self.steps.advance(frame) {
                self.steer(&step, &fit);
                if let Some(news) = self.fly() {
                    frame.send(news);
                }
            }
        }
        self.draw(&frame.theme(), painter, fit);
        if self.playing { Next::Frame } else { Next::Idle }
    }
}

impl Court {
    /// Moves the paddle by the arrow keys, or to the pointer.
    fn steer(&mut self, step: &Step, fit: &FieldFit) {
        let held = |code| f64::from(step.keys_down().contains(code));
        self.paddle += (held(KeyCode::ArrowDown) - held(KeyCode::ArrowUp)) * 0.25;
        for event in step.events() {
            if let InputEvent::Pointer(pointer) = event {
                self.paddle = fit.to_field(pointer.position()).y;
            }
        }
        self.paddle = self.paddle.clamp(PADDLE, COURT.height - PADDLE);
    }

    /// Moves the ball by a step, and says what became of it.
    fn fly(&mut self) -> Option<GamesCommand> {
        self.ball += self.way;
        // Away from the edge it is at, whichever way it went: the paddle may
        // send a ball in a corner back to it.
        if self.ball.y < BALL {
            self.way.y = self.way.y.abs();
        } else if self.ball.y > COURT.height - BALL {
            self.way.y = -self.way.y.abs();
        }
        if self.ball.x > COURT.width - BALL {
            self.way.x = -self.way.x.abs();
        }
        if self.way.x > 0.0 || self.ball.x > FACE + BALL {
            return None;
        }
        let beside = self.ball.y - self.paddle;
        if beside.abs() > PADDLE + BALL {
            // The next game begins from the middle, once the person plays on.
            *self = Court { paddle: self.paddle, ..Court::new(&false) };
            return Some(GamesCommand::Missed);
        }
        // It flies off as steeply as it met the paddle beside its middle.
        self.way = Vector::new(-self.way.x, beside * 0.025);
        Some(GamesCommand::Hit)
    }

    fn draw(&self, theme: &GameTheme, painter: &mut Painter, fit: FieldFit) {
        painter.backdrop(theme, |painter| {
            painter.fill(&RoundedRect::new(fit.place(), 8.0), theme.color(Token::Sunken));
        });
        let shape = |painter: &mut Painter, middle: Point, half: Size, token| {
            let corner = Point::new(middle.x - half.width, middle.y - half.height);
            let shape = Rect::new(corner, half * 2.0);
            painter.fill(&RoundedRect::new(shape, half.width), theme.color(token));
        };
        painter.transform(fit.transform(), |painter| {
            painter.part("paddle", |painter| {
                let middle = Point::new(FACE - 1.0, self.paddle);
                shape(painter, middle, Size::new(1.0, PADDLE), Token::Accent);
            });
            painter.part("ball", |painter| {
                shape(painter, self.ball, Size::new(BALL, BALL), Token::Text);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_that_meets_the_paddle_in_a_corner_leaves_the_edge() {
        let mut court = Court::new(&true);
        court.paddle = PADDLE;
        court.ball = Point::new(FACE + BALL + 0.1, BALL + 0.1);
        court.way = Vector::new(-0.2, -0.15);
        assert!(matches!(court.fly(), Some(GamesCommand::Hit)));
        for _ in 0..STEPS {
            court.fly();
        }
        assert!(court.ball.y > 2.0 * BALL, "it is still at the edge: {:?}", court.ball);
    }
}
