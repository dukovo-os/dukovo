// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands over a board or beside it: the pause, the reason for a loss,
//! what a win brought, the line of a board that waits, and what is said of
//! the files. Each plate has one prominent button at most, which Enter
//! presses too.

use dukui::Plate;
use dukui::prelude::*;

use super::book::Notice;
use super::play::Played;
use super::window::{AppCommand, Mosaic};
use super::{scenes, words};
use crate::kept::Recorded;
use crate::rules::Status;
use crate::say::{self, Told};

/// How wide the plates are: that of a pause, of a loss and of a win.
const PAUSE: f64 = 330.0;
const REASON: f64 = 330.0;
const WON: f64 = 640.0;

/// The plate over a covered board. The button that goes on is in the strip,
/// and a press beside the plate is one on it.
pub(super) fn paused() -> Element<AppCommand> {
    let plate = plate(t!("paused")).description(t!("paused-about")).max_width(PAUSE);
    let cover = cover(plate).on_press_outside(AppCommand::GoOn);
    cover.hiding(scenes::covered()).into_element()
}

/// The plate that tells why a board was lost.
pub(super) fn reason(told: &Told) -> Plate<AppCommand> {
    let plate = plate(told.title.clone())
        .description(told.about.clone())
        .button(button(AppCommand::NewGame(None)).prominent().id("onward"))
        .button(button(AppCommand::GoOnAnyway))
        .under(text(t!("go-on-about")).style(TextStyle::body().size(12.5)).color(Token::Muted))
        .max_width(REASON)
        .large();
    if told.steps.is_empty() {
        return plate;
    }
    let steps = told.steps.iter().enumerate().map(|(at, step)| {
        row![
            text(t!("step-number", number = at + 1)).width(Length::Fixed(16.0)),
            text(step.clone()).width(Length::Fill),
        ]
        .spacing(4.0)
        .align(Align::Baseline)
        .read_as_one()
        .key(at)
    });
    plate.content(col(steps).spacing(6.0))
}

/// The plate of a loss that is still being looked into.
pub(super) fn looking() -> Plate<AppCommand> {
    let plate = plate(t!("lost")).description(t!("looking"));
    plate.button(progress::ring()).max_width(REASON).large()
}

/// The plate under a picture that is won.
pub(super) fn won(window: &Mosaic, played: &Played) -> Plate<AppCommand> {
    let recorded = window.book.get().recorded;
    let seen = &played.seen;
    let title = if seen.gives_picture() {
        t!("picture-yours", picture = seen.picture + 1)
    } else {
        say::picture_name(seen.picture)
    };
    let needed = seen.needed.unwrap_or(seen.presses);
    let (time, presses) = (won_time(played, recorded), seen.presses);
    let line = if presses > needed {
        t!("won-line", time = time, presses = presses, needed = needed)
    } else {
        t!("won-line-least", time = time, presses = presses, needed = needed)
    };
    plate(title)
        .description(line)
        .button(button(AppCommand::NewGame(None)).prominent().id("onward"))
        .button(button(AppCommand::GoHome))
        .max_width(WON)
        .large()
}

/// The time of a win, and what is to say of it.
fn won_time(played: &Played, recorded: Recorded) -> Text {
    let seen = &played.seen;
    let time = words::time(seen.played_ms);
    if seen.helped {
        return t!("time-with-help", time = time);
    }
    if seen.went_on {
        return t!("time-after-loss", time = time);
    }
    if seen.again {
        return t!("time-again", time = time);
    }
    match (recorded.best, recorded.before) {
        (true, Some(before)) => {
            // As the two times read, which show whole seconds.
            let by = (u64::from(before) / 1000).saturating_sub(seen.played_ms / 1000);
            t!("time-best-by", time = time, seconds = by)
        }
        (true, None) => t!("time-first", time = time),
        (false, _) => time,
    }
}

/// What a board that waits for its first press says at its bottom.
pub(super) fn hint(window: &Mosaic, played: &Played) -> Option<Plate<AppCommand>> {
    if let Some(notice) = window.book.get().notice() {
        return Some(told(notice));
    }
    if window.laying().is_some_and(|laying| laying.is_slow) {
        return Some(plate(t!("laying")).button(progress::ring()));
    }
    let waits = played.game.status() == Status::Waiting && window.laying().is_none();
    (waits && window.is_first).then(|| {
        let how = button(AppCommand::HowToPlay);
        plate(t!("to-start")).description(t!("first-start")).button(how)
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

/// The page while the games are in another window, and how to have them
/// here.
pub(super) fn elsewhere(asked: bool) -> Element<AppCommand> {
    let plate = plate(t!("elsewhere"));
    let plate = if asked {
        plate.description(t!("elsewhere-asked")).button(progress::ring())
    } else {
        let bring = button(AppCommand::BringItHere).primary().id("onward");
        plate.description(t!("elsewhere-about")).button(bring)
    };
    scenes::covered().width(Length::Fill).height(Length::Fill).overlay(plate, Anchor::Bottom)
}
