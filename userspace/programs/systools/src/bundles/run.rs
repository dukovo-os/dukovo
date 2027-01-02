// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Running a bundle (ADR 0225): `bundle run`, and a bundle's command by
//! its name, through the link bundled(8) made for it.
//!
//! bundled says which bundle it is, where, and the SHA-256 of the signed
//! list it recorded at install. The runner believes nothing else: it
//! opens the bundle's folder, not through a link, and checks that it is
//! still sealed (root's, mode 0555), that its list is the one recorded and
//! signed by the key recorded, and that its manifest is the one the list
//! names. The program it runs is a regular file of root's that nobody may
//! change, named in the list. An app that runs from its developer's folder
//! (ADR 1244) is opened from there and held to the same list and key, but is
//! not sealed ([`developed::opened`](super::developed::opened)).
//!
//! A command that runs with your access is executed as a program of the
//! system's, once the person allowed runs-with-your-access. Any other
//! runs in the bundle's sandbox: a process of its own whose root is a
//! view (ADR 0215) of the system's commands, libraries, resources and
//! settings, read-only, the devices every program has, the bundle's
//! folder, read-only, each at its real path, its data folder at
//! `~/app-data/NAME`, which it may change, and a `/tmp` of its own. NAME is
//! the app's folder name, which bundled gives it (ADR 0930). The data
//! folder itself comes from bundled, open, as no program of the person's
//! finds the way to it (`bundles::app_data`, ADR 1099): so all of their
//! files (`files.home`) show an app no other's data. What of the home the
//! desktop runs or goes by, an app that has it reads and does not change
//! (`bundles::guarded`, ADR 1214). It
//! runs with the network only as its manifest asks, a clean environment,
//! and the terminal as descriptors 0 to 2. One that was given `display` also
//! finds the desktop it was started in, through a socket of its own
//! (`bundles::desktop`, ADR 0841), and the files it is handed at
//! `/documents` (`bundles::handed`, ADR 1225).
//!
//! A person's app is started so by authd, which `bundle run` asks and then
//! waits for (`bundles::started`, ADR 1098): this is the runner's part,
//! and [`By`] is what the two ways to it differ in. A command that runs
//! with your access is the asker's own to run, and so is any of root's or
//! of a system account's, which belong to no desktop.
//!
//! What else it gets is what the person allowed (ADR 0224,
//! `bundles::grants`): bundled says what they said of the app's
//! permissions, and asks them, through the trusted prompt, about each one
//! asked on first use or with a warning that they have not answered for
//! good. Each folder given is attached at its own path, read-only or not
//! as given. A run that holds a permission follows what the person takes
//! away while it runs, through a connection to bundled: as a view keeps
//! what is attached to it and a socket outlives the capability it was
//! made with, the program is stopped, SIGTERM and two seconds later
//! SIGKILL, and its next run goes without. Every run follows bundled so,
//! whether it holds a permission or not: a run of a version a catalog
//! withdrew as malicious is stopped the same way (ADR 0593).

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) use file_work::links::ACTIVATION_TOKEN;
use file_work::links::{SENT_BY, is_sent};
use manifest::bundle::launchers::check_added_id;
use manifest::bundle::permissions::{self, Tier};
use manifest::bundle::{
    AddOns, Arch, BUNDLE_LINES, Manifest, Need, Request as Asked, RunsWith, Runtime, Wish,
};
use manifest::service::Ports;

use super::advice::Developed;
use super::app_data::{self, Folders, Wanted};
use super::boxed;
use super::data_ask::{self, DataAsk, Reach};
use super::desktop;
use super::developed::{asks, opened};
use super::folder::{Dir, fd_stat};
use super::grants::{self, Grant, Step, YOUR_ACCESS};
use super::guarded::{self, Guarded};
use super::less;
use super::names;
use super::protocol::{AddOn, Answer, FOLDERS_MAX, Find, Found, Lines, Request};
use super::registry::Place;
use super::signed::{self, LIST_MAX, MANIFEST_MAX, SIGNATURE_MAX};
use super::started::Hearing;
use super::started::{self, Said as Says};
use super::sums::{self, Entry, LIST, SIGNATURE};
use super::tracing;
use super::web;
use super::{MANIFEST, answer, ask};
use crate::args::Args;
use crate::bundled;
use crate::proc::Process;
use crate::util::{self, Fail, fail, usage};

/// A command of a bundle installed for everyone, for a program of the
/// system's to run as its own ([`system_program`]).
#[derive(Debug, PartialEq, Eq)]
pub struct SystemProgram {
    /// Its path, in the bundle's sealed folder.
    pub path: String,
    /// The name it is run by.
    pub arg0: String,
}

/// The architecture this system runs.
pub const ARCH: Arch = Arch::X86_64;

/// What a sandboxed program's view holds besides its bundle, its data
/// and its `/tmp`, each at its path, and whether it may change it: the
/// system's own, read-only, and the devices every program has, with the
/// folder of the file that makes memory files with no name (ADR 0851),
/// which a window's pixels are shared in. It has no `/devices/shm`,
/// where it would find other programs' files by their names. Whether the
/// machine has a network every app may know, and netd's file of it says no
/// more (ADR 1174). Of `/processes` it has the folders of its own processes
/// alone (ADR 1481). A place this system lacks is left out.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const ALWAYS: &[(&str, bool)] = &[
    ("/system/commands", false),
    ("/system/libraries", false),
    ("/system/resources", false),
    ("/system/settings", false),
    ("/system/live/network", false),
    // coded's socket, where an app gets the process that reads the code it
    // shows (ADR 1358). It says nothing to coded but that it wants one.
    ("/system/live/coded", false),
    ("/processes", false),
    ("/kernel", false),
    ("/devices/null", true),
    ("/devices/zero", false),
    ("/devices/random", false),
    ("/devices/urandom", false),
    ("/devices/memory", true),
];

/// The folders that a sandboxed program's view holds for the fonts of other
/// bundles (ADR 1313), read-only and besides [`ALWAYS`]: bundled's links, and
/// the folder of fonts that each leads to, with nothing else of its bundle.
/// None on a computer that has no such bundle.
#[must_use]
pub fn fonts() -> Vec<String> {
    let folders = font_index::folders::of_bundles(Path::new(font_index::folders::BUNDLES));
    fonts_in(&folders)
}

fn fonts_in(folders: &[PathBuf]) -> Vec<String> {
    if folders.is_empty() {
        return Vec::new();
    }
    let folders = folders.iter().filter_map(|folder| folder.to_str());
    std::iter::once(font_index::folders::BUNDLES).chain(folders).map(String::from).collect()
}

/// What a bundle that connects out also gets: resolved's folder, which
/// holds the resolver's settings that `/system/settings/resolv.conf`
/// leads to (ADR 0193), and netd's, which an older one leads to.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const NETWORK: &[&str] = &["/system/live/resolved", "/system/live/netd"];

/// What a bundle that reaches the local network (`network.local`) also
/// gets: discoverd's folder, whose socket says what is on it (ADR 0338).
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const DISCOVERY: &str = crate::discoverd::FOLDER;

/// Where drives you plug in appear: `files.volumes`.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const VOLUMES: &str = "/volumes";

/// The folders of `/shared`: `files.shared`.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const SHARED: &str = "/shared";

/// The serial ports' terminals that `devices.serial` gives, by the
/// beginnings of their names in `/devices` (ADR 0246).
pub const SERIAL: &[&str] = &["ttyACM", "ttyUSB"];

/// Where a runner of authd's finds the folder of its person's apps' own
/// `/tmp`s: at [`crate::signin::APPS_TMP_AT`] of its view.
const RUNNER_TMPS: &str = "/app-tmp";

/// The folder in its `/tmp` that a program with a desktop has as its
/// XDG_RUNTIME_DIR.
const RUNTIME: &str = "runtime";

/// What the environment of an app says that was started for a call of an AI
/// client's which takes no window: DukUI opens none until the person asks
/// for one.
pub(crate) const STARTED_FOR_CLIENT: &str = "DUKUI_STARTED_FOR=client";

/// What of a bundle a run starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    /// Its first command, or with no command its only program.
    #[default]
    First,
    /// Its command of this name.
    Command(String),
    /// What a launcher of its names (ADR 1203).
    Launcher {
        /// The launcher's ID.
        id: String,
        /// The ID of the launcher's task, or another way to start it that the
        /// manifest adds ([`ways`](manifest::bundle::ways)), whose arguments
        /// the program gets in place of the launcher's.
        task: Option<String>,
    },
}

impl Choice {
    /// It in words, which [`Choice::from_words`] reads.
    pub(super) fn words(&self) -> String {
        match self {
            Choice::First => "first".into(),
            Choice::Command(name) => format!("command {name}"),
            Choice::Launcher { id, task: None } => format!("launcher {id}"),
            Choice::Launcher { id, task: Some(task) } => format!("launcher {id} {task}"),
        }
    }

    pub(super) fn from_words(words: &str) -> Option<Choice> {
        let words: Vec<&str> = words.split(' ').collect();
        Some(match words[..] {
            ["first"] => Choice::First,
            ["command", name] => Choice::Command(name.into()),
            ["launcher", id] => Choice::Launcher { id: id.into(), task: None },
            ["launcher", id, task] => Choice::Launcher { id: id.into(), task: Some(task.into()) },
            _ => return None,
        })
    }

    /// What starts when the app is started again after an update: a task was
    /// done once, and is not done again.
    pub(super) fn again(self) -> Choice {
        match self {
            Choice::Launcher { id, .. } => Choice::Launcher { id, task: None },
            same => same,
        }
    }
}

/// The options that say which of a bundle's programs runs, as they are read.
#[derive(Default)]
pub(super) struct ChoiceOptions {
    command: Option<String>,
    launcher: Option<String>,
    task: Option<String>,
}

impl ChoiceOptions {
    /// Takes the value of the option `name` from `args`, if it is one of
    /// these and was not given before. Returns whether it is.
    pub(super) fn takes(&mut self, name: &str, args: &mut Args) -> Result<bool, Fail> {
        let option = match name {
            "command" => &mut self.command,
            "launcher" => &mut self.launcher,
            "task" => &mut self.task,
            _ => return Ok(false),
        };
        if option.is_some() {
            return Ok(false);
        }
        *option = Some(args.text()?);
        Ok(true)
    }

    pub(super) fn choice(self) -> Result<Choice, Fail> {
        match (self.command, self.launcher, self.task) {
            (None, None, None) => Ok(Choice::First),
            (Some(name), None, None) => Ok(Choice::Command(name)),
            (None, Some(id), task) => Ok(Choice::Launcher { id, task }),
            (_, None, Some(_)) => Err(usage("--task names a task of --launcher's".into())),
            (Some(_), Some(_), _) => {
                Err(usage("--command and --launcher each say what runs: give one".into()))
            }
        }
    }
}

/// `bundle run [--command NAME | --launcher ID [--task ID]] WORD
/// [ARGUMENT...]`: WORD is the bundle's ID, its folder's name, or one of its
/// commands, which runs unless `choice` names what does (ADR 0931). What
/// `hearing` wants to hear of an app that runs from its developer's folder is
/// written there, and only such an app is traced.
pub(super) fn run(
    word: &str,
    choice: Choice,
    args: Vec<OsString>,
    hearing: Option<Hearing<'_>>,
) -> Result<i32, Fail> {
    super::protocol::check_bundle_word(word).map_err(usage)?;
    match locate(&Find::Id(word.into()))? {
        Target::Bundle(found, said) => {
            if hearing.is_some_and(|hearing| hearing.trace.is_some()) {
                tracing::may(found.developed.is_some(), true)
                    .map_err(|why| fail(format!("{}: {why}", found.id)))?;
            }
            let hearing = hearing.filter(|_| found.developed.is_some());
            let named = word == found.id || word == found.folder || word == found.name;
            let choice = match choice {
                Choice::First if !named => Choice::Command(word.into()),
                choice => choice,
            };
            start(&found, &said, choice, args, hearing)
        }
        Target::AddOn(add_on) if choice == Choice::First => run_add_on(&add_on, word, args),
        Target::AddOn(_) => Err(fail(format!(
            "{word} is an add-on's command, which runs only as itself: leave out --command and \
             --launcher"
        ))),
    }
}

/// Whether `find` names a bundle by a word that is not an ID: its
/// folder's name or a command, which bundled turns into the bundle it
/// names (ADR 0931), and which can name an add-on's command too.
fn by_word(find: &Find) -> bool {
    matches!(find, Find::Id(word) if manifest::bundle::check_full_id(word).is_err())
}

/// A bundle's command, run as `name` through its link (`notes` for
/// `org.example.notes`'s): its exit status.
pub fn command(name: &str, args: Vec<OsString>) -> i32 {
    let result = manifest::bundle::check_command_name(name)
        .map_err(fail)
        .and_then(|()| locate(&Find::Command(name.into())))
        .and_then(|target| match target {
            Target::Bundle(found, said) => {
                start(&found, &said, Choice::Command(name.into()), args, None)
            }
            Target::AddOn(add_on) => run_add_on(&add_on, name, args),
        });
    match result {
        Ok(code) => code,
        Err(failure) => {
            eprintln!("{name}: {}", failure.message);
            if failure.code == 0 { 1 } else { failure.code }
        }
    }
}

/// Why a line runs (ADR 0387).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// A project's file asks for it.
    Project(PathBuf),
    /// It is the person's default, or everyone's.
    Mine,
    Everyone,
    /// It is the newest installed.
    Newest,
    /// The add-on that runs it was added with it (ADR 0388).
    AddOn,
}

/// The lines the add-on commands running now were added with, as
/// [`BUNDLE_LINES`] names them, between spaces.
#[must_use]
pub fn pins() -> String {
    std::env::var(BUNDLE_LINES).unwrap_or_default()
}

/// The line of `lines` to run in the folder `here`, and why (ADR 0387):
/// the one an add-on that runs it was added with, as `pins` names it
/// (ADR 0388), then the one the nearest project file asks for, then the
/// person's default, everyone's, and the newest. A project file that asks
/// for a version no line installed is or holds stops it.
pub fn pick(lines: &Lines, here: &Path, pins: &str) -> Result<(String, Why), String> {
    for pin in pins.split_whitespace() {
        if let Ok((id, Some(line))) = manifest::bundle::split_full_id(pin)
            && id == lines.id
            && lines.lines.iter().any(|l| l == line)
        {
            return Ok((line.into(), Why::AddOn));
        }
    }
    if let Some((path, text)) = project_file(&lines.files, here) {
        let all: Vec<&str> = lines.lines.iter().map(String::as_str).collect();
        match manifest::bundle::wished_line(&text, &all) {
            Wish::Line(line) => return Ok((line, Why::Project(path))),
            Wish::Missing(version) => {
                return Err(format!(
                    "this project uses {} {version}, as {} says, which is not installed: bundle \
                     search {} lists the lines the catalogs have",
                    lines.id,
                    path.display(),
                    lines.id
                ));
            }
            Wish::Nothing => {}
        }
    }
    for (default, why) in [(&lines.mine, Why::Mine), (&lines.everyone, Why::Everyone)] {
        if let Some(line) = default
            && lines.lines.contains(line)
        {
            return Ok((line.clone(), why));
        }
    }
    let newest = lines.lines.last().cloned();
    newest
        .map(|line| (line, Why::Newest))
        .ok_or_else(|| format!("no line of {} is installed", lines.id))
}

