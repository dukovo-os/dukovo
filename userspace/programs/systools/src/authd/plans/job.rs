// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The child of authd's that does a plan which an administrator allowed: it
//! runs the plan's commands one after another, and says what came of them. In
//! between it hears from authd whether it is to wait or to end ([`stopped`]).

use std::fs::File;
use std::io::{Read, Write as _};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

use file_work::administrator::{Came, PLAN_MAX, Plan};
use sysapi::fd::{self, Standard};
use sysapi::memory::is_sealed;

use super::super::file_service::clean;
use super::kinds::{self, COMMANDS};
use super::stopped;
use crate::args::{Arg, Args};
use crate::util::{self, Fail};

/// The option of authd that is the child's.
pub(in super::super) const OPTION: &str = "do-plan";

/// The word after it for a plan that an AI client began.
const CLIENTS: &str = "client";

/// The most characters of why a part was not done.
const WHY_MAX: usize = 300;

/// How authd starts the child, for a plan that an AI client began or not.
pub(super) fn argv(by_client: bool) -> Vec<Vec<u8>> {
    let mut argv = vec![b"authd".to_vec(), format!("--{OPTION}").into_bytes()];
    argv.extend(by_client.then(|| CLIENTS.into()));
    argv
}

/// Whether an AI client began the plan, by what follows [`OPTION`].
pub(super) fn by_client(args: &mut Args) -> Result<bool, Fail> {
    let mut by_client = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(word) if word == CLIENTS => by_client = true,
            arg => return Err(args.unknown(&arg)),
        }
    }
    Ok(by_client)
}

/// `authd --do-plan [client]`: does the plan on its standard input, which
/// authd sealed, and says on its standard output what came of it. With
/// `client`, an AI client began it, and it ends with authd ([`stopped`]).
pub(in super::super) fn does(args: &mut Args) -> Result<i32, Fail> {
    let by_client = by_client(args)?;
    let given = fd::take_standard(Standard::Input);
    let given = given.map_err(|err| util::failed(&"the plan", err))?;
    if !is_sealed(given.as_fd()) {
        return Err(util::fail(format!("--{OPTION} is for authd alone")));
    }
    let mut text = String::new();
    File::from(given)
        .take(PLAN_MAX as u64)
        .read_to_string(&mut text)
        .map_err(|err| util::failed(&"the plan", err))?;
    let plan: Plan = serde_json::from_str(&text).map_err(|err| util::fail(err.to_string()))?;
    let link = fd::take_standard(Standard::Output);
    let mut link = UnixStream::from(link.map_err(|err| util::failed(&"the connection", err))?);
    let came = parts(&plan, || stopped::goes_on(&mut link, by_client), run);
    let line = serde_json::to_string(&came).unwrap_or_default();
    // authd may have been started again meanwhile, and then nobody hears it.
    let _ = writeln!(link, "{line}");
    Ok(i32::from(came != Came::Done))
}

/// Has the commands of `plan` run by `run`, up to the first that fails or
/// that is not to be done any more, as `goes_on` says before each.
pub(super) fn parts(
    plan: &Plan,
    mut goes_on: impl FnMut() -> bool,
    mut run: impl FnMut(&[String]) -> Result<(), String>,
) -> Came {
    let commands = match kinds::look(plan, "", |_| None) {
        Ok(look) => look.commands,
        Err(refused) => return Came::Failed { after: 0, why: refused.write() },
    };
    for (after, command) in commands.iter().enumerate() {
        if !goes_on() {
            return Came::Failed { after, why: stopped::WHY.to_owned() };
        }
        if let Err(why) = run(command) {
            return Came::Failed { after, why: clean(&why, WHY_MAX) };
        }
    }
    Came::Done
}

/// Runs `command`, one of the system's, and says why it failed in its own
/// words.
fn run(command: &[String]) -> Result<(), String> {
    let (program, arguments) = command.split_first().ok_or("no command")?;
    let mut run = Command::new(format!("{COMMANDS}/{program}"));
    run.args(arguments).stdin(Stdio::null()).stdout(Stdio::null());
    let done = run.output().map_err(|err| util::strip_os_error(&err))?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr);
    let line = said.lines().map(str::trim).find(|line| !line.is_empty());
    Err(line.map_or_else(|| format!("{program} failed: {}", done.status), str::to_owned))
}
