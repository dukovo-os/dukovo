// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd(8) for the rows that have a desktop: the taskbar, the Super
//! menu and the other panels over the rows' window server. The other rows
//! have none, so that an app's count is the app's.
//!
//! The window server has it while its settings say `session.shell`, and
//! starts `speed-desktop`, whose home folder is new for each row and whose
//! person has the apps of `apps.rs` and the notifications of `notices.rs`.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dukui_speed::{files, places};
use serde_json::json;
use sysapi::time::monotonic_ns;

use crate::apps;
use crate::frames::Listener;
use crate::machine;
use crate::notices;
use crate::settings::Settings;

/// The desktop's program, beside the apps.
pub const PROGRAM: &str = "speed-desktop";

/// What tells the window server which program is its desktop.
pub const PROGRAM_IS: &str = "WINDOWD_TEST_DESKTOPD";

/// How long the desktop may take to start or to end. The window server
/// starts it three times in a minute at the most.
const PATIENCE: Duration = Duration::from_mins(2);

/// Between two looks for it.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// A desktop that has drawn itself takes no CPU time for this long.
const AT_REST: Duration = Duration::from_secs(1);

/// The part of the window server's settings that has the desktop.
const PART: &str = "session";

/// The settings' part [`PART`] with the desktop or without it.
pub fn part(shown: bool) -> (&'static str, serde_json::Value) {
    (PART, json!({ "shell": shown }))
}

/// A desktop that runs, which [`end`](Shell::end) ends.
#[derive(Debug)]
pub struct Shell {
    /// The process of the desktop.
    pub process: u32,
    /// When the window server was told to start it.
    pub began: u64,
    /// Where it tells its frames, when they are timed.
    pub frames: Option<Listener>,
    program: PathBuf,
    /// Has the desktop as long as it is kept.
    settings: Settings,
}

/// What the desktops of the rows need that is there once for all.
#[derive(Debug, Default)]
pub struct Person {
    /// Whether the services answer that tell of their apps and of their
    /// notifications.
    served: bool,
    /// How many files lie on their desktop when it starts.
    pub files: u32,
}

/// The path or the words `name` holds in the environment.
fn env(name: &str) -> Result<OsString, String> {
    std::env::var_os(name).ok_or_else(|| format!("{name} is not set: the row needs `desktop`"))
}

impl Person {
    /// Starts the desktop over the window server whose first process is
    /// `server`, for a person who has used it before, and waits until its
    /// process is there. With `timed` it tells its frames.
    ///
    /// # Errors
    ///
    /// When it does not start.
    pub fn show_desktop(&mut self, server: u32, timed: bool) -> Result<Shell, String> {
        let program = PathBuf::from(env(PROGRAM_IS)?);
        let home = PathBuf::from(env("HOME")?);
        if !self.served {
            apps::serve(&places::apps(&home), home.join("icons"))?;
            notices::serve(&places::notifyd(&home))?;
            self.served = true;
        }
        let person = places::person(&home);
        let failed = |why: std::io::Error| format!("{}: {why}", person.display());
        if person.exists() {
            fs::remove_dir_all(&person).map_err(failed)?;
        }
        fs::create_dir(&person).map_err(failed)?;
        // The notice of the first time would lie over what the rows look at.
        desktopd::first_time::shown(&person).map_err(failed)?;
        files::fill(&person.join("Desktop"), self.files).map_err(failed)?;
        let frames = timed.then(|| Listener::at(places::frames(&home))).transpose()?;
        let settings = Settings::new(server)?;
        let (part, shown) = part(true);
        let began = monotonic_ns();
        settings.set(part, shown)?;
        let process =
            wait_for("did not start", || Ok(machine::running(&program)?.first().copied()))?;
        Ok(Shell { process, began, frames, program, settings })
    }
}

impl Shell {
    /// Waits until the desktop has done what it had to.
    ///
    /// # Errors
    ///
    /// When it ended, or is never done.
    pub fn wait_at_rest(&self) -> Result<(), String> {
        let mut before = machine::status(self.process)?.cpu;
        wait_for("does not come to rest", || {
            std::thread::sleep(AT_REST);
            let now = machine::status(self.process)?.cpu;
            let rests = std::mem::replace(&mut before, now) == now;
            Ok(rests.then_some(()))
        })
    }

    /// Ends the desktop, and waits until its process has.
    ///
    /// # Errors
    ///
    /// When it does not end.
    pub fn end(self) -> Result<(), String> {
        let Shell { program, settings, .. } = self;
        drop(settings);
        wait_for("did not end", || Ok(machine::running(&program)?.is_empty().then_some(())))
    }
}

/// What `look` finds of the desktop, which otherwise `failed`.
fn wait_for<T>(
    failed: &str,
    mut look: impl FnMut() -> Result<Option<T>, String>,
) -> Result<T, String> {
    let until = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = look()? {
            return Ok(found);
        }
        if Instant::now() >= until {
            return Err(format!("the desktop {failed} in {PATIENCE:?}"));
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// The desktop's program in the folder `apps`.
pub fn program(apps: &Path) -> PathBuf {
    apps.join(PROGRAM)
}
