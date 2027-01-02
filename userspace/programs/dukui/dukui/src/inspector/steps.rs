// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Commands panel: each command as it ran, the newest last, what the
//! chosen one changed and which views it built again, each with why; and at
//! its foot the line of time, every step since the app started.
//!
//! The steps are of the app's past (`recording/past.rs`), which begins with
//! the app. What each changed and built is of the [`Recorder`], which
//! begins with the inspector. Where no past is kept, the panel shows the
//! recorder's alone.
//!
//! A row's key is the number of its step. A command that ran nothing, as a
//! refused one, and a view that no command is why, as when the system's
//! settings changed, are no steps, and have keys of their own.

use std::time::Duration;

use super::record::{Because, Ended, Place, Ran, Recorder, SystemValue, Via, Viewed, short};
use super::seen::{Fact, Key, message, milliseconds};
use crate::recording::past::{Past, Step, Whose};
use crate::{DateTime, Origin, Text};

/// Where the keys of commands that are no steps begin, and those of views.
const RECORDED: Key = 1 << 61;
const VIEWS: Key = 1 << 62;

/// How many steps from before the inspector opened are shown at once.
const EARLIER: usize = 500;

/// The most bars the line of time has: about two to a pixel of a wide window.
const BARS: usize = 2_000;

/// The times that a step's bar is shortest and tallest for.
const QUICK: Duration = Duration::from_micros(10);
const SLOW: Duration = Duration::from_millis(16);

/// One row of the panel's table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) key: Key,
    pub(crate) time: Text,
    /// The type of the component or the model.
    pub(crate) place: Text,
    pub(crate) command: Text,
    /// What the command carries.
    pub(crate) with: Text,
    /// The two as the app's code writes them, for the clipboard.
    pub(crate) code: String,
    /// Who or what it came from.
    pub(crate) from: Text,
    /// It failed, or was refused.
    pub(crate) wrong: bool,
}

/// The line of time.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TimeLine {
    /// How many steps the app has run.
    pub(crate) steps: usize,
    /// The step it stands at: the one the second window shows, or else the
    /// chosen one, or the last.
    pub(crate) at: Option<At>,
    /// Whether the second window shows the app as it was after that step.
    pub(crate) shown: bool,
    /// A bar for each step, or for as many as fit one.
    pub(crate) bars: Vec<Bar>,
    /// The app has more of a past than a recording holds, and the line ends
    /// where that was full.
    pub(crate) full: bool,
}

/// A step the line of time stands at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct At {
    pub(crate) step: usize,
    pub(crate) time: Text,
    pub(crate) command: Text,
}

/// A bar of the line of time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bar {
    pub(crate) whose: Whose,
    /// How tall it is, from 0 to 1, by how long the step took.
    pub(crate) height: f32,
}

/// The panel's rows, what is told of `chosen`, and the line of time, of
/// which `shown` is the step a second window shows.
pub(crate) fn steps(
    record: &Recorder,
    past: Option<&Past>,
    chosen: Option<Key>,
    shown: Option<usize>,
) -> (Vec<Row>, Vec<Fact>, Option<TimeLine>) {
    let steps = past.map_or(&[][..], Past::steps);
    let first = record.commands().iter().find_map(|ran| ran.step);
    // The steps from before the inspector opened, which the record has not.
    let earlier = first.map_or(steps.len(), |first| first - 1);
    let at = chosen.and_then(step_of).filter(|step| (1..=earlier).contains(step));
    let from = match at {
        // They are too many to show them all: those around the chosen one.
        Some(step) if step + EARLIER <= earlier => step.saturating_sub(EARLIER / 2),
        _ => earlier.saturating_sub(EARLIER),
    };
    let to = (from + EARLIER).min(earlier);
    let mut rows: Vec<Row> =
        (from..to).filter_map(|nth| Some(row_of_step(nth + 1, steps.get(nth)?))).collect();
    if to == earlier {
        rows.extend(recorded(record));
    }
    let facts = facts(record, steps, chosen);
    let line = past.map(|past| line(past, chosen.and_then(step_of), shown));
    (rows, facts, line)
}

