// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of the game: the strip, the field with what stands beside it,
//! and what lies over it.
//!
//! The card of a stage that begins or is cleared only stands there while the
//! loop goes on. A pause, the offer of help and a game's end shade the field
//! and say what comes next, with one prominent button that Enter presses
//! too.

use dukui::gpu::KeyCapture;
use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::Scheme;
use dukui::{BRAND_FAMILY, Cover, Numerals, Plate, TextAlign, Weight};

use super::book::Notice;
use super::sides::{self, Sides};
use super::strip::{HIGH, strip};
use super::window::{AppCommand, Hint, Played, Slow, Zappers};
use super::{scenes, words};
use crate::kept::Recorded;
use crate::preferences::{Action, Preferences};
use crate::rules::seen::Brought;
use crate::rules::{Choice, Ending, Status};
use crate::world::{Counts, Steering, Table, World};

/// How wide the plate of what ended is, that of a pause, and the card of a
/// stage.
const PLATE: f64 = 480.0;
const PAUSE: f64 = 396.0;
const CARD: f64 = 360.0;
/// The frames a second with "Fewer pictures a second".
const FEW_FRAMES: f64 = 30.0;

/// The page of the game in the field.
pub(super) fn field(_: &Zappers) -> Element<AppCommand> {
    responsive(|window: &Zappers, room: Room| {
        let Some(played) = &window.played else { return Element::empty() };
        let (width, height) = (room.width(), room.height());
        // In full screen the strip's values are on the sky over the sides,
        // so the field between them has the whole height.
        let whole = Sides::in_room(width, height).filter(|_| system::is_full_screen());
        let (sides, above, height) = match whole {
            Some(_) => (whole, HIGH, height),
            None => (Sides::in_room(width, height - HIGH), 0.0, height - HIGH),
        };
        let strip = strip(window, played, width, sides);
        // The strip has a place over the field and one above it, one of them
        // empty, so that the field keeps its own and its loop goes on. On
        // the sky it lies over what covers the field too, which it is beside
        // in a window.
        let (framed, on_sky) =
            if whole.is_some() { (None, Some(strip)) } else { (Some(strip), None) };
        let on_sky = on_sky.map(|strip| strip.scheme(Scheme::Dark));
        let field = area(window, played, sides, above, height).overlay(on_sky, Anchor::Top);
        // While a plate has the keyboard the loop hears no key, so the page
        // goes on by the one that paused.
        col![framed.map(|strip| strip.extend_glass()), field.height(Length::Fill)]
            .spacing(0.0)
            .on_key_of(&window.preferences.get().keys, Action::Pause, AppCommand::PauseOrGoOn)
    })
}

/// The table for the loop.
fn table(window: &Zappers, played: &Played, preferences: &Preferences) -> Table {
    Table {
        number: played.number,
        game: played.game.clone(),
        paused: !window.is_going(),
        steering: Steering {
            keys: preferences.keys.clone(),
            mouse: f64::from(preferences.mouse_speed) / 100.0,
            holds: preferences.hold_to_fire,
        },
        calm: preferences.is_calm() || window.slow != Slow::No,
        outlines: preferences.outlines,
        help: preferences.help,
        zaps: played.zaps,
    }
}

/// The field of this `height` with what stands beside it, at its sides,
/// under the strip that has the topmost `above` of them, or folded over its
/// top, and what lies over it.
fn area(
    window: &Zappers,
    played: &Played,
    sides: Option<Sides>,
    above: f64,
    height: f64,
) -> Element<AppCommand> {
    let preferences = window.preferences.get();
    let table = table(window, played, &preferences);
    let counts = &played.counts;
    let field = game_canvas::<World>(table.clone())
        .describe(words::field(counts))
        .keys(KeyCapture::codes(table.steering.keys()))
        .pointer_lock(window.is_going(), AppCommand::PointerHeld);
    let field = if preferences.few_frames { field.rate(FEW_FRAMES) } else { field };
    let mut field = field.id("field");
    if window.is_going() {
        // Ahead of full screen, which an Escape that nobody takes leaves.
        field = field.on_escape(AppCommand::Pause);
    }
    let zap_key = sides::zap_key(&preferences);
    let under = |side: Element<AppCommand>| col![side].padding(Inset::default().top(above));
    // Each has its place whether it shows or not, so that the loop goes on
    // as the room beside the field comes and goes.
    let field = field
        .overlay(sides.map(|sides| under(sides::start(played, sides))), Anchor::TopStart)
        .overlay(sides.map(|sides| under(sides::end(counts, sides, zap_key))), Anchor::TopEnd)
        .overlay(sides.is_none().then(|| sides::folded(counts)), Anchor::Top);
    let slow = (window.slow == Slow::Told && window.is_going()).then(slow);
    // The sky is a night sky in a light window too, and what stands on it
    // has the colors of the night.
    let over = over(window, played);
    field
        .overlay(opening(window, played, height), Anchor::Top)
        .overlay(cleared(window, played, height), Anchor::Top)
        .overlay(slow, Anchor::TopStart)
        .scheme(Scheme::Dark)
        .overlay(over, Anchor::Center)
}

