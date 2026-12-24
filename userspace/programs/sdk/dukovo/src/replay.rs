// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo replay`: the app as it stood at the end of a recording, or at a
//! step of it, to go on from there (design 8.4).
//!
//! It opens in a window of this computer's, where DukUI's own feature for
//! that ([`WINDOW`]) stands in for Dukovo. On a Dukovo, and with `--on` or
//! `--machine`, it runs from its bundle's folder as with `dukovo run`, which
//! holds the recording then.

use std::io::Read;
use std::panic::resume_unwind;
use std::path::PathBuf;
use std::process::{Command as Program, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use app_build::bundle::{Bundle, Kind};
use app_build::{Context, Error, Result};
use app_watch::previews;
use serde_json::json;

use crate::Env;
use crate::cli::{Command, Given, Group, flag};
use crate::machine::Stream;
use crate::outside::each_line;
use crate::played::{self, Played};
use crate::run::{self, Begins};
use crate::say::{self, Say};
use crate::work;

/// The feature of DukUI's that has an app open its windows on a computer
/// that is no Dukovo.
const WINDOW: &str = "dukui/window";
/// How many lines of the app's wait to be shown.
const LINES: usize = 64;

/// `dukovo replay`.
pub const REPLAY: Command = Command {
    name: "replay",
    group: Some(Group::LookCloser),
    operands: "FILE",
    brief: "go back through a recording",
    help: "Builds the app and starts it as it stood at the end of the recording FILE, which\n\
           a failed test with `app.explore(..)` leaves in target/dukovo/. It goes on from\n\
           there, in a window of this computer.",
    flags: &[
        flag("to", Some("STEP"), "play it no further than the step of this number"),
        flag("on", Some("MACHINE"), "start it there: a computer, or another test machine"),
        flag("machine", None, "start it on the test machine"),
    ],
    words: &[],
    run: Some(replay),
};

fn replay(env: &Env, given: &Given) -> Result<()> {
    let begins = begins(env, given)?;
    if Bundle::read(&work::app_folder(env)?)?.kind != Kind::App {
        return Err(Error::new("only an app with a window can be recorded"));
    }
    if cfg!(target_os = "radix") || given.has("on") || given.has("machine") {
        return run::replay(env, given, &begins);
    }
    let ready = work::ready(env)?;
    let resources = Some(ready.kit.resources()?);
    let began = Instant::now();
    let path = ready.cargo().host_program(WINDOW)?;
    let took = began.elapsed().as_secs_f32();
    env.say.done("built", &format!("{} in {took:.1} s", ready.package.name));
    let project = ready.package.manifest.parent().unwrap_or(&ready.package.workspace);
    let program = previews::Program { path, project: project.to_path_buf(), resources };
    let mut app = program.command();
    app.env("DUKUI_REPLAY", &begins.recording);
    if let Some(step) = begins.to {
        app.env("DUKUI_REPLAY_TO", step.to_string());
    }
    follow(env.say, app, &ready.package.name)
}

/// The recording that the line names.
fn begins(env: &Env, given: &Given) -> Result<Begins> {
    let file = given.only_operand("FILE, the recording,")?;
    let mut recording: PathBuf = env.here.join(file);
    if !recording.is_file() {
        // A test names what it left from its package's folder.
        let of_the_app = work::app_folder(env).ok().map(|folder| folder.join(file));
        let missing = || Error::new(format!("there is no recording {}", recording.display()));
        recording = of_the_app.filter(|file| file.is_file()).ok_or_else(missing)?;
    }
    let to = given.value("to").map(|step| {
        let number = step.parse().ok().filter(|step| *step > 0);
        number.ok_or_else(|| Error::new(format!("`{step}` is no step: they count from 1")))
    });
    Ok(Begins { recording, to: to.transpose()? })
}

/// Runs `app`, called `name`, until it ends, and says how far it played the
/// recording. What it writes to standard output is its own, but for a
/// program that reads `dukovo`'s, for which each line of it is an object.
fn follow(say: Say, mut app: Program, name: &str) -> Result<()> {
    let running = || format!("running {name}");
    if say.is_json() {
        app.stdout(Stdio::piped());
    }
    let mut app = app.stderr(Stdio::piped()).spawn().context(running)?;
    let mut played = None;
    let out = app.stdout.take().map(|out| Box::new(out) as Box<dyn Read + Send>);
    let error = app.stderr.take().map(|error| Box::new(error) as Box<dyn Read + Send>);
    let outputs = [(Stream::Out, out), (Stream::Err, error)];
    let read = thread::scope(|scope| {
        let (sender, lines) = mpsc::sync_channel(LINES);
        let read = |(stream, output): (Stream, Option<Box<dyn Read + Send>>)| {
            let sender = sender.clone();
            // The lines are heard until the last sender is gone.
            let send = move |line: &str| drop(sender.send((stream, line.to_owned())));
            scope.spawn(move || output.map_or(Ok(()), |output| each_line(output, send)))
        };
        let readers = outputs.map(read);
        drop(sender);
        for (stream, line) in lines {
            if stream == Stream::Out {
                say.object(&json!({ "kind": "out", "text": say::printable(&line, usize::MAX) }));
            } else if let Some(now) = Played::read(&line).filter(|_| played.is_none()) {
                now.say(say);
                played = Some(now);
            } else {
                say::pass_on(&line);
            }
        }
        readers.map(|reader| reader.join().unwrap_or_else(|why| resume_unwind(why)))
    });
    read.into_iter().collect::<std::io::Result<()>>().context(running)?;
    let status = app.wait().context(running)?;
    if status.success() || matches!(played, Some(Played::Not { .. })) {
        return played::check(played.as_ref());
    }
    Err(Error::new(match status.code() {
        Some(code) => format!("{name} ended with code {code}"),
        None => format!("{name} was ended by a signal"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli;
    use crate::commands::COMMANDS;
    use crate::home::Home;
    use crate::outside::Scratch;
    use crate::say::{Form, hold};

    /// The variable in which the stand-ins below are given what they write.
    const WRITES: &str = "DUKOVO_REPLAY_WRITES";

    /// A test that this program, run by the tests below, has instead of an
    /// app: it writes what it is given, and ends badly if that says so.
    #[test]
    fn stands_in_for_an_app() {
        let Ok(line) = std::env::var(WRITES) else { return };
        println!("to everybody");
        eprintln!("hello\n{line}");
        if line.contains("error") {
            std::process::exit(1);
        }
        assert!(!line.contains("panics"), "it panics");
    }

    fn followed(writes: &str) -> (Result<()>, Vec<String>) {
        followed_for(Form::Lines, writes)
    }

    fn followed_for(form: Form, writes: &str) -> (Result<()>, Vec<String>) {
        let mut app = Program::new(std::env::current_exe().unwrap());
        app.args(["--exact", "replay::tests::stands_in_for_an_app", "--nocapture"]);
        app.env(WRITES, writes).stdout(Stdio::null());
        hold(|| follow(Say::uncolored(form), app, "notes"))
    }

    #[test]
    fn for_a_program_each_line_the_app_writes_is_an_object() {
        let (ended, said) = followed_for(Form::Json, r#"dukovo-played: {"steps":2,"of":2}"#);
        ended.unwrap();
        let objects: Vec<serde_json::Value> =
            said.iter().map(|line| serde_json::from_str(line).expect("an object")).collect();
        let text = json!({ "kind": "out", "text": "to everybody" });
        assert!(objects.contains(&text), "{said:?}");
        assert!(objects.iter().any(|object| object["kind"] == "played"), "{said:?}");
    }

    #[test]
    fn it_is_said_how_far_the_app_played_or_why_it_ended() {
        let (ended, said) = followed(r#"dukovo-played: {"steps":2,"of":2}"#);
        ended.unwrap();
        assert_eq!(said, ["played   2 steps"]);
        let (ended, said) = followed(r#"dukovo-played: {"error":"it is no recording"}"#);
        assert_eq!(ended.unwrap_err().message, "the recording was not played");
        assert_eq!(said, ["played   nothing: it is no recording"]);
        let (ended, _) = followed("");
        assert_eq!(ended.unwrap_err().message, "the app ended and played no recording");
        let (ended, _) = followed("panics");
        assert_eq!(ended.unwrap_err().message, "notes ended with code 101");
    }

    #[test]
    fn the_line_names_a_recording_and_a_step_of_it() {
        let folder = Scratch::new("replay-line");
        std::fs::write(folder.0.join("one.recording"), "").unwrap();
        let env = Env {
            say: Say::uncolored(Form::Lines),
            home: Home::in_folder(&folder.0),
            here: folder.0.clone(),
            package: None,
            confined: None,
        };
        let read = |line: &str| {
            let words: Vec<String> = line.split(' ').map(String::from).collect();
            let (_, given) = cli::read(COMMANDS, &words).unwrap();
            begins(&env, &given).map_err(|why| why.message)
        };
        let recording = folder.0.join("one.recording");
        assert_eq!(
            read("replay one.recording --to 12").unwrap(),
            Begins { recording: recording.clone(), to: Some(12) }
        );
        assert_eq!(read("replay one.recording").unwrap(), Begins { recording, to: None });
        assert_eq!(read("replay").unwrap_err(), "FILE, the recording, is missing");
        assert!(read("replay two.recording").unwrap_err().starts_with("there is no recording "));
        let why = read("replay one.recording --to 0").unwrap_err();
        assert_eq!(why, "`0` is no step: they count from 1");
    }
}
