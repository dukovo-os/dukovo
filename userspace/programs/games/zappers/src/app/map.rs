// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way through the sky on the home page: the twenty figures, each at its
//! place along a line, joined up once its stage is cleared.
//!
//! It is one canvas, with a node for each figure by which a screen reader
//! finds it. Left and Right walk along the way, Home and End go to its ends,
//! and a press chooses a figure, twice to play it.

use dukui::access::{Action, Role, State};
use dukui::layout::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::menu;
use dukui::prelude::*;
use dukui::render::{Cap, Painter, Shadow, StrokeStyle, Transform};
use dukui::style::Color;
use dukui::widget::{KeyEvent, PointerButton, PointerEvent, PointerPhase};
use dukui::{CanvasCx, CanvasNode, double_tap_at};

use super::window::{AppCommand, Zappers};
use super::{home, scenes, words};
use crate::draw::{Drawn, Look, PALETTE, boss_picture, figure_places, paint_figure};
use crate::kept::Results;
use crate::rules::Boss;
use crate::stages;

/// The middle of each figure along the way on a map of the size it is drawn
/// for.
const PLACES: [(f64, f64); 20] = [
    (64.0, 335.0),
    (142.0, 282.0),
    (220.0, 325.0),
    (286.0, 261.0),
    (364.0, 223.0),
    (444.0, 273.0),
    (522.0, 320.0),
    (590.0, 256.0),
    (544.0, 193.0),
    (462.0, 144.0),
    (352.0, 108.0),
    (286.0, 141.0),
    (200.0, 184.0),
    (122.0, 144.0),
    (84.0, 81.0),
    (174.0, 60.0),
    (270.0, 50.0),
    (394.0, 34.0),
    (494.0, 51.0),
    (596.0, 93.0),
];
pub(super) const DRAWN: Size = Size { width: 640.0, height: 388.0 };
/// The room of a figure, and of its name under it.
const FIGURE: f64 = 60.0;
const LABEL: f64 = 11.0;
/// The smallest map on which the figures have names beside their numbers.
const NAMED: f64 = 0.8;

/// A map that is drawn as large as `unit` says of the picture's own size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lay {
    unit: f64,
}

impl Lay {
    fn middle(self, stage: u8) -> Point {
        let (x, y) = PLACES[usize::from(stage.clamp(1, stages::COUNT)) - 1];
        Point::new(x * self.unit, y * self.unit)
    }

    /// The room of a figure, which never gets too small to press.
    fn figure(self) -> f64 {
        (FIGURE * self.unit).max(30.0)
    }

    /// The stage whose figure is under `point`.
    fn at(self, point: Point) -> Option<u8> {
        let reach = self.figure() / 2.0 + 4.0;
        (1..=stages::COUNT).find(|&stage| {
            let by = point - self.middle(stage);
            by.x.hypot(by.y) <= reach
        })
    }
}

/// What the map shows, and so when it is drawn again.
#[derive(Clone, Debug, PartialEq)]
struct Shows {
    lay: Lay,
    results: Results,
    /// The stage the ring is round.
    ring: u8,
    is_chosen: bool,
    names: Vec<String>,
}

/// The map in `room`, with its keys and its pointer.
pub(super) fn map(window: &Zappers, room: Size) -> Element<AppCommand> {
    let unit = (room.width / DRAWN.width).min(room.height / DRAWN.height).clamp(0.4, 2.2);
    let lay = Lay { unit };
    let book = window.book.get();
    let under_way = book.under_way().map(|game| game.seen().stage);
    let current = home::current(&book.results, under_way);
    let ring = window.chosen.unwrap_or(current);
    let reached = book.results.reached;
    let shows = Shows {
        lay,
        results: book.results.clone(),
        ring,
        is_chosen: window.chosen.is_some(),
        names: (1..=stages::COUNT).map(|stage| label(stage, reached, unit)).collect(),
    };
    let key = shows.clone();
    let under = move |at: Point| lay.at(at).filter(|stage| *stage <= reached);
    let pressed = move |event: PointerEvent| {
        let is_primary = event.button().is_none_or(|button| button == PointerButton::Primary);
        let presses = event.phase() == PointerPhase::Down && is_primary;
        presses.then(|| under(event.position())).flatten().map(AppCommand::Choose)
    };
    let twice = move |at: Point| match under(at) {
        Some(stage) => AppCommand::PlayStage(stage),
        // Beside the figures the last press chose nothing.
        None => AppCommand::Choose(ring),
    };
    canvas(move |painter, cx| draw(painter, cx, &shows))
        .redraw_when(&key)
        .accessible(nodes(&book.results, lay, ring))
        .on_pointer(pressed)
        .on_key(typed)
        .on_gesture(double_tap_at(twice))
        .focusable()
        .own_focus_ring()
        .context_menu(move |_: &Zappers, press: Option<Point>| {
            figure_menu(press.and_then(under).unwrap_or(ring))
        })
        .accessible_name(t!("sky"))
        .width(Length::Fixed(DRAWN.width * unit))
        .height(Length::Fixed(DRAWN.height * unit))
        .id("sky")
}

