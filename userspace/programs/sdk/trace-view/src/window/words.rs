// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is in a trace, in the person's words.

use dukui::format;
use dukui::prelude::*;
use trace_model::advice::{Advice, Held};
use trace_model::lanes::{Lane, Role, What};
use trace_model::{Doing, Place, Thing, Trace};

/// The longest name or path that is shown, in characters: a trace can come
/// from anybody.
const TEXT_MOST: usize = 200;

/// `ns` as a person reads a time: `31 ms`, `6.2 s`, `420 µs`.
pub fn time(ns: u64) -> Text {
    // From a hundred on, a tenth says nothing.
    let rounded = |value: f64| {
        let tenths = (value * 10.0).round() / 10.0;
        if tenths >= 100.0 { value.round() } else { tenths }
    };
    match ns {
        1_000_000_000.. => t!("time-seconds", value = rounded(ns as f64 / 1e9)),
        1_000_000.. => t!("time-milliseconds", value = rounded(ns as f64 / 1e6)),
        _ => t!("time-microseconds", value = ns.div_ceil(1000)),
    }
}

/// The same with no tenths: how long a frame took is known no better than
/// that.
pub fn time_of_frame(ns: u64) -> Text {
    let ms = ns.saturating_add(500_000) / 1_000_000;
    if (1..1000).contains(&ms) { t!("time-milliseconds", value = ms) } else { time(ns) }
}

/// The moment `ns` of a trace, exact to `digits` digits after the point.
pub fn moment(ns: u64, digits: usize) -> Text {
    let ten = 10_f64.powi(i32::try_from(digits).unwrap_or(9));
    let value = (ns as f64 / 1e9 * ten).round() / ten;
    match digits {
        0 => t!("moment-0", value = value),
        1 => t!("moment-1", value = value),
        2 => t!("moment-2", value = value),
        3 => t!("moment-3", value = value),
        4 => t!("moment-4", value = value),
        5 => t!("moment-5", value = value),
        6 => t!("moment-6", value = value),
        7 => t!("moment-7", value = value),
        8 => t!("moment-8", value = value),
        _ => t!("moment-9", value = value),
    }
}

/// The text of the number `text` as it can be shown: with no letter that
/// draws nothing, and no longer than anybody reads.
pub fn data(trace: &Trace, text: u32) -> String {
    clean(trace.text(text))
}

/// `text` in the same way.
pub fn clean(text: &str) -> String {
    let mut letters = text.chars().map(|one| if one.is_control() { ' ' } else { one });
    let mut clean: String = letters.by_ref().take(TEXT_MOST).collect();
    if letters.next().is_some() {
        clean.push('…');
    }
    clean
}

/// The part of `name` after the last `sign`.
fn after(name: String, sign: &str) -> String {
    match name.rsplit_once(sign) {
        Some((_, after)) if !after.is_empty() => after.to_owned(),
        _ => name,
    }
}

/// What `thing` is called, with no more of it.
pub fn name(trace: &Trace, thing: Thing) -> Text {
    match thing {
        Thing::Frame(_) => return t!("name-frame"),
        Thing::Wait(_) => return t!("name-wait"),
        Thing::Call(_) | Thing::Span(_) => {}
    }
    if let Some(call) = trace.call(thing) {
        return Text::data(&data(trace, call.name));
    }
    let Some(span) = trace.span(thing) else { return Text::data("") };
    let name = data(trace, span.name);
    match span.doing {
        Doing::View => t!("name-view", name = name),
        _ if !name.is_empty() => Text::data(&name),
        Doing::Layout => t!("name-layout"),
        Doing::Paint => t!("name-paint"),
        Doing::Draw => t!("name-draw"),
        Doing::Turn => t!("name-turn"),
        Doing::Own | Doing::Command => t!("name-own"),
    }
}

/// What a bar of the flame graph says: `file.read 212 KB`.
pub fn name_and_size(trace: &Trace, thing: Thing) -> Text {
    match (thing, trace.call(thing)) {
        (Thing::Call(_), Some(call)) if call.amount > 0 => {
            t!("name-and-size", name = name(trace, thing), size = format::bytes(call.amount))
        }
        _ => name(trace, thing),
    }
}