/// The nearest of `files` from the folder `here` up to `/`: its path and
/// what it starts with.
fn project_file(files: &[String], here: &Path) -> Option<(PathBuf, String)> {
    for folder in here.ancestors() {
        for name in files {
            let path = folder.join(name);
            let Ok(file) = File::open(&path) else { continue };
            if !file.metadata().is_ok_and(|m| m.is_file()) {
                continue;
            }
            let mut bytes = Vec::new();
            let _ = file.take(256).read_to_end(&mut bytes);
            return Some((path, String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    None
}

/// What `run` runs.
pub(crate) enum Target {
    /// A bundle's program, and what the person said of its permissions.
    Bundle(Found, Vec<Grant>),
    /// A command of a line's add-ons (ADR 0388).
    AddOn(AddOn),
}

/// Asks bundled which bundle `find` names: it, and what the person
/// said of its permissions. When it names several lines of an ID, the
/// one [`pick`] picks in the working folder (ADR 0387); a command no
/// bundle adds may be an add-on's (ADR 0388).
pub(crate) fn locate(find: &Find) -> Result<Target, Fail> {
    let (_stream, mut input) = ask(&Request::Run { find: find.clone() }, None).map_err(fail)?;
    let mut found = None;
    let mut lines = None;
    let mut add_on = None;
    let mut said = Vec::new();
    let command = matches!(find, Find::Command(_)) || by_word(find);
    loop {
        let first = found.is_none() && lines.is_none() && add_on.is_none();
        match answer(&mut input)? {
            Answer::Found(f) if first => found = Some(f),
            Answer::Lines(l) if first => lines = Some(l),
            Answer::AddOn(a) if first && command => add_on = Some(a),
            Answer::Granted(g) if found.is_some() => said.push(g),
            Answer::Ok(_) => break,
            Answer::Error(why) => return Err(fail(why)),
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
    if let Some(add_on) = add_on {
        return Ok(Target::AddOn(add_on));
    }
    if let Some(lines) = lines {
        let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        let (line, _) = pick(&lines, &here, &pins()).map_err(fail)?;
        let full = format!("{}@{line}", lines.id);
        if find == &Find::Id(full.clone()) {
            return Err(fail("bundled answered out of turn".into()));
        }
        return locate(&Find::Id(full));
    }
    let found = found.ok_or_else(|| fail("bundled found nothing".into()))?;
    // bundled turns a word into the bundle it names, so its answer stands;
    // a command the bundle lacks fails when it starts.
    let asked = match find {
        Find::Id(_) if by_word(find) => true,
        Find::Id(id) => found.id == *id || super::registry::base_id(&found.id) == id,
        Find::Command(_) => true,
    };
    if !asked {
        return Err(fail("bundled found another bundle than the one asked for".into()));
    }
    Ok(Target::Bundle(found, said))
}

/// The most lines [`BUNDLE_LINES`] names.
const PINS_MAX: usize = 16;

/// Runs `add_on`, a command of a line's add-ons, as `name` with `args`
/// (ADR 0388): with the person's access, as a program of theirs, with its
/// line first in [`BUNDLE_LINES`], so that the line's commands it runs
/// are of the line it was added with.
fn run_add_on(add_on: &AddOn, name: &str, args: Vec<OsString>) -> Result<i32, Fail> {
    use std::os::unix::process::CommandExt;
    if add_on.linux {
        return run_linux_add_on(add_on, name, args);
    }
    let base = super::registry::base_id(&add_on.id);
    let now = pins();
    let others = now.split_whitespace().filter(|pin| super::registry::base_id(pin) != base);
    let pins: Vec<&str> =
        std::iter::once(add_on.id.as_str()).chain(others).take(PINS_MAX).collect();
    let error = std::process::Command::new(&add_on.path)
        .arg0(name)
        .args(args)
        .env(BUNDLE_LINES, pins.join(" "))
        .exec();
    Err(util::failed(&add_on.path, error))
}

/// Runs `add_on`, a command of a Linux line's add-ons, as `name` with
/// `args`, in the line's Linux view with your access (ADR 0625), as its
/// commands run: an npm package's command, whose `#!/usr/bin/env node`
/// finds the line's `node` there.
fn run_linux_add_on(add_on: &AddOn, name: &str, args: Vec<OsString>) -> Result<i32, Fail> {
    let (found, said) = match locate(&Find::Id(add_on.id.clone()))? {
        Target::Bundle(found, said) => (found, said),
        Target::AddOn(_) => return Err(fail("bundled answered out of turn".into())),
    };
    let sealed = open_sealed(&found).map_err(fail)?;
    if sealed.manifest.runtime != Runtime::Linux || sealed.manifest.add_ons.is_none() {
        return Err(fail(format!("{} is not the Linux line with add-ons it was", found.id)));
    }
    let real = std::fs::canonicalize(&add_on.path).map_err(|e| util::failed(&add_on.path, e))?;
    let path = real.to_str().ok_or_else(|| fail(format!("{}: not text", real.display())))?;
    let file = File::open(path).map_err(|e| util::failed(&path, e))?;
    let linux =
        Linux { found: &found, said: &said, sealed: &sealed, your_access: true, program: name };
    linux.run(file.into(), path.into(), name.into(), args, By::itself(caller_environment(), None))
}

/// Runs `command`, a command of `found`'s line that runs with your
/// access, with the line's add-ons folder in the variables `add_ons`
/// names, made if it is not there (ADR 0388). When the folder of their
/// commands changed, bundled links them beside the person's commands.
/// Its exit status, as a shell gives it.
fn with_add_ons(
    found: &Found,
    add_ons: &AddOns,
    mut command: std::process::Command,
) -> Result<i32, Fail> {
    use std::os::unix::process::ExitStatusExt;
    let uid = sysapi::process::uid();
    let folder = add_ons_folder(found, uid).map_err(fail)?;
    for variable in &add_ons.variables {
        command.env(&variable.0, &folder);
    }
    let commands = format!("{folder}/{}", add_ons.commands);
    let before = stamp(&commands);
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command.spawn().map_err(|e| util::failed(&program, e))?;
    let status = as_system(|| child.wait()).map_err(|e| util::failed(&program, e))?;
    if stamp(&commands) != before
        && let Err(why) = link_add_ons()
    {
        eprintln!("bundle: {}: the commands of its add-ons are not linked: {why}", found.id);
    }
    Ok(status.code().or_else(|| status.signal().map(|s| 128 + s)).unwrap_or(1))
}

/// Runs `wait` with SIGINT and SIGQUIT ignored, as system(3) waits for
/// its child: the terminal's Ctrl+C is the program's to take. Each does
/// what it did before once `wait` returns.
fn as_system<T>(wait: impl FnOnce() -> T) -> T {
    let interrupts = [libc::SIGINT, libc::SIGQUIT];
    let saved = interrupts.map(sysapi::signal::save);
    for signal in interrupts {
        let _ = sysapi::signal::ignore(signal);
    }
    let result = wait();
    for saved in saved.iter().flatten() {
        let _ = saved.restore();
    }
    result
}

/// The add-ons folder of the line `found` names for `uid`, made theirs if
/// it is not there: `~/applications/add-ons/NAME@LINE`, or for an
/// administrator, everyone's in `/applications` (ADR 0388); by its full
/// ID where a folder has it, from before names (ADR 0930).
fn add_ons_folder(found: &Found, uid: u32) -> Result<String, String> {
    let applications = if uid == 0 {
        bundled::EVERYONE.to_string()
    } else {
        let user = bundled::account(uid)?;
        let home = user.home.trim_end_matches('/');
        // A box reads the person's applications, and keeps its add-ons in
        // its own home.
        let within = if boxed::inside().is_some() { ".add-ons" } else { bundled::APPLICATIONS };
        format!("{home}/{within}")
    };
    let add_ons = format!("{applications}/{}", bundled::ADD_ONS);
    for path in [&applications, &add_ons] {
        folder_of(path, uid, 0o755)?;
    }
    let folder = format!("{add_ons}/{}", names::entry_at(&add_ons, &found.id, &found.name));
    folder_of(&folder, uid, 0o755)?;
    Ok(folder)
}

/// The folder names bundled gives the apps `ids` that are installed for
/// the asker or for everyone, or were (ADR 0930): each one's full ID and
/// name.
///
/// # Errors
///
/// When bundled cannot be asked, or refuses.
pub(crate) fn folder_names(ids: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut named = Vec::new();
    for some in ids.chunks(FOLDERS_MAX) {
        let (_stream, mut input) = ask(&Request::Folders { ids: some.to_vec() }, None)?;
        loop {
            match answer(&mut input).map_err(|f| f.message)? {
                Answer::Folder { id, name } => named.push((id, name)),
                Answer::Ok(_) => break,
                Answer::Error(why) => return Err(why),
                _ => return Err("bundled answered out of turn".into()),
            }
        }
    }
    Ok(named)
}

/// When the folder at `path` last changed, and which it is; none if
/// there is none.
fn stamp(path: &str) -> Option<(i64, i64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path).ok().map(|m| (m.mtime(), m.mtime_nsec(), m.ino()))
}

/// Has bundled link the commands of the person's add-ons anew.
fn link_add_ons() -> Result<(), String> {
    // A box has its own, which no session of the person's finds.
    if boxed::inside().is_some() {
        return Ok(());
    }
    let (_stream, mut input) = ask(&Request::AddOns, None)?;
    match answer(&mut input).map_err(|f| f.message)? {
        Answer::Ok(_) => Ok(()),
        Answer::Error(why) => Err(why),
        _ => Err("bundled answered out of turn".into()),
    }
}

/// Asks bundled to ask the person whether the bundle `found` names may
/// have `permission`: their answer's word.
fn ask_person(found: &Found, permission: &str) -> Result<String, String> {
    let request = Request::Ask {
        id: found.id.clone(),
        permission: permission.into(),
        list: found.list.clone(),
    };
    let (_stream, mut input) = ask(&request, None)?;
    match answer(&mut input).map_err(|f| f.message)? {
        Answer::Ok(word) => Ok(word),
        Answer::Error(why) => Err(why),
        _ => Err("bundled answered out of turn".into()),
    }
}

/// Follows what ends a run of `found`'s bundle: a permission the person
/// takes away, or a withdrawal of its version. bundled's answer to
/// `watch`, and the connection to read the rest from; none when bundled
/// cannot be followed.
///
/// # Errors
///
/// If bundled stopped the version since it was found (ADR 0593).
pub(super) fn watch(found: &Found) -> Result<Option<BufReader<UnixStream>>, String> {
    let Ok((_stream, mut input)) = ask(&Request::Watch { id: found.id.clone() }, None) else {
        return Ok(None);
    };
    match answer(&mut input) {
        Ok(Answer::Ok(_)) => Ok(Some(input)),
        Ok(Answer::Withdrawn(why)) => Err(format!("{} was stopped: {why}", found.id)),
        _ => Ok(None),
    }
}

/// Has `say` say why a program is stopped, and waits for it no longer than
/// `most`: a terminal that is held, or a pipe that nobody empties, keeps no
/// program running. What takes longer is left to its thread, which ends with
/// this program.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
fn say_within(most: Duration, say: impl FnOnce() + Send + 'static) {
    let (says, said) = std::sync::mpsc::channel::<()>();
    let started = std::thread::Builder::new().name("says".into()).spawn(move || {
        say();
        drop(says);
    });
    if started.is_ok() {
        // The other end closes once it is said, which is an error too.
        let _ = said.recv_timeout(most);
    }
}

/// What a run of `id` that was given `names` says when `answer` stops it:
/// a permission it holds taken away, or its version withdrawn (ADR
/// 0593). `None` for an answer that does not stop it.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
fn stopped_line(id: &str, names: &[String], answer: &Answer) -> Option<String> {
    match answer {
        Answer::Revoked(name) if names.contains(name) => {
            Some(format!("{id}: stopped, as you took {name} away from it\n"))
        }
        Answer::Withdrawn(why) => Some(format!("bundle: {id} was stopped: {why}\n")),
        _ => None,
    }
}

/// A bundle's folder, checked: still as bundled sealed it, its list the
/// one recorded, its manifest the one the list names.
pub struct Sealed {
    pub folder: Dir,
    /// Its path.
    pub path: String,
    pub manifest: Manifest,
    pub listed: Vec<Entry>,
    /// Whose folder it is, for an app that runs from its developer's: it is
    /// not sealed, and `path` is its place in the app's view alone.
    pub developer: Option<u32>,
}

/// Whether `st` is root's and nobody may change it.
fn sealed_mode(st: &libc::stat) -> bool {
    st.st_uid == 0 && st.st_mode & 0o222 == 0
}

/// Reads the file `name` of the sealed folder, which must be sealed too.
fn sealed_file(folder: &Dir, path: &str, name: &str, max: u64) -> Result<Vec<u8>, String> {
    let (bytes, st) = folder.read(name, max).map_err(|e| format!("{path}/{name}: {e}"))?;
    if !sealed_mode(&st) {
        return Err(format!("{path}/{name} is not sealed: bundled did not install it so"));
    }
    Ok(bytes)
}

/// Opens and checks the bundle `found` names.
pub fn open_sealed(found: &Found) -> Result<Sealed, String> {
    let (places, owner) = bundled::place_folder(found.place)?;
    if let Some(from) = &found.developed {
        return opened::open(found, from, &places);
    }
    let dir = Dir::open(&places).map_err(|e| format!("{places}: {e}"))?;
    if dir.stat().map_err(|e| format!("{places}: {e}"))?.st_uid != owner {
        return Err(format!("{places} is not its owner's"));
    }
    let path = format!("{places}/{}", found.folder);
    let folder = dir.dir_at(&found.folder).map_err(|e| format!("{path}: {e}"))?;
    let st = folder.stat().map_err(|e| format!("{path}: {e}"))?;
    if st.st_uid != 0 || st.st_mode & 0o7777 != 0o555 {
        return Err(format!("{path} is not sealed: bundled did not install it so"));
    }
    let list = sealed_file(&folder, &path, LIST, LIST_MAX)?;
    if sums::hex(&sums::sha256(&list)) != found.list {
        return Err(format!("{path}: its signed list is not the one bundled installed"));
    }
    let signature = sealed_file(&folder, &path, SIGNATURE, SIGNATURE_MAX)?;
    let (key, _, listed) = signed::check_list(&list, &signature)?;
    if key != found.key {
        return Err(format!("{path}: it is signed by another key than the one installed"));
    }
    let bytes = sealed_file(&folder, &path, MANIFEST, MANIFEST_MAX)?;
    let manifest = signed::manifest_of(&bytes, &listed)?;
    if manifest.full_id() != found.id {
        return Err(format!("{path}: its manifest is {}'s", manifest.full_id()));
    }
    Ok(Sealed { folder, path, manifest, listed, developer: None })
}

/// The program to run, and how.
#[derive(Debug, PartialEq, Eq)]
pub struct Chosen {
    /// Its name among the bundle's programs.
    pub program: String,
    /// Its path in the bundle.
    pub path: String,
    pub runs_with: RunsWith,
    /// The name it is run by: its command's, or its own.
    pub arg0: String,
    /// The arguments before those of who runs it: a launcher's, or a
    /// service's in an app that runs from its developer's folder.
    pub arguments: Vec<OsString>,
    /// What its environment has besides the run's: such a service's.
    pub environment: Vec<String>,
}

/// The program that `choice` of the bundle of `manifest` runs. What a
/// launcher names runs in the sandbox, whatever a command runs the same
/// program with: no person typed it.
pub fn choose(manifest: &Manifest, choice: &Choice) -> Result<Chosen, String> {
    let id = &manifest.id;
    let mut arguments = Vec::new();
    let (arg0, program, runs_with) = match choice {
        Choice::Command(name) => {
            // A line's command runs as NAME-LINE too (ADR 0387).
            let lined = || {
                let line = manifest.line.as_ref()?;
                let base = name.strip_suffix(line.0.as_str())?.strip_suffix('-')?;
                manifest.commands.iter().find(|c| c.name == *base)
            };
            let found = manifest.commands.iter().find(|c| c.name == **name).or_else(lined);
            let c = found.ok_or_else(|| format!("{id} adds no command {name}"))?;
            (c.name.to_string(), c.program.to_string(), c.runs_with)
        }
        Choice::Launcher { id: launcher, task } => {
            let (program, its) = of_launcher(manifest, launcher, task.as_deref())?;
            arguments.extend(its.into_iter().map(OsString::from));
            (program.clone(), program, RunsWith::Sandbox)
        }
        Choice::First => match manifest.commands.first() {
            Some(c) => (c.name.to_string(), c.program.to_string(), c.runs_with),
            None if manifest.programs.len() == 1 => {
                let (name, _) = manifest.programs.iter().next().expect("one program");
                (name.to_string(), name.to_string(), RunsWith::Sandbox)
            }
            None => return Err(format!("{id} adds no command, so there is none to run")),
        },
    };
    let found = manifest.programs.get(program.as_str());
    let p = found.ok_or_else(|| format!("{id} has no program {program}"))?;
    let path = p
        .path
        .get(&ARCH)
        .ok_or_else(|| format!("{id} has no {program} for {} computers", ARCH.word()))?;
    let path = path.0.clone();
    Ok(Chosen { program, path, runs_with, arg0, arguments, environment: Vec::new() })
}

/// The program of `manifest` that the launcher `launcher` starts, or its task
/// `task`, and the arguments it gives.
fn of_launcher(
    manifest: &Manifest,
    launcher: &str,
    task: Option<&str>,
) -> Result<(String, Vec<String>), String> {
    let id = &manifest.id;
    let found = manifest.launchers().into_iter().find(|l| l.id.0 == *launcher);
    let no_task = |task| format!("the launcher {launcher} of {id} has no task {task}");
    let Some(mut found) = found else {
        // One that the app added itself (ADR 1408). The app is given the ID
        // and knows its own, so that a start needs no answer of bundled's.
        let none = || format!("{id} has no launcher {launcher}");
        let added = manifest.added_launchers().ok_or_else(none)?;
        check_added_id(launcher)?;
        return match task {
            Some(task) => Err(no_task(task)),
            None => Ok((added.program.clone(), added.arguments_of(launcher))),
        };
    };
    let arguments = match task {
        Some(task) => manifest.arguments_of(&found, task).ok_or_else(|| no_task(task))?,
        None => std::mem::take(&mut found.arguments),
    };
    Ok((found.program, arguments.into_iter().map(|argument| argument.0).collect()))
}

/// The program that `choice` of `sealed` runs: in one that runs from its
/// developer's folder a service too, which nothing else would run there.
fn chosen(sealed: &Sealed, choice: &Choice) -> Result<Chosen, String> {
    let service = sealed.developer.and_then(|_| opened::service(&sealed.manifest, choice));
    service.map_or_else(|| choose(&sealed.manifest, choice), Ok)
}

/// What a sandboxed program is given of the permissions its bundle asks
/// for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    /// `network.outbound`: to connect out, on every port, to machines
    /// beyond this one's networks.
    pub outbound: bool,
    /// `network.local`: to reach the machines on this one's networks, and
    /// find them (ADR 0337).
    pub local: bool,
    /// `network.listen`: the ports, each with whether it is required.
    pub listen: Vec<(Ports, bool)>,
    /// `files.folder`: your folders, by name, each with whether it may
    /// change it.
    pub folders: Vec<(String, bool)>,
    /// `files.shared`: folders of `/shared`, the same way.
    pub shared: Vec<(String, bool)>,
    /// `files.home`: all of your files.
    pub home: bool,
    /// `files.volumes`: the drives you plug in.
    pub volumes: bool,
    /// `files.app-data`: other apps' data, by ID, to read.
    pub app_data: Vec<String>,
    /// `devices.serial`: the serial ports' terminals.
    pub serial: bool,
    /// `keyring.shared`: every entry of your keyring, beside its own
    /// (ADR 0396).
    pub keyring_shared: bool,
    /// `display`: to show windows in the desktop it is started in (ADR
    /// 0841).
    pub display: bool,
    /// `clipboard.read`: to read the clipboard while another program's
    /// window has the keyboard (ADR 0844).
    pub clipboard_read: bool,
    /// `memory.jit`: memory that is writable and executable at once (ADR
    /// 0624), if given, with whether it is required.
    pub jit: Option<bool>,
    /// `files.in-place`: to work in folders that the person chooses while it
    /// runs, at their own paths (ADR 1471).
    pub in_place: bool,
    /// The permissions given, by name: taking one away stops the program.
    pub names: Vec<String>,
    /// The optional permissions it runs without, by name.
    pub without: Vec<String>,
}

/// The permissions `program` of `manifest` keeps, with what it asks of
/// each: those its bundle asks for, as many as the program keeps
/// (`programs.NAME.permissions`). runs-with-your-access is a command's
/// to ask for, not a sandboxed program's.
pub fn kept<'m>(manifest: &'m Manifest, program: &str) -> Vec<(&'m str, &'m Asked)> {
    let narrowed = manifest.programs.get(program).map_or(&[][..], |p| p.permissions.as_slice());
    manifest
        .permissions
        .iter()
        .filter(|(name, _)| narrowed.is_empty() || narrowed.iter().any(|n| n == name))
        .filter(|(name, _)| *name != YOUR_ACCESS)
        .collect()
}

/// Whether a person who runs the app of `manifest` is asked for the
/// permission `name`: on first use or with a warning, for a program that
/// people run, as a command, from a launcher or as the app's only one. What
/// its services alone keep is an administrator's to set up, and what a
/// command that runs with your access reaches is not asked one by one.
pub fn asks_a_person(manifest: &Manifest, name: &str) -> bool {
    let asked = permissions::find(name)
        .is_some_and(|permission| matches!(permission.tier, Tier::FirstUse | Tier::Warning));
    if !asked {
        return false;
    }
    let commands = |runs_with| manifest.commands.iter().filter(move |c| c.runs_with == runs_with);
    if name == YOUR_ACCESS {
        return commands(RunsWith::YourAccess).next().is_some();
    }
    let launchers = manifest.launchers();
    let alone = manifest.commands.is_empty() && manifest.services.is_empty();
    let runs = |program: &str| {
        commands(RunsWith::Sandbox).any(|command| command.program == *program)
            || launchers.iter().any(|launcher| launcher.program == program)
            || (alone && manifest.programs.len() == 1)
    };
    let keeps = |program: &str| kept(manifest, program).iter().any(|(kept, _)| *kept == name);
    manifest.programs.iter().any(|(program, _)| runs(&program.0) && keeps(&program.0))
}

/// Adds permission `name`, asked as `request`, given with `words`.
pub fn give(given: &mut Given, name: &str, request: &Asked, words: &[String]) {
    let required = request.need == Need::Required;
    let folders = || -> Vec<(String, bool)> {
        words
            .iter()
            .filter_map(|w| w.split_once('='))
            .map(|(folder, access)| (folder.to_string(), access == "read-write"))
            .collect()
    };
    match name {
        "network.outbound" => given.outbound = true,
        "network.local" => given.local = true,
        "network.listen" => given.listen.extend(request.ports.iter().map(|&p| (p, required))),
        "files.folder" => given.folders.extend(folders()),
        "files.shared" => given.shared.extend(folders()),
        "files.home" => given.home = true,
        "files.volumes" => given.volumes = true,
        "files.in-place" => given.in_place = true,
        "files.app-data" => given.app_data.extend(words.iter().cloned()),
        "devices.serial" => given.serial = true,
        "keyring.shared" => given.keyring_shared = true,
        "display" => given.display = true,
        "clipboard.read" => given.clipboard_read = true,
        "memory.jit" => given.jit = Some(required),
        // Notifications are always allowed; starting at sign-in is the
        // session's to do, not the program's.
        _ => {}
    }
    given.names.push(name.into());
}

/// What `program` of `manifest` is given, from what the person said of
/// its permissions (`said`); `person` asks them about each one they have
/// not answered for good, and gives their answer's word. A permission it
/// requires and does not get stops it, saying why.
pub fn given(
    manifest: &Manifest,
    program: &str,
    said: &[Grant],
    mut person: impl FnMut(&str) -> Result<String, String>,
) -> Result<Given, String> {
    let id = &manifest.full_id();
    let mut given = Given::default();
    for (name, request) in kept(manifest, program) {
        let grant = said.iter().find(|g| g.permission == name);
        let step = match grants::step(id, name, request, grant)? {
            Step::Ask => grants::answered(id, name, request, &person(name)?)?,
            step => step,
        };
        match step {
            Step::Give(words) => give(&mut given, name, request, &words),
            Step::Without | Step::Ask => given.without.push(name.into()),
            Step::AtUse => {}
        }
    }
    Ok(given)
}

/// What a command that runs with your access asks for: the permission
/// alone, required, with nothing more in words.
fn your_access_request() -> Asked {
    Asked {
        need: Need::Required,
        why: None,
        folders: Vec::new(),
        ports: Vec::new(),
        apps: Vec::new(),
    }
}

/// Whether `found`'s commands that run with your access may run without
/// asking: the person allowed runs-with-your-access already, as `said`
/// records it. A program that runs such a command where nobody can be
/// asked, as containers(1) runs Podman, checks this first (ADR 1156).
pub(crate) fn allowed_your_access(found: &Found, said: &[Grant]) -> bool {
    let grant = said.iter().find(|g| g.permission == YOUR_ACCESS);
    let step = grants::step(&found.id, YOUR_ACCESS, &your_access_request(), grant);
    matches!(step, Ok(Step::Give(_)))
}

/// Whether a command of `found`'s bundle that runs with your access may:
/// once the person allowed runs-with-your-access, asked with a warning.
fn your_access(found: &Found, said: &[Grant]) -> Result<(), String> {
    // In a box it has what the box has, which the person chose.
    if boxed::inside().is_some() {
        return Ok(());
    }
    let request = your_access_request();
    let grant = said.iter().find(|g| g.permission == YOUR_ACCESS);
    let step = match grants::step(&found.id, YOUR_ACCESS, &request, grant)? {
        Step::Ask => {
            grants::answered(&found.id, YOUR_ACCESS, &request, &ask_person(found, YOUR_ACCESS)?)?
        }
        step => step,
    };
    match step {
        Step::Give(_) => Ok(()),
        _ => Err(format!("{} may not run with your access", found.id)),
    }
}

/// Adds `more` to `env`: a service's environment, as Spark gives it to an
/// installed one, or what a developer asks of their app. It names anything
/// anew but the account and its folder.
fn add_environment(env: &mut Vec<String>, more: &[String]) {
    let name = |entry: &str| entry.split('=').next().unwrap_or_default().to_string();
    for entry in more {
        let named = name(entry);
        if !["HOME", "USER", "LOGNAME"].contains(&named.as_str()) {
            env.retain(|other| name(other) != named);
            env.push(entry.clone());
        }
    }
}

/// The environment a sandboxed program starts with: a clean one (ADR
/// 0225), its data folder as its home, and the caller's terminal type,
/// language and time zone.
pub fn environment(user: &accounts::User, home: &str, caller: &[(String, String)]) -> Vec<String> {
    let mut env = vec![
        format!("HOME={home}"),
        format!("USER={}", user.name),
        format!("LOGNAME={}", user.name),
        "PATH=/system/commands".into(),
    ];
    let term = caller.iter().find(|(name, _)| name == "TERM").map_or("", |(_, v)| v.as_str());
    env.push(format!("TERM={}", crate::signin::terminal_type(term)));
    let settings = caller.iter().filter(|setting| setting.0 != "TERM" && passes_on(setting));
    env.extend(settings.map(|(name, value)| format!("{name}={value}")));
    env
}

/// Whether a sandboxed program's environment has something of `setting`,
/// one of the caller's: its terminal type and whether it wants no color,
/// language and time zone.
pub(super) fn passes_on((name, value): &(String, String)) -> bool {
    let zone = name == "TZ"
        && value.len() <= 64
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-:,.".contains(c));
    // Whether a program in a terminal is to leave its text uncolored.
    let no_color = name == "NO_COLOR" && value.len() <= 64;
    zone || no_color
        || name == "TERM"
        || crate::elevate::language_setting(&format!("{name}={value}"))
}

/// The activation token in `caller`, an environment, if what it holds
/// looks like one: the window server alone judges what it is worth.
pub(super) fn activation_token(caller: &[(String, String)]) -> Option<&str> {
    let (_, token) = caller.iter().find(|(name, _)| name == ACTIVATION_TOKEN)?;
    file_work::links::is_token(token).then_some(token)
}

/// What tells an app by whom its link was sent: the number in `caller` that
/// docd(8) gave the desktop for it, if it looks like one. docd alone says what
/// it stands for, and only to the app that the link went to.
fn sent_by(caller: &[(String, String)]) -> Option<String> {
    let (_, sent) = caller.iter().find(|(name, _)| name == SENT_BY)?;
    is_sent(sent).then(|| format!("{SENT_BY}={sent}"))
}

/// What an app's environment says of its first window: the token in `caller`
/// by which it comes forward, or, for a `windowless` start, that there is to
/// be none.
fn first_window(caller: &[(String, String)], windowless: bool) -> Option<String> {
    if windowless {
        return Some(STARTED_FOR_CLIENT.to_owned());
    }
    activation_token(caller).map(|token| format!("{ACTIVATION_TOKEN}={token}"))
}

/// Opens the program at `path` in the sealed folder, one part at a time,
/// never through a link: a regular file of root's, nobody's to change,
/// that may run, and that the signed list names.
pub(crate) fn open_program(sealed: &Sealed, path: &str) -> Result<OwnedFd, String> {
    if let Some(uid) = sealed.developer {
        return opened::open_program(sealed, uid, path);
    }
    let shown = format!("{}/{path}", sealed.path);
    if !sealed.listed.iter().any(|e| e.path == path) {
        return Err(format!("{shown}: its signed list does not name it"));
    }
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().ok_or_else(|| format!("{shown}: no file"))?;
    let mut dirs: Vec<Dir> = Vec::new();
    for part in parts {
        let at = dirs.last().unwrap_or(&sealed.folder);
        let next = at.dir_at(part).map_err(|e| format!("{shown}: {e}"))?;
        dirs.push(next);
    }
    let at = dirs.last().unwrap_or(&sealed.folder);
    let fd = at.open_at(name, false).map_err(|e| format!("{shown}: {e}"))?;
    let st = fd_stat(&fd).map_err(|e| format!("{shown}: {e}"))?;
    let regular = st.st_mode & libc::S_IFMT == libc::S_IFREG;
    if !regular || !sealed_mode(&st) || st.st_mode & 0o111 == 0 {
        return Err(format!("{shown} is not a sealed program"));
    }
    Ok(fd)
}

/// Command `name` of the bundle `id` installed for everyone, for a program
/// of the system's that runs it as its own, as `database restore` runs
/// PostgreSQL's `pg_restore`: found and checked as `bundle run` finds and
/// checks a bundle, its program sealed. It must be a command that runs with
/// your access, and no person is asked for that: the system runs it for the
/// administrator who asked for what it does, as Spark runs a service of a
/// bundle an administrator installed for everyone, and a console's question
/// would stop the web console's tasks and any machine with no screen.
///
/// # Errors
///
/// If bundled does not find it for everyone, the bundle or its program is
/// not as bundled sealed it, the command runs in the bundle's sandbox, or
/// the bundle has add-ons, which only a person's run brings.
pub fn system_program(id: &str, name: &str) -> Result<SystemProgram, String> {
    manifest::bundle::check_full_id(id)?;
    let found = match locate(&Find::Id(id.into())).map_err(|failure| failure.message)? {
        Target::Bundle(found, _) if found.place == Place::Everyone => found,
        Target::Bundle(..) => return Err(format!("{id} is not installed for everyone")),
        Target::AddOn(_) => return Err("bundled answered out of turn".into()),
    };
    let sealed = open_sealed(&found)?;
    let chosen = choose(&sealed.manifest, &Choice::Command(name.into()))?;
    if chosen.runs_with != RunsWith::YourAccess {
        return Err(format!("{name} of {id} runs in its sandbox, which only a person's run makes"));
    }
    if sealed.manifest.add_ons.is_some() {
        return Err(format!("{id} has add-ons, which only a person's run brings"));
    }
    drop(open_program(&sealed, &chosen.path)?);
    Ok(SystemProgram { path: format!("{}/{}", sealed.path, chosen.path), arg0: chosen.arg0 })
}

/// The processes of the program `number` and those it started, as
/// /processes shows them now.
pub(super) fn tree(number: u64) -> Vec<u64> {
    with_started(vec![number], &crate::proc::processes().unwrap_or_default())
}

/// Those of `processes` that still run, as `all` shows the processes, and
/// what they started.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
fn left_of(processes: &[u64], all: &[Process]) -> Vec<u64> {
    let run = all.iter().filter(|p| p.state != "exited" && processes.contains(&p.number));
    with_started(run.map(|p| p.number).collect(), all)
}

/// The processes `found` and those they started, as `all` shows them.
fn with_started(mut found: Vec<u64>, all: &[Process]) -> Vec<u64> {
    let mut next = 0;
    while let Some(&parent) = found.get(next) {
        let children = all.iter().filter(|p| p.parent == parent && p.state != "exited");
        found.extend(children.map(|p| p.number).filter(|n| !found.contains(n)).collect::<Vec<_>>());
        next += 1;
    }
    found
}

/// The caller's environment, as pairs.
pub(crate) fn caller_environment() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// Makes the folder `path` if it is not there, mode 0700, and checks that
/// it is a folder of `uid`'s, not a link.
pub(crate) fn own_folder(path: &str, uid: u32) -> Result<(), String> {
    folder_of(path, uid, 0o700)
}

/// Makes the folder at `path` with `mode` if it is not there, and checks
/// that it is a folder of `uid`'s.
pub(crate) fn folder_of(path: &str, uid: u32, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match std::fs::DirBuilder::new().mode(mode).create(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
            return Err(format!("{path}: {}", util::strip_os_error(&e)));
        }
        _ => {}
    }
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{path}: {e}"))?;
    if !meta.is_dir() || meta.uid() != uid {
        return Err(format!("{path} is not a folder of yours"));
    }
    Ok(())
}

/// How a run came to be, and what differs with that: made by authd for a
/// person, or by the program that wants it.
pub(crate) struct By<'a> {
    /// The environment of the program that asked.
    pub(crate) caller: Vec<(String, String)>,
    /// The folder the apps' own `/tmp`s are in, and what each one's name
    /// starts with there.
    tmps: (String, &'static str),
    /// The way to the desktop its windows show on, taken by the one program
    /// it starts.
    desktop: Option<desktop::Connect>,
    /// Why it shows none, when it was asked for on a desktop.
    no_windows: Option<String>,
    /// Its first window opens behind the one in front.
    quiet: bool,
    /// It was started for a client, and opens none at first.
    windowless: bool,
    /// bundled's connection, which says what ends the run; none for one
    /// that is still to ask for it.
    watching: Option<BufReader<UnixStream>>,
    /// The run authd started, for its runner.
    pub(crate) run: Option<&'a started::Run>,
    /// The folder the program that asked is in, while the person is still to
    /// be asked of arguments that reach the app's data.
    asks_in: Option<PathBuf>,
    /// Where this program, which starts it itself, says that it runs.
    news: Option<&'a File>,
    /// That the app runs from its developer's folder, and where news of it
    /// goes; none for an installed app.
    developed: Option<&'a Developed>,
}

impl<'a> By<'a> {
    /// For a run that authd started, for a program in the folder `asks_in`
    /// if the person was not asked of its arguments yet.
    pub(super) fn authd(
        caller: Vec<(String, String)>,
        shows: started::Shows,
        watching: BufReader<UnixStream>,
        (run, asks_in): (&'a started::Run, Option<PathBuf>),
    ) -> By<'a> {
        let started::Shows { from_authd, no_windows, quiet, windowless } = shows;
        let desktop = if from_authd {
            Some(desktop::from_authd())
        } else {
            desktop::beside(&caller_environment())
        };
        By {
            caller,
            tmps: (RUNNER_TMPS.into(), ""),
            desktop,
            no_windows,
            quiet,
            windowless,
            watching: Some(watching),
            run: Some(run),
            asks_in,
            news: None,
            developed: None,
        }
    }

    /// For a run this program makes for itself, whose environment is
    /// `caller`, and which it says to `news`, if that is given. Root's apps
    /// have their own `/tmp`s where people's are. A system account, which has
    /// none there and no program to keep an app from, keeps them in its
    /// `/tmp`.
    fn itself(caller: Vec<(String, String)>, news: Option<&'a File>) -> By<'a> {
        let roots = || crate::signin::apps_tmp(0, 0).ok().map(|tmps| (tmps, ""));
        let tmps = (sysapi::process::uid() == 0).then(roots).flatten();
        By {
            tmps: tmps.unwrap_or_else(|| ("/tmp".into(), ".app-")),
            desktop: desktop::beside(&caller),
            caller,
            no_windows: None,
            quiet: false,
            windowless: false,
            watching: None,
            run: None,
            asks_in: None,
            news,
            developed: None,
        }
    }

    /// The same, for an app that runs from its developer's folder, if
    /// `developed` is one.
    pub(super) fn of_developer(self, developed: Option<&'a Developed>) -> By<'a> {
        By { developed, ..self }
    }

    /// Says that the app of `manifest` runs, to whoever hears of it.
    fn runs(&self, manifest: &Manifest) {
        if let Some(mut news) = self.news {
            let _ = writeln!(news, "{}", opened::started(manifest).line());
        }
    }

    /// Has the person asked before the app's program `name` runs with
    /// `args`, for an app that says its arguments reach its data
    /// (`arguments_reach_data`): any program of theirs may run it, and would
    /// have that data by them. Without arguments nobody is asked, and
    /// nobody where no program asked for the run.
    fn ask_of_arguments(
        &mut self,
        manifest: &Manifest,
        name: &str,
        args: &[OsString],
    ) -> Result<(), String> {
        let (Some(run), Some(input)) = (self.run, &mut self.watching) else { return Ok(()) };
        let folder = self.asks_in.take().filter(|_| manifest.arguments_reach_data);
        let Some(folder) = folder.filter(|_| !args.is_empty()) else { return Ok(()) };
        let ask = DataAsk::new(Reach::Arguments, folder.as_os_str(), name.as_ref(), args)?;
        data_ask::allowed(run.proof(), input, &ask, |number| run.say(&Says::Asks(number)))
    }

    /// The folders of apps' data for the run `wanted`: from bundled for a
    /// person's, and in the account's home for any other.
    fn folders(&mut self, wanted: Wanted<'_>) -> Result<Folders, String> {
        match (self.run, &mut self.watching) {
            (Some(_), Some(input)) => app_data::ask(input, wanted),
            _ => app_data::at_home(wanted, sysapi::process::uid()),
        }
    }

    /// The path of the own `/tmp` of the app whose folder name is `name`.
    fn tmp(&self, name: &str) -> String {
        format!("{}/{}{name}", self.tmps.0, self.tmps.1)
    }

    /// The folder in which a Linux bundle's run makes the one it keeps to
    /// itself.
    pub(crate) fn private(&self) -> &str {
        &self.tmps.0
    }

    /// The way to the desktop for a program of `found`'s bundle that was
    /// `given` `display`, if it was asked for on one: a folder of the
    /// person's alone beside the app's `/tmp`, `tmp`, with the socket the
    /// window server now listens at. Without one the program runs and finds
    /// no desktop, and the runner says why.
    fn shown(
        &mut self,
        found: &Found,
        given: &Given,
        tmp: &str,
        uid: u32,
    ) -> Option<desktop::Shown> {
        if !given.display {
            return None;
        }
        let no_windows = |why: &String| eprintln!("bundle: {}: no windows: {why}", found.id);
        self.no_windows.as_ref().inspect(|why| no_windows(why));
        let connect = self.desktop.take()?;
        let folder = format!("{tmp}.display-{}", std::process::id());
        let ask = display::apps::Ask {
            id: found.id.clone(),
            reads_clipboard: given.clipboard_read,
            quiet: self.quiet,
        };
        own_folder(&folder, uid)
            .and_then(|()| desktop::hand_over(folder, &ask, connect))
            .inspect_err(no_windows)
            .ok()
    }
}

/// Whether authd starts the apps of the account `uid`: a person's, or the
/// guest's.
pub(crate) fn started_by_authd(uid: u32) -> bool {
    (accounts::FIRST_USER..=accounts::LAST_USER).contains(&uid)
}

/// The serial ports' terminals there are now, by path.
fn serial_ports() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir("/devices") else { return Vec::new() };
    let mut ports: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| SERIAL.iter().any(|p| name.starts_with(p)))
        .map(|name| format!("/devices/{name}"))
        .collect();
    ports.sort();
    ports
}

/// How a run of a program ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Ended {
    /// With this exit status.
    With(i32),
    /// An app of the desktop's asked to be started again (ADR 1093).
    ToStartAgain,
}

/// Runs what `choice` names of the bundle `found` names, with `args`,
/// given what the person allows of what `said` says, as this program does it
/// or through authd: its exit status. An app that was updated while it ran
/// asks to start again. Its sandbox holds the version it ran as, so the new
/// one is started from out here, as the person who starts the app gets it,
/// with the options of `args`: the windows that showed the files and links in
/// `args` open again by themselves. The runner of an app that authd started
/// does the same (`started::main`).
fn start(
    found: &Found,
    said: &[Grant],
    choice: Choice,
    args: Vec<OsString>,
    hearing: Option<Hearing<'_>>,
) -> Result<i32, Fail> {
    let options: Vec<OsString> = options(&args);
    let mut caller = caller_environment();
    let mut ended = start_once(found, said, &choice, args, (&caller, hearing))?;
    let again = choice.again();
    // Neither of the two is for more than the first run.
    caller.retain(|(name, _)| name != ACTIVATION_TOKEN && name != SENT_BY);
    loop {
        match ended {
            Ended::With(code) => return Ok(code),
            Ended::ToStartAgain => {
                let Target::Bundle(now, said) = locate(&Find::Id(found.id.clone()))? else {
                    return Err(fail("bundled answered out of turn".into()));
                };
                ended = start_once(&now, &said, &again, options.clone(), (&caller, hearing))?;
            }
        }
    }
}

/// The options among `args`, which begin with `-`, up to a `--`: the rest
/// name files and links.
pub(super) fn options(args: &[OsString]) -> Vec<OsString> {
    let options = args.iter().take_while(|arg| *arg != "--");
    options.filter(|arg| arg.as_bytes().starts_with(b"-")).cloned().collect()
}

/// Runs the program once, for a caller whose environment is `caller` and who
/// hears of it as `hearing` says: through authd, for what runs in the sandbox of
/// a person's app.
fn start_once(
    found: &Found,
    said: &[Grant],
    choice: &Choice,
    args: Vec<OsString>,
    (caller, hearing): (&[(String, String)], Option<Hearing<'_>>),
) -> Result<Ended, Fail> {
    let sealed = open_sealed(found).map_err(fail)?;
    let chosen = chosen(&sealed, choice).map_err(fail)?;
    let in_box = boxed::inside().is_some();
    let by_authd = !in_box
        && chosen.runs_with != RunsWith::YourAccess
        && started_by_authd(sysapi::process::uid());
    if hearing.is_some_and(|hearing| hearing.trace.is_some()) {
        let boxed = by_authd && sealed.manifest.runtime != Runtime::Linux;
        tracing::may(true, boxed).map_err(|why| fail(format!("{}: {why}", found.id)))?;
    }
    if by_authd {
        return started::ask(found, choice, args, caller, hearing).map(Ended::With);
    }
    let news = hearing.map(|hearing| hearing.to);
    start_chosen(found, said, (&sealed, &chosen), &args, By::itself(caller.to_vec(), news))
}

/// Runs what `choice` names of the bundle `found` names, with `args`, in
/// its sandbox, as `by` says: a runner's.
///
/// # Errors
///
/// As a run fails, and for a command that runs with the person's access:
/// authd starts none.
pub(super) fn start_here(
    found: &Found,
    said: &[Grant],
    choice: &Choice,
    args: &[OsString],
    mut by: By<'_>,
) -> Result<Ended, Fail> {
    let sealed = open_sealed(found).map_err(fail)?;
    let chosen = chosen(&sealed, choice).map_err(fail)?;
    if chosen.runs_with == RunsWith::YourAccess {
        return Err(fail(format!("{} runs with your access, not as an app", chosen.arg0)));
    }
    by.ask_of_arguments(&sealed.manifest, &chosen.arg0, args).map_err(fail)?;
    start_chosen(found, said, (&sealed, &chosen), args, by)
}

/// Runs the program `chosen` of `sealed`, the bundle `found` names, with
/// its launcher's arguments and `args`, given what the person allows of
/// what `said` says.
fn start_chosen(
    found: &Found,
    said: &[Grant],
    (sealed, chosen): (&Sealed, &Chosen),
    args: &[OsString],
    mut by: By<'_>,
) -> Result<Ended, Fail> {
    let program = open_program(sealed, &chosen.path).map_err(fail)?;
    let path = format!("{}/{}", sealed.path, chosen.path);
    let args = [&chosen.arguments[..], args].concat();
    // In a box each program is one of the box, which has nothing that the
    // box does not have.
    let in_box = boxed::inside().is_some();
    let your_access_too = in_box || chosen.runs_with == RunsWith::YourAccess;
    if sealed.manifest.runtime == Runtime::Linux {
        let linux =
            Linux { found, said, sealed, your_access: your_access_too, program: &chosen.program };
        return linux.run(program, path, chosen.arg0.clone(), args, by).map(Ended::With);
    }
    if your_access_too {
        your_access(found, said).map_err(fail)?;
        if let Some(required) = your_jit(found, &sealed.manifest, said).map_err(fail)? {
            sandbox::give_own_jit(required).map_err(|why| fail(format!("{}: {why}", found.id)))?;
        }
        by.runs(&sealed.manifest);
        // As a program of the system's: with all the caller holds, and so
        // with no view, where a developer's folder is at its own path.
        use std::os::unix::process::CommandExt;
        drop(program);
        let from = found.developed.as_deref().unwrap_or(&sealed.path);
        let path = format!("{from}/{}", chosen.path);
        let mut command = std::process::Command::new(&path);
        command.arg0(&chosen.arg0).args(args);
        if let Some(add_ons) = &sealed.manifest.add_ons {
            return with_add_ons(found, add_ons, command).map(Ended::With);
        }
        let error = command.exec();
        return Err(util::failed(&path, error));
    }
    let given = given(&sealed.manifest, &chosen.program, said, |name| ask_person(found, name))
        .map_err(fail)?;
    let uid = sysapi::process::uid();
    let user = bundled::account(uid).map_err(fail)?;
    let home = user.home.trim_end_matches('/');
    // Each folder of theirs it is given, there to attach, and theirs.
    if given.home {
        guarded::make_folders(home);
    } else {
        for (folder, _) in &given.folders {
            own_folder(&format!("{home}/{folder}"), uid).map_err(fail)?;
        }
    }
    let laid = guarded::laid(&given, home, &Guarded::of(home));
    if laid.iter().any(|folder| folder.write) {
        for why in guarded::leave_one_name(home) {
            eprintln!("bundle: {}: it may change this file by its other name: {why}", found.id);
        }
    }
    let serial = if given.serial { serial_ports() } else { Vec::new() };
    let version = &sealed.manifest.version.0;
    let folders = by.folders(Wanted { found, version, given: &given, home }).map_err(fail)?;
    let tmp = by.tmp(&found.name);
    own_folder(&tmp, uid).map_err(fail)?;
    // Its keyring, served for this run at authd's path in its view (ADR
    // 0396), from a folder of the person's alone. Without it, the program
    // runs and finds authd unreachable.
    let keyring = format!("{tmp}.keyring-{}", std::process::id());
    let owner = super::keyring::owner(&found.id, &found.list);
    let served = own_folder(&keyring, uid)
        .and_then(|()| super::keyring::serve(keyring, &owner, given.keyring_shared))
        .inspect_err(|why| eprintln!("bundle: {}: no keyring: {why}", found.id))
        .ok();
    let mut env = environment(&user, &folders.own.path, &by.caller);
    add_environment(&mut env, &chosen.environment);
    add_environment(&mut env, &asks::settings(sealed, &by.caller));
    let shown = by.shown(found, &given, &tmp, uid);
    if shown.is_some() {
        env.push(desktop::Shown::environment());
        // A folder of its own for what a toolkit keeps beside a
        // desktop's socket, in its /tmp.
        if own_folder(&format!("{tmp}/{RUNTIME}"), uid).is_ok() {
            env.push(format!("XDG_RUNTIME_DIR=/tmp/{RUNTIME}"));
        }
        env.extend(first_window(&by.caller, by.windowless));
        env.extend(sent_by(&by.caller));
    }
    env.extend(
        by.developed.filter(|developed| developed.trace.is_next()).map(|_| tracing::setting()),
    );
    // Without an engine the app runs, and shows that there is none.
    let web = web::wants(&sealed.manifest).then(|| {
        let app =
            web::App { id: &found.id, sealed, given: &given, data: &folders.own, tmp: &tmp, uid };
        web::offer(&app)
            .inspect_err(|why| eprintln!("bundle: {}: no web pages: {why}", found.id))
            .ok()
    });
    let less = less::offer::offer(&found.id, &given, &tmp, uid)
        .inspect_err(|why| eprintln!("bundle: {}: no child with less: {why}", found.id))
        .ok();
    let mut argv: Vec<Vec<u8>> = vec![chosen.arg0.clone().into_bytes()];
    argv.extend(args.iter().map(|a| a.as_bytes().to_vec()));
    // Opened before the sandbox takes its slots, as reading anything is.
    // Every run follows bundled, for a withdrawal of its version (ADR
    // 0593) as much as for a permission taken away.
    let watching = match by.watching.take() {
        Some(input) => Some(input),
        None => watch(found).map_err(fail)?,
    };
    let plan = Plan {
        sealed,
        program: &program,
        path: &path,
        argv: &argv,
        env: &env,
        given: &given,
        home,
        laid: &laid,
        data: &folders,
        tmp: &tmp,
        serial: &serial,
        keyring: served.as_ref(),
        shown: shown.as_ref(),
        web: web.as_ref().and_then(Option::as_ref),
        less: less.as_ref(),
        engine: None,
        run: by.run,
        developed: by.developed,
    };
    let code = sandbox::run(&plan, watching).map_err(|why| fail(format!("{}: {why}", found.id)))?;
    let again = shown.is_some() && code == manifest::bundle::START_AGAIN;
    Ok(if again { Ended::ToStartAgain } else { Ended::With(code) })
}

/// A program of a Linux bundle to run (ADR 0625), as `bundle run` found
/// it: `program` of `sealed`, which `found` names and `said` gives what
/// the person allowed of.
struct Linux<'a> {
    found: &'a Found,
    said: &'a [Grant],
    sealed: &'a Sealed,
    /// It is a command that runs with your access, or its line's add-on.
    your_access: bool,
    program: &'a str,
}

impl Linux<'_> {
    /// Runs the program, open as `file` at `path`, as `arg0` with `args`
    /// in a Linux view, as `linux run` runs one: with your access for a
    /// command that runs with it, else with what you give of what it
    /// asks. Its exit status; when the folder of its line's add-ons'
    /// commands changed meanwhile, bundled links them beside yours.
    fn run(
        &self,
        file: OwnedFd,
        path: String,
        arg0: String,
        args: Vec<OsString>,
        mut by: By<'_>,
    ) -> Result<i32, Fail> {
        let (found, manifest) = (self.found, &self.sealed.manifest);
        let given = if self.your_access {
            your_access(found, self.said).map_err(fail)?;
            by.runs(manifest);
            Given { jit: your_jit(found, manifest, self.said).map_err(fail)?, ..Given::default() }
        } else {
            given(manifest, self.program, self.said, |name| ask_person(found, name))
                .map_err(fail)?
        };
        if let Some(developed) = by.developed {
            developed.not_followed(&given);
        }
        let uid = sysapi::process::uid();
        let user = bundled::account(uid).map_err(fail)?;
        let home = user.home.trim_end_matches('/');
        if !self.your_access && !given.home {
            for (folder, _) in &given.folders {
                own_folder(&format!("{home}/{folder}"), uid).map_err(fail)?;
            }
        }
        // With your access, it keeps what it keeps in your home.
        let folders = if self.your_access {
            None
        } else {
            let version = &manifest.version.0;
            Some(by.folders(Wanted { found, version, given: &given, home }).map_err(fail)?)
        };
        let add_ons = match &manifest.add_ons {
            Some(add_ons) => {
                let folder = add_ons_folder(found, uid).map_err(fail)?;
                let variables = add_ons.variables.iter().map(|v| v.0.clone()).collect();
                Some((folder, variables, format!("{}", add_ons.commands)))
            }
            None => None,
        };
        let commands = add_ons.as_ref().map(|(folder, _, commands)| format!("{folder}/{commands}"));
        let before = commands.as_deref().map(stamp);
        // Opened before the view takes its slots, as reading anything is.
        let watching = match by.watching.take() {
            Some(input) => Some(input),
            None => watch(found).map_err(fail)?,
        };
        let follow = watching.map(|input| crate::linux::Follow {
            input,
            names: given.names.clone(),
            id: found.id.clone(),
        });
        let code = crate::linux::run_bundle(crate::linux::BundleRun {
            id: &found.id,
            sealed: self.sealed,
            program: file,
            path,
            arg0,
            args,
            given,
            folders,
            add_ons: add_ons.map(|(folder, variables, _)| (folder, variables)),
            follow,
            by,
        })?;
        if let Some(commands) = commands
            && before != Some(stamp(&commands))
            && let Err(why) = link_add_ons()
        {
            eprintln!("bundle: {}: the commands of its add-ons are not linked: {why}", found.id);
        }
        Ok(code)
    }
}

