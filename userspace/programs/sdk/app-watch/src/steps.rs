// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Cargo is asked for, and what it answers.
//!
//! A build has two steps. The first settles which crates the app takes,
//! which writes its `Cargo.lock`, and learns which of them are the
//! developer's own; it is run again only when a file that says so changed.
//! The second builds, without the network where nothing is missing.

use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};

use app_build::cargo::{Cargo, Crates, Package, Profile};
use app_build::{Context, Error, Result};
use serde_json::Value;

use crate::files::Followed;
use crate::inputs::{self, Packages};
use crate::job::{self, Ran, Stop};
use crate::kept::Kept;
use crate::problem::{Level, PROBLEMS_MOST, Problem};
use crate::{Project, Wanted};

/// The commands that build an app.
pub(crate) trait Commands: Send + Sync + 'static {
    /// The app.
    fn package(&self) -> &Package;
    /// The folder of the SDK's own crates.
    fn kit(&self) -> &Path;
    /// Settles which crates the app takes, saying in `moved` which were
    /// moved to another version, and gives `cargo metadata` of the app.
    fn settle(&self, moved: &dyn Fn(&str)) -> Result<Command>;
    /// The build, for an app with or without a library beside its program.
    fn build(&self, library: bool) -> Result<Command>;
    /// Whether what is built is the app's test programs.
    fn builds_tests(&self) -> bool;
}

/// The commands of an SDK's Cargo.
pub(crate) struct Sdk {
    project: Project,
    what: Wanted,
    /// What a build for Dukovo takes, once it is settled.
    crates: Mutex<Option<Crates>>,
}

impl Sdk {
    pub(crate) fn new(project: Project, what: Wanted) -> Sdk {
        Sdk { project, what, crates: Mutex::default() }
    }

    fn cargo(&self) -> Cargo<'_> {
        self.project.cargo()
    }
}

impl Commands for Sdk {
    fn package(&self) -> &Package {
        &self.project.package
    }

    fn kit(&self) -> &Path {
        &self.project.kit.folder
    }

    fn settle(&self, moved: &dyn Fn(&str)) -> Result<Command> {
        if self.what == Wanted::ForDukovo {
            let crates = self.cargo().settle(moved)?;
            *self.crates.lock().unwrap_or_else(PoisonError::into_inner) = Some(crates);
        }
        let mut cmd = self.cargo().host("metadata");
        cmd.args(["--format-version", "1"]);
        Ok(cmd)
    }

    fn build(&self, library: bool) -> Result<Command> {
        let program = &self.project.package.program;
        let mut cmd = match self.what {
            Wanted::Previews => {
                let mut cmd = self.cargo().host_with("test", Profile::Watch);
                cmd.args(library.then_some("--lib"));
                cmd.args(["--bins", "--no-run", "--features", PREVIEW]);
                cmd
            }
            Wanted::Program => {
                let mut cmd = self.cargo().host_with("build", Profile::Watch);
                cmd.args(["--bin", program, "--features", PREVIEW]);
                cmd
            }
            Wanted::ForDukovo => {
                let crates = self.crates.lock().unwrap_or_else(PoisonError::into_inner);
                let crates = crates.as_ref().ok_or_else(|| Error::new("nothing is settled"))?;
                self.cargo().build_command(Profile::Run, crates)
            }
        };
        cmd.args(["--message-format", "json"]);
        Ok(cmd)
    }

    fn builds_tests(&self) -> bool {
        self.what == Wanted::Previews
    }
}

/// The feature of DukUI's that has an app's programs show themselves on the
/// developer's own computer.
const PREVIEW: &str = "dukui/preview";

/// A build that ended well.
#[derive(Debug, Default)]
pub(crate) struct Compiled {
    /// The programs it gave, or their copies where such are kept.
    pub(crate) programs: Vec<PathBuf>,
    /// The files they were built from.
    pub(crate) inputs: BTreeSet<PathBuf>,
    pub(crate) warnings: Vec<Problem>,
    /// Whether the copies are those of the last build.
    pub(crate) same: bool,
}

/// How a step ended: well, or with what is wrong.
pub(crate) type Outcome<T> = std::result::Result<T, Vec<Problem>>;

fn wrong(why: &Error) -> Vec<Problem> {
    vec![Problem::of_error(why)]
}