/// What stands under a figure: its number, and its name once it was reached.
fn label(stage: u8, reached: u8, unit: f64) -> String {
    let name = words::name(stage);
    words::said(&if stage <= reached && unit >= NAMED {
        t!("figure-label", number = stage, name = name)
    } else {
        format::number(stage)
    })
}

/// What a key does on the map.
fn typed(event: KeyEvent) -> Option<AppCommand> {
    let modifiers = event.modifiers();
    if modifiers.alt || modifiers.logo || modifiers.control {
        return None;
    }
    let by = match event.code() {
        KeyCode::ArrowLeft => -1,
        KeyCode::ArrowRight => 1,
        KeyCode::Home => -100,
        KeyCode::End => 100,
        _ => return None,
    };
    Some(AppCommand::Walk { by })
}

/// A node for each figure, in the order of the way.
fn nodes(results: &Results, lay: Lay, ring: u8) -> Vec<CanvasNode<AppCommand>> {
    let node = |stage: u8| {
        let wide = lay.figure();
        let corner = lay.middle(stage) + Vector::new(-wide / 2.0, -wide / 2.0);
        let state = words::figure_about(stage, results);
        let node = CanvasNode::new(Rect::new(corner, Size::new(wide, wide)), Role::ListItem)
            .key(stage)
            .name(t!("figure-said", stage = words::stage(stage), state = state))
            .states((stage == ring).then_some(State::Focused));
        if stage > results.reached {
            return node;
        }
        node.actions([(Action::Default, AppCommand::PlayStage(stage))])
    };
    (1..=stages::COUNT).map(node).collect()
}

fn draw(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, shows: &Shows) {
    let look = scenes::look(cx);
    let Shows { lay, results, .. } = shows;
    way(painter, cx, *lay, results.reached, look);
    for stage in 1..=stages::COUNT {
        let middle = lay.middle(stage);
        if stage == shows.ring {
            let color = cx.color(Token::Highlight);
            let circle = Circle::new(middle, lay.figure() / 2.0 + 3.0);
            painter.fill(&circle, color.with_alpha(if shows.is_chosen { 0.22 } else { 0.12 }));
            painter.stroke(&circle, color, &StrokeStyle::new(2.5));
        }
        figure(painter, cx, shows, stage, look);
        let is_reached = stage <= results.reached;
        let color = match look {
            _ if is_reached => cx.color(Token::Text),
            Look::Night => PALETTE.stars.figure.with_alpha(0.78),
            Look::Contrast(_) => cx.color(Token::Muted),
        };
        let style = TextStyle::body().size((LABEL * lay.unit.clamp(1.0, 1.4)) as f32);
        let words = cx.layout_text(&shows.names[usize::from(stage) - 1], &style, None);
        let under = lay.figure() / 2.0 + if stage == shows.ring { 5.0 } else { 1.0 };
        let at = middle + Vector::new(-words.width() / 2.0, under);
        let beyond = PALETTE.stars.beyond;
        if look == Look::Night && is_reached && lay.unit >= NAMED {
            // A shade behind the words, for the brighter parts of the sky.
            let shade = beyond.with_alpha(0.55);
            cx.draw_text(painter, &words, at + Vector::new(0.0, 1.0), shade);
        } else if look == Look::Night {
            // A number alone, small or of a figure to come, needs more of a
            // shade where a star shines behind it.
            let ground = Rect::new(at, Size::new(words.width(), words.height())).outset(2.0);
            let shade = Shadow::new(Vector::default(), 8.0, beyond.with_alpha(0.9));
            painter.shadow(&RoundedRect::new(ground, words.height() / 2.0), &shade);
        }
        cx.draw_text(painter, &words, at, color);
    }
}

