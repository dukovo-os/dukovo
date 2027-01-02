// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app offers scripts and AI clients, kept in its `commands/` folder
//! as its code declares it (dukui-commands(5)).
//!
//! The bundle's manifest is made from the folder, and a review sees there
//! what a change does to the app's interface. Tests that DukUI's derives
//! write compare it with the code, and write it when they are asked to. Who
//! adds a command and runs or packs the app may not have run the tests, and
//! the command would be missing from what the app offers. So `dukovo` runs
//! those tests itself.
//!
//! It does so when it has to: the program that was built holds a hash of how
//! each part is declared ([`Facts::offers`]), and those of the time the
//! folder was last right are kept among the builds. A run does not wait for
//! the tests ([`behind`]); what is packed does ([`before_packing`]), as does
//! a command that the folder's own errors would stop, and a job packs nothing
//! whose folder in the repository is of another code.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use app_build::facts::{self, Facts};
use app_build::project::Project;
use app_build::{Context, Error, Result};
use dkv::actions::COMMANDS;
use sha2::{Digest, Sha256};

use crate::Env;
use crate::check;
use crate::hash;
use crate::pack::Staged;
use crate::say::{self, Tone, printable};
use crate::work::{self, Ready};

/// How the file among the builds begins that says of which code an app's
/// folder is; the app's ID ends it, since the apps of a workspace share the
/// builds.
const NOTE: &str = "commands-of";
/// How the names of the tests begin that compare the folder with the code.
const TESTS: &str = "commands_folder_holds_";
/// The variable that has them write it, and leave the golden pictures alone.
const WRITES: (&str, &str) = ("DUKUI_COMMANDS", "write");
/// The most lines shown of why the folder could not be written.
const LINES_MOST: usize = 40;
/// The longest of them.
const LINE_MOST: usize = 400;

/// What an app's folder is, beside its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It was compared with this code.
    Right,
    /// It is as it was when this code first ran here, and was taken for
    /// right.
    Taken,
    /// It has the code's commands, and nothing says of which code it is, as
    /// in a repository that was just cloned.
    Unsure,
    /// It is of another code.
    Old,
}

/// The folder of an app and what the code says it should hold.
#[derive(Debug)]
struct Offered {
    folder: PathBuf,
    note: PathBuf,
    /// The hash of what the code declares.
    declared: String,
    /// Whether the folder has each command of the code.
    has_all: bool,
    /// How many command groups the code has, each with a test that compares
    /// it.
    groups: usize,
    /// The line of the note that names the very program that was built, for
    /// an app with pages in Settings about to be packed.
    program: Option<String>,
}

impl Offered {
    /// What the program that `facts` are of offers, for the app `project`
    /// whose builds are in `builds`. None for one that offers nothing.
    fn of(project: &Project, builds: &Path, facts: &Facts) -> Result<Option<Offered>> {
        let Some(cargo) = &project.cargo else { return Ok(None) };
        let own = facts.offers.iter().filter(|((package, _), _)| *package == cargo.name);
        let parts: Vec<String> =
            own.map(|((_, part), declared)| format!("{part} {declared}\n")).collect();
        if parts.is_empty() {
            return Ok(None);
        }
        let known = check::folder_ids(&project.folder)?;
        let mut commands = facts.commands.iter().filter(|(package, _)| *package == cargo.name);
        // Another DukUI may write the same another way.
        let dukui = facts.dukui.as_deref().unwrap_or_default();
        Ok(Some(Offered {
            folder: project.folder.join(COMMANDS),
            note: builds.join(format!("{NOTE}-{}", project.bundle.id)),
            declared: digest(format!("{dukui}\n{}", parts.concat()).as_bytes()),
            has_all: commands.all(|(_, id)| known.contains(id)),
            groups: parts.iter().filter(|part| part.starts_with("commands ")).count(),
            program: None,
        }))
    }

