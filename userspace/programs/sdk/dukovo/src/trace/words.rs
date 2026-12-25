// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A trace in words, for a terminal.

use trace_model::advice::{Advice, Held};
use trace_model::{Doing, Thing, Trace};

use crate::say::{printable, size_in_words};

/// The longest name or path that is shown, in characters.
const TEXT_MOST: usize = 200;

/// `ns` as a person reads a time: `31 ms`, `6.2 s`, `420 µs`.
pub fn time(ns: u64) -> String {
    let tenths = |unit: u64| {
        let tenths = ns.saturating_add(unit / 20) / (unit / 10);
        // From a hundred on, a tenth says nothing.
        if tenths >= 1000 || tenths.is_multiple_of(10) {
            (ns.saturating_add(unit / 2) / unit).to_string()
        } else {
            format!("{}.{}", tenths / 10, tenths % 10)
        }
    };
    match ns {
        1_000_000_000.. => format!("{} s", tenths(1_000_000_000)),
        1_000_000.. => format!("{} ms", tenths(1_000_000)),
        _ => format!("{} µs", ns.div_ceil(1000)),
    }
}

/// `count` with its thousands apart, and what it is of.
pub fn count(count: u64, one: &str, many: &str) -> String {
    format!("{} {}", number(count), if count == 1 { one } else { many })
}

/// `number` with its thousands apart.
pub fn number(number: u64) -> String {
    let digits = number.to_string();
    let mut apart = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            apart.push(',');
        }
        apart.push(digit);
    }
    apart
}

/// The text of the number `text`, as a terminal may show it.
pub fn text(trace: &Trace, text: u32) -> String {
    printable(trace.text(text), TEXT_MOST)
}

/// What `thing` is called.
pub fn name(trace: &Trace, thing: Thing) -> String {
    if let Some(call) = trace.call(thing) {
        let bytes = Some(call.amount).filter(|&amount| amount > 0).map(size_in_words);
        let subject = Some(text(trace, call.subject)).filter(|subject| !subject.is_empty());
        let parts = [Some(text(trace, call.name)), bytes, subject];
        return parts.into_iter().flatten().collect::<Vec<_>>().join(" ");
    }
    let Some(span) = trace.span(thing) else { return "a frame".into() };
    let name = text(trace, span.name);
    match span.doing {
        Doing::View => format!("the view of {name}"),
        _ if !name.is_empty() => name,
        Doing::Layout => "the layout".into(),
        Doing::Paint => "the picture".into(),
        Doing::Draw => "the drawing".into(),
        Doing::Own | Doing::Turn | Doing::Command => "the app".into(),
    }
}

/// What `advice` says to do.
pub fn advice(trace: &Trace, advice: &Advice) -> String {
    let inside = |held: Held| match held {
        Held::Run => "run",
        Held::View => "view",
    };
    // A view has no task to give the work to: what it shows was made before.
    let better = |held: Held, with: &str| match held {
        Held::Run => format!("which holds up the window. {with} does it beside."),
        Held::View => {
            "which runs for every change. Do it in a command, and keep the answer.".into()
        }
    };
    match *advice {
        Advice::File { held, wrote } => {
            let what = if wrote { "written" } else { "read" };
            format!("A file was {what} in {}, {}", inside(held), better(held, "cx.spawn"))
        }
        Advice::Asked { held, whom } => {
            let whom = text(trace, whom);
            let whom = if whom.is_empty() { "A service".into() } else { whom };
            format!("{whom} was waited for in {}, {}", inside(held), better(held, "cx.spawn"))
        }
        Advice::Waited { held, call } => {
            let call = text(trace, call);
            format!(
                "The app waited in {} ({call}), {}",
                inside(held),
                better(held, "cx.spawn_blocking")
            )
        }
        Advice::Worked { held, took_ns } => format!(
            "{} worked for {}, {}",
            inside(held),
            time(took_ns),
            better(held, "cx.spawn_compute")
        ),
        Advice::SmallReads { file, count, each } => format!(
            "{} was read in {} pieces of {}. BufReader reads more at once.",
            text(trace, file),
            number(count),
            size_in_words(each)
        ),
        Advice::Opened { file, count } => format!(
            "{} was opened {} times. Open it once and keep it.",
            text(trace, file),
            number(count)
        ),
    }
}