/// The most that is read of what `cargo metadata` writes: ten times what it
/// has to say of a workspace that takes a thousand crates.
const METADATA_MOST: u64 = 128 << 20;

/// The first step, which says each line of Cargo's in `said`. None if it was
/// stopped.
pub(crate) fn settle(
    commands: &dyn Commands,
    stop: &Stop,
    said: impl FnMut(&str) + Send,
    moved: &dyn Fn(&str),
) -> Option<Outcome<Packages>> {
    let cmd = match commands.settle(moved) {
        Ok(cmd) => quietly(cmd, commands.package()),
        Err(why) => return Some(Err(wrong(&why))),
    };
    let ran = job::run(cmd, stop, said, |output| {
        serde_json::from_reader::<_, Value>(output.take(METADATA_MOST))
    });
    let ran = match ran {
        Ok(ran) => ran?,
        Err(why) => return Some(Err(wrong(&Error::new(format!("cannot run Cargo: {why}"))))),
    };
    if !ran.good {
        return Some(Err(vec![Problem::of_cargo(&ran.said, folder_of(commands.package()))]));
    }
    let packages = ran
        .gave
        .context(|| "reading what `cargo metadata` wrote".to_string())
        .and_then(|metadata| Packages::of(&metadata, commands.package(), commands.kit()));
    Some(packages.map_err(|why| wrong(&why)))
}

/// The second step, of an app with `packages`, whose programs are copied to
/// `kept` if one is given. None if it was stopped.
pub(crate) fn compile(
    commands: &dyn Commands,
    packages: &Packages,
    followed: &Followed,
    kept: Option<&Mutex<Kept>>,
    stop: &Stop,
    mut said: impl FnMut(&str) + Send,
) -> Option<Outcome<Compiled>> {
    let app = commands.package();
    let mut run = |offline| run(commands, packages, followed, offline, stop, &mut said);
    let mut ran = run(true)?;
    if ran.as_ref().is_ok_and(misses_something) {
        ran = run(false)?;
    }
    let Ran { good, gave: heard, said } = match ran {
        Ok(ran) => ran,
        Err(problems) => return Some(Err(problems)),
    };
    let (errors, warnings): (Vec<_>, Vec<_>) =
        heard.problems.into_iter().partition(|problem| problem.level == Level::Error);
    // Cargo's come first: a word it does not know may be why the rest is wrong.
    let warnings = [Problem::warnings_of_cargo(&said), warnings].concat();
    if !good {
        // Without an error of the compiler's it is Cargo that says why.
        let errors =
            if errors.is_empty() { vec![Problem::of_cargo(&said, folder_of(app))] } else { errors };
        return Some(Err([errors, warnings].concat()));
    }
    if heard.programs.is_empty() {
        let why = Error::new(format!("{} has no program", app.name))
            .hint("An app is a package with a `src/main.rs`, or a `[[bin]]` of its own.");
        return Some(Err(wrong(&why)));
    }
    let inputs = heard.built.iter().flat_map(|file| inputs::read_for(file, &app.workspace));
    let inputs = inputs.collect();
    let programs = match kept {
        Some(kept) => kept.lock().unwrap_or_else(PoisonError::into_inner).keep(&heard.programs),
        None => Ok((heard.programs, false)),
    };
    let compiled = |(programs, same)| Compiled { programs, inputs, warnings, same };
    Some(programs.map(compiled).map_err(|why| wrong(&why)))
}

/// Runs the build and hears what it writes. None if it was stopped.
///
/// Where it is `offline` it does not ask the crates' index whether there is
/// something newer, which it does at every build and which takes longer than
/// the build of a changed line.
fn run(
    commands: &dyn Commands,
    packages: &Packages,
    followed: &Followed,
    offline: bool,
    stop: &Stop,
    said: impl FnMut(&str) + Send,
) -> Option<Outcome<Ran<Heard>>> {
    let app = commands.package();
    let mut cmd = match commands.build(packages.library) {
        Ok(cmd) => quietly(cmd, app),
        Err(why) => return Some(Err(wrong(&why))),
    };
    cmd.args(offline.then_some(OFFLINE));
    let ran = job::run(cmd, stop, said, |output| {
        let mut heard = Heard::default();
        // What cannot be read is as what was not written.
        let _ = job::lines(output, |line| {
            if let Ok(message) = serde_json::from_slice::<Value>(line) {
                heard.hear(&message, app, packages, followed, commands.builds_tests());
            }
        });
        heard
    });
    let wrong = |why| wrong(&Error::new(format!("cannot run Cargo: {why}")));
    ran.map_err(wrong).transpose()
}