    /// The same for an app of `project` that is about to be packed as
    /// `program`. What a setting is at first is in the folder too, and comes
    /// from an `impl Default`, which no derive sees: only the tests of the
    /// very program say it.
    fn packed_as(mut self, project: &Project, program: &Path) -> Result<Offered> {
        if !project.bundle.settings.is_empty() {
            let bytes =
                std::fs::read(program).context(|| format!("reading {}", program.display()))?;
            self.program = Some(format!("{}\n", digest(&bytes)));
        }
        Ok(self)
    }

    fn state(&self) -> Result<State> {
        let Ok(note) = std::fs::read_to_string(&self.note) else {
            return Ok(if self.has_all { State::Unsure } else { State::Old });
        };
        let right = note
            .strip_prefix(&self.noted(State::Right)?)
            .is_some_and(|program| self.program.as_ref().is_none_or(|own| own == program));
        Ok(if right {
            State::Right
        } else if note == self.noted(State::Taken)? {
            State::Taken
        } else {
            State::Old
        })
    }

    /// What the note says of the folder as it is and the code as here.
    fn noted(&self, state: State) -> Result<String> {
        let folder = digest(&files(&self.folder)?.concat());
        Ok(format!("{state:?}\n{}\n{folder}\n", self.declared))
    }

    /// Refuses a run of the tests that did not compare each command group,
    /// whose output is `stdout`: Cargo succeeds with none at all.
    fn compared_all(&self, stdout: &[u8]) -> Result<()> {
        let said = String::from_utf8_lossy(stdout);
        let ran: BTreeSet<&str> = said
            .lines()
            .filter_map(|line| line.strip_prefix("test ")?.strip_suffix(" ... ok"))
            .filter(|name| name.contains(TESTS))
            .collect();
        if ran.len() >= self.groups {
            return Ok(());
        }
        Err(Error::new(format!(
            "commands/ was not compared with the code: the app has {} command groups, and {} of \
             their tests ran. A target with `test = false`, or a group that is compiled out of \
             tests, hides them.",
            self.groups,
            ran.len()
        )))
    }

    /// Writes down that the folder is `state` as it is.
    fn keep(&self, state: State) -> Result<()> {
        let program = self.program.as_deref().unwrap_or_default();
        std::fs::write(&self.note, self.noted(state)? + program)
            .context(|| format!("writing {}", self.note.display()))
    }
}

fn digest(bytes: &[u8]) -> String {
    hash::hex(&Sha256::digest(bytes))
}

/// The files of the folder, each with its name before what is in it.
fn files(folder: &Path) -> Result<Vec<Vec<u8>>> {
    let reading = || format!("reading {}", folder.display());
    let mut paths = Vec::new();
    match std::fs::read_dir(folder) {
        Ok(entries) => {
            for entry in entries {
                let path = entry.context(reading)?.path();
                if path.extension().is_some_and(|extension| extension == "toml") {
                    paths.push(path);
                }
            }
        }
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
        Err(why) => return Err(why).context(reading),
    }
    paths.sort();
    paths
        .iter()
        .map(|path| {
            let text = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            Ok([format!("{name}\n{}\n", text.len()).as_bytes(), &text].concat())
        })
        .collect()
}

/// `cargo test` of the tests that compare the folder with the code, one
/// after another, since each reads what the others wrote. With `writes` they
/// write it.
fn tests(ready: &Ready, writes: bool) -> Command {
    let mut tests = ready.cargo().host("test");
    // What it says is read, whatever the person's settings have it look like.
    tests.args(["--color", "never", TESTS, "--", "--test-threads=1"]).stdin(Stdio::null());
    if writes {
        tests.envs([WRITES]);
    } else {
        tests.env_remove(WRITES.0).env_remove("DUKUI_BLESS").env("CI", "true");
    }
    tests.stdout(Stdio::piped()).stderr(Stdio::piped());
    tests
}

