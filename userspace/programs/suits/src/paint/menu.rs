// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu: five tiles for the games, the choices under them and the
//! buttons, as the approved mockup shows them.

use window_frame::canvas::all_round;
use window_frame::letters::Face;

use crate::layout::Frame;
use crate::look::Back;
use crate::play::{MenuRow, Play};
use crate::pyramid;
use crate::records::Choices;
use crate::session::Kind;
use crate::tripeaks;

use super::cards::Sprites;
use super::{Align, Scene, Style};

/// What each game's tile says of it.
fn blurb(kind: Kind) -> &'static str {
    match kind {
        Kind::Klondike => "Build down in alternating colors",
        Kind::Spider => "Make eight runs from king to ace",
        Kind::FreeCell => "Every card in sight; four cells",
        Kind::TriPeaks => "Play cards one rank up or down",
        Kind::Pyramid => "Pair cards that add up to 13",
    }
}

/// `words` cut into lines no wider than `room` pixels.
fn wrap(scene: &Scene<'_>, face: Face, room: i32, words: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in words.split_whitespace() {
        match lines.last_mut() {
            Some(line) if scene.letters.width(face, &format!("{line} {word}")) <= room => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

fn small_card(scene: &mut Scene<'_>, frame: &Frame, filled: bool) {
    let rect = scene.rect(frame);
    let look = scene.look;
    let radius = scene.px(2.0);
    let mut canvas = scene.canvas();
    if filled {
        canvas.round(rect, all_round(radius), |_| look.face);
        canvas.ring(rect, radius, 1, look.edge);
    } else {
        canvas.ring(rect, radius, 1, look.place);
    }
}

/// A picture of a game's table in `frame`, a few small cards.
fn icon(scene: &mut Scene<'_>, kind: Kind, frame: &Frame) {
    let (x, y) = (frame.x, frame.y);
    match kind {
        Kind::Klondike => {
            for column in 0..7 {
                for card in 0..=(column / 2).min(3) {
                    let at = Frame::new(
                        x + 3.0 + column as f32 * 16.0,
                        y + 6.0 + card as f32 * 5.0,
                        13.0,
                        18.0,
                    );
                    small_card(scene, &at, true);
                }
            }
        }
        Kind::Spider => {
            for column in 0..10 {
                for card in 0..=(column % 3) {
                    let at = Frame::new(
                        x + 2.0 + column as f32 * 11.0,
                        y + 6.0 + card as f32 * 5.0,
                        9.0,
                        13.0,
                    );
                    small_card(scene, &at, true);
                }
            }
        }
        Kind::FreeCell => {
            for slot in 0..8 {
                let at = Frame::new(x + 4.0 + slot as f32 * 14.0, y + 2.0, 11.0, 15.0);
                small_card(scene, &at, slot >= 4);
                for card in 0..=(slot % 3) {
                    let below = Frame::new(at.x, y + 22.0 + card as f32 * 5.0, 11.0, 15.0);
                    small_card(scene, &below, true);
                }
            }
        }
        Kind::TriPeaks => {
            // The 28 cards of the peaks, 9 wide by 13 tall with the rows
            // stepping down by half a card.
            for index in 0..tripeaks::PLACES {
                let (row, across) = tripeaks::spot(index);
                let at = Frame::new(x + 4.0 + across * 11.0, y + 3.0 + row as f32 * 7.0, 9.0, 13.0);
                small_card(scene, &at, true);
            }
        }
        Kind::Pyramid => {
            for index in 0..pyramid::PLACES {
                let (row, across) = pyramid::spot(index);
                let at =
                    Frame::new(x + 18.0 + across * 12.0, y + 1.0 + row as f32 * 5.0, 9.0, 13.0);
                small_card(scene, &at, true);
            }
        }
    }
}

fn tile(scene: &mut Scene<'_>, play: &Play, kind: Kind, frame: &Frame, focused: bool) {
    let look = scene.look;
    let choices = play.choices();
    let chosen = kind == choices.game;
    let rect = scene.rect(frame);
    let radius = scene.px(8.0);
    let high = look.scheme == crate::Scheme::HighContrast;
    {
        let mut canvas = scene.canvas();
        canvas.round(rect, all_round(radius), |_| look.pane);
        canvas.ring(rect, radius, 1, look.border);
        if chosen {
            canvas.ring(rect, radius, if high { 3 } else { 2 }, look.accent);
        }
    }
    if chosen && focused {
        let ring = scene.rect(&frame.grown(6.0));
        let outer = scene.px(12.0);
        scene.outline(ring, outer, 2.0, look.ring);
    }
    icon(scene, kind, &Frame::new(frame.x + (frame.w - 120.0) / 2.0, frame.y + 8.0, 120.0, 44.0));
    let (name, text, stats) = (scene.face(17.0, 600), scene.face(12.5, 400), scene.face(12.5, 400));
    scene.write_in(
        &Frame::new(frame.x, frame.y + 56.0, frame.w, 24.0),
        Align::Middle,
        name,
        kind.name(),
        look.text,
    );
    let room = scene.px(frame.w - 20.0);
    for (at, line) in wrap(scene, text, room, blurb(kind)).iter().take(3).enumerate() {
        let lines =
            Frame::new(frame.x + 10.0, frame.y + 82.0 + at as f32 * 15.0, frame.w - 20.0, 15.0);
        scene.write_in(&lines, Align::Middle, text, line, look.muted);
    }
    let other = Choices { game: kind, ..*choices };
    let stat = play.records().stat(&other.stat_key());
    let words = format!("Won {} of {} \u{b7} streak {}", stat.won, stat.played, stat.streak);
    scene.write_in(
        &Frame::new(frame.x, frame.bottom() - 22.0, frame.w, 18.0),
        Align::Middle,
        stats,
        &words,
        look.muted,
    );
}

/// Draws the menu.
pub fn draw(scene: &mut Scene<'_>, sprites: &mut Sprites, play: &Play) {
    let look = scene.look;
    let plan = play.menu_plan();
    let rows = play.rows();
    let choices = *play.choices();
    let focus = play.focus();
    let title = scene.face(32.0, 600);
    scene.write_in(&plan.title, Align::Middle, title, "Suit Yourself", look.text);
    for (kind, frame) in Kind::ALL.iter().zip(&plan.tiles) {
        tile(scene, play, *kind, frame, rows.get(focus) == Some(&MenuRow::Games));
    }
    let panel = scene.rect(&plan.panel);
    let radius = scene.px(6.0);
    {
        let mut canvas = scene.canvas();
        canvas.round(panel, all_round(radius), |_| look.pane);
        canvas.ring(panel, radius, 1, look.border);
    }
    let label = scene.face(13.5, 400);
    let default_button =
        if rows.contains(&MenuRow::Resume) { MenuRow::Resume } else { MenuRow::NewDeal };
    for (at, (row, (name, frames))) in rows.iter().zip(&plan.rows).enumerate() {
        if *row == MenuRow::Games {
            continue;
        }
        let mut around = *name;
        if row.is_button() {
            let style = if *row == default_button { Style::Primary } else { Style::Plain };
            scene.button(&frames[0], row.label(), style, true);
            around = frames[0];
        } else {
            scene.write_in(name, Align::Right, label, row.label(), look.muted);
            let chips = row.chips(&choices);
            let chosen = row.selected(&choices);
            for (index, (frame, words)) in frames.iter().zip(&chips).enumerate() {
                let style = if index == chosen && !(*row == MenuRow::Deal && index > 1) {
                    Style::Chosen
                } else {
                    Style::Plain
                };
                scene.button(frame, words, style, true);
                if *row == MenuRow::Back {
                    let back = Back::ALL[index];
                    let side = scene.px(11.0);
                    let swatch = sprites.swatch(back, side);
                    let (x, y) =
                        (scene.px(frame.x + 8.0), scene.px(frame.y + frame.h / 2.0) - swatch.h / 2);
                    scene.blit(swatch, x, y);
                }
                around = around.union(frame);
            }
        }
        if at == focus {
            let ring = scene.rect(&around.grown(3.0));
            let outer = scene.px(7.0);
            scene.outline(ring, outer, 2.0, look.ring);
        }
    }
    let help = scene.face(12.5, 400);
    scene.write_in(
        &plan.help,
        Align::Middle,
        help,
        "Arrows choose \u{b7} Enter plays \u{b7} F11 fills the screen",
        look.muted,
    );
}