/// What a bar of the lane `what` says, if anything: there is less room.
pub fn in_lane(trace: &Trace, what: What, thing: Thing) -> Option<Text> {
    let command = |thing| {
        let name = data(trace, trace.span(thing)?.name);
        Some(Text::data(&after(name, ": "))).filter(|name| *name != Text::data(""))
    };
    match what {
        What::Commands => command(thing),
        What::Frames => {
            let time = trace.time(thing);
            Some(time_of_frame(time.end - time.start))
        }
        What::Thread(_) => match trace.span(thing) {
            Some(span) if span.doing == Doing::Turn => {
                trace.command_of(thing).and_then(command).or_else(|| Some(name(trace, thing)))
            }
            _ => Some(name(trace, thing)),
        },
        What::Files | What::Services | What::Network => {
            let call = trace.call(thing)?;
            if call.amount > 0 {
                return Some(format::bytes(call.amount));
            }
            Some(t!("name-and-time", name = verb(trace, call.name), time = time(call.took_ns)))
        }
    }
}

/// What a method does, in a word: `connect` for `file.connect_address`.
fn verb(trace: &Trace, method: u32) -> String {
    let method = after(data(trace, method), ".");
    method.split('_').next().unwrap_or_default().to_owned()
}

/// What a lane is called, and what more is said of it.
pub fn of_lane(trace: &Trace, lane: &Lane) -> (Text, Text) {
    let names = |of: &dyn Fn(u32) -> String| {
        let mut names: Vec<String> = Vec::new();
        for name in lane.names.iter().map(|&name| of(name)) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        Text::data(&names.join(", "))
    };
    let whole = |text| data(trace, text);
    match lane.what {
        What::Commands => (t!("lane-commands"), t!("lane-commands-more")),
        What::Frames => {
            let each_second = 1e9 / trace.refresh_ns.max(1) as f64;
            let more = match trace.refresh_ns {
                0 => t!("lane-frames-more"),
                _ => t!("lane-frames-each-second", count = each_second.round()),
            };
            (t!("lane-frames"), more)
        }
        What::Files => (t!("lane-files"), names(&|name| verb(trace, name))),
        What::Services => (t!("lane-services"), names(&whole)),
        What::Network => (t!("lane-network"), names(&whole)),
        What::Thread(thread) => {
            let role = trace.lanes().nest(thread).map(|nest| nest.role);
            let (own, _) = trace.thread_name(thread);
            let process = Text::data(&clean(process_of(trace, thread)));
            match role {
                Some(Role::Windows) => (t!("lane-windows"), process),
                Some(Role::Drawing) => (t!("lane-drawing"), process),
                Some(Role::Other) | None => (Text::data(&clean(own)), process),
            }
        }
    }
}

/// The name of the process of the thread `thread`.
fn process_of(trace: &Trace, thread: u32) -> &str {
    let number = trace.threads.get(thread as usize).map(|thread| thread.process);
    let process = trace.processes.iter().find(|process| Some(process.number) == number);
    process.map_or("", |process| trace.text(process.name))
}

/// The thread `thread`, as something is on it.
pub fn on_thread(trace: &Trace, thread: u32) -> Text {
    match trace.lanes().nest(thread).map(|nest| nest.role) {
        Some(Role::Windows) => t!("thread-windows"),
        Some(Role::Drawing) => t!("thread-drawing"),
        Some(Role::Other) | None => {
            t!("thread-other", name = clean(trace.thread_name(thread).0))
        }
    }
}

/// The line of the app's code that `thing` is from, if it is known.
pub fn place_of(trace: &Trace, thing: Thing) -> Option<Place<'_>> {
    let span = trace.span(thing).filter(|span| span.line > 0);
    let of_span = span.map(|span| Place { file: trace.text(span.file), line: span.line });
    of_span.or_else(|| trace.origin(trace.call(thing)?.stack))
}

/// `place` as the person knows it: `src/library.rs:131`.
pub fn place(place: &Place<'_>) -> Text {
    t!("place", file = clean(place.file), line = place.line.to_string())
}

