// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hardware share` (ADR 0750): the list of the machine's parts that an
//! administrator reads and sends to the Dukovo developers, those sent
//! before, and the forms that print JSON for the web console and a script.
//!
//! reportd(8) makes the profile, keeps the draft, sends and deletes it, and
//! refuses who may not; this command asks and shows, and has no rule of its
//! own about what may be sent. What goes over the socket is in
//! [`crate::reports::profiles`], and [`preview`] is what a person at a
//! terminal reads before sending.
//!
//! When it says reportd is not running: `elevate service reportd start`.
//! Its refusals name RPT-101, RPT-102, RPT-106 or RPT-107, each a page of
//! docs/errors. The boot test `hardware-profile` covers the command.

mod preview;

use std::io::Write;
use std::path::PathBuf;

use serde::Serialize;

use crate::alertd::text::date_time;
use crate::args::{Arg, Args};
use crate::reports::client::{self, Client};
use crate::reports::command::table;
use crate::reports::profiles::{Choice, Drafted, Profiles, Sent, Shared, Waiting};
use crate::reports::protocol::{KeptText, Request};
use crate::util::{self, Fail, fail, usage};

/// How many digits of a profile's ID a person is shown, which are enough
/// to name it to reportd.
const ID_SHOWN: usize = 8;

/// What a line of `hardware share` asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    /// The preview, or with a file the text saved to it.
    Share {
        choice: Choice,
        save: Option<PathBuf>,
    },
    List {
        json: bool,
    },
    Text(String),
    Delete(String),
    /// `draft --json`.
    Draft,
    /// `change DRAFT`.
    Change {
        draft: String,
        sha256: String,
        choice: Choice,
    },
    /// `send DRAFT`.
    Send {
        draft: String,
        sha256: String,
    },
}

/// The options of a line, before it is known which command takes them.
#[derive(Default)]
struct Options {
    leave_out: Vec<u32>,
    problems: Vec<u32>,
    save: Option<PathBuf>,
    sha256: Option<String>,
    json: bool,
}

/// `hardware share`.
pub(super) fn command(args: &mut Args) -> Result<i32, Fail> {
    let command = parse(args)?;
    run(&Client::new(), command, &mut std::io::stdout().lock())
}

/// The part numbers of the option `name`, as `2,5`.
fn numbers(args: &mut Args, name: &str) -> Result<Vec<u32>, Fail> {
    let text = args.text()?;
    text.split(',')
        .map(|number| number.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| usage(format!("{name} takes part numbers, as 2,5: not '{text}'")))
}

fn parse(args: &mut Args) -> Result<Command, Fail> {
    let mut options = Options::default();
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "leave-out" => {
                options.leave_out.extend(numbers(args, "--leave-out")?);
            }
            Arg::Long(name) if name == "problems" => {
                options.problems.extend(numbers(args, "--problems")?);
            }
            Arg::Long(name) if name == "save" && options.save.is_none() => {
                options.save = Some(PathBuf::from(args.value()?));
            }
            Arg::Long(name) if name == "sha256" && options.sha256.is_none() => {
                options.sha256 = Some(args.text()?);
            }
            Arg::Long(name) if name == "json" => options.json = true,
            Arg::Operand(word) => operands.push(
                word.into_string()
                    .map_err(|word| usage(format!("'{}' is not UTF-8", word.to_string_lossy())))?,
            ),
            other => return Err(args.unknown(&other)),
        }
    }
    command_of(&operands, options)
}

/// The command `operands` name, with the options that are its own.
fn command_of(operands: &[String], options: Options) -> Result<Command, Fail> {
    let Options { leave_out, problems, save, sha256, json } = options;
    let chooses = !leave_out.is_empty() || !problems.is_empty();
    let choice = Choice { leave_out, problems };
    let (name, rest) = match operands.split_first() {
        Some((name, rest)) => (name.as_str(), rest),
        None => ("", operands),
    };
    if chooses && !matches!(name, "" | "change") {
        return Err(usage("--leave-out and --problems are for hardware share and change".into()));
    }
    if save.is_some() && !name.is_empty() {
        return Err(usage("--save is for hardware share alone".into()));
    }
    if sha256.is_some() && !matches!(name, "change" | "send") {
        return Err(usage("--sha256 is for hardware share change and send".into()));
    }
    let takes = match name {
        "text" | "delete" => Some("a profile's ID"),
        "change" | "send" => Some("a draft's ID"),
        "" | "list" | "draft" => None,
        other => return Err(usage(format!("hardware share has no command '{other}'"))),
    };
    let operand = match (takes, rest) {
        (None, []) => String::new(),
        (Some(_), [operand]) => operand.clone(),
        (Some(what), _) => return Err(usage(format!("hardware share {name} takes {what}"))),
        (None, _) => return Err(usage(format!("hardware share {name} takes no operand"))),
    };
    let form = matches!(name, "draft" | "change" | "send");
    if form && !json {
        return Err(usage(format!("hardware share {name} is for a program: give --json")));
    }
    if json && !form && name != "list" {
        return Err(usage("--json is for hardware share list, draft, change and send".into()));
    }
    let hash = || {
        sha256.clone().ok_or_else(|| {
            usage(format!("hardware share {name} names the draft's SHA-256 with --sha256"))
        })
    };
    Ok(match name {
        "list" => Command::List { json },
        "text" => Command::Text(operand),
        "delete" => Command::Delete(operand),
        "draft" => Command::Draft,
        "change" => Command::Change { draft: operand, sha256: hash()?, choice },
        "send" => Command::Send { draft: operand, sha256: hash()? },
        _ => Command::Share { choice, save },
    })
}

