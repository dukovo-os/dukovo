// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands beside the field: the stage with its figure at the start, the
//! Zap and the powers at the end. Where there is no room beside it, the
//! stage and the Zap are on the strip and the powers over the field's top.

use dukui::layout::{Circle, Point, Rect, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::Gradient;
use dukui::{BRAND_FAMILY, CanvasCx, Weight};

use super::window::{AppCommand, Played};
use super::{scenes, words};
use crate::draw::{PALETTE, capsule_picture};
use crate::preferences::{Action, Preferences};
use crate::rules::{HEIGHT, Power, STEPS, WIDTH};
use crate::world::{Counts, Runs};

/// The widest a side is, and its distance from the window's edge and the
/// field's.
const WIDE: f64 = 142.0;
const AROUND: f64 = 16.0;
const TOP: f64 = 18.0;
/// The least width at which a side can be read.
const LEAST: f64 = 104.0;
/// How high the figure is, and the Zap's meter.
const FIGURE: f64 = 104.0;
const METER: f64 = 9.0;
/// How high the bar of a power is.
const BAR: f64 = 8.0;

/// The sides of a field that has room for them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sides {
    width: f64,
}

impl Sides {
    /// Those of a field in this room, if there is some beside it.
    pub(super) fn in_room(width: f64, height: f64) -> Option<Sides> {
        let shape = f64::from(WIDTH) / f64::from(HEIGHT);
        let field = (height * shape).clamp(0.0, width);
        let own = (width - field) / 2.0 - 2.0 * AROUND;
        // Large words need more room.
        let least = LEAST * system::accessibility().text_size().max(1.0);
        (own >= least).then_some(Sides { width: own.min(WIDE.max(least)) })
    }
}

/// The key that sends the Zap, as the keyboard has it printed.
pub(super) fn zap_key(preferences: &Preferences) -> Option<Text> {
    preferences.keys.places(Action::Zap).into_iter().flatten().next().map(KeyCode::label)
}

fn heading(words: Text) -> Element<AppCommand> {
    let style = TextStyle::body().font(BRAND_FAMILY).size(13.0).weight(Weight::Semibold);
    text(words).style(style).into_element()
}

fn small() -> TextStyle {
    TextStyle::body().size(12.5)
}

fn side(content: Element<AppCommand>, sides: Sides) -> Element<AppCommand> {
    content
        .width(Length::Fixed(sides.width + 2.0 * AROUND))
        .padding(Inset::vertical(TOP).horizontal(AROUND))
}

/// The stage and its figure, whose stars light up.
pub(super) fn start(played: &Played, sides: Sides) -> Element<AppCommand> {
    let counts = &played.counts;
    let number = if counts.round > 1 {
        t!("stage-number-round", round = counts.round, number = counts.stage)
    } else {
        t!("stage-number", number = counts.stage)
    };
    let lit = counts.lit.iter().filter(|lit| **lit).count();
    let about = match words::boss_of(counts.stage) {
        Some(boss) => words::boss_about(boss),
        None => t!("stars-lit", lit = lit, of = counts.lit.len()),
    };
    let helped = counts.helped.then(|| {
        text(t!("with-help")).style(small()).color(Token::Highlight).tooltip(t!("helped-about"))
    });
    side(
        col![
            heading(number),
            text(Text::data(counts.name)).style(small()),
            scenes::figure(counts.stage, &counts.lit)
                .height(Length::Fixed(FIGURE * sides.width / WIDE))
                .padding(Inset::vertical(6.0).horizontal(8.0)),
            text(about).style(small()),
            helped,
        ]
        .spacing(2.0),
        sides,
    )
}

/// The Zap and the powers the ship has.
pub(super) fn end(counts: &Counts, sides: Sides, key: Option<Text>) -> Element<AppCommand> {
    let ready = counts.zap >= counts.zap_full;
    let state = match key {
        _ if !ready => t!("zap-fills"),
        Some(key) => t!("zap-ready-key", key = key),
        None => t!("zap-ready"),
    };
    let powers: Vec<Element<AppCommand>> = powers(counts, sides.width - 44.0).collect();
    let with_you = (!powers.is_empty()).then(|| {
        col![heading(t!("with-you")), col(powers).spacing(9.0)]
            .spacing(8.0)
            .padding(Inset::default().top(14.0))
    });
    side(
        col![
            heading(t!("zap")),
            zap_meter(counts).height(Length::Fixed(METER)),
            text(state).style(small()),
            with_you,
        ]
        .spacing(5.0),
        sides,
    )
}