/// What the person is told once when the effects are left out. It is gone by
/// itself, since a hand on the mouse has the ship to look after.
fn slow() -> Plate<AppCommand> {
    plate(t!("slow")).description(t!("slow-about"))
}

/// The figures hang in the upper part of the field. Under them there is room
/// for what a cleared stage brought.
const UNDER_THE_FIGURE: f64 = 0.565;

/// The heights below which a field is low, and has little room there, and as
/// low as large text makes it.
const LOW: f64 = 400.0;
const LOWEST: f64 = 300.0;

/// What stands under the figure of a stage that is cleared, until the next
/// one begins.
fn cleared(window: &Zappers, played: &Played, height: f64) -> Option<Element<AppCommand>> {
    let counts = &played.counts;
    let brought = counts.brought.filter(|_| window.is_going())?;
    let is_low = height < LOW;
    let title = TextStyle::body().font(BRAND_FAMILY).weight(Weight::Light);
    let title = title.size(if is_low { 20.0 } else { 28.0 });
    let words = text(headline(counts, brought)).style(title).text_align(TextAlign::Center);
    let facts = card(facts(brings(brought)).at_ends()).over_scene().max_width(CARD);
    let under = Inset::default().horizontal(12.0).top(height * UNDER_THE_FIGURE);
    Some(col![words, facts].spacing(10.0).align(Align::Center).padding(under))
}

/// What stands in the field while a stage begins.
fn opening(window: &Zappers, played: &Played, height: f64) -> Option<Element<AppCommand>> {
    let counts = &played.counts;
    let begins = counts.opening && window.is_going();
    begins.then(|| {
        let number = if counts.round > 1 {
            t!("stage-number-round", round = counts.round, number = counts.stage)
        } else {
            t!("stage-number", number = counts.stage)
        };
        let title = TextStyle::body().font(BRAND_FAMILY).size(28.0).weight(Weight::Light);
        let small = TextStyle::body().font(BRAND_FAMILY).size(14.0).weight(Weight::Semibold);
        let about = words::boss_of(counts.stage).map(words::boss_about);
        let about = if window.hint == Hint::First { Some(t!("first-start")) } else { about };
        col![
            text(number).style(small),
            text(Text::data(counts.name)).style(title),
            about.map(|about| {
                let words = text(about).text_align(TextAlign::Center);
                // As low as this the words reach down to the bright ground.
                if height < LOWEST {
                    card(words).over_scene().max_width(CARD)
                } else {
                    words.max_width(CARD)
                }
            }),
        ]
        .spacing(3.0)
        .align(Align::Center)
        .padding(Inset::default().horizontal(12.0).top(height * UNDER_THE_FIGURE))
    })
}

/// What a cleared stage says over its facts.
fn headline(counts: &Counts, brought: Brought) -> Text {
    words::joins(counts.stage, brought.none_lost > 0 && !counts.helped)
}

/// What a cleared stage brought.
fn brings(brought: Brought) -> Vec<(Text, Element<AppCommand>)> {
    let more = |points: u32| value(t!("points-won", points = format::number(points)), 13.0);
    let mut rows = vec![(t!("accuracy", percent = brought.accuracy), more(brought.points))];
    if brought.none_lost > 0 {
        rows.push((t!("no-ship-lost"), more(brought.none_lost)));
    }
    rows
}