/// Does what `command` asks of the reportd behind `client`.
fn run(client: &Client, command: Command, out: &mut dyn Write) -> Result<i32, Fail> {
    match command {
        Command::Share { choice, save } => {
            return preview::share(client, choice, save.as_deref(), &mut preview::Terminal);
        }
        Command::List { json: true } => print_json(out, &profiles(client)?)?,
        Command::List { json: false } => list(&profiles(client)?)?,
        Command::Text(profile) => {
            let kept: KeptText = client.one(&of_profile("profile-text", profile), client::QUICK)?;
            out.write_all(kept.text.as_bytes())?;
        }
        Command::Delete(profile) => {
            client.done(&of_profile("profile-delete", profile), client::ONLINE)?;
            writeln!(out, "Deleted. If it was counted, it leaves the totals with the next count.")?;
        }
        Command::Draft => print_json(out, &draft(client)?)?,
        Command::Change { draft, sha256, choice } => {
            print_json(out, &change(client, draft, sha256, choice)?)?;
        }
        Command::Send { draft, sha256 } => print_json(out, &send(client, draft, sha256)?)?,
    }
    out.flush().map_err(|err| util::failed(&"standard output", err))?;
    Ok(0)
}

/// A request to reportd with nothing but its name.
fn request(ask: &str) -> Request {
    Request { ask: ask.into(), ..Request::default() }
}

/// A request about the profile `profile`.
fn of_profile(ask: &str, profile: String) -> Request {
    Request { profile: Some(profile), ..request(ask) }
}

/// A new draft of the machine's profile, with every part in it.
fn draft(client: &Client) -> Result<Drafted, Fail> {
    client.one(&request("profile"), client::QUICK)
}

/// The draft `draft`, whose text has the hash `sha256`, with what `choice`
/// leaves in it.
fn change(client: &Client, draft: String, sha256: String, choice: Choice) -> Result<Drafted, Fail> {
    let request = Request {
        draft: Some(draft),
        sha256: Some(sha256),
        choice: Some(choice),
        ..request("profile-change")
    };
    client.one(&request, client::QUICK)
}

/// Sends the draft `draft`, whose text has the hash `sha256`.
fn send(client: &Client, draft: String, sha256: String) -> Result<Shared, Fail> {
    let request = Request { draft: Some(draft), sha256: Some(sha256), ..request("profile-send") };
    client.one(&request, client::ONLINE)
}

/// What this machine shared.
fn profiles(client: &Client) -> Result<Profiles, Fail> {
    client.one(&request("profiles"), client::QUICK)
}

/// Writes `value` as the line of JSON that is the answer.
fn print_json(out: &mut dyn Write, value: &impl Serialize) -> Result<(), Fail> {
    let text = serde_json::to_string(value)
        .map_err(|error| fail(format!("cannot write JSON: {error}")))?;
    Ok(writeln!(out, "{text}")?)
}

/// The first digits of a profile's ID, as a person is shown it.
fn short(id: &str) -> String {
    id.chars().take(ID_SHOWN).collect()
}

/// `hardware share list`.
fn list(shared: &Profiles) -> Result<(), Fail> {
    let width = util::terminal_size(std::io::stdout()).map(|(columns, _)| columns);
    println!("Profiles sent");
    table(&sent_rows(&shared.sent), &[false, false, true, false], width, "None.")?;
    println!("\nProfiles waiting to be sent");
    table(&waiting_rows(&shared.waiting), &[false, false, true, false], width, "None.")
}

/// The profiles sent, as a table, newest first as reportd gives them.
fn sent_rows(sent: &[Sent]) -> Vec<Vec<String>> {
    let mut rows = vec![["ID", "SENT (UTC)", "DEVICES", "COUNTED FROM"].map(String::from).to_vec()];
    for profile in sent {
        rows.push(vec![
            short(&profile.id),
            date_time(profile.sent, false),
            profile.devices.to_string(),
            preview::shown(&profile.counted_from),
        ]);
    }
    rows
}

/// The profiles that wait, as a table.
fn waiting_rows(waiting: &[Waiting]) -> Vec<Vec<String>> {
    let mut rows = vec![["ID", "SINCE (UTC)", "TRIES", "WHY"].map(String::from).to_vec()];
    for profile in waiting {
        rows.push(vec![
            short(&profile.id),
            date_time(profile.since, false),
            profile.tries.to_string(),
            profile.error.as_deref().map_or_else(|| "-".into(), preview::shown),
        ]);
    }
    rows
}

#[cfg(test)]
mod tests;