/// The Zap's meter: blue as it fills and pale at its end.
pub(super) fn zap_meter(counts: &Counts) -> Element<AppCommand> {
    let (zap, full) = (counts.zap, counts.zap_full.max(1));
    let part = f64::from(zap) / f64::from(full);
    let percent = u32::from(zap) * 100 / u32::from(full);
    canvas(move |painter, cx: &CanvasCx<'_, '_>| draw_meter(painter, cx, part))
        .redraw_when(&(zap, full))
        .describe(t!("zap-filled", percent = percent))
        .into_element()
}

fn draw_meter(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, part: f64) {
    let size = cx.size();
    let bar = |width: f64, inset: f64| {
        let place = Rect::new(
            Point::new(inset, inset),
            Size::new((width - 2.0 * inset).max(0.0), size.height - 2.0 * inset),
        );
        RoundedRect::new(place, (size.height - 2.0 * inset) / 2.0)
    };
    let (line, ground) = (cx.color(Token::Text), cx.color(Token::Sunken));
    painter.fill(&bar(size.width, 0.0), line.with_alpha(0.4));
    painter.fill(&bar(size.width, 1.0), ground);
    if part > 0.0 {
        let full = bar((size.width * part).max(size.height), 1.0);
        let [from, to] =
            if cx.high_contrast() { [line; 2] } else { [PALETTE.ship.light, PALETTE.ship.zap[1]] };
        let ends = (Point::new(0.0, 0.0), Point::new(size.width, 0.0));
        painter.fill(&full, Gradient::linear(ends.0, ends.1, [(0.0, from), (1.0, to)]));
    }
}

/// The powers the ship has, each with its sign and its bar in the sign's
/// color, which runs out by itself.
fn powers(counts: &Counts, wide: f64) -> impl Iterator<Item = Element<AppCommand>> {
    let goes = counts.goes;
    let timed = counts.powers.iter().map(move |own| {
        let Runs { power, left, of, again, .. } = *own;
        let whole = f64::from(of.max(1));
        let time = Duration::from_secs_f64(f64::from(left) / f64::from(STEPS));
        let bar = meter(f64::from(left) / whole, 0.0..=1.0)
            .fill_color(PALETTE.powers.of(power))
            .runs_out(time)
            .held(!goes)
            .height(Length::Fixed(BAR))
            .key((power as u8, again));
        (power, bar)
    });
    let shield = counts.shield.then(|| {
        let whole = meter(1.0, 0.0..=1.0).fill_color(PALETTE.powers.of(Power::Shield));
        (Power::Shield, whole.height(Length::Fixed(BAR)))
    });
    timed.chain(shield).map(move |(power, bar)| {
        row![
            sign(power),
            bar.accessible_name(words::power(power)).width(Length::Fixed(wide.max(20.0))),
        ]
        .spacing(8.0)
        .align(Align::Center)
        .key(power as u8)
    })
}

/// The capsule of a power as a small picture.
fn sign(power: Power) -> Element<AppCommand> {
    let draw = move |painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        let size = cx.size();
        let middle = Point::new(size.width / 2.0, size.height / 2.0);
        if cx.high_contrast() {
            painter.fill(&Circle::new(middle, size.height / 2.0), cx.color(Token::Background));
        }
        capsule_picture(painter, &PALETTE, power, middle, 0.8);
    };
    canvas(draw)
        .redraw_when(&(power as u8))
        .describe(words::power(power))
        .width(Length::Fixed(33.0))
        .height(Length::Fixed(20.0))
}

/// The Zap's meter and the powers over the top of a field that has no room
/// beside it.
pub(super) fn folded(counts: &Counts) -> Element<AppCommand> {
    let zap = row![
        text(t!("zap")).style(small().weight(Weight::Semibold)),
        zap_meter(counts).width(Length::Fixed(56.0)).height(Length::Fixed(METER)),
    ];
    let zap = zap.spacing(7.0).align(Align::Center).key("zap");
    wrap(std::iter::once(zap).chain(powers(counts, 40.0)))
        .spacing(14.0)
        .line_spacing(6.0)
        .align(Align::Center)
        .padding(8.0)
}
