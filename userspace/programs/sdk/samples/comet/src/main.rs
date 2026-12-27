//! Comets fall out of a night sky, and a ship at the bottom breaks them
//! before they land.
//!
//! [`rules`] says what happens, with no window in it. [`world`] is the loop
//! that plays the game and draws it, and [`look`] has the colors and shapes.
//! This file is the window: the strip over the sky, the pages that lie on the
//! sky, and what is kept.

#![forbid(unsafe_code)]

mod look;
mod rules;
mod world;

#[cfg(test)]
mod previews;
#[cfg(test)]
mod tests;

use dukui::gpu::KeyCapture;
use dukui::layout::Room;
use dukui::prelude::*;
use dukui::{Numerals, Weight};

use crate::rules::Game;
use crate::world::{Table, World};

/// How long after the end of a game nothing begins another: a key pressed so
/// soon was meant for the last shot.
const HASTY: Duration = Duration::from_millis(500);

/// What is kept when the app ends.
#[derive(Stored, Clone, Default)]
#[stored(name = "kept")]
struct Kept {
    best: u32,
    /// The last game, as the loop last said it stands.
    game: Option<Game>,
}

#[derive(Commands)]
#[commands(model = Kept, prefix = "kept")]
enum KeptCommand {
    #[command(internal)]
    Keep(Game),
}

impl Model for Kept {
    type Command = KeptCommand;

    fn run(&mut self, KeptCommand::Keep(game): KeptCommand, _cx: &mut ModelCx<Self>) {
        self.best = self.best.max(game.score);
        self.game = Some(game);
    }
}

/// What the window shows.
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Playing,
    Paused,
    /// A game that is over, and since when.
    Over(DateTime),
}

pub struct GameWindow {
    kept: Shared<Kept>,
    page: Page,
}

#[derive(Commands)]
#[commands(prefix = "play", component = GameWindow)]
pub enum PlayCommand {
    /// Begins a new game, in place of the one under way.
    #[command(shortcut = "Ctrl+N", always_ask)]
    NewGame,
    /// Pauses the game.
    #[command(shortcut = "P")]
    Pause,
    /// Goes on with the game under way.
    #[command(not_scriptable)]
    GoOn,
    /// Shows the home page, and keeps the game under way.
    #[command(shortcut = "Escape")]
    GoHome,
    /// The game as the loop has it.
    #[command(internal)]
    Stands(Game),
}

impl Component for GameWindow {
    type Command = PlayCommand;

    fn declare(d: &mut Declare<GameWindow>) {
        d.queries();
    }

    fn view(&self) -> Element<PlayCommand> {
        let words = self.words().map(over_the_sky);
        if self.page == Page::Home {
            return stack![world::still(), words].model(&self.kept);
        }
        let seen = self.status();
        let sky = game_canvas::<World>(Table {
            game: self.game(),
            playing: seen.playing,
        });
        let sky = sky
            .describe(t!(
                "sky",
                stage = seen.stage,
                score = seen.score,
                ships = seen.ships
            ))
            // The other keys are the app's shortcuts, such as Escape and P.
            .keys(KeyCapture::codes(world::KEYS))
            .id("sky");
        let sky = stack![sky, words].height(Length::Fill);
        col![strip(), sky].spacing(0.0).model(&self.kept)
    }

    fn command_state(&self, command: &PlayCommand) -> CommandState {
        let (can, why) = match command {
            PlayCommand::Pause => (self.page == Page::Playing, t!("nothing-to-pause")),
            PlayCommand::GoOn => (self.waits(), t!("no-game")),
            PlayCommand::GoHome => (self.page != Page::Home, t!("is-home")),
            _ => return CommandState::available(),
        };
        if can {
            CommandState::available()
        } else {
            CommandState::unavailable(why)
        }
    }

    fn run(&mut self, command: PlayCommand, cx: &mut Cx<Self>) {
        match command {
            PlayCommand::NewGame => {
                if let Page::Over(since) = self.page
                    && cx.now().since(since) < HASTY
                {
                    return;
                }
                // The seed is the only chance that comes from outside a game.
                let game = Game::new(cx.random());
                cx.send(&self.kept, KeptCommand::Keep(game));
                self.turn_to(Page::Playing, cx);
            }
            PlayCommand::Pause => self.turn_to(Page::Paused, cx),
            PlayCommand::GoOn => self.turn_to(Page::Playing, cx),
            PlayCommand::GoHome => self.turn_to(Page::Home, cx),
            PlayCommand::Stands(game) => {
                // The loop may speak of a game that another has replaced.
                if game.seed != self.game().seed {
                    return;
                }
                if game.is_over() && self.page != Page::Home {
                    cx.announce(t!("points", score = game.score));
                    self.turn_to(Page::Over(cx.now()), cx);
                }
                cx.send(&self.kept, KeptCommand::Keep(game));
            }
        }
    }
}

