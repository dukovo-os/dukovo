// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What folds out under a job that is not over: its speed as a line over
//! time, the file it is at, how much is done, and the check of each copy.

use dukui::format;
use dukui::prelude::*;
use dukui::style::Token;
use file_work::ask::{Row, Saying};
use file_work::plan::Act;
use file_work::split;

use super::{Note, WorkCommand};

/// How wide the words beside the line want to be at the least, in points.
const LINES: f64 = 200.0;
/// How large the line over time is, in points.
const GRAPH: (f64, f64) = (300.0, 52.0);

/// The details of `row`.
pub(super) fn of(row: &Row, note: &Note) -> Element<WorkCommand> {
    // What is new each moment stands out from what says what it is.
    let named = |words| text(words).caption().filled_in(Token::Text).into_element();
    let mut lines: Vec<Element<WorkCommand>> = Vec::new();
    if let Some(speed) = note.pace.speed() {
        let speed = t!("atlas-work-a-second", size = format::file_size(speed));
        lines.push(named(t!("atlas-work-speed", speed = speed)));
    }
    if let Some(progress) = &row.progress {
        if let Some((_, name)) = progress.now.as_deref().and_then(split) {
            lines.push(named(t!("atlas-work-now", name = format::file_name(name).into_owned())));
        }
        let (done, of) = (progress.done, progress.of);
        let count = match progress.bytes_of {
            0 => t!("atlas-work-counts", done = done, of = of),
            all => t!(
                "atlas-work-counts-bytes",
                done = done,
                of = of,
                bytes = format::file_size(progress.bytes),
                all = format::file_size(all)
            ),
        };
        lines.push(text(count).caption().into_element());
    }
    let lines = lines.into_iter().enumerate().map(|(at, line)| line.key(at));
    let lines = col(lines).spacing(Space::Tight);
    let lines = col![lines, check(row)].spacing(Space::Label).min_width(LINES);
    let graph = (note.pace.speeds().len() > 0).then(|| graph(&note.pace));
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
fn graph(pace: &Pace) -> Element<WorkCommand> {
    let speeds: Vec<_> = pace.speeds().enumerate().collect();
    let area = area_mark(&speeds, |&(second, speed)| (second as f64, speed));
    let line = line_mark(&speeds, |&(second, speed)| (second as f64, speed));
    let drawn = chart![area.color(Token::Link), line.color(Token::Link)].compact();
    drawn
        .describe(t!("atlas-work-graph"))
        .into_element()
        .width(Length::Fixed(GRAPH.0))
        .height(Length::Fixed(GRAPH.1))
}
