// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The garden's page: the strip, the garden, and what lies over it while
//! the snakes don't go.
//!
//! A game that waits for its first turn says so on a small plate at the
//! bottom, where it covers no snake. A pause, a cleared maze, a round's end
//! and a game's end shade the garden and say what comes next, with one
//! prominent button that Enter presses too.

use dukui::gpu::KeyCapture;
use dukui::prelude::*;
use dukui::{Cover, Plate, Weight};

use super::book::Notice;
use super::strip::strip;
use super::window::{AppCommand, Hint, Meander, Played};
use super::{scenes, words};
use crate::kept::{Place, Recorded};
use crate::rules::{Choice, Ending, Player, Status};
use crate::say;
use crate::world::{Table, World};

/// How wide the plate of what ended is, and that of a pause.
const PLATE: f64 = 430.0;
const PAUSE: f64 = 396.0;
/// The strip's plate in full screen: how high the strip is on it with words
/// of 100 percent, what a card keeps free over and under its content, and
/// how much of the hedge shows round it.
const ON_PLATE: f64 = 26.0;
const IN_CARD: f64 = 24.0;
const AROUND: f64 = 8.0;

/// The page of the game in the garden.
pub(super) fn garden(window: &Meander) -> Element<AppCommand> {
    let Some(played) = &window.played else { return Element::empty() };
    let preferences = window.preferences.get();
    let steering = preferences.steering(played.seen.snakes.len());
    let keys = KeyCapture::codes(steering.keys());
    let on_plate = ON_PLATE * system::accessibility().text_size().max(1.0);
    let above = if system::is_full_screen() { on_plate + IN_CARD + 2.0 * AROUND } else { 0.0 };
    let table = Table {
        number: played.number,
        game: played.game.clone(),
        paused: played.is_covered(),
        steering,
        calm: preferences.is_calm(),
        above,
        flowers: preferences.flowers,
        presses: preferences.presses,
        help: preferences.help,
        asked: window.asked,
    };
    let field = game_canvas::<World>(table)
        .describe(words::garden(&played.seen, played.game.choice()))
        .keys(keys)
        .id("garden");
    // In full screen an Escape that nobody takes leaves it, so while the game
    // goes on the first one pauses. In a window it goes home, which pauses.
    let field = if system::is_full_screen() && !played.is_covered() {
        field.on_escape(AppCommand::Pause)
    } else {
        field
    };
    let hint = hint(window, played).filter(|_| !played.is_covered());
    let field = field.overlay(hint, Anchor::Bottom).overlay(over(window, played), Anchor::Center);
    // The strip has a place over the garden and one above it, one of them
    // empty, so that the garden keeps its own and its loop goes on. Over the
    // garden it lies over what covers that too, which it is beside in a
    // window.
    let (framed, on_scene) =
        if above > 0.0 { (None, Some(strip())) } else { (Some(strip()), None) };
    let on_scene = on_scene.map(|strip| {
        let plate = card(strip.height(Length::Fixed(on_plate))).over_scene();
        col![plate.width(Length::Fill)].padding(AROUND).width(Length::Fill)
    });
    let field = field.overlay(on_scene, Anchor::Top);
    col![framed.map(|strip| strip.extend_glass()), field.height(Length::Fill)]
        .spacing(0.0)
        .context_menu(Meander::game_menu)
}

/// What covers the garden: the pause, which a press beside it ends as its
/// prominent button does, or what came to its end.
fn over(window: &Meander, played: &Played) -> Option<Cover<AppCommand>> {
    let plate = match played.seen.status {
        Status::Over(ending) => ended(played, ending, window.book.get().recorded),
        Status::Cleared => cleared(played),
        Status::RoundOver(winner) => round_over(played, winner),
        Status::Waiting | Status::Playing if played.paused => {
            return Some(cover(paused(window, played)).on_press_outside(AppCommand::GoOn));
        }
        Status::Waiting | Status::Playing => return None,
    };
    Some(cover(plate.max_width(PLATE)))
}

fn paused(window: &Meander, played: &Played) -> Plate<AppCommand> {
    let to_go_on = words::to_go_on(played.game.choice(), &window.preferences.get());
    plate(t!("paused"))
        .button(button(AppCommand::GoOn).prominent())
        .button(button(AppCommand::StartAgain))
        .button(button(AppCommand::ShowPreferences))
        .button(button(AppCommand::GoHome))
        .under(text(to_go_on).style(TextStyle::body().size(12.5)).color(Token::Muted))
        .max_width(PAUSE)
}

/// The plate of a game that is over.
fn ended(played: &Played, ending: Ending, recorded: Recorded) -> Plate<AppCommand> {
    let title = match ending {
        Ending::Won(Player::Leaf) => t!("leaf-wins"),
        Ending::Won(Player::River) => t!("river-wins"),
        Ending::AllMazes => t!("all-mazes"),
        Ending::Filled => t!("garden-filled"),
        Ending::Crashed(_) if recorded.best => match played.game.choice() {
            Choice::Maze { .. } => t!("best-mazes"),
            Choice::Classic { .. } | Choice::Today { .. } | Choice::Two => t!("best-garden"),
        },
        Ending::Crashed(_) => t!("game-over"),
    };
    let line = say::end_line(&played.seen).filter(|_| played.game.choice() != Choice::Two);
    let plate = plate(title);
    let plate = match line {
        Some(line) => plate.description(line),
        None => plate,
    };
    plate
        .content(brought(played, recorded.before))
        .button(button(AppCommand::PlayAgain).prominent())
        .button(button(AppCommand::GoHome))
        .button(button(AppCommand::SavePicture))
}