impl GameWindow {
    fn new(kept: Shared<Kept>, page: Page) -> GameWindow {
        GameWindow { kept, page }
    }

    /// The last game. Before the first there is one with no comet.
    fn game(&self) -> Game {
        let game = self.kept.get().game.clone();
        game.unwrap_or_else(|| Game::new(0))
    }

    /// Whether there is a game to go on with.
    fn waits(&self) -> bool {
        let kept = self.kept.get();
        kept.game.as_ref().is_some_and(|game| !game.is_over())
    }

    /// Shows `page`. The sky has the keys while the game is played, and else
    /// the button that goes on.
    fn turn_to(&mut self, page: Page, cx: &mut Cx<Self>) {
        self.page = page;
        let playing = page == Page::Playing;
        cx.focus(if playing { "sky" } else { "onward" });
    }

    /// What the page says and offers.
    fn words(&self) -> Option<Element<PlayCommand>> {
        let Seen { score, best, .. } = self.status();
        let waits = self.waits();
        Some(match self.page {
            Page::Playing => return None,
            Page::Home => col![
                title(t!("app-name")),
                text(t!("about")),
                waits.then(|| text(t!("waits", score = score))),
                waits.then(|| onward(PlayCommand::GoOn)),
                waits.then(|| button(PlayCommand::NewGame)),
                (!waits).then(|| onward(PlayCommand::NewGame)),
                (best > 0).then(|| text(t!("best-score", score = best))),
                text(t!("keys")).color(Token::Muted),
            ],
            Page::Paused => col![
                title(t!("paused")),
                onward(PlayCommand::GoOn),
                button(PlayCommand::GoHome),
            ],
            Page::Over(_) => col![
                title(t!("game-over")),
                text(t!("points", score = score)),
                text(t!("best-score", score = best)),
                onward(PlayCommand::NewGame),
                button(PlayCommand::GoHome),
            ],
        })
    }
}

/// What a person at the screen sees of the game, which is all that a screen
/// reader and an AI client are told.
#[derive(Debug, PartialEq, QueryValue)]
pub struct Seen {
    /// Whether the comets are falling now.
    playing: bool,
    score: u32,
    best: u32,
    ships: u32,
    stage: u32,
}

#[queries]
impl GameWindow {
    /// The score, the best score, the ships left and the stage.
    fn status(&self) -> Seen {
        let game = self.game();
        Seen {
            playing: self.page == Page::Playing,
            score: game.score,
            best: self.kept.get().best,
            ships: game.ships,
            stage: game.stage,
        }
    }
}

/// What counts, on the window's own glass over the sky.
fn strip() -> Element<PlayCommand> {
    responsive(|window: &GameWindow, room: Room| {
        let seen = window.status();
        // A narrow window keeps what a player looks at: score and ships.
        let wide = room.width() >= 480.0;
        row![
            count(t!("score"), seen.score),
            wide.then(|| count(t!("best"), seen.best)),
            spacer(),
            wide.then(|| text(t!("stage", stage = seen.stage))),
            spacer(),
            count(t!("ships"), seen.ships),
            button(PlayCommand::Pause),
        ]
        .spacing(18.0)
        .align(Align::Center)
        .padding(Inset::vertical(0.0).horizontal(12.0))
    })
    .height(Length::Fixed(42.0))
    .extend_glass()
}

fn count(label: Text, number: u32) -> Element<PlayCommand> {
    let style = TextStyle::body().size(17.0).weight(Weight::Semibold);
    row![
        text(label),
        text(format::number(number)).style(style.numerals(Numerals::Tabular)),
    ]
    .spacing(7.0)
    .align(Align::Baseline)
    .read_as_one()
}

/// Words on a plate in the middle, which scrolls where the window is too low.
fn over_the_sky(words: Element<PlayCommand>) -> Element<PlayCommand> {
    let card = card(words.spacing(10.0).padding(12.0)).over_scene();
    let card = col![card.width(Length::Fixed(300.0))].align(Align::Center);
    // The scroll view ends where the padding does, and so does the shadow.
    scroll(card.padding(Inset::vertical(34.0).horizontal(20.0))).center()
}

fn title(words: Text) -> Element<PlayCommand> {
    let style = TextStyle::display().size(28.0);
    text(words).style(style).into_element().heading_level(1)
}

/// The one button of a page that stands out. It has the focus, so that Enter
/// presses it.
fn onward(command: PlayCommand) -> Element<PlayCommand> {
    button(command).prominent().id("onward").initial_focus()
}

fn app() -> App {
    App::new("org.example.comet")
        .stored::<Kept>()
        .window(|| {
            Window::new(GameWindow::new(Shared::of_app(), Page::Home))
                .size(944.0, 640.0)
                .min_size(330.0, 300.0)
                .kind(WindowKind::Game)
        })
        .single_window()
}

fn main() -> dukui::Result {
    app().launch()
}
