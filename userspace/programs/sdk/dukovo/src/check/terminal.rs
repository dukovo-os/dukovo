// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The other face of an app that works in a terminal (`terminal` of `[app]`,
//! dukovo-check(7)): its program is built for this computer and started with
//! no display and `--help`, as a person at a terminal starts it first. It
//! has to answer and end, and to open no window.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use app_build::{Context, Result};
use dukui_host::report::{MODE, NO_WINDOW, WINDOW_ASKED};

use super::{Finding, Level};
use crate::say::printable;
use crate::{Env, work};

/// The rule that an app which works in a terminal answers there.
const TERMINAL: &str = "terminal";
/// How long the app has to answer `--help` and end. It has nothing to wait
/// for, and a computer under load is slow to start a program.
const HELP_TIME: Duration = Duration::from_secs(20);
/// How long what it wrote is waited for once it has ended: a program it
/// started and that outlives it may hold on to its output.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// The most that is kept of what the app writes; the rest is read and left.
const KEPT: u64 = 64 << 10;
/// How often the app is looked at while it runs.
const LOOKS: Duration = Duration::from_millis(20);
/// The longest line of the app's that a finding quotes.
const QUOTED: usize = 200;

/// Builds the program of the app of `ready` and tries it with no display.
///
/// # Errors
///
/// If it does not build or cannot be started.
pub(super) fn look(env: &Env, ready: &work::Ready) -> Result<Option<Finding>> {
    let app = ready.followed();
    let features = app.cargo().dukui().map(|name| format!("{name}/preview"));
    let program = app.cargo().host_program(&features.unwrap_or_default())?;
    env.say.progress("starting the app with no display");
    let found = tried(&program, HELP_TIME);
    env.say.progress("");
    found
}

/// What is wrong with how `program` answers `--help` where there is no
/// display, if it has `time` to do so.
fn tried(program: &Path, time: Duration) -> Result<Option<Finding>> {
    let starting = || format!("starting {}", program.display());
    let mut command = Command::new(program);
    command
        .arg("--help")
        // An input that stays open and says nothing, so that a program that
        // reads it waits, and does not take its end for an answer.
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env(MODE, NO_WINDOW);
    for display in ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"] {
        command.env_remove(display);
    }
    app_watch::in_a_group(&mut command);
    let mut app = command.spawn().context(starting)?;
    let output = app.stdout.take().map(kept);
    let errors = app.stderr.take().map(kept);
    let ended = wait(&mut app, time).context(starting)?;
    // What it started ends with it, and lets go of its output.
    app_watch::end(&mut app);
    let text = |from: Option<Receiver<String>>| {
        from.and_then(|from| from.recv_timeout(LAST_WORDS).ok()).unwrap_or_default()
    };
    let (output, errors) = (text(output), text(errors));
    let wrong = if output.lines().any(|line| line == WINDOW_ASKED) {
        "opens a window".to_string()
    } else {
        match ended {
            None => format!("does not end within {} s", time.as_secs()),
            Some(status) if !status.success() => {
                let said = errors.lines().rfind(|line| !line.trim().is_empty());
                let said = said.map(|line| format!(": {}", printable(line, QUOTED)));
                format!("ends with {status}{}", said.unwrap_or_default())
            }
            Some(_) if output.trim().is_empty() => "says nothing".to_string(),
            Some(_) => return Ok(None),
        }
    };
    let what = format!("started with no display and `--help`, the app {wrong}");
    Ok(Some(Finding::new(Level::Error, TERMINAL, what).fixed_by(
        "Have `main` answer `--help` and end before anything else, and launch a window\n\
         only where `dukui::can_show_windows()` says one can open.",
    )))
}

/// How `app` ended, or none if it did not within `time`: it is then ended.
fn wait(app: &mut Child, time: Duration) -> std::io::Result<Option<ExitStatus>> {
    let until = Instant::now() + time;
    while Instant::now() < until {
        if let Some(status) = app.try_wait()? {
            return Ok(Some(status));
        }
        thread::sleep(LOOKS);
    }
    app_watch::end(app);
    app.wait()?;
    Ok(None)
}

/// Reads all of `from` on a thread of its own, so that the app never waits
/// for room to write, and gives the first of it once all is read.
fn kept(mut from: impl Read + Send + 'static) -> Receiver<String> {
    let (all, read) = mpsc::channel();
    thread::spawn(move || {
        let mut first = Vec::new();
        // What cannot be read is as what was not written.
        let _ = (&mut from).take(KEPT).read_to_end(&mut first);
        let _ = std::io::copy(&mut from, &mut std::io::sink());
        // Nobody may wait for it any longer.
        let _ = all.send(String::from_utf8_lossy(&first).into_owned());
    });
    read
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::outside::Scratch;

    #[test]
    fn a_terminal_app_answers_help_with_no_display_and_opens_no_window() {
        let folder = Scratch::new("check-terminal");
        let said = |script: &str| {
            folder.write("app", &format!("#!/bin/sh\n{script}\n"));
            let program = folder.0.join("app");
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let found = tried(&program, Duration::from_secs(2)).unwrap();
            found.map(|finding| finding.message)
        };
        let help = "[ \"$1\" = --help ] && [ -z \"$WAYLAND_DISPLAY$DISPLAY\" ]";
        assert_eq!(said(&format!("{help} && echo usage")), None);
        let with =
            |what: &str| Some(format!("started with no display and `--help`, the app {what}"));
        assert_eq!(said(&format!("echo '{WINDOW_ASKED}'; exit 1")), with("opens a window"));
        assert_eq!(said("true"), with("says nothing"));
        assert_eq!(said("read line"), with("does not end within 2 s"));
        assert_eq!(said("sleep 30 & sleep 30"), with("does not end within 2 s"));
        assert_eq!(said("echo 'no board' >&2; exit 3"), with("ends with exit status: 3: no board"));
    }
}
