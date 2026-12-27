//! The window in the states a person sees it in, for `dukovo preview` and
//! `dukovo check`.

use dukui::system;

use super::*;
use crate::rules::{Input, STEPS};

/// The window on `page`, five seconds into a game.
fn on(page: Page) -> GameWindow {
    let mut game = Game::new(7);
    for _ in 0..STEPS * 5 {
        game.step(Input::default());
    }
    let kept = Kept {
        best: 340,
        game: Some(game),
    };
    GameWindow::new(Shared::new(kept), page)
}

#[dukui::preview]
fn the_first_start() -> App {
    app()
}

#[dukui::preview]
fn a_game_waits() -> GameWindow {
    on(Page::Home)
}

#[dukui::preview]
fn a_game_is_played() -> GameWindow {
    on(Page::Playing)
}

#[dukui::preview]
fn a_pause() -> GameWindow {
    on(Page::Paused)
}

#[dukui::preview]
fn the_end() -> GameWindow {
    on(Page::Over(system::now()))
}