/// What the tests say is wrong, from what Cargo wrote: what the failed ones
/// said, or without one why they did not build.
fn why(stdout: &[u8], stderr: &[u8]) -> String {
    let (stdout, stderr) = (String::from_utf8_lossy(stdout), String::from_utf8_lossy(stderr));
    let failed = stdout.lines().skip_while(|line| *line != "failures:").skip(1);
    let failed: Vec<&str> = failed
        .take_while(|line| *line != "failures:")
        .filter(|line| !is_around_a_report(line))
        .collect();
    let lines = if failed.is_empty() {
        stderr.lines().skip_while(|line| !line.starts_with("error")).collect()
    } else {
        failed
    };
    let shown = lines.iter().take(LINES_MOST).map(|line| printable(line, LINE_MOST));
    shown.collect::<Vec<_>>().join("\n")
}

/// Whether libtest or a panic says `line` around the report of a test.
fn is_around_a_report(line: &str) -> bool {
    let begins = ["---- ", "thread '", "note: run with `RUST_BACKTRACE"];
    line.is_empty() || begins.iter().any(|begin| line.starts_with(begin))
}

/// The error of tests that wrote these.
fn differs(stdout: &[u8], stderr: &[u8]) -> Error {
    Error::new(format!(
        "commands/, which says what the app offers scripts and AI clients, is not what the code \
         declares:\n{}",
        why(stdout, stderr)
    ))
}

/// Brings the folder of `project`, which was built, up to date before it is
/// packed, and says whether that changed it. In a job it is compared alone:
/// what is in the repository is what was reviewed.
///
/// # Errors
///
/// If the folder is not what the code declares, and cannot be made so.
pub fn before_packing(env: &Env, project: &Project, program: &Path, ready: &Ready) -> Result<bool> {
    let builds = ready.cargo().folder();
    let Some(offered) = Offered::of(project, &builds, &facts::read(program)?)? else {
        return Ok(false);
    };
    let offered = offered.packed_as(project, program)?;
    if offered.state()? == State::Right {
        return Ok(false);
    }
    let writes = !say::in_a_job();
    let before = files(&offered.folder)?;
    env.say.news(Tone::Faint, "comparing", "commands/ with what the code declares", &[]);
    let compare =
        || tests(ready, writes).output().map(Some).context(|| "running cargo".to_string());
    settle(&offered, compare).map_err(|error| {
        if writes {
            error
        } else {
            error.hint("A job writes nothing: do it on your computer, and commit what it changes.")
        }
    })?;
    let changed = files(&offered.folder)? != before;
    if changed {
        env.say.done("wrote", "commands/, as the code declares it now");
    }
    Ok(changed)
}

/// Has `run`, a run of the tests, bring the folder of `offered` up to date or
/// compare it, and notes it as right once each group was compared. Whether
/// that was done: not if `run` was stopped, which it says with none.
fn settle(offered: &Offered, mut run: impl FnMut() -> Result<Option<Output>>) -> Result<bool> {
    let before = files(&offered.folder)?;
    let Some(mut said) = run()? else { return Ok(false) };
    if said.status.success() && files(&offered.folder)? != before {
        // Where a type is written depends on the other files, so new ones may
        // leave one that the next look writes again.
        let Some(again) = run()? else { return Ok(false) };
        said = again;
    }
    if !said.status.success() {
        return Err(differs(&said.stdout, &said.stderr));
    }
    offered.compared_all(&said.stdout)?;
    offered.keep(State::Right)?;
    Ok(true)
}

/// The folder of an app whose tests all run: they write it, unless this is a
/// job, where they compare it.
#[derive(Debug)]
pub struct Tested {
    folder: PathBuf,
    /// Its files before the tests; none in a job.
    before: Option<Vec<Vec<u8>>>,
}