/// Whether the build that `ran` without the network needs it, for a crate
/// that is not on the computer: Cargo then names the argument it was given.
fn misses_something(ran: &Ran<Heard>) -> bool {
    !ran.good && ran.gave.problems.is_empty() && ran.said.contains(OFFLINE)
}

/// Cargo's argument to do without the network.
const OFFLINE: &str = "--offline";

/// `cmd` with no color in what it says, which is read here, in the folder of
/// `app`, whose settings of Cargo count wherever the watch was started.
fn quietly(mut cmd: Command, app: &Package) -> Command {
    cmd.current_dir(folder_of(app));
    cmd.env("CARGO_TERM_COLOR", "never").env("CARGO_TERM_PROGRESS_WHEN", "never");
    cmd
}

/// The folder of `app`'s package.
fn folder_of(app: &Package) -> &Path {
    app.manifest.parent().unwrap_or(&app.workspace)
}

/// What a build wrote in its messages.
#[derive(Debug, Default)]
struct Heard {
    programs: Vec<PathBuf>,
    /// Every file built of the developer's own packages.
    built: Vec<PathBuf>,
    problems: Vec<Problem>,
}

impl Heard {
    fn hear(
        &mut self,
        message: &Value,
        app: &Package,
        packages: &Packages,
        followed: &Followed,
        tests: bool,
    ) {
        let manifest = message["manifest_path"].as_str().map(PathBuf::from);
        let ours = manifest.as_ref().is_some_and(|path| packages.manifests.contains(path));
        match message["reason"].as_str() {
            Some("compiler-artifact") if ours => {
                let files = message["filenames"].as_array().into_iter().flatten();
                self.built.extend(files.filter_map(Value::as_str).map(PathBuf::from));
                let is_program = manifest.as_ref() == Some(&app.manifest)
                    && message["profile"]["test"] == tests
                    && (tests || message["target"]["name"] == *app.program);
                if let Some(program) = message["executable"].as_str().filter(|_| is_program) {
                    self.programs.push(program.into());
                }
            }
            Some("compiler-message") => {
                let problem = Problem::of(message, &app.workspace, followed);
                // The warnings of a crate that is not the developer's own
                // are not theirs to mend.
                let problem = problem.filter(|problem| ours || problem.level == Level::Error);
                let Some(problem) = problem else { return };
                let known = self.problems.iter().any(|known| known.is(&problem));
                let same = self.problems.iter().filter(|known| known.level == problem.level);
                if !known && same.count() < PROBLEMS_MOST {
                    self.problems.push(problem);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn app() -> (Package, Packages) {
        let folder = std::env::temp_dir().join("app");
        let app = Package {
            manifest: folder.join("Cargo.toml"),
            name: "notes".into(),
            program: "notes".into(),
            target: folder.join("target"),
            workspace: folder,
        };
        let packages = Packages::alone(&app);
        (app, packages)
    }

    fn artifact(app: &Package, target: &str, test: bool, executable: &Value) -> Value {
        json!({
            "reason": "compiler-artifact", "manifest_path": app.manifest,
            "target": { "name": target }, "profile": { "test": test }, "executable": executable,
            "filenames": [format!("/t/{target}")],
        })
    }

    fn heard(messages: &[Value], tests: bool) -> Heard {
        let (app, packages) = app();
        let mut heard = Heard::default();
        for message in messages {
            heard.hear(message, &app, &packages, &packages.followed(&app), tests);
        }
        heard
    }

    #[test]
    fn the_programs_are_the_apps_own_and_the_tests_are_told_from_them() {
        let (app, _) = app();
        let foreign = Package { manifest: "/registry/x/Cargo.toml".into(), ..app.clone() };
        let messages = [
            artifact(&app, "store", false, &json!(null)),
            artifact(&app, "notes", false, &json!("/t/notes")),
            artifact(&app, "tool", false, &json!("/t/tool")),
            artifact(&app, "store", true, &json!("/t/store-1f")),
            artifact(&app, "notes", true, &json!("/t/notes-1f")),
            artifact(&foreign, "notes", false, &json!("/t/other")),
        ];
        let program = heard(&messages, false);
        assert_eq!(program.programs, [PathBuf::from("/t/notes")]);
        assert_eq!(program.built.len(), 5);
        let tests = heard(&messages, true);
        assert_eq!(tests.programs, ["/t/store-1f", "/t/notes-1f"].map(PathBuf::from));
    }

    /// Commands whose build is this script of the shell.
    #[cfg(unix)]
    struct Scripted(Package, String);

    #[cfg(unix)]
    impl Commands for Scripted {
        fn package(&self) -> &Package {
            &self.0
        }

        fn kit(&self) -> &Path {
            Path::new("/no-kit")
        }

        fn settle(&self, _: &dyn Fn(&str)) -> Result<Command> {
            Ok(Command::new("false"))
        }

        fn build(&self, _: bool) -> Result<Command> {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", &self.1, "cargo"]);
            Ok(cmd)
        }

        fn builds_tests(&self) -> bool {
            false
        }
    }

    /// What a build says and how it ends that is `script`, with what is
    /// written in its messages for `$BUILT`.
    #[cfg(unix)]
    fn build_of(name: &str, script: &str) -> (Vec<String>, Outcome<Compiled>) {
        let folder = crate::testing::Scratch::new(name);
        let app = crate::testing::package_of(&folder);
        let built = artifact(&app, "notes", false, &json!("/t/notes"));
        let script = script.replace("$BUILT", &format!("echo '{built}'"));
        let (packages, stop, mut said) = (Packages::alone(&app), Stop::default(), Vec::new());
        let followed = packages.followed(&app);
        let commands = Scripted(app, script);
        let hears = |line: &str| said.push(line.to_owned());
        let ended = compile(&commands, &packages, &followed, None, &stop, hears);
        (said, ended.expect("nobody stopped it"))
    }

    #[cfg(unix)]
    #[test]
    fn a_build_asks_the_network_only_for_a_crate_that_is_not_here() {
        let (said, ended) = build_of("steps-here", "echo run $1 >&2; $BUILT");
        assert_eq!(said, ["run --offline"]);
        assert_eq!(ended.unwrap().programs, [PathBuf::from("/t/notes")]);

        let script = r#"echo run $1 >&2
            [ -z "$1" ] || { echo "error: no matching package, with --offline" >&2; exit 101; }
            $BUILT"#;
        let (said, ended) = build_of("steps-missing", script);
        assert_eq!(said, ["run --offline", "error: no matching package, with --offline", "run"]);
        assert_eq!(ended.unwrap().programs, [PathBuf::from("/t/notes")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_fails_for_another_reason_is_not_run_again() {
        let script = "echo 'error: a script of the build failed' >&2; exit 101";
        let (said, ended) = build_of("steps-fails", script);
        assert_eq!(said.len(), 1);
        assert_eq!(ended.unwrap_err()[0].message, "a script of the build failed");
    }

    #[test]
    fn a_problem_is_heard_once_and_a_warning_of_another_crate_never() {
        let (app, _) = app();
        let of = |manifest: &Path, level: &str, text: &str| {
            json!({ "reason": "compiler-message", "manifest_path": manifest,
                    "message": { "level": level, "message": text, "spans": [] } })
        };
        let other = Path::new("/registry/x/Cargo.toml");
        let messages = [
            of(&app.manifest, "error", "one"),
            of(&app.manifest, "error", "one"),
            of(&app.manifest, "warning", "two"),
            of(other, "warning", "three"),
            of(other, "error", "four"),
        ];
        let said: Vec<_> =
            heard(&messages, false).problems.into_iter().map(|p| p.message).collect();
        assert_eq!(said, ["one", "two", "four"]);
        let warnings = (0..PROBLEMS_MOST + 5).map(|n| of(&app.manifest, "warning", &n.to_string()));
        let many: Vec<_> = warnings.chain([of(&app.manifest, "error", "last")]).collect();
        let problems = heard(&many, false).problems;
        assert_eq!(problems.len(), PROBLEMS_MOST + 1);
        assert_eq!(problems.last().unwrap().message, "last", "warnings take no error's place");
    }
}
