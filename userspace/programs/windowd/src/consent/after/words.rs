// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of the cards about what the clients changed. A key and its value
//! are what a file says, so they stand under Details, and never in a label.

use consent::plain;
use serde_json::Value;
use settings_file::lately::{Back, Changed, PutBack, Stays};
use window_frame::consent::Icon;

use super::Changes;
use crate::cards::{Button, Part, Sheet, Words};
use crate::consent::words::short;

/// The places of the question's buttons that do something.
pub const GO_ON: usize = 0;
pub const PUT_BACK: usize = 1;

/// The place of the button that opens the log, on the card of what a client
/// did.
pub const LOG: usize = 0;

/// How many settings are listed: more than a person reads on a card.
const LISTED_MOST: usize = 40;

/// What the strip of the cards says.
const ABOUT: &str = "AI clients";

/// The label of a setting under Details.
const SETTING: &str = "Setting";

fn sheet(parts: Vec<Part>, buttons: Vec<Button>) -> Sheet {
    let default = buttons.len() - 1;
    let icon = Icon::Client;
    Sheet { about: ABOUT, locked: false, icon, parts, buttons, default, takes_key: false }
}

/// `count` settings.
fn settings(count: usize) -> String {
    if count == 1 { "1 setting".to_owned() } else { format!("{count} settings") }
}

/// The key `key` as Details have it.
fn called(key: &[String]) -> String {
    short(&key.join("."))
}

/// `value` as Details have it.
fn is(value: Option<&Value>) -> String {
    match value {
        None => "as the system has it".to_owned(),
        Some(Value::Bool(true)) => "on".to_owned(),
        Some(Value::Bool(false)) => "off".to_owned(),
        Some(Value::String(text)) => short(text),
        Some(value) => short(&value.to_string()),
    }
}

/// The lines of Details, of which there are not more than are read.
fn listed(lines: impl ExactSizeIterator<Item = String>) -> Part {
    let more = lines.len().saturating_sub(LISTED_MOST);
    let mut all: Vec<_> =
        lines.take(LISTED_MOST).map(|line| (SETTING.to_owned(), plain(&line))).collect();
    if more > 0 {
        all.push(("More".to_owned(), settings(more)));
    }
    Part::Details(all)
}

fn from_to(back: &Back) -> String {
    format!("{}: {}, was {}", called(&back.key), is(back.from.as_ref()), is(back.to.as_ref()))
}

/// What becomes of the work of clients that were stopped, of which `found`
/// can go back and `waits` jobs of an administrator's wait. One of the two is
/// there.
pub fn question(found: &[Changes], waits: usize) -> Sheet {
    let say = |words: &str| Words::new().say(words);
    let mut parts =
        vec![Part::Sentence(say("AI clients are stopped. What becomes of their work?"))];
    for Changes { name, backs } in found {
        let since = format!(" changed {} since it began.", settings(backs.len()));
        parts.push(Part::Text(Words::new().name(short(name)).say(since)));
    }
    if waits > 0 {
        let words =
            "Work with an administrator's rights that they began waits before its next step.";
        parts.push(Part::Text(say(words)));
    }
    let ends = if found.is_empty() {
        parts.push(Part::Quiet(say("What is done of it stays as it is.")));
        Button::yes("End it")
    } else {
        parts.push(Part::Quiet(say("What they did in apps and files is not put back.")));
        let backs: Vec<_> = found.iter().flat_map(|changes| &changes.backs).map(from_to).collect();
        parts.push(listed(backs.into_iter()));
        Button::yes("Stop and put back")
    };
    sheet(parts, vec![Button::yes("Go on"), ends, Button::no("Stay stopped")])
}

/// What the client `name` changed in its last go, the oldest first, or why
/// that is not known.
pub fn did(name: &str, last: &Result<Vec<Changed>, String>) -> Sheet {
    let named = || Words::new().name(short(name));
    let mut parts = Vec::new();
    let elsewhere = "What it did in apps and files is in the actions log.";
    match last {
        Err(why) => {
            let words = " may have changed settings, but the notes of that cannot be read.";
            parts.push(Part::Sentence(named().say(words)));
            parts.push(Part::Details(vec![("Why".to_owned(), short(why))]));
        }
        Ok(last) if last.is_empty() => {
            parts.push(Part::Sentence(named().say(" changed no setting in the last 30 days.")));
        }
        Ok(last) => {
            let words = format!(" changed {} last.", settings(last.len()));
            parts.push(Part::Sentence(named().say(words)));
        }
    }
    parts.push(Part::Quiet(Words::new().say(elsewhere)));
    if let Ok(last) = last
        && !last.is_empty()
    {
        let line = |changed: &Changed| {
            let key = called(&changed.key);
            match &changed.values {
                Some((from, to)) => {
                    format!("{key}: {}, was {}", is(to.as_ref()), is(from.as_ref()))
                }
                None => format!("{key}: too long to show"),
            }
        };
        parts.push(listed(last.iter().map(line)));
    }
    sheet(parts, vec![Button::no("Open the actions log"), Button::no("Close")])
}

/// Nothing of the client `name` can go back.
pub fn nothing_back(name: &str) -> Sheet {
    let words = " changed no setting in the last 30 days, so nothing was put back.";
    let named = Words::new().name(short(name)).say(words);
    let elsewhere = "What it did in apps and files is not put back.";
    let parts = vec![Part::Sentence(named), Part::Quiet(Words::new().say(elsewhere))];
    sheet(parts, vec![Button::no("Close")])
}

/// What became of putting back.
pub fn went_back(back: &Result<PutBack, String>) -> Sheet {
    let say = |words: String| Words::new().say(words);
    let mut parts = Vec::new();
    match back {
        Err(why) => {
            parts.push(Part::Sentence(say("No setting could be put back.".to_owned())));
            parts.push(Part::Details(vec![("Why".to_owned(), short(why))]));
        }
        Ok(PutBack { back, stayed }) => {
            let sentence = match back.len() {
                0 => "Nothing was put back.".to_owned(),
                1 => "1 setting is as it was.".to_owned(),
                count => format!("{count} settings are as they were."),
            };
            parts.push(Part::Sentence(say(sentence)));
            for (why, one, many) in [
                (
                    Stays::ChangedSince,
                    "stays as it is, as somebody changed it since.",
                    "stay as they are, as somebody changed them since.",
                ),
                (
                    Stays::NotNoted,
                    "stays as it is: what it was is too long to be kept.",
                    "stay as they are: what they were is too long to be kept.",
                ),
                (
                    Stays::OfComputer,
                    "stays as it is: it is the whole computer's, and an administrator changes it \
                     in Settings.",
                    "stay as they are: they are the whole computer's, and an administrator \
                     changes them in Settings.",
                ),
            ] {
                let count = stayed.iter().filter(|(.., stays)| *stays == why).count();
                if count > 0 {
                    let words =
                        format!("{} {}", settings(count), if count == 1 { one } else { many });
                    parts.push(Part::Flag { warns: false, words: say(words) });
                }
            }
            let back = back.iter().map(|(_, key)| format!("{}: as it was", called(key)));
            let stayed = stayed.iter().map(|(_, key, _)| format!("{}: stays", called(key)));
            let all: Vec<String> = back.chain(stayed).collect();
            if !all.is_empty() {
                parts.push(listed(all.into_iter()));
            }
        }
    }
    sheet(parts, vec![Button::no("Close")])
}