/// What a game brought, and what one with help says of it. `before` is the
/// best score until then.
fn brought(played: &Played, before: u32) -> Element<AppCommand> {
    let helped = played.seen.helped.then(|| text(t!("helped-about")).color(Token::Muted));
    col![helped, facts(results(played, before)).at_ends()].spacing(13.0)
}

/// What a game brought, as rows of a label and its value.
fn results(played: &Played, before: u32) -> Vec<(Text, Element<AppCommand>)> {
    let seen = &played.seen;
    if played.game.choice() == Choice::Two {
        return two_results(played);
    }
    let length = seen.snakes.first().map_or(0, |snake| snake.parts.len() as u32);
    let berries = if seen.golden_eaten > 0 {
        t!("berries-golden", berries = seen.berries, golden = seen.golden_eaten)
    } else {
        format::number(seen.berries)
    };
    let number = |number: u32| format::number(number);
    let mut rows = vec![(t!("score"), value(number(seen.score), 20.0))];
    if before > 0 {
        rows.push((t!("best-before"), value(number(before), 13.0)));
    }
    if let Some(maze) = &seen.maze {
        let name = words::maze_name(maze.number);
        rows.push((t!("maze"), value(t!("maze-named", number = maze.number, name = name), 13.0)));
    }
    rows.push((t!("berries"), value(berries, 13.0)));
    rows.push((t!("length"), value(number(length), 13.0)));
    rows.push((t!("time"), value(words::time(seen.played_ms), 13.0)));
    rows
}

/// The rounds each snake won, and the time.
fn two_results(played: &Played) -> Vec<(Text, Element<AppCommand>)> {
    let mut rows = Vec::new();
    for snake in &played.seen.snakes {
        let name = match snake.player {
            Player::Leaf => t!("leaf"),
            Player::River => t!("river"),
        };
        rows.push((name, value(t!("rounds-won", rounds = snake.rounds), 13.0)));
    }
    rows.push((t!("time"), value(words::time(played.seen.played_ms), 13.0)));
    rows
}

fn value(words: Text, size: f32) -> Element<AppCommand> {
    let style = TextStyle::body().size(size).weight(Weight::Semibold);
    text(words).style(style.numerals(dukui::Numerals::Tabular)).into_element()
}

/// The plate of a maze that is cleared, with the next one waiting.
fn cleared(played: &Played) -> Plate<AppCommand> {
    let number = played.seen.maze.as_ref().map_or(1, |maze| maze.number);
    let next = number + 1;
    plate(t!("maze-cleared"))
        .description(t!("next-maze", number = next, name = words::maze_name(next)))
        .content(brought(played, 0))
        .button(button(AppCommand::NextMaze).prominent())
        .button(button(AppCommand::GoHome))
}

/// The plate between two rounds of a game for two.
fn round_over(played: &Played, winner: Option<Player>) -> Plate<AppCommand> {
    let title = match winner {
        Some(Player::Leaf) => t!("round-leaf"),
        Some(Player::River) => t!("round-river"),
        None => t!("round-none"),
    };
    plate(title)
        .content(brought(played, 0))
        .button(button(AppCommand::NextRound).prominent())
        .button(button(AppCommand::GoHome))
}

/// What a garden that waits for a turn says at its bottom.
fn hint(window: &Meander, played: &Played) -> Option<Plate<AppCommand>> {
    if played.moves {
        return None;
    }
    if let Some(notice) = window.book.get().notice() {
        return Some(told(notice));
    }
    let start = words::to_start(played.game.choice(), played.moved);
    Some(match window.hint {
        Hint::Brief => plate(start),
        Hint::First => {
            plate(start).description(t!("first-start")).button(button(AppCommand::HowToPlay))
        }
        Hint::Help => plate(t!("help-ask"))
            .description(t!("help-ask-detail"))
            .button(button(AppCommand::NoHelp))
            .button(button(AppCommand::ShowHelp).primary()),
    })
}

/// What the person is told once of the files, over the bottom of a page.
pub(super) fn told(notice: &Notice) -> Plate<AppCommand> {
    let (what, about) = match notice {
        Notice::Aside(aside) => {
            let [what, about] = say::aside(aside);
            (what, about)
        }
        Notice::NotKept(why) => (t!("not-kept"), t!("not-kept-about", why = why.reason())),
    };
    let good = button(AppCommand::Understood).content(text(t!("go-on-after"))).primary();
    plate(what).description(about).button(good)
}

/// The page while the game is at `place`: a garden that is not played, and
/// how to have the game here.
pub(super) fn elsewhere(place: Place, asked: bool) -> Element<AppCommand> {
    let (title, about) = match place {
        Place::Terminal => (t!("elsewhere-terminal"), t!("elsewhere-about-terminal")),
        Place::Window => (t!("elsewhere-window"), t!("elsewhere-about-window")),
    };
    let plate = if asked {
        plate(title).description(t!("elsewhere-asked")).button(progress::ring())
    } else {
        let bring = button(AppCommand::BringItHere).primary().id("onward");
        plate(title).description(about).button(button(AppCommand::NewGameHere)).button(bring)
    };
    scenes::elsewhere().width(Length::Fill).height(Length::Fill).overlay(plate, Anchor::Bottom)
}