/// What a command that runs with your access is given of memory.jit (ADRs
/// 0624 and 1443): what its bundle asks, once you allowed it.
/// With your access, it is given nothing else of its permissions: it has
/// all of yours.
fn your_jit(found: &Found, manifest: &Manifest, said: &[Grant]) -> Result<Option<bool>, String> {
    const JIT: &str = "memory.jit";
    let Some(request) = manifest.permissions.get(JIT) else { return Ok(None) };
    if boxed::inside().is_some() {
        return Ok(Some(request.need == Need::Required));
    }
    let grant = said.iter().find(|g| g.permission == JIT);
    let step = match grants::step(&found.id, JIT, request, grant)? {
        Step::Ask => grants::answered(&found.id, JIT, request, &ask_person(found, JIT)?)?,
        step => step,
    };
    Ok(matches!(step, Step::Give(_)).then_some(request.need == Need::Required))
}

/// What the sandbox is built from.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub struct Plan<'a> {
    pub sealed: &'a Sealed,
    /// The program, open.
    pub program: &'a OwnedFd,
    /// Its path, the same in the view.
    pub path: &'a str,
    pub argv: &'a [Vec<u8>],
    pub env: &'a [String],
    pub given: &'a Given,
    /// The person's home.
    pub home: &'a str,
    /// The folders of theirs that it is given, with what goes on top of
    /// each to read alone.
    pub laid: &'a [guarded::Laid],
    /// Its data folder, which it may change, and those of the other apps
    /// it reads (`files.app-data`).
    pub data: &'a Folders,
    /// Its `/tmp`, which it may change.
    pub tmp: &'a str,
    /// The serial ports' terminals it is given.
    pub serial: &'a [String],
    /// The keyring served for it, whose folder its view holds at authd's
    /// path; the sandbox opens it once it is built.
    pub keyring: Option<&'a super::keyring::Served>,
    /// Its way to the desktop, whose folder its view holds at
    /// [`desktop::AT`].
    pub shown: Option<&'a desktop::Shown>,
    /// Its way to the web engine, whose folder its view holds at
    /// [`web::AT`].
    pub web: Option<&'a web::Offered>,
    /// Its way to children that have less than it has, which its view holds
    /// at [`sysapi::less::FOLDER`].
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub less: Option<&'a less::offer::Offered>,
    /// That the program is itself the web engine of an app, and what it has
    /// of that app's.
    pub engine: Option<&'a web::Engine>,
    /// The run authd started, for its runner.
    pub run: Option<&'a started::Run>,
    /// That the app runs from its developer's folder; none for an installed
    /// one.
    pub(crate) developed: Option<&'a Developed>,
}

