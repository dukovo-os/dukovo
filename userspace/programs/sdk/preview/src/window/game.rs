// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands around the picture of an app that shows a game: a bar over
//! it, which holds the game, goes a frame on or back and slows it down, and
//! below it the line of the frames that can be gone back to.
//!
//! The app does all of it and says after each frame how its game is
//! ([`Game`]). Here is what the person sees of that and asks for.
//!
//! A game that loses the keyboard pauses, as a good game does, and then
//! there is no going on from the frame it was held at. So the app does not
//! hear that the keyboard went elsewhere while its game is held.

use dukui::Choices;
use dukui::layout::Edge;
use dukui::menu::{Menu, check_item, item, radio_items, separator, submenu};
use dukui::prelude::*;
use dukui_host::Input;
use dukui_host::game::{Game, Plays};
use window_parts::ground::ground;

use super::Window;
use super::command::PreviewCommand;
use super::live::Playing;
use super::viewing::ViewingCommand;
use super::words::{Look, said};
use crate::session::scene::Scene;
use crate::session::screen::Starts;

/// The least width of the picture's place with room for all of the bar, in
/// points.
const WHOLE_BAR: f64 = 550.0;
/// The least with room for what a frame took beside the line.
const ONE_LINE: f64 = 400.0;

/// How fast a game goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, CommandArg)]
pub enum Pace {
    /// A tenth of its speed.
    Tenth,
    /// A quarter.
    Quarter,
    /// A half.
    Half,
    /// As it is played.
    #[default]
    Full,
    /// Twice that.
    Double,
}

impl Pace {
    /// How much of the time passes for the game, in percent.
    const fn percent(self) -> u32 {
        match self {
            Pace::Tenth => 10,
            Pace::Quarter => 25,
            Pace::Half => 50,
            Pace::Full => 100,
            Pace::Double => 200,
        }
    }

    /// The one that `game` has.
    fn of(game: &Game) -> Pace {
        let paces = [Pace::Tenth, Pace::Quarter, Pace::Half, Pace::Full, Pace::Double];
        paces.into_iter().find(|pace| pace.percent() == game.speed).unwrap_or_default()
    }
}

impl<S: Starts + 'static> Window<S> {
    /// The game that the app shows.
    pub(super) fn game(&self) -> Option<&Game> {
        self.session.screen().scene()?.game.as_ref()
    }

    /// What the picture of `scene` has to do with its game.
    pub(super) fn playing(&self, scene: &Scene) -> Playing {
        let parts = if self.viewing.get().redrawn { scene.game_parts() } else { Vec::new() };
        Playing { has_bar: scene.game.is_some(), parts }
    }

    /// Whether what stands around the picture is narrower than `width`.
    fn is_narrower(&self, width: f64) -> bool {
        self.stage.is_some_and(|stage| stage.size.width < width)
    }

    /// The bar over the picture, if there is a game in it.
    pub(super) fn game_bar(&self) -> Option<Element<PreviewCommand>> {
        use PreviewCommand as Does;
        let game = self.game()?;
        let (pace, redrawn) = (Pace::of(game), self.viewing.get().redrawn);
        let paces = move |_: &Self| -> Menu<Does> {
            menu![t!("game-pace"), radio_items(pace, Does::PaceGame)]
        };
        // Where it is narrow the bar has only the most needed, and the rest in
        // its last menu.
        let is_narrow = self.is_narrower(WHOLE_BAR);
        let marks = || check_item(redrawn, ViewingCommand::Redrawn);
        let bar = command_bar![
            item(Does::BeginGame).icon_only(),
            item(Does::FrameBefore).keep_visible(),
            check_item(game.plays, Does::PlayGame).keep_visible(),
            item(Does::NextFrame).keep_visible(),
            separator(),
            submenu(pace.label(), paces),
            is_narrow.then(marks),
        ];
        let seed = game.seed.as_ref().filter(|_| !is_narrow);
        let seed = seed.map(|seed| said(t!("game-seed", seed = Text::data(seed)), Look::Quiet));
        let marks = (!is_narrow).then(|| command_bar![marks()].inline());
        let bar = row![bar.inline(), spacer(), seed, marks].align(Align::Center);
        Some(ground(Token::Pane, Some(Edge::Bottom), bar.width(Length::Fill)))
    }

    /// The line below the picture, if there is a game in it.
    pub(super) fn game_line(&self) -> Option<Element<PreviewCommand>> {
        let game = self.game()?;
        let frame = said(t!("game-frame", frame = game.frame), Look::Quiet);
        let line = slider(game.frame, PreviewCommand::ShowFrame)
            .range(game.first..=game.last.max(game.first + 1))
            .step(1)
            .accessible_name(t!("game-line"))
            .width(Length::Fill);
        let facts = said(facts(game), Look::Quiet);
        let line = if self.is_narrower(ONE_LINE) {
            col![row![frame, line].spacing(Space::Related).align(Align::Center), facts]
        } else {
            row![frame, line, facts].spacing(Space::Unrelated).align(Align::Center)
        };
        let line = line.padding(Space::Related).width(Length::Fill);
        Some(ground(Token::Pane, Some(Edge::Top), line))
    }

    /// Does `command`, which is one about the game.
    pub(super) fn does_with_game(&mut self, command: &PreviewCommand, cx: &mut Cx<Self>) {
        use PreviewCommand as Does;
        let plays = match command {
            Does::PlayGame(plays) => Plays::On(*plays),
            Does::NextFrame => Plays::Next,
            Does::FrameBefore => Plays::Before,
            Does::ShowFrame(frame) => Plays::At(*frame),
            Does::PaceGame(pace) => Plays::Speed(pace.percent()),
            Does::BeginGame => Plays::Again,
            _ => return self.left_game(),
        };
        match plays {
            Plays::On(true) => {
                self.holds_game = false;
                // It is played with the keyboard.
                cx.focus("picture");
            }
            Plays::On(false) | Plays::Next | Plays::Before | Plays::At(_) => {
                self.holds_game = true;
            }
            Plays::Speed(_) | Plays::Again => {}
        }
        self.session.game(plays);
    }

    /// Tells the app that the keyboard went elsewhere, unless its game is
    /// held.
    fn left_game(&mut self) {
        let is_held = self.holds_game || self.game().is_some_and(|game| !game.plays);
        if !self.is_inside && !is_held {
            self.session.input(Input::Focus(false));
        }
    }

    /// Follows how the game is.
    pub(super) fn after_game(&mut self) {
        self.holds_game &= self.game().is_some_and(|game| game.plays);
    }

    /// Whether `command`, which is one about the game, can be done now.
    pub(super) fn state_with_game(&self, command: &PreviewCommand) -> CommandState {
        match (self.game(), command) {
            (None, _) => CommandState::unavailable(t!("preview-has-no-game")),
            (Some(game), PreviewCommand::FrameBefore) if game.frame <= game.first => {
                CommandState::unavailable(t!("preview-is-first-frame"))
            }
            _ => CommandState::available(),
        }
    }
}

/// How long the frame that shows took, and how much of the window was drawn
/// again for it.
fn facts(game: &Game) -> Text {
    let percent = (game.share * 100.0).clamp(0.0, 100.0);
    // Some of it is never none.
    let percent = if percent > 0.0 { percent.max(1.0).round() } else { 0.0 };
    let took = game.took as f64 / 1000.0;
    t!("game-facts", took = took, count = game.parts.len(), percent = percent)
}
