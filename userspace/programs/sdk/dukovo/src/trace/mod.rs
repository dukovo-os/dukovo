// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo trace`: what the app asked of the system, and when (design 12,
//! ADR 1249).
//!
//! The app is run as `dukovo run` runs it, traced. What `bundle develop`
//! says between the lines of its news is [`kept`] in a file, to which the
//! lines of the app's code are added here, where its program is. `trace-model`
//! reads that file for the [`window`], for the [`summary`] in a terminal and
//! for other programs.

mod kept;
mod summary;
mod window;
mod words;

use std::fs::File;
use std::path::{Path, PathBuf};

use app_build::cargo::Profile;
use app_build::{Context, Error, Result};
use dkv::trace::EXTENSION;
use serde_json::json;
use trace_model::Trace;

pub use self::kept::{FILE, Kept};
use crate::Env;
use crate::cli::{Command, Given, Group, flag};
use crate::say::{Tone, shown_path};
use crate::{run, work};

/// `dukovo trace`.
pub const TRACE: Command = Command {
    name: "trace",
    group: Some(Group::LookCloser),
    operands: "[FILE]",
    brief: "what it asked of the system, and when",
    help: "Runs the app as `run` does, and once it ends shows each call it made of the\n\
           system, how long that took and from which line it came, below its commands and\n\
           frames, in a window. Ctrl+C ends the app. With FILE, shows a trace that --save\n\
           wrote. What the app read and wrote is not in it, unless --data asks for that.",
    flags: &[
        flag("summary", None, "print the costliest calls and the late frames, and open no window"),
        flag("save", Some("FILE"), "write the trace to the file, and open no window"),
        flag("export", Some("chrome"), "write it as the JSON that ui.perfetto.dev opens"),
        flag("data", None, "have the first bytes of each read and write in it as well"),
        flag("profile", Some("trace"), "build it as `pack` does, with the lines of its code"),
        flag("on", Some("MACHINE"), "a computer `machine add` kept, or another test machine"),
        flag("here", None, "run it on this computer, which is a Dukovo"),
        flag("fresh", None, "empty the app's data first"),
        flag("open", Some("FILE"), "open the file with the app; may be given again"),
        flag("headless", None, "show no window of the test machine"),
        flag("name", Some("NAME"), "a test machine of that name"),
        flag("memory", Some("MB"), "the test machine's memory"),
        flag("cpus", Some("N"), "the test machine's processors"),
    ],
    words: &[],
    run: Some(trace),
};

/// The options that say how the app is run, which a file has no use for.
const OF_A_RUN: [&str; 10] =
    ["data", "profile", "on", "here", "fresh", "open", "headless", "name", "memory", "cpus"];

/// What is done with a trace besides showing it in a window.
#[derive(Debug, PartialEq, Eq)]
struct Wants {
    summary: bool,
    /// The file to write.
    save: Option<PathBuf>,
    /// Whether that is for Perfetto.
    chrome: bool,
}

impl Wants {
    fn of(env: &Env, given: &Given) -> Result<Wants> {
        let chrome = match given.value("export") {
            None => false,
            Some("chrome") => true,
            Some(other) => {
                return Err(Error::new(format!("a trace is not exported as `{other}`"))
                    .hint("--export chrome writes what ui.perfetto.dev and Chrome open."));
            }
        };
        let save = given.value("save").map(|file| env.here.join(file));
        Ok(Wants { summary: given.has("summary"), save, chrome })
    }

    fn window(&self) -> bool {
        !self.summary && self.save.is_none() && !self.chrome
    }
}

/// How the app is run to be traced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watched {
    /// Whether the data of its reads and writes is kept.
    pub data: bool,
    /// What it is built as.
    pub profile: Profile,
}

impl Watched {
    fn of(given: &Given) -> Result<Watched> {
        let profile = match given.value("profile") {
            None | Some("run") => Profile::Run,
            Some("trace") => Profile::Trace,
            Some(other) => {
                return Err(Error::new(format!("there is no profile `{other}` to trace"))
                    .hint("--profile trace builds the app as `dukovo pack` does."));
            }
        };
        Ok(Watched { data: given.has("data"), profile })
    }
}