#[cfg(not(target_os = "radix"))]
pub(crate) mod sandbox {
    use std::io::BufReader;
    use std::os::unix::net::UnixStream;

    use super::{Plan, Ports};

    pub fn give_own_jit(_required: bool) -> Result<(), String> {
        Err("bundles run on Dukovo".into())
    }

    pub(crate) fn listens() -> Vec<(Ports, bool)> {
        Vec::new()
    }

    /// Built for another system, for tests: there is no sandbox to run in.
    pub fn run(_plan: &Plan<'_>, _watching: Option<BufReader<UnixStream>>) -> Result<i32, String> {
        Err("bundles run on Dukovo".into())
    }

    /// There is no program of a sandbox to have end.
    pub enum Running {}

    impl Running {
        pub fn end(&self) {
            match *self {}
        }
    }
}

#[cfg(target_os = "radix")]
pub(crate) mod sandbox {
    use std::fs::File;
    use std::io::{BufReader, Write};
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use file_work::allow;
    use radix_abi::capability::{self, ObjectKind, Rights};
    use radix_abi::directory::{self, OpenFlags};
    use radix_abi::{jit, network, process, startup};

    use super::{
        ALWAYS, DISCOVERY, Given, NETWORK, Plan, Ports, left_of, less, say_within, stopped_line,
        tree,
    };
    use crate::bundles::advice::{self, Following, Listening};
    use crate::bundles::handed::{self, Handed};
    use crate::bundles::in_place::{self, Places};
    use crate::bundles::laying::{self, GIVEN, Has, READ_ONLY, attach_handed, failed};
    use crate::bundles::own_domain::{self, OwnDomain};
    use crate::bundles::protocol::Answer;
    use crate::bundles::tracing::{self, Tracing};
    use crate::bundles::{desktop, keyring, started, web};
    use crate::notifyd;
    use crate::proc::PROC;
    use crate::signin::{self, Spares};
    use crate::sys::{self, SYS};
    use crate::util;

