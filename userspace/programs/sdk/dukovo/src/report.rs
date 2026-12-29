// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo report`: what the last check, test and pack of a job found, for
//! the page of its run (drawing 16 of Phase 24's design).
//!
//! Where [`FOLDER`] names a folder, those three commands leave there what
//! they found, each in a file of its own, and how they ended. The report is
//! made of these files, so it can say what went wrong after a job stopped at
//! any of the three. The GitHub Action sets the variable and shows the
//! report; it does nothing else, so that all there is to it has tests here.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Instant;

use app_build::bundle::{self, Bundle};
use app_build::project::Project;
use app_build::{Context, Error, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use toml_edit::{DocumentMut, Item, Table};

use crate::cli::{Command, Given, flag};
use crate::publish::page;
use crate::{Env, outside, work};

mod summary;

/// The variable that names the folder.
pub const FOLDER: &str = "DUKOVO_REPORT";
/// The commands that leave something, in the order of the report.
const STEPS: [&str; 3] = ["check", "test", "pack"];
/// Far more than one of the files holds.
const FILE_MOST: u64 = 16 << 20;
/// The file with the pictures that differ, which a browser opens.
const PICTURES: &str = "what-differs";

/// `dukovo report`.
pub const REPORT: Command = Command {
    name: "report",
    group: None,
    operands: "",
    brief: "what a job found, for the page of its run",
    help: "Prints what the last check, test and pack found, as Markdown for the page of a CI\n\
           job. They leave it in the folder the variable DUKOVO_REPORT names, which the\n\
           GitHub Action sets.\n\
           \n\
           With --gather it copies the package into FOLDER, and the pictures that differ as\n\
           one page, and prints where each is, as package=FILE and pictures=FILE. What a job\n\
           that publishes takes with --built is in the folder of built=FOLDER.",
    flags: &[
        flag(
            "gather",
            Some("FOLDER"),
            "copy the package and the pictures there, for people to get",
        ),
        flag("mark", Some("WORD"), "what tells this job's files from others', such as pr12"),
        flag("package-at", Some("URL"), "where people get the package"),
        flag("pictures-at", Some("URL"), "where people see the pictures"),
        flag("than", Some("WORDS"), "what the size is compared with, instead of the one before"),
    ],
    words: &[],
    run: Some(report),
};

/// What `dukovo check` leaves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    /// What has to be put right, a line each.
    pub errors: Vec<String>,
    /// What is worth a thought.
    pub advice: Vec<String>,
    /// How many previews were shown.
    pub previews: usize,
}

/// What `dukovo test` leaves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tested {
    /// How many tests passed.
    pub passed: usize,
    /// How many ran on a machine with Dukovo.
    pub on_a_dukovo: usize,
    /// Those that failed.
    pub failed: Vec<FailedTest>,
    /// How many golden pictures there are.
    pub pictures: usize,
    /// Those that differ.
    pub differing: Vec<Picture>,
    /// Whether the machine ran on the processor itself.
    pub is_fast: bool,
}

/// A test that failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedTest {
    /// Its name.
    pub name: String,
    /// What it wrote.
    pub output: String,
}

/// A picture that differs, by the files of its three forms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// Its name.
    pub name: String,
    /// None was before.
    pub is_new: bool,
    /// As it was, unless it is new or only its checksum is kept.
    pub before: Option<PathBuf>,
    /// As it is now.
    pub now: PathBuf,
    /// With each place that differs framed.
    pub differs: Option<PathBuf>,
}

/// What `dukovo pack` leaves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Packed {
    /// The package.
    pub file: PathBuf,
    /// The folder of the pictures for the app's own page, if it has any.
    pub pictures: PathBuf,
    /// Its bytes.
    pub bytes: u64,
    /// Those of the version packed before, where that is known.
    pub before: Option<u64>,
    /// Whether what it asks for was compared with that version.
    pub is_compared: bool,
    /// What it asks for that the version before did not, or all of it, each
    /// with the reason.
    pub asks: Vec<(String, String)>,
}

/// How a command ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Ended {
    seconds: f64,
    /// Why it failed, if it did.
    error: Option<String>,
}

/// A command of the job.
#[derive(Clone, Debug, PartialEq)]
struct Step<T> {
    /// None if it did not run, or was stopped.
    ended: Option<Ended>,
    /// What it left.
    found: Option<T>,
}