/// A trace at hand.
#[derive(Debug)]
struct Taken {
    file: PathBuf,
    trace: Trace,
    /// The folder of the app's project.
    project: Option<PathBuf>,
}

fn trace(env: &Env, given: &Given) -> Result<()> {
    let wants = Wants::of(env, given)?;
    let file = match given.operands.as_slice() {
        [] => None,
        [file] => Some(env.here.join(file)),
        [_, more, ..] => return Err(Error::new(format!("`{more}` is one word too many"))),
    };
    if file.is_some()
        && let Some(flag) = OF_A_RUN.iter().find(|flag| given.has(flag))
    {
        return Err(Error::new(format!(
            "--{flag} says how the app is run, and a file is of a run that is over"
        )));
    }
    // What a window takes is asked for and fetched before the app is run.
    let ready = wants.window().then(|| window::ready(env)).transpose()?;
    let taken = match &file {
        None => again(env, given)?,
        Some(file) => {
            Taken { file: file.clone(), trace: read(file)?, project: work::app_folder(env).ok() }
        }
    };
    if let Some(ready) = ready {
        let mut again = || again(env, given);
        return window::show(env, &ready, taken, file.is_none().then_some(&mut again));
    }
    if wants.summary {
        summary::say(env.say, &taken.trace);
    }
    write(env, &wants, &taken)
}

/// Runs the app of the project at hand and traces it.
fn again(env: &Env, given: &Given) -> Result<Taken> {
    let run::Traced { kept, program, project } = run::trace(env, given, Watched::of(given)?)?;
    let (file, trace, wrong) = kept.finish(program.as_deref())?;
    if let Some(why) = wrong {
        let text = format!("the trace ends before the app did: {why}");
        env.say.news(Tone::Notice, "cut", &text, &[]);
    }
    Ok(Taken { file, trace, project: Some(project) })
}

/// The trace in `file`.
fn read(file: &Path) -> Result<Trace> {
    let reading = || format!("reading {}", file.display());
    trace_model::read(File::open(file).context(reading)?).context(reading)
}

/// Writes the file that `wants` names.
fn write(env: &Env, wants: &Wants, taken: &Taken) -> Result<()> {
    let to = match &wants.save {
        Some(file) => file.clone(),
        None if wants.chrome => env.here.join(name_of(&taken.file, &taken.trace)),
        None => return Ok(()),
    };
    let writing = || format!("writing {}", to.display());
    if wants.chrome {
        // Whole or not at all, as a program may wait for it.
        let beside = app_build::beside(&to);
        let written = File::create(&beside)
            .and_then(|file| trace_model::chrome::write(&taken.trace, file))
            .and_then(|()| std::fs::rename(&beside, &to));
        written
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&beside);
            })
            .context(writing)?;
    } else if !is_same(&taken.file, &to) {
        std::fs::copy(&taken.file, &to).context(writing)?;
    }
    let shown = shown_path(&to, std::env::home_dir().as_deref());
    let what = if wants.chrome { ". https://ui.perfetto.dev opens it" } else { "" };
    env.say.news(Tone::Good, "written", &format!("{shown}{what}"), &[("file", json!(to))]);
    Ok(())
}

/// Whether both paths lead to one file, which a copy would empty.
fn is_same(one: &Path, other: &Path) -> bool {
    one == other || one.canonicalize().is_ok_and(|one| other.canonicalize().ok() == Some(one))
}

/// The name of the file that `trace`, kept in `file`, is exported to when
/// none is given: the same with another ending, or the app's for the one that
/// every run writes anew.
fn name_of(file: &Path, trace: &Trace) -> String {
    let own = file.file_stem().and_then(|stem| stem.to_str()).filter(|_| {
        file.extension().is_some_and(|ending| ending == EXTENSION) && !file.ends_with(FILE)
    });
    let of_the_app = || {
        let name = trace.about.name.to_lowercase();
        let plain = |c: char| if c.is_alphanumeric() { c } else { '-' };
        let name: String = name.chars().take(kept::NAME_MOST).map(plain).collect();
        if name.is_empty() { "app".to_string() } else { name }
    };
    format!("{}-trace.json", own.map_or_else(of_the_app, str::to_string))
}

#[cfg(test)]
mod tests;