    /// What a program serves a filesystem by.
    const FUSE: &str = "/devices/fuse";

    /// How long a program whose permission was taken away has to end
    /// after SIGTERM, before SIGKILL.
    const STOP_TIME: Duration = Duration::from_secs(2);
    /// How often it is looked at whether it has.
    const LOOK: Duration = Duration::from_millis(50);
    /// How long the words of why it is stopped are waited for.
    const SAYS_WITHIN: Duration = Duration::from_millis(500);
    /// How long the children with less of a program that is over may still
    /// take. They are asked to end as it is, with as much time, and what starts
    /// them kills for five seconds what is left.
    const CHILDREN_TIME: Duration = Duration::from_secs(6);

    /// Slots for the work.
    struct Slots {
        base: u32,
        view: u32,
        given: u32,
        scratch: u32,
        child: u32,
        network: u32,
        /// For the trace of an app under development, which stays.
        trace: u32,
    }

    /// Builds the view, starts the program in it, and waits for it,
    /// stopping it if a permission it was given is taken away while it
    /// runs, as `watching` says.
    pub fn run(plan: &Plan<'_>, watching: Option<BufReader<UnixStream>>) -> Result<i32, String> {
        // Read before the spare slots are taken: an empty spare is a free
        // descriptor to the C library, which reading a folder would take.
        let links = laying::links(&["/", "/system"]);
        let fonts = super::fonts();
        let mut documents = files(plan);
        let tracing = Tracing::of(plan)?;
        // A process has one trace.
        let following = if tracing.is_none() { Following::of(plan) } else { None };
        // A person's app runs in a domain of its own or not at all. It is
        // kept until all that runs in it has ended.
        let domain = OwnDomain::make_enclosed("app", plan.run.is_some())?.map(Arc::new);
        let own = domain.as_deref().map(OwnDomain::slot);
        let spares = Spares::new(7).map_err(|e| format!("no slots: {e}"))?;
        let [base, view, given, scratch, child, network, trace] =
            [0, 1, 2, 3, 4, 5, 6].map(|i| spares.slot(i));
        let slots = Slots { base, view, given, scratch, child, network, trace };
        let (traced, lists) = (tracing.as_ref(), (&links[..], &fonts[..]));
        // Held until the engine runs, so that whoever has it end finds it, or
        // came first and lets none start.
        let mut runs = plan.engine.map(web::Engine::runs);
        let number = build_and_start(plan, &slots, own, lists, &mut documents, traced)?;
        let [view, trace] = spares.into_these([1, 6]);
        // An engine's domain, kept for what it leaves running.
        let engines = plan.engine.and(domain.clone());
        if let Some(runs) = &mut runs {
            **runs = Some(Running { number, domain: engines.clone() });
        }
        drop(runs);
        // Before the app is followed: what it was refused is said after it.
        if let Some(run) = plan.run {
            run.runs(&plan.sealed.manifest);
        }
        let (tracing, advice) = match (trace, tracing, following) {
            (Some(trace), Some(tracing), _) => {
                let started = tracing.start(trace, number);
                let started = started.inspect_err(|err| eprintln!("bundle: no trace: {err}"));
                (started.ok(), None)
            }
            (Some(trace), None, Some(following)) => (None, following.start(trace, number)),
            _ => (None, None),
        };
        // Only now: a connection taken while the spares were held could
        // land in one of their slots, which dropping them empties.
        if let Some(served) = plan.keyring {
            served.open();
        }
        if let Some(shown) = plan.shown {
            shown.follow();
        }
        if let Some(less) = plan.less {
            less.open();
        }
        let id = plan.sealed.manifest.full_id();
        let around = Around { domain, children: plan.less.map(less::offer::Offered::end) };
        let names = plan.given.names.clone();
        let followed = Followed::start(watching, number, names, id.clone(), around);
        // The view goes unless the app may have folders put into it.
        let view = view.filter(|_| plan.given.in_place);
        let in_place = view.is_some();
        let documents = documents.map(|(files, root)| {
            drop(root);
            let places = view.map(|view| {
                let run = Box::new(Changing { view, stop: followed.stop.clone() });
                let given = plan.laid.iter().map(|laid| (laid.path.clone(), laid.write));
                Places::new(run, id, plan.home, given)
            });
            files.follow(number, places)
        });
        let code = wait(number, plan.run.is_some());
        // Nothing that an engine left running has anyone to show pages to. Only
        // then is there nothing to end.
        if let Some(domain) = engines {
            domain.stop();
        }
        if let Some(engine) = plan.engine {
            *engine.runs() = None;
        }
        if let Some(run) = plan.run {
            run.ended();
        }
        // What the app left running keeps the folders it has in place until
        // they are taken back, which this follows.
        followed.ended(plan.run, documents.filter(|_| in_place));
        // The trace is whole before the app's end is said.
        if let Some(tracing) = tracing {
            tracing.ended(code);
        }
        // All that was refused is said before the app's end is.
        let heard = advice.is_some_and(Listening::ended);
        if let Some(developed) = plan.developed.filter(|_| !heard) {
            developed.not_followed(plan.given);
        }
        Ok(code)
    }

    /// The filesystem in which the app finds the files it is handed, and the
    /// folder at its root: for an app that authd started and that shows
    /// windows or names what it opens, as a program of a terminal may.
    fn files(plan: &Plan<'_>) -> Option<(Handed, OwnedFd)> {
        plan.run?;
        if plan.shown.is_none() && plan.sealed.manifest.opens().is_empty() {
            return None;
        }
        let made = File::options().read(true).write(true).open(FUSE).and_then(|served| {
            let connection = sysapi::kernel::slot_of(&served);
            let root = sysapi::kernel::new_descriptor(|to| {
                directory::serve_fuse(&SYS, startup::SLOT_ROOT, connection, to, 0)
            });
            let root = root.map_err(sysapi::kernel::io_error)?;
            Ok((Handed::new(sysapi::process::uid(), served)?, root))
        });
        made.inspect_err(|why| no_files(&util::strip_os_error(why))).ok()
    }

    fn no_files(why: &str) {
        eprintln!("bundle: the app can be handed no files: {why}");
    }

    /// The view of an app that runs, for folders that it is to have in place.
    struct Changing {
        /// The view's slot, which alone can change it.
        view: File,
        stop: Stop,
    }

    impl in_place::Run for Changing {
        fn attach(&self, path: &str, folder: &OwnedFd) -> Result<(), String> {
            laying::attach_later(sysapi::kernel::slot_of(&self.view), path, folder)
        }

        fn detach(&self, path: &str) -> Result<(), String> {
            laying::detach(sysapi::kernel::slot_of(&self.view), path)
        }