/// The line from figure to figure: gone as far as was reached, and dashes
/// beyond.
fn way(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, lay: Lay, reached: u8, look: Look) {
    let (gone, ahead): (Color, Color) = match look {
        Look::Night => (PALETTE.stars.gold.with_alpha(0.65), PALETTE.stars.figure.with_alpha(0.3)),
        Look::Contrast(colors) => (colors.ink, cx.color(Token::Muted)),
    };
    for stage in 1..stages::COUNT {
        let (from, to) = (lay.middle(stage), lay.middle(stage + 1));
        let (along, room) = (to - from, lay.figure() * 0.38);
        let length = along.x.hypot(along.y).max(1.0);
        if length <= 2.0 * room {
            continue;
        }
        // It stops short of the figures, so that it is none of their lines.
        let part = along * (room / length);
        let mut path = Path::new();
        path.move_to(from + part);
        path.line_to(to - part);
        let style = StrokeStyle::new(1.8).cap(Cap::Round);
        if stage < reached {
            painter.stroke(&path, gone, &style);
        } else {
            painter.stroke(&path, ahead, &style.dashes(&[3.0, 6.0]));
        }
    }
}

fn figure(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, shows: &Shows, stage: u8, look: Look) {
    let (lay, results) = (shows.lay, &shows.results);
    let (middle, wide) = (lay.middle(stage), lay.figure());
    let own = results.figure(stage);
    let Ok(drawn) = stages::stage(stage) else { return };
    if let (Some(boss), Some(_), Look::Night) = (drawn.boss, own, look) {
        let unit = wide / 2.0 / reach(boss);
        let to = Transform::scale(unit).then(&Transform::translate(middle - Point::default()));
        painter.transform(to, |painter| boss_picture(painter, &PALETTE, boss));
        return;
    }
    let room = wide * 0.66;
    let corner = middle + Vector::new(-room / 2.0, -room / 2.0);
    let places: Vec<Point> = figure_places(drawn, Size::new(room, room))
        .into_iter()
        .map(|place| corner + (place - Point::default()))
        .collect();
    let gold = own.is_some_and(|figure| figure.gold);
    let color = match look {
        Look::Night if gold => PALETTE.stars.gold,
        Look::Night => PALETTE.stars.figure,
        Look::Contrast(_) if gold => cx.color(Token::Accent),
        Look::Contrast(colors) => colors.ink,
    };
    let (strength, line) = match own {
        Some(_) => (0.95, 1.0),
        None if stage <= results.reached => (0.95, 0.35),
        None => (0.34, 0.6),
    };
    let glows = look == Look::Night;
    let how = Drawn { color, strength, size: 0.62 * lay.unit.clamp(0.7, 1.6), glows, line };
    paint_figure(painter, &places, &drawn.lines, how, |_| true);
}

/// How far the small picture of a boss reaches from its middle.
fn reach(boss: Boss) -> f64 {
    match boss {
        Boss::Lantern => 108.0,
        Boss::Loom => 100.0,
        Boss::Orrery => 98.0,
        Boss::Zenith => 145.0,
    }
}

/// The menu of a stage's figure.
fn figure_menu(stage: u8) -> Menu<AppCommand> {
    menu![
        words::stage(stage),
        menu::item(AppCommand::PlayStage(stage)),
        menu::separator(),
        menu::item(AppCommand::ShowStatistics),
        menu::item(AppCommand::HowToPlay),
        menu::item(Standard::Preferences),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_figure_has_room_of_its_own_and_is_found_under_a_press() {
        for unit in [0.45, 1.0, 1.6] {
            let lay = Lay { unit };
            for stage in 1..=stages::COUNT {
                assert_eq!(lay.at(lay.middle(stage)), Some(stage), "stage {stage} at {unit}");
                let middle = lay.middle(stage);
                let (wide, high) = (DRAWN.width * unit, DRAWN.height * unit);
                assert!((0.0..=wide).contains(&middle.x) && (0.0..=high).contains(&middle.y));
            }
        }
    }
}
