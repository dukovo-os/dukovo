// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo mcp work`: does what one call asks of the project, and says it as
//! the command of the same name says it to a person. Only `dukovo mcp`
//! starts it ([`super::job`]).
//!
//! It works while its standard input is open. At its end it stops the
//! programs that have a process group of their own and then its own group,
//! which it leads: Cargo, rustc and the tests.

use std::io::BufRead;
use std::path::Path;
use std::thread;

use app_build::project::messages;
use app_build::{Context, Error, Result};
use app_watch::previews::{self, Question, Stop};
use dukui_host::report::Listed;

use super::job::Order;
use super::tools::{Asked, Look};
use crate::cli::{Command, Given};
use crate::preview::{self, Programs, until_stopped};
use crate::{Env, check, test};

/// `dukovo mcp work`, which `--help` does not name.
pub const WORK: Command = Command {
    name: "work",
    group: None,
    operands: "",
    brief: "",
    help: "",
    flags: &[],
    words: &[],
    run: Some(work),
};

/// The most bytes of the line that says what to do: an address on the disk
/// and a few short texts.
const ORDER_MOST: u64 = 64 * 1024;

fn work(env: &Env, _: &Given) -> Result<()> {
    let Order { asked, picture } = order(std::io::stdin().lock())?;
    let stop = Stop::default();
    let stops = stop.clone();
    thread::spawn(move || {
        // Nothing more is said to it: this waits for the end.
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        stops.stop();
        end_with_all();
    });
    let env = Env { confined: Some(stop), package: None, ..env.clone() };
    match asked {
        Asked::Check => check::check(&env, &Given::default()),
        Asked::Test(filter) => test::on_this_computer(&env, filter.as_deref()),
        Asked::Previews => list(&env),
        Asked::Picture(look) => take(&env, &look, &picture),
    }
}

/// Reads what to do.
fn order(from: impl BufRead) -> Result<Order> {
    let mut line = String::new();
    let reading = || "reading what to do: `dukovo mcp` starts this by itself".to_string();
    from.take(ORDER_MOST).read_line(&mut line).context(reading)?;
    let order: Order = serde_json::from_str(&line).context(reading)?;
    order.asked.is_possible()?;
    Ok(order)
}

/// Ends this program and those it started.
fn end_with_all() {
    #[cfg(unix)]
    {
        use rustix::process::{Signal, getpgrp, getpid, kill_process_group};
        // Only the server gives it a group of its own.
        if getpgrp() == getpid() {
            let _ = kill_process_group(getpgrp(), Signal::KILL);
        }
    }
    #[cfg(windows)]
    {
        let mut end = std::process::Command::new(crate::outside::system_program("taskkill.exe"));
        end.args(["/T", "/F", "/PID", &std::process::id().to_string()]);
        // It ends this program too, unless it is not there.
        let _ = end.status();
    }
    std::process::exit(1);
}

/// That nobody waits for the call any more.
fn stopped() -> Error {
    Error::new("the call was canceled")
}

/// The previews of the app at hand.
fn list(env: &Env) -> Result<()> {
    let (project, resources) = preview::app(env)?;
    let mut programs = until_stopped(env, |stop| preview::built(env, &project, &resources, stop))?
        .ok_or_else(stopped)?;
    // It says how to write one where there is none.
    preview::choose(&mut programs, None)?;
    for listed in programs.iter().flat_map(|(_, listed)| listed) {
        env.say.lines(&format!("{}  {}", listed.name, place(listed)));
    }
    let mut languages: Vec<String> = messages(&project.folder)
        .unwrap_or_default()
        .into_iter()
        .map(|message| message.language)
        .collect();
    languages.sort();
    languages.dedup();
    if !languages.is_empty() {
        env.say.lines(&format!("Languages: {}", languages.join(", ")));
    }
    Ok(())
}

/// Where the code of a preview is, as a compiler writes it.
fn place(listed: &Listed) -> String {
    format!("{}:{}", listed.file.display(), listed.line)
}

