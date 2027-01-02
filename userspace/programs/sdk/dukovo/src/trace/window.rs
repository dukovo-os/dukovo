// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window of a trace: `dukovo-trace`, a program of its own as that of
//! the previews is ([`packages::of_window`]). It closes when its input ends,
//! and asks on its output to have the app traced again.

use std::io::{self, BufReader};
use std::path::PathBuf;
use std::process::{ChildStdin, Command as Process, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use app_build::bundle::Bundle;
use app_build::{Context, Error, Result};
use dukui_host::report::RESOURCES;
use serde::Serialize;
use trace_model::window::{Asked, Opening, Told, next, write};

use super::Taken;
use crate::packages::{self, Part};
use crate::{Env, machine, work};

/// The window's program.
const WINDOW: &str = "dukovo-trace";
/// The exit code after a second Ctrl+C: 128 and SIGINT's number, as a shell
/// says it.
const INTERRUPTED: i32 = 130;

/// All a window takes that is not in the trace.
#[derive(Debug)]
pub struct Ready {
    /// Its program.
    pub program: PathBuf,
    /// The folder with Dukovo's fonts, icons and time zones.
    pub resources: PathBuf,
}

/// Fetches what the window takes, of the SDK of the project at hand, or of
/// the one the person chose where there is none.
///
/// # Errors
///
/// If something is missing and cannot be fetched.
pub fn ready(env: &Env) -> Result<Ready> {
    let sdk = match work::app_folder(env) {
        Ok(folder) => Bundle::read(&folder)?.sdk,
        Err(_) => packages::chosen(env)?,
    };
    let resources = packages::need(env, &sdk, &[Part::Dev])?.join(Part::Dev.name());
    Ok(Ready { program: packages::of_window(env, WINDOW)?, resources })
}

/// Traces the app again.
pub type Again<'a> = &'a mut dyn FnMut() -> Result<Taken>;

/// The window's input, which is closed to close it.
type Input = Arc<Mutex<Option<ChildStdin>>>;

/// Shows `taken` in the window until that is closed. `again` is there for a
/// trace that can be made once more.
///
/// # Errors
///
/// If the window's program cannot be run or ends badly.
pub fn show(env: &Env, ready: &Ready, taken: Taken, mut again: Option<Again<'_>>) -> Result<()> {
    let Ready { program, resources } = ready;
    let starting = || format!("starting {}", program.display());
    let opening = Opening {
        trace: taken.file,
        project: taken.project,
        again: again.is_some(),
        data: env.home.config().join("trace"),
    };
    // A window takes the room of the trace itself.
    drop(taken.trace);

    let mut window = Process::new(program);
    window.stdin(Stdio::piped()).stdout(Stdio::piped()).env(RESOURCES, resources);
    crate::preview::fetches_pictures(&mut window);
    app_watch::in_a_group(&mut window);
    let mut window = window.spawn().context(starting)?;
    let mut asks = window.stdout.take().map(BufReader::new);
    let input: Input = Arc::new(Mutex::new(window.stdin.take()));
    tell(&input, &opening).context(starting)?;
    env.say.done("opening", "the window of the trace, which Ctrl+C closes");
    close_at_ctrl_c(&input);
    while let Some(Ok(Some(Asked::Again))) = asks.as_mut().map(next) {
        let Some(again) = &mut again else { break };
        let told = match again() {
            Ok(taken) => Told::Traced(taken.file),
            Err(why) => {
                env.say.error(&why);
                Told::Failed(why.message)
            }
        };
        // The run heard Ctrl+C meanwhile.
        close_at_ctrl_c(&input);
        if tell(&input, &told).is_err() {
            break;
        }
    }
    // One that says what nobody understands would wait for an answer.
    drop(input.lock().unwrap_or_else(PoisonError::into_inner).take());
    let ended = window.wait().context(starting)?;
    if ended.success() { Ok(()) } else { Err(Error::new(format!("the window ended: {ended}"))) }
}

/// Has Ctrl+C close the window whose input is `input`, until something else
/// hears it.
fn close_at_ctrl_c(input: &Input) {
    let (input, mut pressed) = (Arc::clone(input), machine::ctrl_c());
    thread::spawn(move || {
        if pressed.blocking_recv().is_none() {
            return;
        }
        drop(input.lock().unwrap_or_else(PoisonError::into_inner).take());
        // It does not close.
        if pressed.blocking_recv().is_some() {
            std::process::exit(INTERRUPTED);
        }
    });
}

/// Writes `said` to the window, if its input is still open.
fn tell(input: &Input, said: &impl Serialize) -> io::Result<()> {
    match &mut *input.lock().unwrap_or_else(PoisonError::into_inner) {
        Some(input) => write(said, input),
        None => Err(io::ErrorKind::BrokenPipe.into()),
    }
}