/// The app the report is of. What its files do not say is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct App {
    name: String,
    version: String,
    sdk: String,
}

impl App {
    /// The app in `folder`. A job whose check found that its files are wrong
    /// has that to report, so then it is what they say all the same.
    fn read(folder: &Path) -> App {
        if let Ok(project) = Project::read(folder)
            && let Ok(version) = project.version()
        {
            let Bundle { name, sdk, .. } = &project.bundle;
            return App { name: name.clone(), version: version.to_string(), sdk: sdk.clone() };
        }
        let table = |file: &str| -> DocumentMut {
            let text = outside::read(&folder.join(file), outside::CARGO_TOML_MOST);
            text.ok().and_then(|text| text.parse().ok()).unwrap_or_default()
        };
        let word = |table: &Table, key: &str| table.get(key)?.as_str().map(str::to_string);
        let (app, cargo) = (table(bundle::FILE), table("Cargo.toml"));
        let package = cargo.get("package").and_then(Item::as_table).cloned().unwrap_or_default();
        let of_folder = || folder.file_name().map(|name| name.to_string_lossy().into_owned());
        let name = word(&app, "name").or_else(|| word(&package, "name")).or_else(of_folder);
        App {
            name: name.unwrap_or_default(),
            version: word(&app, "version")
                .or_else(|| word(&package, "version"))
                .unwrap_or_default(),
            sdk: word(&app, "sdk").unwrap_or_default(),
        }
    }

    /// `Notes 1.3.0`.
    fn title(&self) -> String {
        format!("{} {}", self.name, self.version).trim().to_string()
    }
}

/// What a job found.
#[derive(Clone, Debug, PartialEq)]
struct Job {
    app: App,
    check: Step<Checked>,
    test: Step<Tested>,
    pack: Step<Packed>,
}

/// The folder the commands leave things in, if the variable names one.
fn folder() -> Option<PathBuf> {
    std::env::var_os(FOLDER).filter(|folder: &OsString| !folder.is_empty()).map(PathBuf::from)
}

/// Runs the command `name`, and leaves how it ended if it is one of those
/// the report is of.
///
/// # Errors
///
/// Those of `run`.
pub fn during(env: &Env, name: &str, run: impl FnOnce() -> Result<()>) -> Result<()> {
    let Some(folder) = folder().filter(|_| STEPS.contains(&name)) else { return run() };
    let began = Instant::now();
    let is_ready = begin_in(&folder, name);
    let ended = run();
    let how = Ended {
        seconds: began.elapsed().as_secs_f64(),
        error: ended.as_ref().err().map(|error| error.message.clone()),
    };
    if let Err(error) = is_ready.and_then(|()| leave_in(&folder, &format!("{name}.ended"), &how)) {
        // The work itself is not worse for it.
        env.say.trouble(&format!("nothing was left for the report: {}", error.message));
    }
    ended
}

/// Forgets what an earlier run of the command `name` left in `folder`.
fn begin_in(folder: &Path, name: &str) -> Result<()> {
    std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    for file in [format!("{name}.json"), format!("{name}.ended.json")] {
        let path = folder.join(file);
        if path.exists() {
            std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
        }
    }
    Ok(())
}

/// Leaves `found`, what the command `name` found, if the report is wanted.
///
/// # Errors
///
/// If it cannot be written.
pub fn leave(name: &str, found: impl FnOnce() -> Result<serde_json::Value>) -> Result<()> {
    match folder() {
        Some(folder) => leave_in(&folder, name, &found()?),
        None => Ok(()),
    }
}

fn leave_in(folder: &Path, name: &str, what: &impl Serialize) -> Result<()> {
    let text = serde_json::to_string_pretty(what).map_err(|why| Error::new(why.to_string()))?;
    outside::replace(&folder.join(format!("{name}.json")), text.as_bytes())
}

/// What the command `name` left in `folder`.
fn left_in<T: DeserializeOwned>(folder: &Path, name: &str) -> Result<Option<T>> {
    let path = folder.join(format!("{name}.json"));
    let Some(text) = outside::read_if_there(&path, FILE_MOST)? else { return Ok(None) };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|why| Error::new(format!("{}: {why}", path.display())))
}