impl Tested {
    /// Has `tests`, a run of the app's tests, write the folder.
    ///
    /// # Errors
    ///
    /// If a file cannot be read.
    pub fn by(tests: &mut Command, ready: &Ready) -> Result<Tested> {
        let folder = ready.package.manifest.with_file_name(COMMANDS);
        let before = if say::in_a_job() {
            None
        } else {
            tests.envs([WRITES]);
            Some(files(&folder)?)
        };
        Ok(Tested { folder, before })
    }

    /// Ends what the tests began, once they ran, and says that they wrote it.
    ///
    /// # Errors
    ///
    /// If a file cannot be read, or Cargo cannot be run.
    pub fn end(self, env: &Env, ready: &Ready) -> Result<()> {
        if self.before.is_none_or(|before| files(&self.folder).is_ok_and(|now| now == before)) {
            return Ok(());
        }
        // Again, as in `before_packing`. What is wrong the tests have said.
        tests(ready, true).output().context(|| "running cargo".to_string())?;
        env.say.done("wrote", "commands/, as the code declares it now");
        Ok(())
    }
}

/// The folder of an app that runs, being brought up to date meanwhile. What
/// is not done as this is dropped is stopped, and the next run does it.
#[derive(Debug)]
pub struct Behind(Arc<Mutex<Going>>);

/// How far that is.
#[derive(Debug)]
enum Going {
    /// Cargo is not started yet.
    Ahead,
    Cargo(Child),
    /// It ended, or was stopped.
    Over,
}

/// Begins to bring the folder of the app `staged`, which is about to run, up
/// to date if it is of another code. The bundle that runs has it as it was;
/// `then` ends the line that says it is written.
///
/// # Errors
///
/// If a file cannot be read or written.
pub fn behind(env: &Env, staged: &Staged, then: &'static str) -> Result<Option<Behind>> {
    let Some(program) = &staged.program else { return Ok(None) };
    let facts = facts::read(program)?;
    let Some(offered) = Offered::of(&staged.project, &staged.builds, &facts)? else {
        return Ok(None);
    };
    match offered.state()? {
        State::Right | State::Taken => return Ok(None),
        // It is what somebody committed. What changes from now on is seen.
        State::Unsure => return offered.keep(State::Taken).map(|()| None),
        State::Old => {}
    }
    let going = Arc::new(Mutex::new(Going::Ahead));
    let (env, of_thread) = (env.clone(), Arc::clone(&going));
    // The run goes on whatever comes of it, and `dukovo pack` waits for it.
    std::thread::spawn(move || match write(&env, &offered, &of_thread) {
        Ok(true) => env.say.done("wrote", &format!("commands/, as the code declares it now{then}")),
        Ok(false) => {}
        Err(why) => env.say.news(Tone::Notice, "note", &why.to_string(), &[]),
    });
    Ok(Some(Behind(going)))
}

/// Has the tests write the folder. Whether they did: not if they were
/// stopped, which [`Behind`] does.
fn write(env: &Env, offered: &Offered, going: &Mutex<Going>) -> Result<bool> {
    let ready = work::ready(env)?;
    settle(offered, || run_beside(&ready, going))
}

/// One run of the tests that write the folder, which `going` can stop. None if
/// it did.
fn run_beside(ready: &Ready, going: &Mutex<Going>) -> Result<Option<Output>> {
    let mut tests = tests(ready, true);
    let (stdout, stderr) = {
        let mut going = lock(going);
        if matches!(*going, Going::Over) {
            return Ok(None);
        }
        let mut child = tests.spawn().context(|| "running cargo".to_string())?;
        let pipes = (child.stdout.take(), child.stderr.take());
        *going = Going::Cargo(child);
        pipes
    };
    // Both end with the last program that Cargo started.
    let stderr = std::thread::spawn(move || read_all(stderr));
    let stdout = read_all(stdout);
    let stderr = stderr.join().unwrap_or_default();
    let mut child = {
        let mut going = lock(going);
        match std::mem::replace(&mut *going, Going::Ahead) {
            Going::Cargo(child) => child,
            other => {
                *going = other;
                return Ok(None);
            }
        }
    };
    let status = child.wait().context(|| "waiting for cargo".to_string())?;
    Ok(Some(Output { status, stdout, stderr }))
}

