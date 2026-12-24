// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The band over a folder that shows as it was: which moment that is, what
//! can be done there, the way back to now, and the line of all moments.

use dukui::prelude::*;
use dukui::style::Token;
use dukui::{TextStyle, Weight};
use file_kit::earlier::{Was, months};
use file_kit::places::Where;

use crate::commands::{AtlasCommand, Said};
use crate::look::{Face, Ground, Inset, Stop, Stops, ground, press, stops, toned};
use crate::pane::Pane;
use crate::window::Atlas;

/// The band over the folder of `pane`, which shows as it `was`.
pub fn band(atlas: &Atlas, pane: &Pane, was: &Was) -> Element<AtlasCommand> {
    let when = t!("atlas-earlier-when", when = was.words(atlas.now));
    let said = wrap![
        toned(when, TextStyle::body().weight(Weight::Semibold), Token::Text),
        toned(t!("atlas-earlier-may"), TextStyle::body(), Token::Muted),
        toned(t!("atlas-earlier-may-not"), TextStyle::body(), Token::Muted),
    ]
    .spacing(Space::Tight)
    .line_spacing(0.0)
    .width(Length::Fill);
    let words = t!("atlas-earlier-back");
    let back = press(Face::Step, words.clone(), to_now(pane, was)).holds(text(words).link());
    let content =
        col![row![said, back].spacing(Space::Related).align(Align::Start), line(atlas, pane, was)]
            .spacing(Space::Related);
    ground(Ground::Past, Inset { top: 9.0, end: 14.0, bottom: 9.0, start: 14.0 }.around(content))
}

/// What goes to the folder as it is.
fn to_now(pane: &Pane, was: &Was) -> AtlasCommand {
    AtlasCommand::Pane(pane.id(), Said::Go(Where::Folder(was.now())))
}

/// The line with a dot for each moment of the folder, and now at its end.
/// Until the moments are read it has the one that shows.
fn line(atlas: &Atlas, pane: &Pane, was: &Was) -> Element<AtlasCommand> {
    let known = pane.moments().map(|moments| &moments.rows[..]).filter(|rows| !rows.is_empty());
    let rows = known.unwrap_or(std::slice::from_ref(was));
    let id = pane.id();
    let mut all: Vec<_> = rows
        .iter()
        .rev()
        .map(|row| Stop {
            name: row.words(atlas.now),
            command: AtlasCommand::Pane(id, Said::TurnTime(row.clone())),
            below: None,
        })
        .collect();
    for (at, month) in months(rows, atlas.now.date()) {
        if let Some(stop) = all.get_mut(at) {
            stop.below = Some(month);
        }
    }
    // One that was cleared away since stands where it was: before the first
    // that is later.
    let at = rows.iter().rev().position(|row| row.at() >= was.at()).unwrap_or(all.len() - 1);
    let now = t!("atlas-earlier-now");
    all.push(Stop { name: now.clone(), command: to_now(pane, was), below: Some(now) });
    stops(Stops { name: t!("atlas-earlier-moments"), all, at })
}