/// The step a row's key is of.
pub(crate) fn step_of(key: Key) -> Option<usize> {
    (key < RECORDED).then(|| usize::try_from(key).ok()).flatten()
}

/// The key of the row of the step `step`.
pub(crate) fn key_of(step: usize) -> Key {
    step as Key
}

fn key_of_ran(ran: &Ran) -> Key {
    ran.step.map_or(RECORDED | ran.number, key_of)
}

/// The rows of what the record has, in the order it came: a batch's views
/// were built after its commands ran.
fn recorded(record: &Recorder) -> Vec<Row> {
    let mut rows: Vec<((u64, bool, u64), Row)> = record
        .commands()
        .iter()
        .map(|ran| ((ran.batch, false, ran.number), row_of_ran(ran)))
        .collect();
    let by_itself = |view: &&Viewed| !view.because.iter().any(|because| ran_of(because).is_some());
    let views = record.views().iter().filter(by_itself);
    rows.extend(views.map(|view| ((view.batch, true, view.number), row_of_view(view))));
    rows.sort_by_key(|(order, _)| *order);
    rows.into_iter().map(|(_, row)| row).collect()
}

/// The number of the command that is why a view was built.
fn ran_of(because: &Because) -> Option<u64> {
    match because {
        Because::Ran { command, .. } | Because::Model { command, .. } => Some(*command),
        Because::System(_) | Because::Back => None,
    }
}

/// A command as the app's code writes it, in two: its name, and what it
/// carries.
fn parts(what: &str) -> (Text, Text) {
    let ends = what.find(|letter: char| !letter.is_alphanumeric() && letter != '_');
    let (name, with) = what.split_at(ends.unwrap_or(what.len()));
    let with = with.trim();
    let inside = [('(', ')'), ('{', '}')].into_iter().find_map(|(opens, closes)| {
        // One that was cut short has no end.
        with.strip_prefix(opens).map(|with| with.strip_suffix(closes).unwrap_or(with))
    });
    (Text::data(name), Text::data(inside.unwrap_or(with).trim()))
}

fn row_of_step(number: usize, step: &Step) -> Row {
    let (command, with) = parts(&step.what);
    Row {
        key: key_of(number),
        time: time(step.at),
        place: name(step.to),
        command,
        with,
        code: step.what.to_string(),
        from: from(step.via, step.whose == Whose::Person),
        wrong: false,
    }
}

fn row_of_ran(ran: &Ran) -> Row {
    let (command, with) = parts(&ran.what);
    let by_person = Whose::of(ran.via, &ran.by) == Whose::Person;
    let from = match &ran.by {
        Origin::Client(client) if by_person => Text::data(client.name()),
        Origin::Page(page) if by_person => Text::data(page.as_str()),
        _ => from(ran.via, by_person),
    };
    let wrong = ran.ended != Ended::Ran;
    Row {
        key: key_of_ran(ran),
        time: time(ran.at),
        place: name(ran.to),
        command,
        with,
        code: ran.what.clone(),
        from,
        wrong,
    }
}

fn row_of_view(view: &Viewed) -> Row {
    let nothing = || Text::verbatim("");
    Row {
        key: VIEWS | view.number,
        time: nothing(),
        place: name(view.component),
        command: message("view"),
        with: view.because.first().map_or_else(|| message("first-built"), why),
        code: String::new(),
        from: message("from-system"),
        wrong: false,
    }
}

/// Who or what a command came from, in a word.
fn from(via: Via, by_person: bool) -> Text {
    message(match via {
        Via::Task => "from-task",
        Via::Timer => "from-timer",
        Via::System => "from-system",
        Via::Frame => "from-frame",
        Via::Stream => "from-stream",
        _ if by_person => "from-person",
        _ => "from-app",
    })
}

