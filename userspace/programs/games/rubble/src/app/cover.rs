// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The field's page: the strip, the field, and what lies over it while
//! nothing moves.
//!
//! A game that waits for its first ball says so on a small plate at the
//! bottom, where it covers no brick. A pause, a cleared level and a game's
//! end shade the field and say what comes next, with one prominent button
//! that Enter presses too.

use dukui::gpu::KeyCapture;
use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::Scheme;
use dukui::{Cover, Numerals, Plate, Weight};

use super::book::Notice;
use super::play::Played;
use super::strip::{HIGH, powers_over, strip};
use super::window::{AppCommand, Hint, Rubble, Slow};
use super::{scenes, words};
use crate::kept::Recorded;
use crate::levels;
use crate::rules::{Choice, Ending, Status};
use crate::say;
use crate::walls::Place;
use crate::world::{Table, World};

/// The room under a hint, in which the paddle and its ball show.
const OVER_PADDLE: f64 = 56.0;
/// How wide the plate of what ended is, and that of a pause.
const PLATE: f64 = 430.0;
const PAUSE: f64 = 396.0;

/// The page of the game in the field.
pub(super) fn field(window: &Rubble) -> Element<AppCommand> {
    let Some(played) = &window.played else { return Element::empty() };
    let preferences = window.preferences.get();
    let controls = preferences.controls();
    let above = if system::is_full_screen() { HIGH } else { 0.0 };
    let keys = KeyCapture::codes(controls.keys());
    let holds = preferences.holds_pointer && !played.is_covered() && !window.is_asked_something();
    let table = Table {
        number: played.number,
        game: played.kept.game.clone(),
        paused: played.is_covered(),
        controls,
        calm: preferences.is_calm() || window.slow != Slow::No,
        above,
        help: preferences.help,
        finds_last: preferences.finds_last,
    };
    let field = game_canvas::<World>(table)
        .describe(words::field(&played.seen))
        .keys(keys)
        .pointer_lock(holds, AppCommand::Hold)
        .id("field");
    // In full screen an Escape that nobody takes leaves it, so while the ball
    // flies the first one pauses. In a window it goes home, which pauses.
    let flies = played.seen.status == Status::Playing && !played.paused;
    let field = match (played.is_trial, flies && system::is_full_screen()) {
        (true, _) => field.on_escape(AppCommand::BackToBuilding),
        (false, true) => field.on_escape(AppCommand::Pause),
        (false, false) => field,
    };
    let powers = responsive(|window: &Rubble, room: Room| {
        let over = window.played.as_ref().and_then(|played| powers_over(played, room.width()));
        over.unwrap_or_else(Element::empty)
    });
    let hint = hint(window, played).filter(|_| !played.is_covered());
    let hint = hint.map(|hint| col![hint].padding(Inset::of(0.0, 0.0).bottom(OVER_PADDLE)));
    let slow = (window.slow == Slow::Told && !played.is_covered()).then(slow);
    let field = field
        .overlay(powers.padding(Inset::of(0.0, 0.0).top(above)), Anchor::TopStart)
        .overlay(hint, Anchor::Bottom)
        .overlay(slow, Anchor::Top)
        .overlay(over(window, played), Anchor::Center);
    // The strip has a place over the field and one above it, one of them
    // empty, so that the field keeps its own and its loop goes on. On the
    // picture it lies over what covers the field too, which it is beside in
    // a window, and has the colors of the night, as the places have.
    let (framed, on_scene) =
        if above > 0.0 { (None, Some(strip())) } else { (Some(strip()), None) };
    let field = field.overlay(on_scene.map(|strip| strip.scheme(Scheme::Dark)), Anchor::Top);
    col![framed.map(|strip| strip.extend_glass()), field.height(Length::Fill)]
        .spacing(0.0)
        .context_menu(Rubble::game_menu)
}

/// What covers the field: the pause, which a press beside it ends as its
/// prominent button does, or what came to its end.
fn over(window: &Rubble, played: &Played) -> Option<Cover<AppCommand>> {
    let plate = match played.seen.status {
        _ if played.is_trial && !played.is_on() => trial_over(played),
        Status::Over(ending) => ended(played, ending, window.book.get().recorded),
        Status::Cleared => cleared(played),
        Status::Waiting | Status::Playing if played.paused => {
            return Some(cover(paused(played)).on_press_outside(AppCommand::GoOn));
        }
        Status::Waiting | Status::Playing => return None,
    };
    Some(cover(plate.max_width(PLATE)))
}

fn paused(played: &Played) -> Plate<AppCommand> {
    let again = match played.seen.level {
        Some(level) => t!("start-level-again", level = level),
        None => t!("start-wall-again"),
    };
    let home = if played.is_trial { AppCommand::BackToBuilding } else { AppCommand::GoHome };
    plate(t!("paused"))
        .button(button(AppCommand::GoOn).prominent())
        .button(button(AppCommand::StartAgain).content(text(again)))
        .button(button(AppCommand::ShowPreferences))
        .button(button(home))
        .under(text(t!("paused-about")).style(TextStyle::body().size(12.5)).color(Token::Muted))
        .max_width(PAUSE)
}

