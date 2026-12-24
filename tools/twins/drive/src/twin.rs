// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A twin that runs: how each toolkit's is started, the `TWIN` lines it
//! writes, and its processes. The twins and their lines are
//! `tools/twins/{gtk,qt,electron}`'s.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use sysapi::time::monotonic_ns;

use crate::procs;

/// Where the twins and Electron are in the tree `ob twins` puts together.
const GTK: &str = "/usr/bin/twin-gtk";
const QT: &str = "/usr/bin/twin-qt";
const ELECTRON: &str = "/usr/lib/electron/electron";
const ELECTRON_APP: &str = "/usr/share/twins/electron";

/// How much of a failed twin's standard error is shown.
const ERRORS_SHOWN: usize = 8;

/// A toolkit the twins are written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toolkit {
    Gtk,
    Qt,
    Electron,
}

impl Toolkit {
    pub const ALL: [Toolkit; 3] = [Toolkit::Gtk, Toolkit::Qt, Toolkit::Electron];

    pub fn name(self) -> &'static str {
        match self {
            Toolkit::Gtk => "gtk",
            Toolkit::Qt => "qt",
            Toolkit::Electron => "electron",
        }
    }

    /// The command that starts the twin's app `args` (its name, and a file
    /// for the editor) with its drawing on the CPU.
    fn command(self, args: &[&str]) -> Command {
        let mut command = match self {
            Toolkit::Gtk => {
                let mut command = Command::new(GTK);
                command.env("GSK_RENDERER", "cairo");
                command
            }
            Toolkit::Qt => {
                let mut command = Command::new(QT);
                command.env("QT_QPA_PLATFORM", "wayland");
                command
            }
            Toolkit::Electron => {
                let mut command = Command::new(ELECTRON);
                command.args([
                    "--ozone-platform=wayland",
                    "--disable-gpu",
                    "--no-sandbox",
                    ELECTRON_APP,
                ]);
                command
            }
        };
        command.args(args);
        command
    }
}

/// A line a twin writes for whatever drives it.
#[derive(Debug, PartialEq, Eq)]
pub enum Said {
    /// A window has its first content laid out.
    Ready(u32),
    /// Where a thing is, in its window's surface.
    Place { window: u32, name: String, x: i32, y: i32 },
}

/// What `line` says, or `None` for any other line.
pub fn said(line: &str) -> Option<Said> {
    let mut words = line.split(' ');
    if words.next()? != "TWIN" {
        return None;
    }
    let kind = words.next()?;
    let window = words.next()?.parse().ok()?;
    let said = match kind {
        "ready" => Said::Ready(window),
        "place" => {
            let name = words.next()?.to_owned();
            let x = words.next()?.parse().ok()?;
            let y = words.next()?.parse().ok()?;
            Said::Place { window, name, x, y }
        }
        _ => return None,
    };
    words.next().is_none().then_some(said)
}

/// A twin that runs, ended with all its processes when this is dropped.
#[derive(Debug)]
pub struct Twin {
    child: Child,
    /// The twin's lines, with the time each was read.
    lines: Receiver<(u64, String)>,
    places: Vec<(u32, String, i32, i32)>,
    errors: PathBuf,
}

