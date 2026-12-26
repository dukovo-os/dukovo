// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A call that builds the project, as the server sees it: a program of its
//! own, `dukovo mcp work`, with a folder of its own below the project's
//! folder for builds.
//!
//! The program is told what to do on its standard input, which stays open
//! for as long as the client waits. When it closes, because the client
//! canceled the call or the server is gone, however it went, the program
//! ends all that it started and itself ([`super::work`]).
//!
//! The environment holds Cargo to what is on this computer, and has it
//! write a lock of its own in place of the project's. What the tests and the
//! previews keep for a while goes to the call's folder too.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{fs, thread};

use app_build::{Context, Error, Result};
use serde::{Deserialize, Serialize};

use super::tools::Asked;
use crate::outside::{add_line, each_line, workspace_of};
use crate::packages;
use crate::say::printable_code;

/// How many bytes are kept of the start of an answer's text, and as many of
/// its end: an answer is of 64 KiB at most, which holds the first errors of
/// any build, and what came of it.
pub const ANSWER_KEPT: usize = 32 * 1024;
/// The largest picture that is given: a window of many screens' size.
const PICTURE_MOST: u64 = 16 << 20;
/// How often the program is asked whether it has ended.
const ASKED_EVERY: Duration = Duration::from_millis(50);
/// How long it may take to end what it started, once nobody waits for it.
/// It is ended from here after that.
const ENDING_MOST: Duration = Duration::from_secs(5);
/// How long its last words may take to come once it has ended. A program
/// that a test left behind may hold the pipe for as long as it runs.
const LAST_WORDS_MOST: Duration = Duration::from_secs(1);

/// What a call's program tells the server.
#[derive(Debug)]
pub enum Told {
    /// What Cargo is at.
    Doing(String),
    /// It has ended, and all is cleared away.
    Ended(Ended),
}

/// What came of a call.
#[derive(Debug)]
pub struct Ended {
    /// Whether it ended well.
    pub good: bool,
    /// What was said, of which the middle may be left out.
    pub said: String,
    /// The picture that was asked for.
    pub picture: Option<Vec<u8>>,
}

/// What the program is told to do, as one line of JSON.
#[derive(Debug, Serialize, Deserialize)]
pub struct Order {
    /// What the client asks.
    pub asked: Asked,
    /// The file to write a picture to.
    pub picture: PathBuf,
}

/// A call's program. To drop this is to cancel it.
pub struct Job {
    _open: ChildStdin,
    _waits: Sender<()>,
}

impl Job {
    /// Starts the program that does what is `asked` of the app in the folder
    /// `project`. `tell` hears of it from another thread, last that it has
    /// ended.
    ///
    /// # Errors
    ///
    /// If the program cannot be started, or has no folder to work in.
    pub fn start(
        project: &Path,
        asked: Asked,
        tell: impl Fn(Told) + Clone + Send + 'static,
    ) -> Result<Job> {
        let starting = || "starting the program that builds the app".to_string();
        let place = Place::new(project, std::env::var_os("CARGO_TARGET_DIR"))?;
        let mut worker = command(project, &place)?;
        let (from_worker, output) = std::io::pipe().context(starting)?;
        worker.stdin(Stdio::piped()).stdout(output.try_clone().context(starting)?).stderr(output);
        app_watch::in_a_group(&mut worker);
        let mut child = worker.spawn().context(starting)?;
        // It holds the pipe's other end, which would never close.
        drop(worker);
        let mut open = child.stdin.take().ok_or_else(|| Error::new(starting()))?;
        let order = Order { asked, picture: place.picture() };
        let order = serde_json::to_string(&order).context(starting)?;
        writeln!(open, "{order}").context(starting)?;

        let said = Arc::new(Mutex::new(String::new()));
        let (heard, is_heard) = mpsc::channel();
        let (saying, doing) = (Arc::clone(&said), tell.clone());
        thread::spawn(move || {
            // What cannot be read is as what was not said.
            let _ = each_line(from_worker, |line| hear(line, &saying, &doing));
            // The one that waits for it may be gone.
            let _ = heard.send(());
        });
        let (waits, waited_for) = mpsc::channel();
        thread::spawn(move || {
            let status = wait(child, &waited_for);
            let _ = is_heard.recv_timeout(LAST_WORDS_MOST);
            let said = said.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let picture = picture(&place.picture());
            // The next call may begin once this one is cleared away.
            drop(place);
            let good = status.is_some_and(|status| status.success());
            tell(Told::Ended(Ended { good, said, picture }));
        });
        Ok(Job { _open: open, _waits: waits })
    }
}

/// Takes in a line that the program or one that it started wrote.
fn hear(line: &str, said: &Mutex<String>, doing: &impl Fn(Told)) {
    let line = printable_code(line);
    if app_watch::is_progress(&line) {
        doing(Told::Doing(line.trim().to_string()));
    } else {
        let mut said = said.lock().unwrap_or_else(PoisonError::into_inner);
        add_line(&mut said, &line, ANSWER_KEPT);
    }
}

/// Waits until `child` has ended. When nobody waits for it any more, which
/// closes `waited_for`, it ends itself, and is ended here if it does not.
fn wait(mut child: Child, waited_for: &Receiver<()>) -> Option<ExitStatus> {
    let mut canceled: Option<Instant> = None;
    loop {
        if let Some(status) = child.try_wait().ok()? {
            return Some(status);
        }
        if canceled.is_some_and(|since| since.elapsed() > ENDING_MOST) {
            app_watch::end(&mut child);
            return child.wait().ok();
        }
        if canceled.is_some() {
            thread::sleep(ASKED_EVERY);
        } else if waited_for.recv_timeout(ASKED_EVERY) == Err(RecvTimeoutError::Disconnected) {
            canceled = Some(Instant::now());
        }
    }
}