        fn end(&self, line: String) -> bool {
            self.stop.now(line)
        }
    }

    /// A run that follows bundled, to stop the program when a permission
    /// it was given is taken away or its version withdrawn: `bundle run`'s
    /// sandbox, and a Linux bundle's view (ADR 0625).
    pub(crate) struct Followed {
        stop: Stop,
        /// What hangs up once the thread that follows bundled ends.
        bundled: Option<Receiver<()>>,
    }

    /// What ends a run before its time: bundled's word that a permission was
    /// taken away or the version withdrawn, and docd's that a folder in place
    /// was taken back (ADR 1471).
    #[derive(Clone)]
    pub(crate) struct Stop {
        number: u64,
        /// That the program was waited for: its number is no longer its.
        ended: Arc<Mutex<bool>>,
        stopping: Arc<AtomicBool>,
        /// Held until all of it has ended.
        doing: Arc<Mutex<()>>,
        run: Around,
    }

    impl Stop {
        /// Says `line` to the person, and stops the program and what it
        /// started: its children with less at once, and all that runs in the
        /// run's own domain, or without one the program and its descendants.
        /// Whether nothing of it runs once this is over.
        fn now(&self, line: String) -> bool {
            let _doing = self.doing.lock().unwrap_or_else(PoisonError::into_inner);
            if self.stopping.swap(true, Ordering::SeqCst) {
                return self.is_over(Duration::ZERO);
            }
            // In one write, as other programs write to the same terminal.
            say_within(SAYS_WITHIN, move || {
                let _ = std::io::stderr().write_all(line.as_bytes());
            });
            if let Some(children) = &self.run.children {
                children.now();
            }
            match &self.run.domain {
                Some(domain) => stop_domain(domain, self.number),
                None => stop_tree(self.number, &self.ended),
            }
            self.is_over(CHILDREN_TIME)
        }

        /// Whether nothing of it runs, for which its children have `time`.
        fn is_over(&self, time: Duration) -> bool {
            let children = self.run.children.as_ref();
            children.is_none_or(|children| children.is_over_within(time))
                && self.run.domain.as_deref().is_none_or(|domain| !domain.is_used())
        }
    }

    /// What a run has around its program.
    #[derive(Clone, Default)]
    pub(crate) struct Around {
        /// The run's own domain, if it has one.
        pub domain: Option<Arc<OwnDomain>>,
        /// What ends the program's children with less, which are in another.
        pub children: Option<less::offer::End>,
    }

    impl Followed {
        /// Follows `watching`, bundled's connection, for program `number`,
        /// which was given the permissions `names` of bundle `id` and has
        /// `run` around it.
        pub(crate) fn start(
            watching: Option<BufReader<UnixStream>>,
            number: u64,
            names: Vec<String>,
            id: String,
            run: Around,
        ) -> Followed {
            let stop = Stop {
                number,
                ended: Arc::default(),
                stopping: Arc::default(),
                doing: Arc::default(),
                run,
            };
            let bundled = watching.and_then(|input| follow(input, names, id, stop.clone()));
            Followed { stop, bundled }
        }

        /// Whether the run has to end, by bundled's word or docd's.
        pub(crate) fn stopping(&self) -> bool {
            self.stop.stopping.load(Ordering::SeqCst)
        }

        /// The program was waited for: its number is no longer its. If it
        /// was being stopped, waits until what it started is too, which
        /// may take the rest of `STOP_TIME`, and tells `run` that the system
        /// had it end. Else `run` has what the program left running, which
        /// is followed on, with the folders that it has in `places`.
        pub(crate) fn ended(self, run: Option<&started::Run>, places: Option<handed::Following>) {
            *self.stop.ended.lock().unwrap_or_else(PoisonError::into_inner) = true;
            if self.stopping() {
                drop(self.stop.doing.lock().unwrap_or_else(PoisonError::into_inner));
                if let Some(run) = run {
                    run.ended_by_bundled();
                }
            } else if let (Some(run), Some(domain)) = (run, self.stop.run.domain) {
                let followed = self.bundled.unwrap_or_else(|| mpsc::channel().1);
                let goes_on = Box::new(move || domain.is_used());
                run.leaves(started::Left { followed, goes_on, places });
            }
        }
    }

    /// Has `stop` end the run when bundled says on `input` that a permission it
    /// was given (`names`) was taken away, or that its version was withdrawn
    /// (ADR 0593). What this gives hangs up once bundled is not followed any
    /// more.
    fn follow(
        mut input: BufReader<UnixStream>,
        names: Vec<String>,
        id: String,
        stop: Stop,
    ) -> Option<Receiver<()>> {
        let (follows, followed) = mpsc::channel();
        let started = std::thread::Builder::new().name("watch".into()).spawn(move || {
            let _follows: Sender<()> = follows;
            // bundled may go away: nothing can be taken away then.
            while let Ok(Some(answer)) = Answer::read(&mut input) {
                if let Some(line) = stopped_line(&id, &names, &answer) {
                    stop.now(line);
                    return;
                }
            }
        });
        if started.is_err() {
            eprintln!("bundle: cannot follow what stops the program");
        }
        started.is_ok().then_some(followed)
    }

    /// Stops all that runs in `domain`, program `number` and whatever came
    /// of it, also what is no longer found as its child: SIGTERM, and what
    /// has not ended `STOP_TIME` later is killed. So is, at the end, the
    /// linuxd that serves a Linux program, which is this process's child as
    /// the program is.
    fn stop_domain(domain: &OwnDomain, number: u64) {
        let this = u64::from(std::process::id());
        let left = || {
            let all = domain.processes().into_iter().filter_map(|n| crate::proc::process(n).ok());
            let run = all.filter(|p| p.state != "exited");
            run.filter(|p| p.number == number || p.parent != this).map(|p| p.number)
        };
        for process in left() {
            if let Ok(pid) = i32::try_from(process) {
                let _ = sysapi::process::kill(pid, libc::SIGTERM);
            }
        }
        let until = Instant::now() + STOP_TIME;
        while left().next().is_some() && Instant::now() < until {
            std::thread::sleep(LOOK);
        }
        // Also if none was left: one that started others as they were
        // looked at may have been missed.
        domain.stop();
        // Who waits for this runner to end then finds the app gone.
        let until = Instant::now() + STOP_TIME;
        while domain.is_used() && Instant::now() < until {
            std::thread::sleep(LOOK);
        }
    }

    /// Stops program `number` and its descendants: SIGTERM, then SIGKILL to
    /// each that has not ended `STOP_TIME` later. `ended` is as in
    /// [`Stop`].
    fn stop_tree(number: u64, ended: &Mutex<bool>) {
        let signal = |processes: &[u64], signal: i32| {
            let ended = ended.lock().unwrap_or_else(PoisonError::into_inner);
            for &process in processes {
                let Ok(pid) = i32::try_from(process) else { continue };
                if process != number || !*ended {
                    let _ = sysapi::process::kill(pid, signal);
                }
            }
        };
        // Each one found before any is signalled: one whose parent ends is
        // no longer found as its child.
        let mut left = tree(number);
        signal(&left, libc::SIGTERM);
        let until = Instant::now() + STOP_TIME;
        while !left.is_empty() && Instant::now() < until {
            std::thread::sleep(LOOK);
            // While nobody says which processes there are, they are taken
            // to run.
            if let Ok(all) = crate::proc::processes() {
                left = left_of(&left, &all);
            }
        }
        signal(&left, libc::SIGKILL);
    }

    /// A program that runs in a view, for who has it end by another way than
    /// bundled's: a web engine, whose app is gone.
    pub struct Running {
        number: u64,
        domain: Option<Arc<OwnDomain>>,
    }

    impl Running {
        /// Has all of it end. No later process has its number, if it was waited
        /// for since.
        pub fn end(&self) {
            match &self.domain {
                Some(domain) => stop_domain(domain, self.number),
                None => stop_tree(self.number, &Mutex::new(false)),
            }
        }
    }

    /// Attaches what is at `from` of the root at `at` in the view, to change
    /// with `write` and else to read: with `under`, a folder that goes under
    /// the view's own there, so that what is attached in it after shows on
    /// top. It is locked, so that no copy of the view that the program makes
    /// lets go of it and shows what lies beneath (ADR 0639).
    /// The program reaches no socket in it.
    fn lay(s: &Slots, at: &str, from: &str, under: bool, write: bool) -> Result<(), String> {
        let folder = std::fs::symlink_metadata(from).is_ok_and(|found| found.is_dir());
        let kind = if folder { OpenFlags::DIRECTORY } else { OpenFlags::NONE };
        let flags = OpenFlags(kind.bits() | OpenFlags::NO_FOLLOW.bits());
        let rights = if write { GIVEN } else { READ_ONLY };
        let opened = from.trim_start_matches('/').as_bytes();
        directory::open(&SYS, s.base, opened, flags, rights, s.scratch, 0)
            .map_err(failed(format!("opening {from}")))?;
        let name = at.trim_start_matches('/').as_bytes();
        let attached = sys::bar_sockets(s.scratch, s.given).and_then(|()| {
            if under {
                directory::attach_under(&SYS, s.view, name, s.scratch, true)
            } else {
                directory::attach(&SYS, s.view, name, s.scratch, true)
            }
        });
        let _ = capability::delete(&SYS, s.scratch);
        attached.map_err(failed(format!("attaching {at}")))
    }

    fn build_and_start(
        plan: &Plan<'_>,
        s: &Slots,
        domain: Option<u32>,
        (links, fonts): (&[(String, Vec<u8>)], &[String]),
        documents: &mut Option<(Handed, OwnedFd)>,
        tracing: Option<&Tracing>,
    ) -> Result<u64, String> {
        // Without the bypass right or control, whatever this program's
        // root has: the view acts for whoever runs it, as the owners and
        // modes of its files let them.
        let rights = capability::info(&SYS, startup::SLOT_ROOT).map_err(failed("the root"))?.rights;
        let narrowed = Rights(rights.bits() & GIVEN.bits());
        capability::derive(&SYS, startup::SLOT_ROOT, s.base, narrowed, 0)
            .map_err(failed("narrowing the root"))?;
        directory::make_view(&SYS, s.base, s.view).map_err(failed("making its view"))?;
        // reach(1) lays out the same view to say which apps reach a file
        // (`attached` in reach.rs): a place added or changed here is one
        // to add or change there too.
        // Opens `path` of the root and attaches it at the same path.
        let attach = |path: &str, write: bool| -> Result<(), String> {
            let at = path.trim_start_matches('/');
            let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{path}: {e}"))?;
            let flags = if meta.is_dir() { OpenFlags::DIRECTORY } else { OpenFlags::NONE };
            let rights = if write { GIVEN } else { READ_ONLY };
            let flags = OpenFlags(flags.bits() | OpenFlags::NO_FOLLOW.bits());
            directory::open(&SYS, s.base, at.as_bytes(), flags, rights, s.scratch, 0)
                .map_err(failed(format!("opening {path}")))?;
            let attached = directory::attach(&SYS, s.view, at.as_bytes(), s.scratch, false);
            let _ = capability::delete(&SYS, s.scratch);
            attached.map_err(failed(format!("attaching {path}")))
        };
        for &(path, write) in ALWAYS {
            match domain.filter(|_| path == PROC) {
                Some(domain) => own_domain::attach_processes(domain, s.view, s.scratch)?,
                None if std::fs::symlink_metadata(path).is_ok() => attach(path, write)?,
                None => {}
            }
        }
        // A bundle of fonts may go or change just now, and an app starts
        // without its fonts as well.
        for path in fonts {
            if let Err(why) = attach(path, false) {
                eprintln!("bundle: starting without some fonts: {why}");
            }
        }
        for path in NETWORK.iter().filter(|_| plan.given.outbound || plan.given.local) {
            if std::fs::symlink_metadata(path).is_ok() {
                attach(path, false)?;
            }
        }
        if plan.given.local && std::fs::symlink_metadata(DISCOVERY).is_ok() {
            attach(DISCOVERY, false)?;
        }
        // What the person gave it: all of their files, or the folders
        // given; the drives, the folders of /shared and the serial ports
        // given. What it may only read of a folder it may change goes on
        // top of it, and the folders of apps' data that bundled gave on top
        // of the home, as does a developer's folder, which is not at that
        // place in it: they go under the view's own folder (ADR 0640).
        for folder in plan.laid {
            let under = folder.path == plan.home || !folder.shown.is_empty();
            lay(s, &folder.path, &folder.path, under, folder.write)?;
            for shown in &folder.shown {
                lay(s, &shown.at, &shown.from, shown.how.is_under(), shown.how.is_way())?;
            }
        }
        // A port the person cannot open is not theirs to give.
        for port in plan.serial {
            if let Err(why) = attach(port, true) {
                eprintln!("bundle: {port} left out: {why}");
            }
        }
        // The bundle's folder: the very one checked, read-only; through
        // the home, if that is attached and holds it, as nothing is
        // attached beneath what is. A developer's folder is not in it.
        let developed = plan.sealed.developer.is_some();
        let in_home = plan.sealed.path.starts_with(&format!("{}/", plan.home));
        if !(plan.given.home && in_home) || developed {
            let folder = sysapi::kernel::slot_of(&plan.sealed.folder);
            capability::derive(&SYS, folder, s.scratch, READ_ONLY, 0)
                .map_err(failed(plan.sealed.path.clone()))?;
            let at = plan.sealed.path.trim_start_matches('/');
            let attached = directory::attach(&SYS, s.view, at.as_bytes(), s.scratch, false);
            let _ = capability::delete(&SYS, s.scratch);
            attached.map_err(failed(format!("attaching {}", plan.sealed.path)))?;
        }
        let others = plan.data.others.iter().map(|other| (other, false));
        for (folder, write) in std::iter::once((&plan.data.own, true)).chain(others) {
            match &folder.handed {
                Some(fd) => attach_handed(
                    s.view,
                    [s.scratch, s.given],
                    &folder.path,
                    fd,
                    if write { Has::OWN } else { Has::READ },
                )?,
                // On top of the home too, whose `app-data` is read alone: its
                // own with the sockets its programs reach each other by.
                None if write => attach(&folder.path, write)?,
                None => lay(s, &folder.path, &folder.path, false, write)?,
            }
        }
        // Its own /tmp, at /tmp.
        let tmp = plan.tmp.trim_start_matches('/');
        let flags = OpenFlags(OpenFlags::DIRECTORY.bits() | OpenFlags::NO_FOLLOW.bits());
        directory::open(&SYS, s.base, tmp.as_bytes(), flags, GIVEN, s.scratch, 0)
            .map_err(failed(format!("opening {}", plan.tmp)))?;
        let attached = directory::attach(&SYS, s.view, b"tmp", s.scratch, false);
        let _ = capability::delete(&SYS, s.scratch);
        attached.map_err(failed("attaching /tmp"))?;
        // Its keyring, which the runner serves, where authd is; its way
        // to the desktop, which the window server listens at; its way to the
        // web engine and to children with less; and its way to notifyd, which
        // takes its notifications and gives it none, for an app under
        // development only if it asks for them: each a folder with a socket,
        // to reach, not to change.
        let keyring = plan.keyring.map(|served| (served.folder(), keyring::AT));
        let desktop = plan.shown.map(|shown| (shown.folder(), desktop::AT));
        let web = plan.web.map(|web| (web.folder(), web::AT));
        let less =
            plan.less.map(|less| (less.folder(), sysapi::less::FOLDER.trim_start_matches('/')));
        let notices = std::fs::symlink_metadata(notifyd::APPS_FOLDER)
            .is_ok()
            .then_some((notifyd::APPS_FOLDER, notifyd::APPS_AT))
            .filter(|_| plan.engine.is_none() && advice::may_notify(plan.developed, plan.given));
        let attach_folder = |folder: &str, at: &str| -> Result<(), String> {
            let from = folder.trim_start_matches('/');
            directory::open(&SYS, s.base, from.as_bytes(), flags, READ_ONLY, s.scratch, 0)
                .map_err(failed(format!("opening {folder}")))?;
            let attached = directory::attach(&SYS, s.view, at.as_bytes(), s.scratch, false);
            let _ = capability::delete(&SYS, s.scratch);
            attached.map_err(failed(format!("attaching {folder}")))
        };
        for (folder, at) in keyring.into_iter().chain(desktop).chain(web).chain(less).chain(notices)
        {
            attach_folder(folder, at)?;
        }
        if let Some(pages) = plan.engine.and_then(|engine| engine.pages.as_ref()) {
            attach_handed(s.view, [s.scratch, s.given], web::PAGES, pages, Has::READ)?;
        }
        // The app's first process, by whose number bundled knows it from here
        // on, and docd what files it has.
        own_domain::make_process(domain, s.child).map_err(failed("making its process"))?;
        let number = process::info(&SYS, s.child).map_err(failed("its number"))?.number;
        let starting = plan.run.map(|run| run.starting(number)).transpose()?;
        if let Some((files, root)) = documents {
            match files.begin(number) {
                Ok(()) => {
                    attach_handed(s.view, [s.scratch, s.given], handed::AT, root, Has::OWN)?;
                    let folder = allow::apps_folder(sysapi::process::uid());
                    attach_folder(&folder, allow::APPS_AT)?;
                }
                Err(why) => {
                    no_files(&why);
                    *documents = None;
                }
            }
        }
        for (at, target) in links {
            // A name the view has already keeps what it has.
            let _ = directory::attach_link(&SYS, s.view, at.as_bytes(), target);
        }
        // Without control: nothing more is attached to it.
        capability::derive(&SYS, s.view, s.given, GIVEN, 0)
            .map_err(failed("narrowing its view"))?;

        let mut shares = vec![
            (s.given, startup::SLOT_ROOT),
            (startup::SLOT_RANDOM, startup::SLOT_RANDOM),
            (startup::SLOT_LOG, startup::SLOT_LOG),
        ];
        if let Some(engine) = plan.engine {
            let listener = sysapi::kernel::slot_of(&engine.listener);
            shares.push((listener, startup::SLOT_FD_BASE + web::LISTENS));
        }
        for fd in 0..3 {
            let slot = match plan.engine {
                Some(engine) if fd == 0 => sysapi::kernel::slot_of(&engine.null),
                _ => sys::slot_of(fd),
            };
            if capability::info(&SYS, slot).is_ok() {
                shares.push((slot, startup::SLOT_FD_BASE + fd as u32));
            }
        }
        if let Some(tracing) = tracing {
            let marks = sysapi::kernel::slot_of(tracing.marks());
            shares.push((marks, startup::SLOT_FD_BASE + tracing::MARKS));
        }
        for (from, to) in shares {
            process::share(&SYS, s.child, from, to, Rights::ALL, 0)
                .map_err(failed("giving it its capabilities"))?;
        }
        give_network(plan.given, s.child, s.network)?;
        if let Some(required) = plan.given.jit {
            give_jit(s.child, required)?;
        }
        let argv: Vec<&[u8]> = plan.argv.iter().map(Vec::as_slice).collect();
        let block = signin::exec_block_in(
            plan.data.own.path.as_bytes(),
            plan.path.as_bytes(),
            &argv,
            plan.env,
        );
        let program = sys::slot_of(plan.program.as_raw_fd());
        // From its first call on, so before it starts.
        let trace =
            |flags| process::trace_new(&SYS, startup::SLOT_PROCESS, s.child, flags, s.trace);
        if tracing.is_some() {
            trace(tracing::FLAGS).map_err(failed("tracing it"))?;
        } else if let Some(flags) = advice::followed(plan.developed)
            && let Err(status) = trace(flags)
        {
            let why = sys::status_name(status.0);
            eprintln!("bundle: {}: what it is refused is not said: {why}", plan.path);
        }
        process::exec(&SYS, s.child, program, &block).map_err(failed("starting it"))?;
        drop(starting);
        Ok(number)
    }