/// What covers the field: the pause, which a press beside it ends as its
/// prominent button does, the offer of help, or what came to its end.
fn over(window: &Zappers, played: &Played) -> Option<Cover<AppCommand>> {
    if let Status::Over(ending) = played.counts.status {
        let plate = ended(window, played, ending, window.book.get().recorded);
        return Some(cover(plate.max_width(PLATE)));
    }
    if window.hint == Hint::Help {
        return Some(cover(offer().max_width(PLATE)));
    }
    let paused = played.paused.then(|| paused(played));
    paused.map(|plate| cover(plate).on_press_outside(AppCommand::GoOn))
}

fn muted(words: Text) -> Element<AppCommand> {
    text(words).style(TextStyle::body().size(12.5)).color(Token::Muted).into_element()
}

fn paused(played: &Played) -> Plate<AppCommand> {
    let counts = &played.counts;
    let stage = words::stage_in(counts.stage, counts.round);
    plate(t!("paused"))
        .button(button(AppCommand::GoOn).prominent().id("onward"))
        .button(button(AppCommand::StartAgain))
        .button(button(AppCommand::ShowPreferences))
        .button(button(AppCommand::GoHome))
        .under(muted(t!("paused-at", stage = stage, points = counts.score)))
        .max_width(PAUSE)
}

/// The offer of help with playing, which is made once.
fn offer() -> Plate<AppCommand> {
    plate(t!("help-ask"))
        .description(t!("help-ask-detail"))
        .button(button(AppCommand::NoHelp))
        .button(button(AppCommand::ShowHelp).primary().id("onward"))
}

/// The plate of a game that is over.
fn ended(
    window: &Zappers,
    played: &Played,
    ending: Ending,
    recorded: Recorded,
) -> Plate<AppCommand> {
    let counts = &played.counts;
    let title = match (ending, counts.brought) {
        (Ending::Cleared, Some(brought)) => headline(counts, brought),
        _ if recorded.best => t!("best-game"),
        _ => t!("game-over"),
    };
    let choice = played.game.choice();
    let again = match window.again(choice) {
        Choice::Stages { from, .. } if from > 1 => Some(muted(t!("again-from", stage = from))),
        _ => None,
    };
    let helped = counts.helped.then(|| muted(t!("helped-about")));
    let rows = facts(results(played, recorded.before)).at_ends();
    let plate = plate(title)
        .content(col![helped, rows].spacing(13.0))
        .button(button(AppCommand::PlayAgain).prominent().id("onward"))
        .button(button(AppCommand::GoHome));
    match again {
        Some(again) => plate.under(again),
        None => plate,
    }
}

/// What a game brought, as rows of a label and its value.
fn results(played: &Played, before: u32) -> Vec<(Text, Element<AppCommand>)> {
    let counts = &played.counts;
    let mut rows = vec![(t!("score"), value(format::number(counts.score), 20.0))];
    if before > 0 {
        rows.push((t!("best-before"), value(format::number(before), 13.0)));
    }
    rows.push((t!("stage"), value(words::stage_short(counts.stage, counts.round), 13.0)));
    rows.extend(counts.brought.into_iter().flat_map(brings));
    rows.push((t!("time"), value(words::time(played.game.seen().played_ms), 13.0)));
    rows
}

fn value(words: Text, size: f32) -> Element<AppCommand> {
    let style = TextStyle::body().size(size).weight(Weight::Semibold);
    text(words).style(style.numerals(Numerals::Tabular)).into_element()
}

/// What the person is told once of the files, over the bottom of a page.
pub(super) fn told(notice: &Notice) -> Plate<AppCommand> {
    let (what, about) = match notice {
        Notice::Aside(aside) => {
            let [what, about] = words::aside(aside);
            (what, about)
        }
        Notice::NotKept(why) => (t!("not-kept"), t!("not-kept-about", why = why.reason())),
    };
    let good = button(AppCommand::Understood).content(text(t!("go-on-after"))).primary();
    plate(what).description(about).button(good)
}

/// The page while the game is in another window, and how to have it here.
pub(super) fn elsewhere(asked: bool) -> Element<AppCommand> {
    let plate = plate(t!("elsewhere"));
    let plate = if asked {
        plate.description(t!("elsewhere-asked")).button(progress::ring())
    } else {
        let bring = button(AppCommand::BringItHere).primary().id("onward");
        plate.description(t!("elsewhere-about")).button(bring)
    };
    scenes::sky(true)
        .describe(t!("elsewhere"))
        .width(Length::Fill)
        .height(Length::Fill)
        .overlay(plate, Anchor::Bottom)
}