/// The bytes of the picture `file`, if one was made and is not too large.
fn picture(file: &Path) -> Option<Vec<u8>> {
    let size = fs::metadata(file).ok()?.len();
    (size <= PICTURE_MOST).then(|| fs::read(file).ok()).flatten()
}

/// This program, as it does the work of a call in `place` on the app in
/// `project`.
fn command(project: &Path, place: &Place) -> Result<Command> {
    let me = packages::program().context(|| "finding this program".to_string())?;
    let mut cmd = Command::new(me);
    cmd.args(["mcp", "work"]).current_dir(project);
    for name in ["TMPDIR", "TMP", "TEMP"] {
        cmd.env(name, place.temporary());
    }
    let (no_install, no) = app_build::toolchain::NO_INSTALL;
    cmd.env("CARGO_RESOLVER_LOCKFILE_PATH", place.lock())
        .env("CARGO_NET_OFFLINE", "true")
        // What Cargo has kept from the network is not thinned out either.
        .env("CARGO_CACHE_AUTO_CLEAN_FREQUENCY", "never")
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_TERM_PROGRESS_WHEN", "never")
        .env("NO_COLOR", "1")
        .env(no_install, no)
        // The first says that everything is agreed to, and with the second
        // the tests take what they draw for what they should.
        .env_remove("CI")
        .env_remove("DUKUI_BLESS");
    Ok(cmd)
}

/// A call's folder, which goes with this.
#[derive(Debug)]
struct Place(PathBuf);

impl Place {
    /// An empty folder below the folder for builds of the app in `project`,
    /// with a copy of its `Cargo.lock`. The builds go to `elsewhere` where
    /// the person has said so.
    fn new(project: &Path, elsewhere: Option<OsString>) -> Result<Place> {
        let workspace = workspace_of(project).unwrap_or_else(|| project.to_path_buf());
        let builds = match elsewhere.filter(|set| !set.is_empty()) {
            Some(set) => project.join(set),
            None => workspace.join("target"),
        };
        // Two servers may be at work for one project.
        let place = Place(builds.join("dukovo").join("mcp").join(std::process::id().to_string()));
        let making = || format!("making {}", place.0.display());
        if place.0.exists() {
            // One was ended before it could take its folder away.
            fs::remove_dir_all(&place.0).context(making)?;
        }
        fs::create_dir_all(place.temporary()).context(making)?;
        let lock = workspace.join("Cargo.lock");
        if lock.is_file() {
            fs::copy(&lock, place.lock()).context(|| format!("copying {}", lock.display()))?;
        }
        Ok(place)
    }

    fn lock(&self) -> PathBuf {
        self.0.join("Cargo.lock")
    }

    fn temporary(&self) -> PathBuf {
        self.0.join("tmp")
    }

    fn picture(&self) -> PathBuf {
        self.0.join("picture.png")
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // What stays is taken away before the next call.
        let _ = fs::remove_dir_all(&self.0);
        if let Some(all) = self.0.parent() {
            // It stays while another server has a folder in it.
            let _ = fs::remove_dir(all);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;

    #[test]
    fn a_call_s_folder_is_empty_at_first_and_gone_at_the_end() {
        let project = Scratch::new("mcp-place");
        project.write("Cargo.toml", "[workspace]\n");
        project.write("Cargo.lock", "version = 4\n");
        project.write("app/Cargo.toml", "[package]\n");
        let app = project.0.join("app");
        let left = Place::new(&app, None).unwrap();
        fs::write(left.picture(), "old").unwrap();
        let folder = left.0.clone();
        std::mem::forget(left);
        let place = Place::new(&app, Some("".into())).unwrap();
        assert!(!place.picture().exists() && place.temporary().is_dir());
        assert!(place.0.starts_with(project.0.join("target")) && place.0 == folder);
        assert_eq!(fs::read_to_string(place.lock()).unwrap(), "version = 4\n");
        drop(place);
        assert!(!project.0.join("target/dukovo/mcp").exists());
        assert!(project.0.join("target/dukovo").exists());
    }

    #[test]
    fn a_call_s_folder_is_where_the_person_has_builds_go() {
        let project = Scratch::new("mcp-elsewhere");
        project.write("Cargo.toml", "[package]\n[workspace]\n");
        let elsewhere = project.0.join("builds");
        let place = Place::new(&project.0, Some(elsewhere.clone().into())).unwrap();
        assert!(place.0.starts_with(&elsewhere), "{place:?}");
        let place = Place::new(&project.0, Some("near".into())).unwrap();
        assert!(place.0.starts_with(project.0.join("near")), "{place:?}");
    }

    #[test]
    fn a_picture_that_is_too_large_is_none() {
        let folder = Scratch::new("mcp-picture");
        let file = folder.0.join("picture.png");
        assert_eq!(picture(&file), None);
        fs::write(&file, "png").unwrap();
        assert_eq!(picture(&file).as_deref(), Some(&b"png"[..]));
        fs::File::create(&file).unwrap().set_len(PICTURE_MOST + 1).unwrap();
        assert_eq!(picture(&file), None);
    }

    #[test]
    fn what_cargo_does_is_told_and_what_it_says_is_kept() {
        let said = Mutex::new(String::new());
        let told = Mutex::new(Vec::new());
        let doing = |what: Told| told.lock().unwrap().push(format!("{what:?}"));
        for line in ["   Compiling notes v0.1.0", "error: \x1b[31mno\x1b[0m", "\tlet x;"] {
            hear(line, &said, &doing);
        }
        assert_eq!(*said.lock().unwrap(), "error:  [31mno [0m\n\tlet x;\n");
        assert_eq!(*told.lock().unwrap(), ["Doing(\"Compiling notes v0.1.0\")"]);
    }
}