impl Twin {
    /// Starts `toolkit`'s twin with `args` in the home folder `home`, which
    /// is made, against the window server at `display`.
    pub fn start(
        toolkit: Toolkit,
        args: &[&str],
        home: &Path,
        display: &Path,
    ) -> Result<Twin, String> {
        let failed = |why: std::io::Error| format!("{}: {why}", home.display());
        std::fs::create_dir_all(home.join("config")).map_err(failed)?;
        let errors = home.join("stderr");
        let mut command = toolkit.command(args);
        // What the toolkit's command sets, which `env_clear` drops.
        let own = command_env(&command);
        command
            .env_clear()
            .envs(own)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_RUNTIME_DIR", crate::desk::RUNTIME)
            .env("WAYLAND_DISPLAY", display)
            .env("PATH", "/usr/bin")
            .env("LANG", "C.UTF-8")
            // There is no session bus and no accessibility bus to ask.
            .env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
            .env("NO_AT_BRIDGE", "1")
            .env("GTK_A11Y", "none")
            .current_dir(home)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(File::create(&errors).map_err(failed)?);
        let program = command.get_program().to_string_lossy().into_owned();
        let mut child = command.spawn().map_err(|why| format!("cannot run {program}: {why}"))?;
        let (send, lines) = mpsc::channel();
        let out = child.stdout.take().ok_or("the twin has no standard output")?;
        let reader = std::thread::Builder::new().name("twin's lines".into());
        reader
            .spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if send.send((monotonic_ns(), line)).is_err() {
                        break;
                    }
                }
            })
            .map_err(failed)?;
        Ok(Twin { child, lines, places: Vec::new(), errors })
    }

    /// The twin's first process, which leads its process group.
    pub fn leader(&self) -> u32 {
        self.child.id()
    }

    /// Fails when the twin's first process has ended.
    pub fn alive(&mut self) -> Result<(), String> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(format!("the twin ended: {status}")),
            Err(why) => Err(format!("the twin cannot be asked after: {why}")),
        }
    }

    /// Waits for `TWIN ready window`, keeping the places said on the way,
    /// and gives when the line was read.
    pub fn ready(&mut self, window: u32, patience: Duration) -> Result<u64, String> {
        let until = Instant::now() + patience;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok((at, line)) => match said(&line) {
                    Some(Said::Ready(ready)) if ready == window => return Ok(at),
                    Some(Said::Place { window, name, x, y }) => {
                        self.places.push((window, name, x, y));
                    }
                    _ => {}
                },
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("the twin wrote no `TWIN ready {window}` in {patience:?}"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("the twin ended before `TWIN ready {window}`"));
                }
            }
        }
    }

    /// Where `name` is in the surface of `window`.
    pub fn place(&self, window: u32, name: &str) -> Result<(f64, f64), String> {
        let found = self.places.iter().find(|place| place.0 == window && place.1 == name);
        let (.., x, y) = found.ok_or(format!("the twin said no place for `{name}`"))?;
        Ok((f64::from(*x), f64::from(*y)))
    }

    /// The last lines of the twin's standard error.
    pub fn errors(&self) -> Vec<String> {
        let text = std::fs::read_to_string(&self.errors).unwrap_or_default();
        let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
        let last = lines.len().saturating_sub(ERRORS_SHOWN);
        lines[last..].iter().map(|&line| line.to_owned()).collect()
    }
}

/// What the command of a toolkit sets itself.
fn command_env(command: &Command) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    command.get_envs().filter_map(|(name, value)| Some((name.into(), value?.into()))).collect()
}

impl Drop for Twin {
    fn drop(&mut self) {
        for pid in procs::family(self.leader()).into_iter().rev() {
            if let Ok(pid) = pid.try_into() {
                // A process that ended since it was listed needs no signal.
                let _ = sysapi::process::kill(pid, libc::SIGKILL);
            }
        }
        // The leader is killed by the loop above; this waits for it.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_twins_lines_are_read_and_others_are_not() {
        assert_eq!(said("TWIN ready 2"), Some(Said::Ready(2)));
        assert_eq!(
            said("TWIN place 1 list 170 320"),
            Some(Said::Place { window: 1, name: "list".into(), x: 170, y: 320 })
        );
        for line in ["", "TWIN ready", "TWIN ready one", "TWIN ready 1 x", "TWIN gone 1", "ready 1"]
        {
            assert_eq!(said(line), None, "{line}");
        }
    }

    #[test]
    fn a_toolkits_command_draws_on_the_cpu() {
        let command = Toolkit::Gtk.command(&["counter"]);
        assert_eq!(command_env(&command), [("GSK_RENDERER".into(), "cairo".into())]);
        let electron = Toolkit::Electron.command(&["editor", "/tmp/a"]);
        let args: Vec<_> = electron.get_args().map(|arg| arg.to_string_lossy()).collect();
        assert!(args.contains(&"--disable-gpu".into()));
        assert_eq!(args[args.len() - 3..], [ELECTRON_APP, "editor", "/tmp/a"]);
    }
}