/// The time of day at `at`, to the second. The message formats it in UTC, for
/// it is the person's own already.
fn time(at: DateTime) -> Text {
    message("time").arg("when", i64::from(at.time().seconds()) * 1_000)
}

fn name(type_name: &str) -> Text {
    Text::data(&short(type_name))
}

/// The line of time of `past`.
fn line(past: &Past, chosen: Option<usize>, shown: Option<usize>) -> TimeLine {
    let steps = past.steps();
    let at = shown.or(chosen).unwrap_or(steps.len());
    let at = at.checked_sub(1).and_then(|nth| Some((nth + 1, steps.get(nth)?)));
    let each = steps.len().div_ceil(BARS).max(1);
    // Of the steps that share a bar, the slowest shows.
    let slowest = |steps: &[Step]| {
        let step = steps.iter().max_by_key(|step| step.took)?;
        Some(Bar { whose: step.whose, height: height(step.took) })
    };
    TimeLine {
        steps: steps.len(),
        at: at.map(|(number, step)| At {
            step: number,
            time: time(step.at),
            command: parts(&step.what).0,
        }),
        shown: shown.is_some(),
        bars: steps.chunks(each).filter_map(slowest).collect(),
        full: past.is_full(),
    }
}

/// How tall the bar is of a step that took `took`: a step of twice the time
/// is as much taller again, for they range over a thousandfold.
fn height(took: Duration) -> f32 {
    let took = took.clamp(QUICK, SLOW).as_secs_f32();
    let (quick, slow) = (QUICK.as_secs_f32(), SLOW.as_secs_f32());
    0.2 + 0.8 * (took / quick).ln() / (slow / quick).ln()
}

/// What is told of the row `chosen`.
fn facts(record: &Recorder, steps: &[Step], chosen: Option<Key>) -> Vec<Fact> {
    let Some(chosen) = chosen else { return Vec::new() };
    if let Some(ran) = record.commands().iter().find(|ran| key_of_ran(ran) == chosen) {
        return of_ran(record, ran);
    }
    if chosen >= VIEWS {
        let view = record.views().iter().find(|view| VIEWS | view.number == chosen);
        return view.map_or_else(Vec::new, of_view);
    }
    let step = step_of(chosen).and_then(|step| steps.get(step.checked_sub(1)?));
    step.map_or_else(Vec::new, of_step)
}

/// What is told of a step from before the inspector opened, which nobody
/// watched.
fn of_step(step: &Step) -> Vec<Fact> {
    vec![
        Fact::new("command", Text::data(step.id)),
        Fact::new("via", via(step.via)),
        Fact::new("run-took", milliseconds(step.took)),
        Fact::new("earlier", message("earlier")),
    ]
}

fn of_ran(record: &Recorder, ran: &Ran) -> Vec<Fact> {
    let mut facts: Vec<Fact> = Vec::new();
    match &ran.ended {
        Ended::Ran => {}
        Ended::Failed(why) => facts.push(Fact::new("failed", why.clone())),
        Ended::Refused(why) => facts.push(Fact::new("refused", why.clone())),
    }
    let changes = ran.changes.iter();
    facts.extend(
        changes.map(|field| Fact { name: Text::data(&field.name), says: field.says.clone() }),
    );
    // Each view by the reason that this command is.
    let because = |view: &'_ &Viewed| {
        view.because.iter().copied().find(|because| ran_of(because) == Some(ran.number))
    };
    let views: Vec<(&Viewed, Because)> =
        record.views().iter().filter_map(|view| Some((view, because(&view)?))).collect();
    if ran.ended == Ended::Ran {
        facts.push(Fact::new("drawn", drawn(record, ran.batch, &views)));
    }
    facts.extend(
        views.iter().map(|(view, because)| Fact { name: name(view.component), says: why(because) }),
    );
    facts.extend([
        Fact::new("command", Text::data(ran.id)),
        Fact::new("component", Text::data(ran.to)),
        Fact::new("via", via(ran.via)),
        Fact::new("by", by(&ran.by)),
        Fact::new("run-took", milliseconds(ran.took)),
    ]);
    facts.extend(ran.undo.iter().map(|undo| Fact::new("undo", Text::data(undo))));
    facts
}