    /// Gives the program memory.jit, before it runs, with the jit
    /// capability the session holds in SLOT_JIT (ADR 0624); the program
    /// itself is never given the capability. Without one, as outside a
    /// session, a program that requires it does not start, and one that
    /// asks for it as optional runs without it.
    pub(crate) fn give_jit(child: u32, required: bool) -> Result<(), String> {
        if !holds_jit(required)? {
            return Ok(());
        }
        jit::allow(&SYS, startup::SLOT_JIT, child).map_err(failed("giving it memory.jit"))
    }

    /// Gives this process memory.jit, as [`give_jit`] does, for the
    /// program that takes its place. The kernel lets no process give it
    /// to itself, so a child, which has a copy of the jit capability and
    /// of one to this process, gives it and ends (ADR 1443): the program
    /// keeps the number, the group and the terminal it was started with,
    /// as every command that runs with your access does.
    pub(crate) fn give_own_jit(required: bool) -> Result<(), String> {
        if !holds_jit(required)? {
            return Ok(());
        }
        // The child gets copies of what may be copied and passed on.
        let rights = Rights(Rights::CONTROL.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits());
        let own = sysapi::kernel::new_descriptor(|to| {
            capability::derive(&SYS, startup::SLOT_PROCESS, to, rights, 0)
        })
        .map_err(failed("a capability to this process"))?;
        let forked = sysapi::process::fork().map_err(|e| format!("giving it memory.jit: {e}"))?;
        let giver = match forked {
            sysapi::process::Fork::Child => {
                let given = jit::allow(&SYS, startup::SLOT_JIT, sysapi::kernel::slot_of(&own));
                sysapi::process::exit_now(i32::from(given.is_err()))
            }
            sysapi::process::Fork::Parent(giver) => giver,
        };
        match sysapi::process::wait(giver) {
            Ok(status) if status.success() => Ok(()),
            Ok(_) => Err("the kernel did not give it memory.jit".into()),
            Err(e) => Err(format!("giving it memory.jit: {e}")),
        }
    }

    /// Whether the session holds the jit capability. Not to hold it fails
    /// what requires memory.jit; what only asks for it runs without.
    fn holds_jit(required: bool) -> Result<bool, String> {
        let held = capability::info(&SYS, startup::SLOT_JIT)
            .is_ok_and(|info| info.kind == ObjectKind::Jit);
        if required && !held {
            return Err("it requires memory.jit, and only a sign-in session gives it: this one \
                        holds no jit capability"
                .into());
        }
        Ok(held)
    }

    /// The caller's network capabilities, in their slots: each with its
    /// rights and the ports it covers, from `first` to before `past`.
    fn held() -> Vec<(u32, Rights, u32, u32)> {
        let end = startup::SLOT_NETWORK + startup::NETWORK_SLOTS;
        (startup::SLOT_NETWORK..end)
            .filter_map(|slot| {
                let info = capability::info(&SYS, slot).ok()?;
                if info.kind != ObjectKind::Network {
                    return None;
                }
                let ports = network::ports(&SYS, slot).ok()?;
                Some((slot, info.rights, ports.first, ports.first.saturating_add(ports.count)))
            })
            .collect()
    }

    /// The ports that the caller may listen on, none of them required, for
    /// a program that runs with their access.
    pub(crate) fn listens() -> Vec<(Ports, bool)> {
        let ports = |first: u32, past: u32| {
            let first = u16::try_from(first).ok()?;
            let last = u16::try_from(past.checked_sub(1)?).ok()?;
            (first <= last).then_some((Ports { first, last }, false))
        };
        held()
            .into_iter()
            .filter(|(_, rights, ..)| rights.bits() & Rights::RECEIVE.bits() != 0)
            .filter_map(|(.., first, past)| ports(first, past))
            .collect()
    }

    /// Gives the program the network its manifest asks for, out of what
    /// the caller holds, in its slots from SLOT_NETWORK: to connect out,
    /// beyond this machine's networks (the send right) and to them (the
    /// local right, ADR 0337) as it asks, then each range of ports to
    /// listen on, in order. A required range the caller cannot listen on
    /// stops it; an optional one is left out.
    pub(crate) fn give_network(given: &Given, child: u32, network: u32) -> Result<(), String> {
        let kept = Rights::COPY.union(Rights::TRANSFER);
        let held = held();
        let end = startup::SLOT_NETWORK + startup::NETWORK_SLOTS;
        let mut to = startup::SLOT_NETWORK;
        // In a box: the network space it is in.
        let space = capability::info(&SYS, startup::SLOT_NETWORK);
        if space.is_ok_and(|info| info.kind == ObjectKind::NetworkSpace) {
            return process::share(
                &SYS,
                child,
                startup::SLOT_NETWORK,
                startup::SLOT_NETWORK,
                Rights::ALL,
                0,
            )
            .map_err(failed("giving it its network"));
        }
        let mut give = |from: u32, first: u32, count: u32, right: Rights| -> Result<(), String> {
            if to >= end {
                return Err("it asks for more ranges of ports than a program holds".into());
            }
            network::restrict(&SYS, from, network, first, count, right.union(kept))
                .map_err(failed("its network"))?;
            let shared = process::share(&SYS, child, network, to, Rights::ALL, 0);
            let _ = capability::delete(&SYS, network);
            shared.map_err(failed("giving it its network"))?;
            to += 1;
            Ok(())
        };
        let reach = (if given.outbound { Rights::SEND.bits() } else { 0 })
            | (if given.local { Rights::LOCAL.bits() } else { 0 });
        for &(slot, rights, first, past) in &held {
            let has = rights.bits() & reach;
            if let Some(right) = Rights::from_bits(has).filter(|_| has != 0 && first < past) {
                give(slot, first, past - first, right)?;
            }
        }
        for &(ports, required) in &given.listen {
            let (first, past) = (u32::from(ports.first), u32::from(ports.last) + 1);
            let covering = held.iter().find(|&&(_, rights, from, until)| {
                rights.bits() & Rights::RECEIVE.bits() != 0 && from <= first && past <= until
            });
            match covering {
                Some(&(slot, ..)) => give(slot, first, past - first, Rights::RECEIVE)?,
                None if required => {
                    return Err(format!(
                        "it listens on port {ports}, which you may not listen on: below 1024, \
                         only an administrator's commands do"
                    ));
                }
                None => {}
            }
        }
        Ok(())
    }

