// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panel: what one thing was, where in the code it is from, and what
//! can be better about it.

use dukui::format;
use dukui::prelude::*;
use trace_model::advice::Advice;
use trace_model::chosen::{Detail, Group};
use trace_model::{Thing, Trace};
use window_parts::ground::{boxed, ground};

use super::command::TraceCommand;
use super::{Shows, Window, words};

/// How wide the names of the values are.
const NAMES: f64 = 84.0;
/// How many kinds of calls are named. The table has them all.
const CALLS_MOST: usize = 4;
/// How many bytes of a read or a write are shown.
const DATA_MOST: usize = 1024;
/// How high they are at the most.
const DATA_HIGH: f64 = 160.0;

/// A value of the panel, and its name.
type Line = [Element<TraceCommand>; 2];

fn line(name: Text, value: impl IntoElement<TraceCommand>) -> Line {
    [text(name).caption().into_element(), value.into_element().width(Length::Fill)]
}

fn said(name: Text, value: Text) -> Line {
    line(name, text(value))
}

impl Window {
    /// What the chosen thing was. `is_beside` says whether it is beside the
    /// lanes, where it has a foot, or below them.
    pub(super) fn panel(shows: &Shows, is_beside: bool) -> Element<TraceCommand> {
        let trace = shows.look.trace();
        let Some(thing) = shows.look.thing() else {
            return text(t!("panel-nothing")).caption().padding(Space::Margin).width(Length::Fill);
        };
        let detail = trace.detail(thing);
        let title = text(words::name(trace, thing)).group_header();
        let mut lines = Vec::new();
        time_lines(trace, thing, &detail, &mut lines);
        call_lines(trace, thing, &detail, &mut lines);
        if let Some(place) = &detail.place {
            let link = link(TraceCommand::ShowLine).words(words::place(place));
            lines.push(line(t!("panel-from"), link));
        }
        if let Some(thread) = detail.thread {
            lines.push(said(t!("panel-on"), words::on_thread(trace, thread)));
        }
        let values = grid([Length::Fixed(NAMES), Length::Fill]).rows(lines);
        let advice = trace.advice(thing);
        let advice = advice.iter().map(|advice| advised(trace, advice));
        let foot = (!trace.began.data && touches_files(trace, &detail))
            .then(|| text(t!("panel-no-data")).caption());
        let content = col![
            title,
            values.spacing(Space::Related),
            col(advice).spacing(Space::Related),
            col(data_of(trace, thing)).spacing(Space::Related),
        ];
        let content = content.spacing(Space::Related).padding(Space::Margin).width(Length::Fill);
        let foot = foot.map(|foot| foot.padding(Space::Margin).width(Length::Fill));
        let content = if is_beside {
            col![scroll(content).height(Length::Fill), foot].spacing(0.0).into_element()
        } else {
            scroll(col![content, foot].spacing(0.0)).height(Length::Fill)
        };
        content.width(Length::Fill).accessible_name(t!("panel-name"))
    }
}

/// How long it took, and whether that was in time.
fn time_lines(trace: &Trace, thing: Thing, detail: &Detail<'_>, lines: &mut Vec<Line>) {
    let took = if let Some(frame) = trace.frame(thing) {
        lines.push(said(t!("panel-took"), words::time_of_frame(detail.took_ns)));
        let shown = match (frame.shown_ns, frame.missed) {
            (0, _) => t!("panel-never"),
            (_, 0) => t!("panel-in-time"),
            (_, missed) => t!("panel-late", missed = missed),
        };
        lines.push(said(t!("panel-shown"), shown));
        return;
    } else if let Thing::Wait(_) = thing {
        words::time(detail.took_ns)
    } else if detail.frame.is_some() {
        t!("panel-took-of-frame", time = words::time(detail.took_ns))
    } else {
        words::time(detail.took_ns)
    };
    lines.push(said(t!("panel-took"), took));
    if detail.waited_ns > 0 && matches!(thing, Thing::Call(_)) {
        lines.push(said(t!("panel-waited"), words::time(detail.waited_ns)));
    }
}