/// The plate of a wall that was tried while it is built.
fn trial_over(played: &Played) -> Plate<AppCommand> {
    let is_cleared = matches!(played.seen.status, Status::Over(Ending::WallCleared));
    let title = if is_cleared { t!("wall-cleared") } else { t!("game-over") };
    plate(title)
        .content(facts(results(played, 0)).at_ends())
        .button(button(AppCommand::BackToBuilding).prominent())
        .button(button(AppCommand::StartAgain))
}

/// The plate of a game that is over.
fn ended(played: &Played, ending: Ending, recorded: Recorded) -> Plate<AppCommand> {
    let is_journey = matches!(played.kept.game.choice(), Choice::Journey { .. });
    let title = match ending {
        Ending::JourneyDone => t!("journey-done"),
        Ending::WallCleared if recorded.best => t!("wall-cleared-best"),
        Ending::WallCleared => t!("wall-cleared"),
        Ending::NoLives if recorded.best && is_journey => t!("best-game"),
        Ending::NoLives => t!("game-over"),
    };
    plate(title)
        .description(helpful(played, ending))
        .content(brought(played, recorded.before))
        .button(button(AppCommand::PlayAgain).prominent())
        .button(button(AppCommand::GoHome))
}

/// The one line that helps after a game.
fn helpful(played: &Played, ending: Ending) -> Text {
    match (ending, played.seen.level) {
        (Ending::NoLives, Some(level)) => t!("lost-at-level", level = level),
        (Ending::NoLives, None) => t!("lost-at-wall", left = played.seen.left),
        (Ending::WallCleared, _) => t!("say-wall-cleared"),
        (Ending::JourneyDone, _) => t!("say-journey-done"),
    }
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
    let number = |number: u32| value(format::number(number), 13.0);
    let mut rows = vec![(t!("score"), value(format::number(seen.score), 20.0))];
    if before > 0 {
        rows.push((t!("best-before"), number(before)));
    }
    rows.push((t!("bricks-broken"), number(seen.broken)));
    rows.push((t!("bricks-fallen"), number(seen.fallen)));
    if seen.largest_fall > 0 {
        rows.push((t!("largest-fall"), number(seen.largest_fall)));
    }
    rows.push((t!("time"), value(words::time(seen.played_ms), 13.0)));
    rows
}

fn value(words: Text, size: f32) -> Element<AppCommand> {
    let style = TextStyle::body().size(size).weight(Weight::Semibold);
    text(words).style(style.numerals(Numerals::Tabular)).into_element()
}

/// The plate of a level that is cleared, with the next one waiting.
fn cleared(played: &Played) -> Plate<AppCommand> {
    let next = played.seen.level.unwrap_or(1).saturating_add(1).min(levels::COUNT);
    plate(t!("level-cleared", level = next - 1))
        .description(t!("next-level", level = next, name = words::level_name(next)))
        .content(brought(played, 0))
        .button(button(AppCommand::NextLevel).prominent())
        .button(button(AppCommand::GoHome))
}

/// What a field that waits for a ball says at its bottom.
fn hint(window: &Rubble, played: &Played) -> Option<Plate<AppCommand>> {
    if played.moves {
        return None;
    }
    if let Some(notice) = window.book.get().notice() {
        return Some(told(notice));
    }
    let send = window.preferences.get().controls().send.first().map(|key| key.label());
    let start = t!("to-start", key = send.unwrap_or_else(|| t!("none")));
    match window.hint {
        // Beyond the first ball of a game the paddle says enough.
        Hint::Brief if played.has_begun() => None,
        Hint::Brief => Some(plate(start)),
        Hint::First => {
            Some(plate(start).description(t!("first-start")).button(button(AppCommand::HowToPlay)))
        }
        Hint::Help => Some(
            plate(t!("help-ask"))
                .description(t!("help-ask-detail"))
                .button(button(AppCommand::NoHelp))
                .button(button(AppCommand::ShowHelp).primary()),
        ),
    }
}

/// What the person is told once when the effects are left out. It is gone by
/// itself, since a hand on the mouse has the ball to look after.
fn slow() -> Plate<AppCommand> {
    plate(t!("slow")).description(t!("slow-about"))
}

/// What the person is told once of the files, over the bottom of a page.
pub(super) fn told(notice: &Notice) -> Plate<AppCommand> {
    let (what, about) = match notice {
        Notice::Aside(aside) => {
            let [what, about] = say::aside(aside);
            (what, about)
        }
        Notice::NotKept(why) => (t!("not-kept"), t!("not-kept-about", why = why.reason())),
        Notice::Earlier => (t!("earlier-here"), t!("earlier-here-about")),
    };
    let words = match notice {
        Notice::Earlier => t!("good"),
        Notice::Aside(_) | Notice::NotKept(_) => t!("go-on"),
    };
    let good = button(AppCommand::Understood).content(text(words)).primary();
    plate(what).description(about).button(good)
}

/// The page while the game is in another window: a place without a wall,
/// and how to have the game here.
pub(super) fn elsewhere(asked: bool) -> Element<AppCommand> {
    let title = t!("elsewhere");
    let plate = if asked {
        plate(title).description(t!("elsewhere-asked")).button(progress::ring())
    } else {
        let bring = button(AppCommand::BringItHere).primary().id("onward");
        let plate = plate(title).description(t!("elsewhere-about"));
        plate.button(button(AppCommand::NewGameHere)).button(bring)
    };
    scenes::place(Place::OldTown)
        .width(Length::Fill)
        .height(Length::Fill)
        .overlay(plate, Anchor::Bottom)
}
