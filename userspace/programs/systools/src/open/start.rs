// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Starting the app that opens something.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use file_work::apps::{Start, With};
use launchers::openers::Opener;

use super::Screen;
use crate::util;

const ATLAS: &str = "/system/commands/atlas";
const BUNDLE: &str = "/system/commands/bundle";
const TERMINAL: &str = "/system/commands/terminal";

/// How long a program that ends at once is watched, for its failure to be
/// said.
const AT_ONCE: Duration = Duration::from_millis(300);

/// An app to be started.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Starts {
    /// What it is called.
    name: String,
    what: What,
    terminal: bool,
    /// What it opens: whole paths and links, none of which can be taken for
    /// an option.
    things: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum What {
    Atlas,
    App(With),
}

impl Starts {
    /// Atlas, with `folders`.
    pub(super) fn atlas(folders: Vec<String>) -> Starts {
        Starts { name: "Atlas".into(), what: What::Atlas, terminal: false, things: folders }
    }

    /// `opener`, with `things` that no one has to hand it.
    pub(super) fn app(opener: &Opener, things: Vec<String>) -> Starts {
        let (name, terminal) = (opener.name.clone(), opener.terminal);
        Starts { name, what: What::App(With::of(&opener.launcher)), terminal, things }
    }

    /// The app that docd handed files to.
    pub(super) fn handed(start: Start) -> Starts {
        let Start { with, name, terminal, files, asked: _ } = start;
        Starts { name, what: What::App(with), terminal, things: files }
    }

    /// The command that runs it, whose first word is the program.
    fn words(&self) -> Result<Vec<String>, String> {
        let mut words = match &self.what {
            What::Atlas => vec![ATLAS.to_owned()],
            What::App(With { app, launcher: Some(launcher) }) => {
                [BUNDLE, "run", "--launcher", launcher, app].map(str::to_owned).to_vec()
            }
            What::App(With { app, launcher: None }) => {
                let own = launchers::system_launcher(Path::new(launchers::DIR), app)?;
                [vec![own.program], own.arguments].concat()
            }
        };
        words.extend(self.things.iter().cloned());
        Ok(words)
    }

    /// Starts it, and with `wait` waits until it has ended. On a desktop a
    /// program of a terminal gets a window of its own; without one it runs in
    /// this terminal, which is waited for in any case.
    ///
    /// # Errors
    ///
    /// When it does not start, or ends at once and says that it failed.
    pub(super) fn start(&self, screen: Screen, wait: bool) -> Result<(), String> {
        let mut words = self.words()?;
        if screen == Screen::Desktop && self.terminal {
            words.insert(0, TERMINAL.to_owned());
        }
        let mut program = Command::new(&words[0]);
        program.args(&words[1..]);
        let here = wait || screen != Screen::Desktop;
        if !here {
            // It goes on when this terminal closes.
            program.process_group(0);
            program.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        }
        let failed = |why: String| format!("{} did not start: {why}", self.name);
        let mut child = program.spawn().map_err(|e| failed(util::strip_os_error(&e)))?;
        let status = if here { child.wait().map(Some) } else { ends_at_once(&mut child) };
        match status {
            Ok(Some(status)) if !status.success() => Err(ended(&self.name, status)),
            Ok(_) => Ok(()),
            Err(e) => Err(failed(util::strip_os_error(&e))),
        }
    }
}

/// How `child` ended, if it does within [`AT_ONCE`].
fn ends_at_once(child: &mut Child) -> std::io::Result<Option<ExitStatus>> {
    let until = Instant::now() + AT_ONCE;
    loop {
        let status = child.try_wait()?;
        if status.is_some() || Instant::now() >= until {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ended(name: &str, status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("{name} ended with status {code}"),
        None => format!("{name} was ended"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_started_as_its_bundle_and_with_whole_paths() {
        let start = Start {
            with: With { app: "org.example.notes".into(), launcher: Some("main".into()) },
            name: "Notes".into(),
            terminal: false,
            files: vec!["/documents/3/a b.txt".into()],
            asked: None,
        };
        assert_eq!(
            Starts::handed(start).words().unwrap(),
            [BUNDLE, "run", "--launcher", "main", "org.example.notes", "/documents/3/a b.txt"]
        );
        let atlas = Starts::atlas(vec!["/users/dana".into(), "/tmp".into()]);
        assert_eq!(atlas.words().unwrap(), [ATLAS, "/users/dana", "/tmp"]);
    }

    #[test]
    fn what_ends_at_once_with_an_error_did_not_open_anything() {
        let run = |words: &str| Command::new("/bin/sh").args(["-c", words]).spawn().unwrap();
        let ends = |words: &str| ends_at_once(&mut run(words)).unwrap();
        assert_eq!(ended("Notes", ends("exit 7").unwrap()), "Notes ended with status 7");
        assert!(ends("true").unwrap().success());
        let mut runs_on = run("exec sleep 5");
        assert_eq!(ends_at_once(&mut runs_on).unwrap(), None);
        runs_on.kill().unwrap();
        assert_eq!(ended("Notes", runs_on.wait().unwrap()), "Notes was ended");
    }
}