fn lock(going: &Mutex<Going>) -> MutexGuard<'_, Going> {
    going.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Behind {
    fn drop(&mut self) {
        if let Going::Cargo(mut child) = std::mem::replace(&mut *lock(&self.0), Going::Over) {
            // One that ended by itself meanwhile is not there to be stopped.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn read_all(from: Option<impl Read>) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some(mut from) = from {
        // What was read until an error still says something.
        let _ = from.read_to_end(&mut bytes);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;

    /// What an app whose code is `declared` offers, with its folder in
    /// `folder`.
    fn offered(folder: &Scratch, declared: &str, has_all: bool) -> Offered {
        Offered {
            folder: folder.0.join(COMMANDS),
            note: folder.0.join(NOTE),
            declared: declared.into(),
            has_all,
            groups: 0,
            program: None,
        }
    }

    #[test]
    fn what_settings_are_at_first_is_asked_again_for_each_program_that_is_packed() {
        let folder = Scratch::new("offers-settings");
        folder.write("commands/prefs.toml", "one");
        let app = offered(&folder, "code", true);
        let packed = |program: &str| Offered {
            program: Some(format!("{program}\n")),
            ..offered(&folder, "code", true)
        };
        app.keep(State::Right).unwrap();
        assert_eq!(packed("a").state().unwrap(), State::Old);
        packed("a").keep(State::Right).unwrap();
        assert_eq!(packed("a").state().unwrap(), State::Right);
        assert_eq!(packed("b").state().unwrap(), State::Old);
        // A run beside the app does not wait for that.
        assert_eq!(app.state().unwrap(), State::Right);
    }

    #[test]
    fn a_folder_is_right_until_it_or_the_code_changes() {
        let folder = Scratch::new("offers-right");
        folder.write("commands/note.toml", "one");
        let app = offered(&folder, "code", true);
        assert_eq!(app.state().unwrap(), State::Unsure);
        app.keep(State::Taken).unwrap();
        assert_eq!(app.state().unwrap(), State::Taken);
        app.keep(State::Right).unwrap();
        assert_eq!(app.state().unwrap(), State::Right);
        // The tests keep another file there that says nothing of the code.
        folder.write("commands/results.json", "{}");
        assert_eq!(app.state().unwrap(), State::Right);

        assert_eq!(offered(&folder, "other", true).state().unwrap(), State::Old);
        folder.write("commands/note.toml", "two");
        assert_eq!(app.state().unwrap(), State::Old);
        folder.write("commands/note.toml", "one");
        assert_eq!(app.state().unwrap(), State::Right);
        folder.write("commands/tag.toml", "");
        assert_eq!(app.state().unwrap(), State::Old);
    }

    #[test]
    fn a_folder_that_lacks_a_command_is_old_without_a_note() {
        let folder = Scratch::new("offers-lacks");
        let app = offered(&folder, "code", false);
        assert_eq!(app.state().unwrap(), State::Old);
        // An app whose first commands these are has no folder yet.
        app.keep(State::Right).unwrap();
        assert_eq!(app.state().unwrap(), State::Right);
    }

    #[test]
    fn what_the_failed_tests_say_is_shown_without_what_is_around_it() {
        let said = "\nrunning 1 test\ntest model::commands_folder_holds_note ... FAILED\n\n\
                    failures:\n\n\
                    ---- model::commands_folder_holds_note stdout ----\n\n\
                    thread 'model::commands_folder_holds_note' (7) panicked at src/model.rs:3:1:\n\
                    `note.add` has no description.\n  Add one.\n\
                    note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n\
                    \n\nfailures:\n    model::commands_folder_holds_note\n\n\
                    test result: FAILED. 0 passed; 1 failed\n";
        assert_eq!(why(said.as_bytes(), b""), "`note.add` has no description.\n  Add one.");
    }

    #[test]
    fn tests_that_do_not_build_show_what_the_compiler_says() {
        let said =
            "   Compiling notes v0.1.0\nerror[E0425]: cannot find `x`\n --> src/tests.rs:1:1\n";
        assert_eq!(
            why(b"", said.as_bytes()),
            "error[E0425]: cannot find `x`\n --> src/tests.rs:1:1"
        );
    }

    #[test]
    fn what_goes_on_beside_a_run_ends_with_it() {
        let mut cargo = Command::new(std::env::current_exe().unwrap());
        cargo.args(["--ignored", "--exact", "offers::tests::stands_in_for_cargo"]);
        cargo.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cargo.spawn().unwrap();
        let stdout = child.stdout.take();
        let going = Arc::new(Mutex::new(Going::Cargo(child)));
        drop(Behind(Arc::clone(&going)));
        assert!(matches!(*lock(&going), Going::Over));
        // It would go on for a minute.
        let started = std::time::Instant::now();
        read_all(stdout);
        assert!(started.elapsed().as_secs() < 30);
    }

    #[test]
    #[ignore = "a program that another test starts"]
    fn stands_in_for_cargo() {
        std::thread::sleep(std::time::Duration::from_mins(1));
    }

    /// A run of the tests that compares the groups `named` and leaves `file`
    /// in the folder of `app`.
    #[cfg(unix)]
    fn run_of(app: &Scratch, named: &[&str], file: &str) -> Option<Output> {
        use std::os::unix::process::ExitStatusExt;
        app.write("commands/note.toml", file);
        let stdout: String =
            named.iter().flat_map(|name| ["test a::", TESTS, name, " ... ok\n"]).collect();
        let status = std::process::ExitStatus::from_raw(0);
        Some(Output { status, stdout: stdout.into_bytes(), stderr: Vec::new() })
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_the_tests_changed_is_looked_at_again_before_it_is_right() {
        let folder = Scratch::new("offers-again");
        folder.write("commands/note.toml", "old");
        let mut app = offered(&folder, "code", true);
        app.groups = 2;
        let mut runs = 0;
        let done = settle(&app, || {
            runs += 1;
            Ok(run_of(&folder, &["a", "b"], if runs == 1 { "half" } else { "whole" }))
        });
        assert!(done.unwrap());
        assert_eq!(runs, 2);
        assert_eq!(app.state().unwrap(), State::Right);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_no_test_compared_is_not_noted_as_right() {
        let folder = Scratch::new("offers-none");
        folder.write("commands/note.toml", "old");
        let mut app = offered(&folder, "code", true);
        app.groups = 1;
        let why = settle(&app, || Ok(run_of(&folder, &[], "old"))).unwrap_err();
        assert!(why.message.contains("0 of their tests ran"), "{why}");
        assert_eq!(app.state().unwrap(), State::Unsure);
    }

    #[test]
    fn each_app_of_a_workspace_has_its_own_note() {
        let note = |id: &str| {
            let folder = Scratch::new(&format!("offers-note-{id}"));
            folder.write("Cargo.toml", "[package]\nname = \"notes\"\nversion = \"0.1.0\"\n");
            folder.write("bundle.toml", &format!("id = \"{id}\"\nname = \"N\"\nicon = \"accessories-calculator\"\nsdk = \"1.1\"\n"));
            let project = Project::read(&folder.0).unwrap();
            let mut facts = Facts::default();
            facts.offers.insert(("notes".into(), "commands note".into()), "1".into());
            Offered::of(&project, &folder.0.join("builds"), &facts).unwrap().unwrap().note
        };
        assert_ne!(note("org.example.one").file_name(), note("org.example.two").file_name());
    }
}
