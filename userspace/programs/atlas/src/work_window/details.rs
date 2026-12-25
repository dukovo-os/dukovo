// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What folds out under a job that is not over: its speed as a line over
//! time, the file it is at, how much is done, and the check of each copy.

use dukui::layout::Path;
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Token;
use file_kit::names;
use file_work::ask::{Row, Saying};
use file_work::plan::Act;
use file_work::split;

use super::speed::Speed;
use super::{Note, WorkCommand};
use crate::common::Common;

/// How wide the words beside the line want to be at the least, in points.
const LINES: f64 = 200.0;
/// How large the line over time is, in points.
const GRAPH: (f64, f64) = (300.0, 52.0);

/// The details of `row`.
pub(super) fn of(row: &Row, note: &Note, common: &Common) -> Element<WorkCommand> {
    let units = common.units();
    // What is new each moment stands out from what says what it is.
    let named = |words| text(words).caption().filled_in(Token::Text).into_element();
    let mut lines: Vec<Element<WorkCommand>> = Vec::new();
    if let Some(speed) = note.speed.now() {
        let speed = t!("atlas-work-a-second", size = names::size(speed, units));
        lines.push(named(t!("atlas-work-speed", speed = speed)));
    }
    if let Some(progress) = &row.progress {
        if let Some((_, name)) = progress.now.as_deref().and_then(split) {
            lines.push(named(t!("atlas-work-now", name = names::shown(name).into_owned())));
        }
        let (done, of) = (progress.done, progress.of);
        let count = match progress.bytes_of {
            0 => t!("atlas-work-counts", done = done, of = of),
            all => t!(
                "atlas-work-counts-bytes",
                done = done,
                of = of,
                bytes = names::size(progress.bytes, units),
                all = names::size(all, units)
            ),
        };
        lines.push(text(count).caption().into_element());
    }
    let lines = lines.into_iter().enumerate().map(|(at, line)| line.key(at));
    let lines = col(lines).spacing(Space::Tight);
    let lines = col![lines, check(row)].spacing(Space::Label).min_width(LINES);
    let graph = (!note.speed.shares().is_empty()).then(|| graph(&note.speed));
    wrap![graph, lines].spacing(14.0).into_element()
}

/// The box that has each further copy read back, for work that copies.
fn check(row: &Row) -> Option<Element<WorkCommand>> {
    let copies = matches!(row.doing.act, Act::Copy | Act::Move) && !row.back;
    let job = row.doing.id;
    copies.then(|| {
        let make =
            move |checked| WorkCommand::Say(job, Saying::Check(checked), t!("atlas-work-check"));
        toggle(row.check, make).into_element()
    })
}

/// The speed over time, the newest at the end.
fn graph(speed: &Speed) -> Element<WorkCommand> {
    let shares = speed.shares();
    let drawn = canvas::<WorkCommand>(move |painter, cx| {
        let size = cx.size();
        let ground = Rect::new(Point::new(0.0, 0.0), size);
        painter.fill(&ground, cx.color(Token::Sunken));
        painter.stroke(&ground.inset(0.5), cx.color(Token::Border), &StrokeStyle::new(1.0));
        let step = (size.width - 2.0) / (shares.len().max(2) - 1) as f64;
        let at = |index: usize, share: f64| {
            let x = 1.0 + step * index as f64;
            Point::new(x, size.height - 1.0 - share * (size.height - 8.0))
        };
        let mut line = Path::new();
        let mut area = Path::new();
        area.move_to(Point::new(1.0, size.height - 1.0));
        for (index, &share) in shares.iter().enumerate() {
            let point = at(index, share);
            if index == 0 {
                line.move_to(point);
            } else {
                line.line_to(point);
            }
            area.line_to(point);
        }
        area.line_to(Point::new(at(shares.len() - 1, 0.0).x, size.height - 1.0));
        painter.fill(&area, cx.color(Token::Link).with_alpha(0.28));
        painter.stroke(&line, cx.color(Token::Link), &StrokeStyle::new(1.5));
    });
    drawn
        .describe(t!("atlas-work-graph"))
        .into_element()
        .width(Length::Fixed(GRAPH.0))
        .height(Length::Fixed(GRAPH.1))
}
