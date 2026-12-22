// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Commands panel: each command as it ran, the newest first, and under
//! it the views it built again, each with why.
//!
//! A command's key is its number. A view shows under each command that is
//! why it was built, with a key of its own there; one that no command is
//! why, as when the system's settings changed, shows between the commands.

use std::collections::HashMap;
use std::time::Duration;

use super::record::{Because, Ended, Place, Ran, Recorder, SystemValue, Via, Viewed, short};
use super::seen::{Fact, Key, Line, Outline, message, milliseconds};
use crate::{Origin, Text};

/// Where the keys of views begin, and how many reasons of one view have a
/// key of their own.
const VIEWS: Key = 1 << 62;
const REASONS: usize = 16;

/// What `record` holds, with what is told of `chosen`.
pub(crate) fn commands(record: &Recorder, chosen: Option<Key>) -> (Outline, Vec<Fact>) {
    // Under each command, the views it is why for.
    let mut under: HashMap<u64, Vec<(Key, &Viewed, &Because)>> = HashMap::new();
    let mut roots: Vec<(u64, u64, Root<'_>)> = Vec::new();
    for view in record.views() {
        let mut placed = false;
        for (at, because) in view.because.iter().take(REASONS).enumerate() {
            let (Because::Ran { command, .. } | Because::Model { command, .. }) = because else {
                continue;
            };
            under.entry(*command).or_default().push((key_of(view, at), view, because));
            placed = true;
        }
        if !placed {
            roots.push((view.batch, view.number, Root::View(view)));
        }
    }
    roots.extend(record.commands().iter().map(|ran| (ran.batch, ran.number, Root::Command(ran))));
    // A batch's views were built after its commands ran.
    roots.sort_by_key(|(batch, number, root)| (*batch, matches!(root, Root::View(_)), *number));

    let mut outline = Outline::default();
    let mut facts = Vec::new();
    for (.., root) in roots.into_iter().rev() {
        match root {
            Root::Command(ran) => {
                let views = under.remove(&ran.number).unwrap_or_default();
                outline.add(None, ran.number, line_of(ran, &views));
                if chosen == Some(ran.number) {
                    facts = facts_of(ran, &views);
                }
                for (key, view, because) in views {
                    let line = Line::new(name(view.component)).note(Some(why(because)));
                    outline.add(Some(ran.number), key, line);
                    if chosen == Some(key) {
                        facts = of_view(view);
                    }
                }
            }
            Root::View(view) => {
                let key = key_of(view, 0);
                let note = view.because.first().map_or_else(|| message("first-built"), why);
                outline.add(None, key, Line::new(name(view.component)).note(Some(note)));
                if chosen == Some(key) {
                    facts = of_view(view);
                }
            }
        }
    }
    (outline, facts)
}

/// A line that is in no other.
enum Root<'a> {
    Command(&'a Ran),
    View(&'a Viewed),
}

fn key_of(view: &Viewed, reason: usize) -> Key {
    VIEWS | (view.number * REASONS as u64 + reason as u64)
}

fn name(type_name: &str) -> Text {
    Text::data(&short(type_name))
}

fn line_of(ran: &Ran, views: &[(Key, &Viewed, &Because)]) -> Line {
    let note = message("ran")
        .arg("via", via(ran.via))
        .arg("to", short(ran.to))
        .arg("took", milliseconds(ran.took))
        .arg("views", views.len());
    Line::new(Text::data(ran.id)).note(Some(note)).wrong(ran.ended != Ended::Ran)
}

fn facts_of(ran: &Ran, views: &[(Key, &Viewed, &Because)]) -> Vec<Fact> {
    let views: Duration = views.iter().map(|(_, view, _)| view.took).sum();
    let mut facts = vec![
        Fact::new("command", Text::data(&ran.what)),
        Fact::new("component", Text::data(ran.to)),
        Fact::new("via", via(ran.via)),
        Fact::new("by", by(&ran.by)),
        Fact::new("ran-at", Text::data(&format!("{:?}", ran.at))),
        Fact::new("run-took", milliseconds(ran.took)),
        Fact::new("views-took", milliseconds(views)),
    ];
    match &ran.ended {
        Ended::Ran => {}
        Ended::Failed(why) => facts.push(Fact::new("failed", why.clone())),
        Ended::Refused(why) => facts.push(Fact::new("refused", why.clone())),
    }
    facts.extend(ran.undo.iter().map(|undo| Fact::new("undo", Text::data(undo))));
    facts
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
            SystemValue::Memory => "memory",
            SystemValue::Windows => "windows",
            SystemValue::Stored => "stored",
            SystemValue::SizeClass => "size-class",
            SystemValue::Room => "room",
        }),
        Because::Back => named("back"),
    }
}