    /// Waits for the program, and gives its exit status as a shell does:
    /// 128 and the signal's number for one a signal ended. A runner of
    /// authd's (`asked`) takes the signals it was sent for itself.
    fn wait(number: u64, asked: bool) -> i32 {
        use std::os::unix::process::ExitStatusExt;
        let pid = i32::try_from(number).unwrap_or(-1);
        let wait = || sysapi::process::wait(pid);
        // A wait that fails is taken as an exit with 0, as it always was.
        let status = if asked { wait() } else { super::as_system(wait) }.unwrap_or_default();
        status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use file_work::links::TOKEN_MAX;

    use super::*;
    use crate::bundles::grants::Said;

    #[test]
    fn every_apps_view_holds_where_its_heat_and_memory_are_read_and_no_app_may_change_them() {
        for path in ["/kernel", "/processes"] {
            assert!(ALWAYS.contains(&(path, false)), "{path}");
        }
    }

    #[test]
    fn an_apps_view_holds_the_folders_of_fonts_and_nothing_else_of_their_bundles() {
        assert_eq!(fonts_in(&[]), Vec::<String>::new());
        let folders = ["/applications/fonts/fonts", "/applications/more/share/fonts"];
        let held = fonts_in(&folders.map(PathBuf::from));
        assert_eq!(held, ["/applications/.fonts", folders[0], folders[1]]);
    }

    #[test]
    fn a_word_that_is_no_id_is_left_to_bundled_to_turn_into_one() {
        for id in ["org.example.notes", "org.nodejs.node@24"] {
            assert!(!by_word(&Find::Id(id.into())), "{id}");
        }
        for word in ["notes", "notes-2", "node@24", "rg"] {
            assert!(by_word(&Find::Id(word.into())), "{word}");
        }
        assert!(!by_word(&Find::Command("rg".into())));
    }

    #[test]
    fn an_app_started_again_keeps_its_options_and_not_its_files() {
        let args = |args: &[&str]| args.iter().map(OsString::from).collect::<Vec<_>>();
        let given = args(&["--profile=work", "plans.txt", "-v", "--", "-odd name"]);
        assert_eq!(options(&given), args(&["--profile=work", "-v"]));
    }

    #[test]
    fn a_token_is_passed_on_and_anything_else_in_its_place_is_not() {
        let token = |value: &str| {
            let caller = [("LANG".into(), "C".into()), (ACTIVATION_TOKEN.into(), value.into())];
            activation_token(&caller).map(String::from)
        };
        assert_eq!(token("a1_B2-c3"), Some("a1_B2-c3".into()));
        for wrong in ["", "two words", "a\nLD_PRELOAD=x", &"a".repeat(TOKEN_MAX + 1)] {
            assert_eq!(token(wrong), None, "{wrong:?}");
        }
        assert_eq!(activation_token(&[]), None);
    }

    #[test]
    fn the_number_of_who_sent_a_link_is_passed_on_and_anything_else_is_not() {
        let sent = |value: &str| sent_by(&[(SENT_BY.into(), value.into())]);
        let number = "0123456789abcdef0123456789abcdef";
        assert_eq!(sent(number), Some(format!("DUKUI_SENT_BY={number}")));
        for wrong in ["", "person", "0123456789abcdef0123456789abcde\n", &number.repeat(2)] {
            assert_eq!(sent(wrong), None, "{wrong:?}");
        }
        assert_eq!(sent_by(&[]), None);
    }

    #[test]
    fn an_app_started_for_a_client_alone_is_told_to_open_no_window() {
        let caller = [(ACTIVATION_TOKEN.into(), "a1".into())];
        assert_eq!(first_window(&caller, false).as_deref(), Some("XDG_ACTIVATION_TOKEN=a1"));
        assert_eq!(first_window(&caller, true).as_deref(), Some("DUKUI_STARTED_FOR=client"));
        assert_eq!(first_window(&[], false), None);
    }

    #[test]
    fn what_nobody_reads_does_not_hold_up_what_stops_a_program() {
        let (reads, blocks) = std::sync::mpsc::channel::<()>();
        let asked = Instant::now();
        say_within(Duration::from_millis(20), move || {
            // It ends as the other end goes, which is an error.
            let _ = blocks.recv();
        });
        assert!(asked.elapsed() < Duration::from_secs(20));
        drop(reads);
        let said = Arc::new(AtomicBool::new(false));
        let says = Arc::clone(&said);
        say_within(Duration::from_secs(60), move || says.store(true, Ordering::SeqCst));
        assert!(said.load(Ordering::SeqCst), "it is waited for while it may be read");
        assert!(asked.elapsed() < Duration::from_secs(20), "and no longer");
    }

    #[test]
    fn a_program_is_stopped_once_neither_it_nor_what_it_started_runs() {
        let process = |number, parent, state: &str| Process {
            number,
            parent,
            state: state.into(),
            ..Process::default()
        };
        let mut all = vec![
            process(10, 1, "running"),
            process(11, 10, "running"),
            process(12, 11, "created"),
            process(20, 1, "running"),
        ];
        assert_eq!(left_of(&[10, 11], &all), [10, 11, 12], "one started since is found");
        all[0].state = "exited".into();
        all[1].parent = 1;
        assert_eq!(left_of(&[10, 11, 12], &all), [11, 12], "one whose parent ended is too");
        all.retain(|p| p.number == 20);
        assert_eq!(left_of(&[11, 12], &all), [0u64; 0]);
    }

    #[test]
    fn a_services_environment_is_as_it_says_but_for_whose_it_is() {
        let mut env =
            ["HOME=/data", "USER=alex", "PATH=/system/commands"].map(String::from).to_vec();
        let more = ["PATH=/a=b", "HOME=/users/alex", "MODE=fast"].map(String::from);
        add_environment(&mut env, &more);
        assert_eq!(env, ["HOME=/data", "USER=alex", "PATH=/a=b", "MODE=fast"]);
    }

    #[test]
    fn a_run_stops_for_a_withdrawal_and_for_a_permission_it_holds() {
        let held = vec!["network.outbound".to_string()];
        let withdrawn = Answer::Withdrawn("catalog dukovo: it sends the keys away".into());
        assert_eq!(
            stopped_line("org.example.app", &[], &withdrawn).as_deref(),
            Some("bundle: org.example.app was stopped: catalog dukovo: it sends the keys away\n")
        );
        let taken = Answer::Revoked("network.outbound".into());
        assert_eq!(
            stopped_line("org.example.app", &held, &taken).as_deref(),
            Some("org.example.app: stopped, as you took network.outbound away from it\n")
        );
        // A permission the run does not hold, and any other answer, go on.
        assert_eq!(stopped_line("org.example.app", &[], &taken), None);
        assert_eq!(stopped_line("org.example.app", &held, &Answer::Ok(String::new())), None);
    }

    #[test]
    fn a_project_chooses_its_line_then_the_defaults_then_the_newest() {
        let root = std::env::temp_dir().join(format!("lines-{}", std::process::id()));
        let deep = root.join("project/src/parts");
        std::fs::create_dir_all(&deep).unwrap();
        let mut lines = Lines {
            id: "org.nodejs.node".into(),
            lines: vec!["20".into(), "22".into()],
            files: vec![".nvmrc".into(), ".node-version".into()],
            mine: None,
            everyone: None,
        };
        let picked = |lines: &Lines| pick(lines, &deep, "");
        // No file anywhere up: the newest, then everyone's default, then
        // the person's own.
        assert_eq!(picked(&lines), Ok(("22".into(), Why::Newest)));
        lines.everyone = Some("20".into());
        assert_eq!(picked(&lines), Ok(("20".into(), Why::Everyone)));
        lines.mine = Some("22".into());
        assert_eq!(picked(&lines), Ok(("22".into(), Why::Mine)));
        // A default whose line is not installed is passed over.
        lines.mine = Some("18".into());
        assert_eq!(picked(&lines), Ok(("20".into(), Why::Everyone)));
        // The nearest file, of the first name in a folder, chooses.
        let project = root.join("project");
        std::fs::write(project.join(".node-version"), "22.11.0\n").unwrap();
        let file = project.join(".node-version");
        assert_eq!(picked(&lines), Ok(("22".into(), Why::Project(file))));
        std::fs::write(project.join(".nvmrc"), "v20\n").unwrap();
        let file = project.join(".nvmrc");
        assert_eq!(picked(&lines), Ok(("20".into(), Why::Project(file))));
        std::fs::write(deep.join(".nvmrc"), "lts/iron\n").unwrap();
        assert_eq!(picked(&lines), Ok(("20".into(), Why::Everyone)));
        std::fs::write(deep.join(".nvmrc"), "18\n").unwrap();
        let why = picked(&lines).unwrap_err();
        assert!(why.starts_with("this project uses org.nodejs.node 18, as "), "{why}");
        assert!(why.contains("parts/.nvmrc says, which is not installed"), "{why}");
        // The line an add-on was added with comes first, even there.
        let pinned = |pins: &str| pick(&lines, &deep, pins);
        assert_eq!(pinned("org.example.app@1 org.nodejs.node@22"), Ok(("22".into(), Why::AddOn)));
        // One not installed, or of another ID, is passed over.
        assert!(pinned("org.nodejs.node@24").is_err());
        assert!(pinned("org.nodejs.nodejs@22 node@22").is_err());
        // A bundle whose lines name no files reads none.
        lines.files.clear();
        assert_eq!(picked(&lines), Ok(("20".into(), Why::Everyone)));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn manifest(extra: &str, permissions: &str) -> Manifest {
        let text = manifest::bundle::template("org.example.notes", "Notes", "Example", "MIT")
            .replace("\"permissions\": {}", &format!("\"permissions\": {permissions}"))
            .replace("\"data\":", &format!("{extra}\"data\":"));
        manifest::bundle::from_json(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"))
    }

    #[test]
    fn the_command_chooses_the_program() {
        let m = manifest("", "{}");
        let chosen = choose(&m, &Choice::First).unwrap();
        assert_eq!(
            chosen,
            Chosen {
                program: "notes".into(),
                path: "bin/notes".into(),
                runs_with: RunsWith::Sandbox,
                arg0: "notes".into(),
                arguments: Vec::new(),
                environment: Vec::new(),
            }
        );
        let command = |name: &str| choose(&m, &Choice::Command(name.into()));
        assert_eq!(command("notes").unwrap(), chosen);
        assert_eq!(command("ls").unwrap_err(), "org.example.notes adds no command ls");
    }

    #[test]
    fn a_person_is_asked_only_for_what_they_run() {
        const SHARED: &str = "files.shared";
        let asks = r#"{"files.shared": {"need": "required", "folders": {"www": "read"}},
                       "network.outbound": {"need": "optional"}}"#;
        let mut app = manifest("", asks);
        // A command in the sandbox needs it; what is given at install and
        // what the app does not ask for is no question.
        assert!(asks_a_person(&app, SHARED));
        assert!(!asks_a_person(&app, "network.outbound"));
        assert!(!asks_a_person(&app, "files.home"));
        assert!(!asks_a_person(&app, YOUR_ACCESS));
        // Run with your access, as nginx is, it reaches the folder anyway,
        // and only the service is left that the permission is for.
        app.commands[0].runs_with = RunsWith::YourAccess;
        assert!(!asks_a_person(&app, SHARED));
        assert!(asks_a_person(&app, YOUR_ACCESS));
        // With no command at all, its one program is what people run.
        app.commands.clear();
        assert!(asks_a_person(&app, SHARED));
        // A launcher runs its program in the sandbox.
        let windows = asks.replacen('{', r#"{"display": {"need": "required"}, "#, 1);
        let mut app = manifest("", &windows);
        app.commands[0].runs_with = RunsWith::YourAccess;
        assert!(asks_a_person(&app, SHARED));
    }

    #[test]
    fn a_launcher_chooses_the_program_with_its_arguments_or_a_task_s() {
        let launchers = r#""entries": {"launchers": [{
            "id": "list", "program": "notes", "arguments": ["--list"],
            "tasks": [{"id": "new", "name": "New note", "arguments": ["--new", "A note"]}]
        }]},"#;
        let m = manifest(launchers, "{}");
        let launcher = |id: &str, task: Option<&str>| {
            choose(&m, &Choice::Launcher { id: id.into(), task: task.map(str::to_owned) })
        };
        let list = launcher("list", None).unwrap();
        assert_eq!((&*list.program, &*list.arg0), ("notes", "notes"));
        assert_eq!(list.arguments, ["--list"]);
        assert_eq!(list.runs_with, RunsWith::Sandbox);
        assert_eq!(launcher("list", Some("new")).unwrap().arguments, ["--new", "A note"]);
        let none = launcher("main", None).unwrap_err();
        assert_eq!(none, "org.example.notes has no launcher main");
        let none = launcher("list", Some("print")).unwrap_err();
        assert_eq!(none, "the launcher list of org.example.notes has no task print");
        // One that the app added is told its ID, and has no tasks.
        let browser = r#""entries": {"added_launchers": {
            "program": "notes", "arguments": ["--site={id}", "-q"]}},"#;
        let browser = manifest(browser, "{}");
        let its = |id: &str, task: Option<&str>| {
            choose(&browser, &Choice::Launcher { id: id.into(), task: task.map(str::to_owned) })
        };
        let maps = its("maps", None).unwrap();
        assert_eq!((maps.program.as_str(), maps.runs_with), ("notes", RunsWith::Sandbox));
        assert_eq!(maps.arguments, ["--site=maps", "-q"]);
        assert!(its("--maps", None).is_err());
        let none = its("maps", Some("new")).unwrap_err();
        assert_eq!(none, "the launcher maps of org.example.notes has no task new");
        // A bundle that shows windows and names no launcher has one made.
        let made = manifest("", r#"{"display": {"need": "required"}}"#);
        let main = choose(&made, &Choice::Launcher { id: "main".into(), task: None }).unwrap();
        assert_eq!((&*main.program, main.arguments.len()), ("notes", 0));
    }

    #[test]
    fn a_choice_reads_back_from_its_words_and_does_no_task_twice() {
        let task = Some("new".to_owned());
        let choices = [
            Choice::First,
            Choice::Command("notes".into()),
            Choice::Launcher { id: "list".into(), task: None },
            Choice::Launcher { id: "list".into(), task },
        ];
        for choice in &choices {
            assert_eq!(Choice::from_words(&choice.words()).as_ref(), Some(choice));
        }
        for bad in ["", "command", "launcher", "launcher a b c", "first notes"] {
            assert_eq!(Choice::from_words(bad), None, "{bad:?}");
        }
        let again = choices.clone().map(Choice::again);
        assert_eq!((&again[..3], &again[3]), (&choices[..3], &choices[2]));
    }

    /// Asks nobody: a test that asks fails.
    fn nobody(name: &str) -> Result<String, String> {
        Err(format!("asked about {name}"))
    }

    fn grant(permission: &str, said: Said, words: &[&str]) -> Grant {
        let words: Vec<String> = words.iter().map(|w| (*w).to_string()).collect();
        Grant { permission: permission.into(), said, since: 1, given: words.clone(), asked: words }
    }

    #[test]
    fn what_install_gives_is_given() {
        let m = manifest("", "{}");
        assert_eq!(given(&m, "notes", &[], nobody).unwrap(), Given::default());
        let net = r#"{"network.outbound": {"need": "required"},
            "network.listen": {"need": "optional", "ports": [8080, "9000-9009"]},
            "notifications": {"need": "optional"}}"#;
        let g = given(&manifest("", net), "notes", &[], nobody).unwrap();
        assert!(g.outbound);
        let ports: Vec<String> = g.listen.iter().map(|(p, _)| p.to_string()).collect();
        assert_eq!(ports, ["8080", "9000-9009"]);
        assert!(g.listen.iter().all(|&(_, required)| !required));
        assert_eq!(g.names, ["network.outbound", "network.listen", "notifications"]);
        // Taken away, it is not.
        let off = [grant("network.outbound", Said::Never, &[])];
        let optional = net.replace("\"required\"", "\"optional\"");
        let g = given(&manifest("", &optional), "notes", &off, nobody).unwrap();
        assert!(!g.outbound);
        assert_eq!(g.without, ["network.outbound"]);
        let why = given(&manifest("", net), "notes", &off, nobody).unwrap_err();
        assert!(why.contains("bundle grant org.example.notes network.outbound"), "{why}");
    }

    #[test]
    fn what_is_asked_on_first_use_is_given_once_allowed() {
        let folder =
            r#"{"files.folder": {"need": "required", "folders": {"documents": "read-write"}}}"#;
        let m = manifest("", folder);
        // Not said yet: the person is asked, and their answer decides.
        let mut asked = Vec::new();
        let g = given(&m, "notes", &[], |name| {
            asked.push(name.to_string());
            Ok("once".into())
        })
        .unwrap();
        assert_eq!(asked, ["files.folder"]);
        assert_eq!(g.folders, [("documents".to_string(), true)]);
        let why = given(&m, "notes", &[], |_| Ok("never".into())).unwrap_err();
        assert!(why.contains("which you did not allow"), "{why}");
        let why = given(&m, "notes", &[], |_| Ok("elsewhere".into())).unwrap_err();
        assert!(why.contains("bundle grant org.example.notes files.folder"), "{why}");
        // Allowed for good, or given to read only: not asked again.
        let always = [grant("files.folder", Said::Allow, &["documents=read-write"])];
        assert_eq!(
            given(&m, "notes", &always, nobody).unwrap().folders,
            [("documents".to_string(), true)]
        );
        let mut read = grant("files.folder", Said::Allow, &["documents=read"]);
        read.asked = vec!["documents=read-write".into()];
        assert_eq!(
            given(&m, "notes", &[read], nobody).unwrap().folders,
            [("documents".to_string(), false)]
        );
        // Optional and not allowed: it runs without, and is not asked.
        let optional = folder.replace("required", "optional");
        let never = [grant("files.folder", Said::Never, &["documents=read-write"])];
        let g = given(&manifest("", &optional), "notes", &never, nobody).unwrap();
        assert_eq!(g.without, ["files.folder"]);
        assert!(g.folders.is_empty());
        // What only an administrator gives, or nothing yet, never runs.
        let debug = r#"{"processes.debug": {"need": "required"}}"#;
        let why = given(&manifest("", debug), "notes", &[], nobody).unwrap_err();
        assert!(why.contains("cannot give yet"), "{why}");
    }

    #[test]
    fn a_program_narrows_itself() {
        let text = manifest::bundle::template("org.example.notes", "Notes", "Example", "MIT")
            .replace(
                "\"path\": { \"x86_64\": \"bin/notes\" } }",
                "\"path\": { \"x86_64\": \"bin/notes\" }, \"permissions\": [\"network.listen\"] }",
            )
            .replace(
                "\"permissions\": {}",
                r#""permissions": {"network.outbound": {"need": "required"},
                    "network.listen": {"need": "required", "ports": [8080]}}"#,
            );
        let m = manifest::bundle::from_json(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        let g = given(&m, "notes", &[], nobody).unwrap();
        assert!(!g.outbound);
        assert_eq!(g.listen.len(), 1);
        assert_eq!(g.names, ["network.listen"]);
    }

    #[test]
    fn each_file_permission_says_what_it_gives() {
        let all = r#"{"files.home": {"need": "required"},
            "files.volumes": {"need": "required"},
            "files.shared": {"need": "required", "folders": {"team": "read"}},
            "files.app-data": {"need": "required", "apps": ["org.example.mail"]},
            "devices.serial": {"need": "required"},
            "keyring.shared": {"need": "required"}}"#;
        let g = given(&manifest("", all), "notes", &[], |_| Ok("always".into())).unwrap();
        assert!(g.home && g.volumes && g.serial && g.keyring_shared);
        assert_eq!(g.shared, [("team".to_string(), false)]);
        assert_eq!(g.app_data, ["org.example.mail"]);
    }

    #[test]
    fn the_desktop_is_given_with_the_bundle_and_the_clipboard_once_allowed() {
        let windows = r#"{"display": {"need": "required"},
            "clipboard.read": {"need": "optional"}}"#;
        let m = manifest("", windows);
        // Windows come with the install; the clipboard is asked about.
        let mut asked = Vec::new();
        let g = given(&m, "notes", &[], |name| {
            asked.push(name.to_string());
            Ok("never".into())
        })
        .unwrap();
        assert_eq!(asked, ["clipboard.read"]);
        assert!(g.display && !g.clipboard_read);
        assert_eq!((g.names, g.without), (vec!["display".into()], vec!["clipboard.read".into()]));
        let g = given(&m, "notes", &[], |_| Ok("always".into())).unwrap();
        assert!(g.display && g.clipboard_read);
        // Either taken away stops a run that holds it, as its name is
        // among those given.
        assert_eq!(g.names, ["display", "clipboard.read"]);
        let off = [grant("display", Said::Never, &[])];
        let why = given(&m, "notes", &off, nobody).unwrap_err();
        assert!(why.contains("bundle grant org.example.notes display"), "{why}");
    }

    #[test]
    fn the_environment_is_clean() {
        let user = accounts::User {
            name: "alice".into(),
            uid: 1000,
            gid: 1000,
            full_name: String::new(),
            home: "/users/alice".into(),
            shell: "/system/commands/nukesh".into(),
        };
        let caller: Vec<(String, String)> = [
            ("TERM", "linux"),
            ("LANG", "en_US.UTF-8"),
            ("LC_TIME", "C"),
            ("TZ", "Europe/Paris"),
            ("NO_COLOR", "1"),
            ("SECRET", "x"),
            ("LD_PRELOAD", "/tmp/x.so"),
            ("PATH", "/users/alice/bin"),
        ]
        .iter()
        .map(|(k, v)| ((*k).into(), (*v).into()))
        .collect();
        let env = environment(&user, "/users/alice/app-data/notes", &caller);
        assert_eq!(
            env,
            [
                "HOME=/users/alice/app-data/notes",
                "USER=alice",
                "LOGNAME=alice",
                "PATH=/system/commands",
                "TERM=linux",
                "LANG=en_US.UTF-8",
                "LC_TIME=C",
                "TZ=Europe/Paris",
                "NO_COLOR=1",
            ]
        );
    }
}