/// Writes the picture of the preview that `look` names to the file `to`.
fn take(env: &Env, look: &Look, to: &Path) -> Result<()> {
    let (project, resources) = preview::app(env)?;
    until_stopped(env, |stop| {
        let mut programs = preview::built(env, &project, &resources, stop)?.ok_or_else(stopped)?;
        only(&mut programs, &look.name)?;
        let variants = vec![look.variant()];
        let question = Question { variants, pictures: true, findings: false, in_turn: true };
        for (program, listed) in &programs {
            let answers = previews::ask(program, listed, &question, stop, |_, _| {})
                .context(preview::running)?
                .ok_or_else(stopped)?;
            for answer in &answers.answers {
                let seen = answer.seen.first();
                let picture = seen.and_then(|seen| seen.picture.as_ref()).ok_or_else(|| {
                    let why = seen.and_then(|seen| seen.failed.as_deref());
                    let why = why.unwrap_or("it gave no picture");
                    Error::new(format!("{} cannot be shown: {why}", answer.preview.name))
                })?;
                std::fs::copy(picture, to).context(|| format!("writing {}", to.display()))?;
                env.say.lines(&format!("{}  {}", answer.preview.name, place(&answer.preview)));
            }
        }
        Ok(())
    })
}

/// Leaves of `programs` the one preview that is called `name` or stands at
/// the place `name`.
fn only(programs: &mut Programs, name: &str) -> Result<()> {
    if programs.iter().flat_map(|(_, listed)| listed).any(|listed| place(listed) == name) {
        for (_, listed) in programs.iter_mut() {
            listed.retain(|listed| place(listed) == name);
            // Two that a macro makes are at one line.
            listed.truncate(1);
        }
        programs.retain(|(_, listed)| !listed.is_empty());
        programs.truncate(1);
        return Ok(());
    }
    preview::choose(programs, Some(name))?;
    let places: Vec<String> =
        programs.iter().flat_map(|(_, listed)| listed.iter().map(place)).collect();
    if places.len() > 1 {
        return Err(Error::new(format!("several previews are called `{name}`"))
            .hint(format!("Name one by its place: {}.", places.join(", "))));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use app_watch::previews::Program;

    use super::*;

    fn programs() -> Programs {
        let listed = |name: &str, line: u32| Listed {
            test: format!("a::f{line}::dukui_preview"),
            name: name.into(),
            file: "src/a.rs".into(),
            line,
            golden: false,
            page: false,
        };
        let program =
            |path: &str| Program { path: path.into(), project: "notes".into(), resources: None };
        vec![
            (program("one"), vec![listed("Empty", 3), listed("Full", 9)]),
            (program("two"), vec![listed("empty", 20)]),
        ]
    }

    fn chosen(name: &str) -> Result<Vec<u32>> {
        let mut programs = programs();
        only(&mut programs, name)?;
        Ok(programs.iter().flat_map(|(_, listed)| listed).map(|listed| listed.line).collect())
    }

    #[test]
    fn a_picture_is_of_one_preview_by_its_name_or_its_place() {
        assert_eq!(chosen("full").unwrap(), [9]);
        assert_eq!(chosen("f20").unwrap(), [20], "as its function is called");
        assert_eq!(chosen("src/a.rs:3").unwrap(), [3]);
        let why = chosen("empty").unwrap_err();
        assert_eq!(why.message, "several previews are called `empty`");
        assert_eq!(why.hint.unwrap(), "Name one by its place: src/a.rs:3, src/a.rs:20.");
        assert!(chosen("none").unwrap_err().hint.unwrap().contains("Empty, Full, empty"));
    }

    #[test]
    fn an_order_is_read_with_the_same_care_as_a_client_s_call() {
        let read = |asked: Asked| {
            let order = Order { asked, picture: "p.png".into() };
            order_of(&serde_json::to_string(&order).unwrap())
        };
        assert_eq!(read(Asked::Check).unwrap().asked, Asked::Check);
        assert!(read(Asked::Test(Some("--nocapture".into()))).is_err());
        assert!(order_of("").is_err());
        assert!(order_of(&"x".repeat(1 << 20)).is_err());
    }

    fn order_of(line: &str) -> Result<Order> {
        order(line.as_bytes())
    }
}