impl Job {
    /// What the commands left in `folder` of `app`.
    fn read(folder: &Path, app: App) -> Result<Job> {
        fn step<T: DeserializeOwned>(folder: &Path, name: &str) -> Result<Step<T>> {
            let ended = left_in(folder, &format!("{name}.ended"))?;
            Ok(Step { ended, found: left_in(folder, name)? })
        }
        Ok(Job {
            app,
            check: step(folder, STEPS[0])?,
            test: step(folder, STEPS[1])?,
            pack: step(folder, STEPS[2])?,
        })
    }
}

fn report(env: &Env, given: &Given) -> Result<()> {
    let left = folder().ok_or_else(|| {
        Error::new(format!("{FOLDER} is not set")).hint(
            "It names the folder in which `dukovo check`, `test` and `pack` leave what they find.",
        )
    })?;
    let job = Job::read(&left, App::read(&work::app_folder(env)?))?;
    if let Some(to) = given.value("gather") {
        return gather(env, &job, &env.here.join(to), given.value("mark"));
    }
    let links = summary::Links {
        package: given.value("package-at"),
        pictures: given.value("pictures-at"),
        than: given.value("than"),
        mark: given.value("mark"),
    };
    let text = summary::markdown(&job, &links);
    env.say.lines(text.trim_end());
    env.say.object(&json!({ "kind": "report", "markdown": text }));
    Ok(())
}

/// The name of the package of `job` for people to get: `notes-1.3.0.dkv`, or
/// with `mark`, `notes-1.3.0-pr12.dkv`.
fn package_name(packed: &Packed, mark: Option<&str>) -> String {
    let name = |part: Option<&std::ffi::OsStr>| {
        part.map_or_default(|part| part.to_string_lossy().into_owned())
    };
    let stem = name(packed.file.file_stem());
    let mark = mark.map_or_default(|mark| format!("-{mark}"));
    format!("{stem}{mark}.{}", dkv::EXTENSION)
}

/// Copies what `dukovo publish --built` takes of `packed` into a folder below
/// `to`: the package under its own name, with the pictures of the app's page
/// beside it.
fn to_publish(packed: &Packed, to: &Path) -> Result<PathBuf> {
    let folder = to.join("built");
    // A package of an earlier run would be a second one.
    if folder.exists() {
        std::fs::remove_dir_all(&folder).context(|| format!("removing {}", folder.display()))?;
    }
    let pictures = folder.join(page::PICTURES);
    std::fs::create_dir_all(&pictures).context(|| format!("making {}", pictures.display()))?;
    copy(&packed.file, &folder.join(package_name(packed, None)))?;
    if packed.pictures.is_dir() {
        let reading = || format!("reading {}", packed.pictures.display());
        for entry in std::fs::read_dir(&packed.pictures).context(reading)? {
            let entry = entry.context(reading)?;
            copy(&entry.path(), &pictures.join(entry.file_name()))?;
        }
    }
    Ok(folder)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    std::fs::copy(from, to)
        .map(drop)
        .context(|| format!("copying {} to {}", from.display(), to.display()))
}

/// Copies what people may want of `job` into the folder `to`, and prints
/// where each is.
fn gather(env: &Env, job: &Job, to: &Path, mark: Option<&str>) -> Result<()> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    if mark.is_some_and(|mark| mark.is_empty() || !mark.chars().all(is_word)) {
        return Err(Error::new("--mark is part of a file's name: letters, digits, `-`, `_`, `.`"));
    }
    std::fs::create_dir_all(to).context(|| format!("making {}", to.display()))?;
    let say = |what: &str, path: &Path| {
        env.say.lines(&format!("{what}={}", path.display()));
        env.say.object(&json!({ "kind": what, "file": path }));
    };
    if let Some(packed) = &job.pack.found {
        let path = to.join(package_name(packed, mark));
        copy(&packed.file, &path)?;
        say("package", &path);
        say("built", &to_publish(packed, to)?);
    }
    let differing = job.test.found.as_ref().map_or_default(|tested| tested.differing.as_slice());
    if !differing.is_empty() {
        let mark = mark.map_or_default(|mark| format!("-{mark}"));
        let path = to.join(format!("{PICTURES}{mark}.html"));
        let page = summary::pictures(&job.app, differing)?;
        outside::replace(&path, page.as_bytes())?;
        say("pictures", &path);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
