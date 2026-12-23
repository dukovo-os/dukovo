// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What can be typed after `dukovo`: the table [`crate::cli`] reads a line
//! by, and the help that is made of it.

use crate::cli::{Command, EVERYWHERE, Flag, Group, flag};
use crate::say::{Say, Tone};
use crate::work;

/// The first line of the list.
const TITLE: &str = "write, see, test and publish apps for Dukovo";

/// The column the list and the options say what a thing does in.
const COLUMN: usize = 17;

/// The groups of the list, in its order, with their headings.
const GROUPS: &[(Group, &str)] = &[
    (Group::Begin, "Begin"),
    (Group::Write, "Write"),
    (Group::LookCloser, "Look closer"),
    (Group::HandItOut, "Hand it out"),
    (Group::TheKit, "The kit"),
];

/// Every command, in the order of the list.
pub const COMMANDS: &[Command] = &[Command {
    name: "build",
    group: None,
    operands: "",
    brief: "build it for Dukovo",
    help: "Builds the app for Dukovo and prints where its program is. `run` and `pack`\n\
           do this by themselves.",
    flags: &[flag("release", None, "build what `pack` packs, and not what `run` runs")],
    words: &[],
    run: Some(work::build),
}];

/// What `--help` prints for the command `path`, or the list of them all.
#[must_use]
pub fn help(say: &Say, path: &[&'static Command]) -> String {
    let Some(command) = path.last() else { return list(say) };
    let names: Vec<&str> = path.iter().map(|command| command.name).collect();
    let line = format!("dukovo {}", names.join(" "));
    let mut text = format!("{}  {}\n", say.tone(Tone::Strong, &line), command.brief);
    text.push_str(&format!("\nUsage: {line}"));
    if !command.words.is_empty() {
        let words: Vec<&str> = command.words.iter().map(|word| word.name).collect();
        text.push_str(&format!(" {}", words.join(" | ")));
    }
    if !command.operands.is_empty() {
        text.push_str(&format!(" {}", command.operands));
    }
    text.push('\n');
    if !command.help.is_empty() {
        text.push_str(&format!("\n{}\n", command.help));
    }
    for word in command.words {
        text.push_str(&row(&usage(word), word.brief));
    }
    text.push_str(&format!("\n{}\n", say.tone(Tone::Strong, "Options")));
    for flag in command.flags.iter().chain(EVERYWHERE) {
        text.push_str(&row(&option(flag), flag.help));
    }
    text.trim_end().to_string()
}

/// What `dukovo` alone prints: the commands by step.
fn list(say: &Say) -> String {
    let mut text = format!("{}  {TITLE}\n\n", say.tone(Tone::Strong, "dukovo"));
    for (group, heading) in GROUPS {
        let commands: Vec<&Command> =
            COMMANDS.iter().filter(|command| command.group == Some(*group)).collect();
        if commands.is_empty() {
            continue;
        }
        text.push_str(&format!("{}\n", say.tone(Tone::Strong, heading)));
        for command in commands {
            text.push_str(&row(&usage(command), command.brief));
        }
    }
    text.push_str("\nEach has --help and --json.");
    text
}

fn usage(command: &Command) -> String {
    format!("{} {}", command.name, command.operands).trim_end().to_string()
}

fn option(flag: &Flag) -> String {
    match flag.value {
        Some(value) => format!("--{} {value}", flag.name),
        None => format!("--{}", flag.name),
    }
}

/// A row of two columns. A first that is as wide as its column has the
/// second on a line of its own.
fn row(first: &str, second: &str) -> String {
    if first.len() < COLUMN {
        format!("  {first:COLUMN$}{second}\n")
    } else {
        format!("  {first}\n  {:COLUMN$}{second}\n", "")
    }
}