/// What the screen reader says of `thing`, and what a copy of it begins
/// with: `file.read, notes.db, 10.9 ms`.
pub fn in_full(trace: &Trace, thing: Thing) -> Text {
    let time_of = trace.time(thing);
    let took = time_of.end - time_of.start;
    if let Some(frame) = trace.frame(thing) {
        let took = time_of_frame(took);
        return match frame.missed {
            0 => t!("in-full-frame", time = took),
            missed => t!("in-full-late", time = took, missed = missed),
        };
    }
    let name = name(trace, thing);
    let subject = trace.call(thing).map_or(0, |call| call.subject);
    match data(trace, subject) {
        subject if subject.is_empty() => t!("name-and-time", name = name, time = time(took)),
        subject => t!("in-full-call", name = name, subject = subject, time = time(took)),
    }
}

/// What `advice` says to do.
pub fn advice(trace: &Trace, advice: &Advice) -> Text {
    let whom = |text| data(trace, text);
    match *advice {
        Advice::File { held: Held::Run, wrote: false } => t!("advice-file-read-in-run"),
        Advice::File { held: Held::Run, wrote: true } => t!("advice-file-written-in-run"),
        Advice::File { held: Held::View, wrote: false } => t!("advice-file-read-in-view"),
        Advice::File { held: Held::View, wrote: true } => t!("advice-file-written-in-view"),
        Advice::Asked { held, whom: 0 } => match held {
            Held::Run => t!("advice-service-asked-in-run"),
            Held::View => t!("advice-service-asked-in-view"),
        },
        Advice::Asked { held: Held::Run, whom: name } => {
            t!("advice-asked-in-run", whom = whom(name))
        }
        Advice::Asked { held: Held::View, whom: name } => {
            t!("advice-asked-in-view", whom = whom(name))
        }
        Advice::Waited { held: Held::Run, call } => t!("advice-waited-in-run", call = whom(call)),
        Advice::Waited { held: Held::View, call } => t!("advice-waited-in-view", call = whom(call)),
        Advice::Worked { held: Held::Run, took_ns } => {
            t!("advice-worked-in-run", time = time(took_ns))
        }
        Advice::Worked { held: Held::View, took_ns } => {
            t!("advice-worked-in-view", time = time(took_ns))
        }
        Advice::SmallReads { file, count, each } => {
            t!("advice-small-reads", file = whom(file), count = count, each = format::bytes(each))
        }
        Advice::Opened { file, count } => t!("advice-opened", file = whom(file), count = count),
    }
}

#[cfg(test)]
mod tests {
    use trace_model::sample::notes;

    use super::*;

    fn english(text: &Text) -> String {
        text.in_english().replace(['\u{2068}', '\u{2069}'], "")
    }

    #[test]
    fn a_time_has_a_tenth_only_where_it_says_something() {
        let said = |ns| english(&time(ns));
        assert_eq!(said(31_000_000), "31 ms");
        assert_eq!(said(19_240_000), "19.2 ms");
        assert_eq!(said(123_400_000), "123 ms");
        assert_eq!(said(6_240_000_000), "6.2 s");
        assert_eq!(said(419_001), "420 µs");
        assert_eq!(english(&time_of_frame(30_700_000)), "31 ms");
        assert_eq!(english(&time_of_frame(400_000)), "400 µs");
    }

    #[test]
    fn a_name_from_a_file_has_no_letter_that_is_not_seen_and_an_end() {
        assert_eq!(clean("notes\n\u{1b}[2J.db"), "notes  [2J.db");
        let long = clean(&"a".repeat(1000));
        assert_eq!(long.chars().count(), TEXT_MOST + 1);
    }

    #[test]
    fn the_lanes_say_what_is_in_them() {
        let trace = notes();
        let lanes = trace.lanes().lanes.iter().map(|lane| of_lane(&trace, lane));
        let lanes: Vec<String> =
            lanes.map(|(name, more)| format!("{}: {}", english(&name), english(&more))).collect();
        assert_eq!(
            lanes[..4],
            ["Commands: what you did", "Frames: 60 a second", "UI thread: notes", "Drawing: notes",]
        );
        assert!(lanes.contains(&"Files: read".to_owned()), "{lanes:?}");
        assert!(lanes.contains(&"Services: docd, notifyd".to_owned()), "{lanes:?}");
    }
}