/// The calls it made, or what the one call was, and how they went.
fn call_lines(trace: &Trace, thing: Thing, detail: &Detail<'_>, lines: &mut Vec<Line>) {
    if let Some(call) = trace.call(thing) {
        let subject = words::data(trace, call.subject);
        if !subject.is_empty() {
            lines.push(said(t!("panel-to"), Text::data(&subject)));
        }
        if call.amount > 0 {
            lines.push(said(t!("panel-size"), format::bytes(call.amount)));
        }
    } else if !detail.calls.is_empty() {
        let calls = detail
            .calls
            .iter()
            .take(CALLS_MOST)
            .map(|group| text(calls_of(trace, group)).into_element());
        let more = detail.calls.len().saturating_sub(CALLS_MOST);
        let more = (more > 0).then(|| text(t!("panel-calls-more", count = more)).into_element());
        lines.push(line(t!("panel-calls"), col(calls.chain(more)).spacing(Space::Tight)));
    }
    let count: u64 = detail.calls.iter().map(|group| group.count).sum();
    if count == 0 {
        return;
    }
    let error = words::data(trace, detail.error);
    lines.push(said(
        t!("panel-answer"),
        match detail.failed {
            0 => t!("panel-good"),
            failed if failed == count => t!("panel-failed", error = error),
            failed => t!("panel-some-failed", count = failed, error = error),
        },
    ));
}

/// `2 × file.read, 392 KB`
fn calls_of(trace: &Trace, group: &Group) -> Text {
    let name = words::data(trace, group.name);
    match group.amount {
        0 => t!("panel-calls-of", count = group.count, name = name),
        amount => t!(
            "panel-calls-with-size",
            count = group.count,
            name = name,
            size = format::bytes(amount)
        ),
    }
}

/// Whether anything of `detail` read or wrote, so that there would be data.
fn touches_files(trace: &Trace, detail: &Detail<'_>) -> bool {
    let to_files = |name: &str| name.starts_with("file.");
    detail.calls.iter().any(|group| group.amount > 0 && to_files(trace.text(group.name)))
}

/// A box that says what can be better, with the way to more about it.
fn advised(trace: &Trace, advice: &Advice) -> Element<TraceCommand> {
    // What holds up a window belongs into a task, which has a page.
    let about_tasks = matches!(
        advice,
        Advice::File { .. } | Advice::Asked { .. } | Advice::Waited { .. } | Advice::Worked { .. }
    );
    let words = col![
        text(words::advice(trace, advice)),
        about_tasks.then(|| link(TraceCommand::ReadAboutTasks)),
    ];
    let words = words.spacing(Space::Tight).padding(Space::Related).width(Length::Fill);
    boxed(Token::WarnSoft, Token::Warn, words)
}

/// What a call gave and got, if the trace has it.
fn data_of(trace: &Trace, thing: Thing) -> Vec<Element<TraceCommand>> {
    let Thing::Call(call) = thing else { return Vec::new() };
    let Some((gave, got)) = trace.data(call) else { return Vec::new() };
    let shown = |name: Text, bytes: &[u8]| {
        let cut = bytes.len() > DATA_MOST;
        let words = text(Text::data(&readable(&bytes[..bytes.len().min(DATA_MOST)]))).mono();
        let words = scroll(words.keep_direction().padding(Space::Related)).max_height(DATA_HIGH);
        col![
            text(name).caption(),
            ground(Token::Sunken, None, words.width(Length::Fill)),
            cut.then(|| text(t!("panel-data-cut", count = DATA_MOST)).caption()),
        ]
        .spacing(Space::Tight)
    };
    let both = [(t!("panel-gave"), gave), (t!("panel-got"), got)];
    both.into_iter()
        .filter(|(_, bytes)| !bytes.is_empty())
        .map(|(name, bytes)| shown(name, bytes))
        .collect()
}

/// `bytes` as text, with a dot for each that is none.
fn readable(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let seen = |one: char| match one {
        '\n' | '\t' => one,
        one if one.is_control() || one == char::REPLACEMENT_CHARACTER => '·',
        one => one,
    };
    text.chars().map(seen).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_that_is_no_text_is_shown_as_dots() {
        assert_eq!(readable(b"SQLite\0\x01\xff ok\n"), "SQLite··· ok\n");
    }
}
