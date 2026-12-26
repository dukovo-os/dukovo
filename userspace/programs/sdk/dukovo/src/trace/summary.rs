// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo trace --summary`: the ten costliest calls and every late frame.

use serde_json::{Value, json};
use trace_model::{Frame, Lost, Place, Thing, Trace};

use super::words::{advice, count, name, number, text, time};
use crate::say::{Say, Tone, size_in_words};

/// How many calls are listed.
const COSTLIEST: usize = 10;

/// What is said of a trace with nothing in it.
pub const NOTHING: &str = "Nothing was traced: the app ended before its window";

/// Says what `trace` comes to.
pub fn say(say: Say, trace: &Trace) {
    say.object(&object(trace));
    lines(say, trace).iter().for_each(|line| say.lines(line));
}

fn from(place: Option<Place<'_>>) -> Option<String> {
    place.map(|place| format!("{}:{}", place.file, place.line))
}

fn lines(say: Say, trace: &Trace) -> Vec<String> {
    let mut lines = vec![String::new()];
    if trace.is_empty() {
        lines.push(NOTHING.into());
        return lines;
    }
    let about = &trace.about;
    let title = format!("{} {}, {}", about.name, about.version, time(trace.ran_ns()));
    lines.push(say.tone(Tone::Strong, &crate::say::printable(&title, 200)));
    let late = trace.late().count() as u64;
    let lost = match trace.lost(Lost::Calls) {
        0 => "none lost".to_string(),
        lost => format!("at least {} lost", number(lost)),
    };
    if !trace.frames.is_empty() {
        let late = if late == 0 { "none late".into() } else { format!("{} late", number(late)) };
        lines.push(format!("{}, {late}", count(trace.frames.len() as u64, "frame", "frames")));
    }
    lines.push(format!("{}, {lost}", count(trace.calls_made(), "call", "calls")));
    if let Some(slower) = trace.ended.and_then(|ended| ended.slower_by()) {
        lines.push(match slower {
            0 => "The app ran as fast as it does when nobody watches".into(),
            _ => format!("The app ran {slower} percent slower for being watched"),
        });
    }

    let costs = trace.costliest(COSTLIEST);
    if !costs.is_empty() {
        lines.extend([String::new(), say.tone(Tone::Strong, "What took longest")]);
        let rows: Vec<[String; 5]> = costs
            .iter()
            .map(|cost| {
                let amount =
                    if cost.amount == 0 { String::new() } else { size_in_words(cost.amount) };
                let subject = [amount, text(trace, cost.subject)];
                let subject: Vec<&str> =
                    subject.iter().map(String::as_str).filter(|text| !text.is_empty()).collect();
                [
                    time(cost.took_ns),
                    format!("{} ×", number(cost.count)),
                    text(trace, cost.name),
                    subject.join(" "),
                    from(cost.place).unwrap_or_default(),
                ]
            })
            .collect();
        lines.extend(table(&rows, [true, true, false, false, false]));
    }

    if late > 0 {
        lines.extend([String::new(), say.tone(Tone::Strong, "Late frames")]);
    }
    for (thing, frame) in trace.late() {
        lines.push(late_line(trace, thing, frame));
        for advice_to in trace.advice(thing) {
            lines.push(format!("      {}", say.tone(Tone::Notice, &advice(trace, &advice_to))));
        }
    }
    lines
}

/// A late frame: when it was, how long it took, what it missed and why.
fn late_line(trace: &Trace, thing: Thing, frame: &Frame) -> String {
    let missed = count(frame.missed.into(), "picture", "pictures");
    let mut line = format!("  at {}, {}, {missed} missed", at(frame.start_ns), time(frame.took_ns));
    let Thing::Frame(number) = thing else { return line };
    if let Some(command) = trace.command_of(thing) {
        line.push_str(&format!(", after {}", name(trace, command)));
    }
    if let Some(cause) = trace.cause(number) {
        let detail = trace.detail(cause);
        line.push_str(&format!(": {} {}", name(trace, cause), time(detail.took_ns)));
        if let Some(place) = from(detail.place) {
            line.push_str(&format!(", {place}"));
        }
    }
    line
}

/// When in the trace `ns` is, as its window has it above the lanes.
fn at(ns: u64) -> String {
    let ms = ns / 1_000_000;
    format!("{}.{:03} s", ms / 1000, ms % 1000)
}

/// `rows` in columns, those that `right` names with their ends below each
/// other.
fn table<const N: usize>(rows: &[[String; N]], right: [bool; N]) -> Vec<String> {
    let width = |column: usize| rows.iter().map(|row| row[column].chars().count()).max();
    let widths: [usize; N] = std::array::from_fn(|column| width(column).unwrap_or(0));
    let line = |row: &[String; N]| {
        let cells = row.iter().zip(widths).zip(right).map(|((text, width), right)| {
            let space = " ".repeat(width - text.chars().count());
            if right { format!("{space}{text}") } else { format!("{text}{space}") }
        });
        format!("  {}", cells.collect::<Vec<_>>().join("  ")).trim_end().to_string()
    };
    rows.iter().map(line).collect()
}

fn object(trace: &Trace) -> Value {
    let calls: Vec<Value> = trace
        .costliest(COSTLIEST)
        .iter()
        .map(|cost| {
            json!({
                "name": trace.text(cost.name), "to": trace.text(cost.subject),
                "from": from(cost.place), "count": cost.count, "took_ns": cost.took_ns,
                "waited_ns": cost.waited_ns, "bytes": cost.amount,
            })
        })
        .collect();
    let late: Vec<Value> = trace
        .late()
        .map(|(thing, frame)| {
            let cause = match thing {
                Thing::Frame(number) => trace.cause(number),
                _ => None,
            };
            let place = cause.and_then(|cause| from(trace.detail(cause).place));
            let told = trace.advice(thing);
            let told: Vec<String> = told.iter().map(|one| advice(trace, one)).collect();
            json!({
                "at_ns": frame.start_ns, "took_ns": frame.took_ns, "missed": frame.missed,
                "command": trace.command_of(thing).map(|command| name(trace, command)),
                "cause": cause.map(|cause| name(trace, cause)), "from": place, "advice": told,
            })
        })
        .collect();
    json!({
        "kind": "trace", "id": trace.about.id, "name": trace.about.name,
        "version": trace.about.version, "took_ns": trace.ran_ns(),
        "frames": trace.frames.len(), "calls": trace.calls_made(),
        "calls_lost": trace.lost(Lost::Calls), "marks_lost": trace.lost(Lost::Marks),
        "slower_percent": trace.ended.and_then(|ended| ended.slower_by()),
        "costliest": calls, "late": late,
    })
}