/// Which views were built again, and which of the app's components were not,
/// in the batch of the number `batch`.
fn drawn(record: &Recorder, batch: u64, views: &[(&Viewed, Because)]) -> Text {
    let rested = record.rested(batch).filter(|rested| !rested.some.is_empty());
    let left = rested.map(|rested| {
        let names: Vec<String> = rested.some.iter().map(|name| short(name)).collect();
        message("left-alone")
            .arg("components", names.join(", "))
            .arg("count", names.len())
            .arg("more", rested.more)
    });
    let took: Duration = views.iter().map(|(view, _)| view.took).sum();
    let mut names: Vec<String> = views.iter().map(|(view, _)| short(view.component)).collect();
    names.sort_unstable();
    names.dedup();
    let built = if names.is_empty() {
        message("none-drawn")
    } else {
        message("drawn").arg("components", names.join(", ")).arg("took", milliseconds(took))
    };
    match left {
        Some(left) => message("drawn-and-left").arg("drawn", built).arg("left", left),
        None => built,
    }
}
fn of_view(view: &Viewed) -> Vec<Fact> {
    let mut facts = vec![
        Fact::new("component", Text::data(view.component)),
        Fact::new("view-took", milliseconds(view.took)),
    ];
    facts.extend(view.because.iter().map(|because| Fact::new("because", why(because))));
    facts
}

/// How a command came, in words.
fn via(via: Via) -> Text {
    let named = |name: &str| message(&format!("via-{name}"));
    match via {
        Via::App => named("app"),
        Via::Control(kind) => named("control").arg("kind", kind),
        Via::Shortcut => named("shortcut"),
        Via::Menu => named("menu"),
        Via::Palette => named("palette"),
        Via::Reader => named("reader"),
        Via::Drop => named("drop"),
        Via::Window => named("window"),
        Via::Start => named("start"),
        Via::Timer => named("timer"),
        Via::System => named("system"),
        Via::Frame => named("frame"),
        Via::Stream => named("stream"),
        Via::Task => named("task"),
        Via::Change(model) => named("change").arg("model", short(model)),
        Via::Answer(command) => named("answer").arg("command", command),
        Via::Sent(command) => named("sent").arg("command", command),
        Via::Undo => named("undo"),
        Via::Redo => named("redo"),
    }
}

/// Who began a command's chain, in words.
pub(crate) fn by(origin: &Origin) -> Text {
    match origin {
        Origin::Person => message("by-person"),
        Origin::App => message("by-app"),
        Origin::Client(client) => message("by-client").arg("name", client.name()),
        Origin::Page(page) => message("by-page").arg("url", page.as_str()),
    }
}

/// Why a view was built again, in words.
fn why(because: &Because) -> Text {
    let named = |name: &str| message(&format!("because-{name}"));
    match because {
        Because::Ran { id, place, .. } => match place {
            Place::Here => named("here"),
            Place::Inside(part) => named("inside").arg("component", short(part)),
            Place::Around(holder) => named("around").arg("component", short(holder)),
        }
        .arg("command", *id),
        Because::Model { model, id, .. } => {
            named("model").arg("model", short(model)).arg("command", *id)
        }
        Because::System(value) => named(match value {
            SystemValue::Look => "look",
            SystemValue::Time => "time",
            SystemValue::Clipboard => "clipboard",
            SystemValue::Power => "power",
            SystemValue::Network => "network",
            SystemValue::Permission => "permission",
            SystemValue::Terminal => "terminal",
            SystemValue::Memory => "memory",
            SystemValue::Windows => "windows",
            SystemValue::Stored => "stored",
            SystemValue::SizeClass => "size-class",
            SystemValue::Room => "room",
        }),
        Because::Back => named("back"),
    }
}
