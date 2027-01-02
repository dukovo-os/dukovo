// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! git in the shell (ADR 0288): what the right prompt shows of a
//! repository, Tab's words for git, the corrections, warnings and undos
//! of git commands, what the empty line suggests after one, and the
//! plain-words account of a repository's state that Alt+E gives.
//!
//! The branch, a detached head's tag, an operation in progress
//! (rebase, merge, cherry-pick, revert, bisect) and the stashes are read
//! from the repository's files, without running git. The counts of
//! files staged, changed, untracked and in conflict, and how far the
//! branch is ahead of and behind its upstream, come from `git status`,
//! run beside the shell: the prompt waits for it a moment at most and
//! otherwise shows what it found the last time, and the next prompt
//! takes the run's answer, so that a big repository never holds the
//! prompt up.
//!
//! The runs of git in this file are the shell's own, for a hint. They
//! write nothing and start no program that a repository's settings name
//! (ADR 1480, [`command`], [`reading`]). Nor does the shell wait on them
//! for long: a setting can name a pipe or a device, which git reads for
//! ever, so each run has a limit of time, after which it is ended with all
//! that it started and the shell goes on without the hint ([`ANSWER_WAIT`],
//! [`BEHIND_WAIT`]).
//!
//! Everything here is a hint that shows the real git command: nothing
//! runs until Enter, and nothing hides or replaces git.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use ::explain::{Stake, subcommand_words};

use crate::expand::{printable, quote};
use crate::jobs::Reaped;
use crate::sys;

/// A repository: its work tree, its git folder (a worktree's own), and
/// the folder its branches and objects are in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub work: PathBuf,
    pub dir: PathBuf,
    pub common: PathBuf,
}

/// The repository `start` is in: `.git` in it or the nearest folder
/// above, a folder or, in a worktree or a submodule, a file naming it. A
/// folder without a `HEAD` is no repository, to git either.
pub fn find(start: &Path) -> Option<Repo> {
    let mut work = start.to_path_buf();
    loop {
        let git = work.join(".git");
        if let Ok(meta) = std::fs::metadata(&git)
            && (!meta.is_dir() || git.join("HEAD").symlink_metadata().is_ok())
        {
            let dir = if meta.is_dir() {
                git
            } else {
                let text = read(&git)?;
                let target = text.trim().strip_prefix("gitdir:")?.trim();
                work.join(target)
            };
            let common = match read(&dir.join("commondir")) {
                Some(text) => dir.join(text.trim()),
                None => dir.clone(),
            };
            return Some(Repo { work, dir, common });
        }
        if !work.pop() {
            return None;
        }
    }
}

/// What a repository's file holds. Only a regular file has an end for
/// sure: a pipe or a device under its name is none.
fn read(path: &Path) -> Option<String> {
    let regular = std::fs::metadata(path).is_ok_and(|meta| meta.is_file());
    regular.then(|| std::fs::read_to_string(path).ok()).flatten()
}

/// Where HEAD is. git allows no control character in a name, but the files
/// these are read from can hold one, which a terminal would obey, so a name
/// with one is shown as `$'...'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    /// On a branch, which may have no commit yet.
    Branch(String),
    /// On a commit: its short name, and a tag that names it.
    Detached { short: String, tag: Option<String> },
}

impl Head {
    pub fn branch(&self) -> Option<&str> {
        match self {
            Head::Branch(name) => Some(name),
            Head::Detached { .. } => None,
        }
    }
}

pub fn head(repo: &Repo) -> Option<Head> {
    let text = read(&repo.dir.join("HEAD"))?;
    let text = text.trim();
    if let Some(name) = text.strip_prefix("ref:") {
        let name = name.trim();
        return Some(Head::Branch(printable(name.strip_prefix("refs/heads/").unwrap_or(name))));
    }
    let hash = text.to_string();
    let short: String = hash.chars().take(7).collect();
    let tag = tag_at(repo, &hash).map(|tag| printable(&tag));
    Some(Head::Detached { short: printable(&short), tag })
}

/// A tag that names the commit `hash`: a lightweight tag's file, or a
/// line of packed-refs, where an annotated tag's commit follows it after
/// `^`.
fn tag_at(repo: &Repo, hash: &str) -> Option<String> {
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(repo.common.join("refs/tags")) {
        for entry in entries.flatten() {
            if read(&entry.path()).is_some_and(|t| t.trim() == hash) {
                found.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    if let Some(packed) = read(&repo.common.join("packed-refs")) {
        let mut last: Option<&str> = None;
        for line in packed.lines() {
            if let Some(peeled) = line.strip_prefix('^') {
                if peeled.trim() == hash
                    && let Some(name) = last
                {
                    found.push(name.to_string());
                }
                continue;
            }
            last = None;
            let Some((value, name)) = line.split_once(' ') else { continue };
            if let Some(tag) = name.strip_prefix("refs/tags/") {
                if value == hash {
                    found.push(tag.to_string());
                }
                last = Some(tag);
            }
        }
    }
    found.sort();
    found.pop()
}

/// An operation git has stopped in the middle of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    Rebase {
        step: usize,
        total: usize,
    },
    Merge,
    CherryPick,
    Revert,
    Bisect,
    /// `git am`, applying mailed patches.
    Apply,
}

impl Operation {
    /// The command it is, as `git <command> --continue` takes it.
    pub fn command(&self) -> &'static str {
        match self {
            Operation::Rebase { .. } => "rebase",
            Operation::Merge => "merge",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
            Operation::Bisect => "bisect",
            Operation::Apply => "am",
        }
    }

    /// What the prompt says.
    pub fn label(&self) -> String {
        match self {
            Operation::Rebase { step, total } if *total > 0 => format!("REBASING {step}/{total}"),
            Operation::Rebase { .. } => "REBASING".into(),
            Operation::Merge => "MERGING".into(),
            Operation::CherryPick => "CHERRY-PICKING".into(),
            Operation::Revert => "REVERTING".into(),
            Operation::Bisect => "BISECTING".into(),
            Operation::Apply => "APPLYING".into(),
        }
    }
}

pub fn operation(repo: &Repo) -> Option<Operation> {
    let number = |path: PathBuf| read(&path).and_then(|t| t.trim().parse::<usize>().ok());
    let merge = repo.dir.join("rebase-merge");
    if merge.is_dir() {
        return Some(Operation::Rebase {
            step: number(merge.join("msgnum")).unwrap_or(0),
            total: number(merge.join("end")).unwrap_or(0),
        });
    }
    let apply = repo.dir.join("rebase-apply");
    if apply.is_dir() {
        if apply.join("applying").exists() {
            return Some(Operation::Apply);
        }
        return Some(Operation::Rebase {
            step: number(apply.join("next")).unwrap_or(0),
            total: number(apply.join("last")).unwrap_or(0),
        });
    }
    if repo.dir.join("MERGE_HEAD").exists() {
        return Some(Operation::Merge);
    }
    if repo.dir.join("CHERRY_PICK_HEAD").exists() {
        return Some(Operation::CherryPick);
    }
    if repo.dir.join("REVERT_HEAD").exists() {
        return Some(Operation::Revert);
    }
    if repo.dir.join("BISECT_LOG").exists() {
        return Some(Operation::Bisect);
    }
    None
}

/// The stashes: the lines of the stash's reflog.
pub fn stashes(repo: &Repo) -> usize {
    read(&repo.common.join("logs/refs/stash")).map_or(0, |t| t.lines().count())
}

/// When the oldest stash was made, in seconds since 1970.
pub fn oldest_stash(repo: &Repo) -> Option<i64> {
    let text = read(&repo.common.join("logs/refs/stash"))?;
    let line = text.lines().next()?;
    // `old new Name <email> time zone\tmessage`
    let before_tab = line.split('\t').next()?;
    let mut words = before_tab.rsplit(' ');
    let _zone = words.next()?;
    words.next()?.parse().ok()
}

/// What `git status` says of a work tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub staged: usize,
    pub changed: usize,
    pub untracked: usize,
    pub conflicts: usize,
    /// Each file and its two-letter state: index, then work tree, as
    /// `git status --short` has it (`??` untracked, `UU` in conflict).
    pub files: Vec<(String, String)>,
}

impl Status {
    pub fn clean(&self) -> bool {
        self.staged + self.changed + self.untracked + self.conflicts == 0
    }
}

/// Reads `git status --porcelain=v2 --branch -z`.
pub fn parse_status(text: &str) -> Status {
    let mut status = Status::default();
    let mut fields = text.split('\0');
    while let Some(entry) = fields.next() {
        if let Some(header) = entry.strip_prefix("# ") {
            if let Some(name) = header.strip_prefix("branch.upstream ") {
                status.upstream = Some(printable(name));
            } else if let Some(ab) = header.strip_prefix("branch.ab ") {
                for word in ab.split(' ') {
                    if let Some(n) = word.strip_prefix('+') {
                        status.ahead = n.parse().unwrap_or(0);
                    } else if let Some(n) = word.strip_prefix('-') {
                        status.behind = n.parse().unwrap_or(0);
                    }
                }
            }
            continue;
        }
        let kind = entry.chars().next();
        match kind {
            Some('1' | '2') => {
                // `1 XY sub mH mI mW hH hI path`; a `2` has a score before
                // the path and the old path in the next field.
                let parts = if kind == Some('1') { 9 } else { 10 };
                let mut words = entry.splitn(parts, ' ');
                let xy = words.nth(1).unwrap_or("..");
                let path = words.last().unwrap_or_default().to_string();
                if kind == Some('2') {
                    fields.next();
                }
                let (x, y) = (xy.chars().next().unwrap_or('.'), xy.chars().nth(1).unwrap_or('.'));
                if x != '.' {
                    status.staged += 1;
                }
                if y != '.' {
                    status.changed += 1;
                }
                status.files.push((path, xy.replace('.', " ")));
            }
            Some('u') => {
                let path = entry.splitn(11, ' ').last().unwrap_or_default().to_string();
                let xy = entry.split(' ').nth(1).unwrap_or("UU").to_string();
                status.conflicts += 1;
                status.files.push((path, xy));
            }
            Some('?') => {
                status.untracked += 1;
                status.files.push((entry[2..].to_string(), "??".into()));
            }
            _ => {}
        }
    }
    status
}

/// What `git status` found in each work tree, and when; and the runs
/// that had not finished when their prompt was drawn.
#[derive(Default)]
struct Found {
    last: HashMap<PathBuf, (Status, Instant)>,
    running: HashMap<PathBuf, Run>,
}

thread_local! {
    static FOUND: RefCell<Found> = RefCell::new(Found::default());
}

impl Found {
    fn keep(&mut self, work: &Path, found: &Status) {
        self.last.insert(work.to_path_buf(), (found.clone(), Instant::now()));
    }

    /// What a run of `git status` in `work` has come to.
    fn take(&mut self, work: &Path, progress: Progress) {
        match progress {
            Progress::Going(run) if run.started.elapsed() > BEHIND_WAIT => run.stop(),
            Progress::Going(run) => {
                self.running.insert(work.to_path_buf(), run);
            }
            Progress::Ended(Some(text)) => {
                self.keep(work, &parse_status(&String::from_utf8_lossy(&text)));
            }
            Progress::Ended(None) => {}
        }
    }

    fn last(&self, work: &Path) -> Option<Status> {
        self.last.get(work).map(|(found, _)| found.clone())
    }
}

/// A git under way beside the shell. Its output is read as it comes, so
/// that git never waits on a full pipe for long.
struct Run {
    /// The first of a process group of its own, so that all it started ends
    /// with it, and none of them takes a key that is typed for the shell.
    child: Child,
    started: Instant,
    out: OwnedFd,
    text: Vec<u8>,
    /// The output has ended.
    read: bool,
}

/// Where a run is.
enum Progress {
    Going(Run),
    /// It ended: what it printed, when it succeeded.
    Ended(Option<Vec<u8>>),
}

/// How long the prompt waits for git's list of settings at least, which
/// takes about a millisecond.
const SETTINGS_WAIT: Duration = Duration::from_millis(100);

/// How long the shell waits for git's answer to a question of its own while
/// the person waits too, as at Tab and Alt+E. Git takes well under a second
/// in all but the largest repositories.
const ANSWER_WAIT: Duration = Duration::from_secs(2);

/// How long a `git status` may go on behind the prompts, for the repositories
/// that take longest.
const BEHIND_WAIT: Duration = Duration::from_mins(1);

impl Run {
    fn start(mut command: Command) -> Option<Run> {
        let mut child = command.stdout(Stdio::piped()).process_group(0).spawn().ok()?;
        let out = OwnedFd::from(child.stdout.take()?);
        let run = Run { child, started: Instant::now(), out, text: Vec::new(), read: false };
        if sysapi::fd::set_nonblocking(&run.out, true).is_err() {
            run.stop();
            return None;
        }
        Some(run)
    }

    /// `git status` of `repo`. The settings in force there are asked for
    /// right before, each time: a list from an earlier prompt would lack
    /// the filters set up since. Where that takes past `until`, and past
    /// [`SETTINGS_WAIT`], there is no status.
    fn status(repo: &Repo, until: Instant, reaped: &Reaped) -> Option<Run> {
        let until = until.max(Instant::now() + SETTINGS_WAIT);
        match Run::start(settings_command(repo))?.progress(until, reaped) {
            Progress::Ended(settings) => Run::start(status_command(repo, &settings?)?),
            Progress::Going(run) => {
                run.stop();
                None
            }
        }
    }

    /// Its process group, as kill(2) takes one.
    fn group(&self) -> Option<i32> {
        i32::try_from(self.child.id()).ok().map(|first| -first)
    }

    /// Ends git and all that it started.
    fn stop(mut self) {
        if let Some(group) = self.group() {
            let _ = sys::kill(group, libc::SIGKILL);
        }
        let _ = self.child.wait();
    }

    /// Reads what has come, and then whether it ended, waiting until
    /// `until` at most. A run the shell's own wait for its jobs took
    /// left its wait status in `reaped`.
    fn progress(mut self, until: Instant, reaped: &Reaped) -> Progress {
        let mut buffer = [0u8; 8192];
        loop {
            while !self.read {
                match sysapi::fd::read(&self.out, &mut buffer) {
                    Ok(0) => self.read = true,
                    Ok(n) => self.text.extend_from_slice(&buffer[..n]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => return Progress::Ended(None),
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if self.read {
                let pid = self.child.id().try_into().unwrap_or(-1);
                let success = match self.child.try_wait() {
                    Ok(Some(status)) => status.success(),
                    Ok(None) if !left.is_zero() => {
                        std::thread::sleep(left.min(Duration::from_millis(1)));
                        continue;
                    }
                    Ok(None) => return Progress::Going(self),
                    Err(_) => reaped.get(pid).is_some_and(|status| status == 0),
                };
                return Progress::Ended(success.then_some(self.text));
            }
            if left.is_zero() {
                return Progress::Going(self);
            }
            if sysapi::poll::wait_readable(&self.out, left).is_err() {
                return Progress::Ended(None);
            }
        }
    }
}

/// A git command that the shell runs by itself in `dir`. A repository's
/// settings can name programs for git to start, which is for the
/// person's own git commands and not for a hint: the file watcher, the
/// check of signatures in `git log` and its relatives, and the fetch of
/// objects that a partial clone left out are off. Without optional locks
/// git leaves the index as it is, so no hook runs either; a `git diff` of
/// the work tree alone writes it all the same, so `git status` is asked
/// instead. What reads the files themselves takes [`reading`]'s options as
/// well.
fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
        ])
        .env("GIT_NO_LAZY_FETCH", "1")
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// The settings in force in `repo`'s work tree, as [`reading`] takes
/// them: each run of git that follows reads the same ones, from the same
/// folder. `GIT_CONFIG` would have `git config`, alone, read another
/// file.
fn settings_command(repo: &Repo) -> Command {
    let mut command = command(&repo.work);
    command.env_remove("GIT_CONFIG").args([WORK_TREE, "config", "--list", "--null"]);
    command
}

/// The work tree is the folder that holds `.git`, whatever the settings
/// say, so that no setting is looked for anywhere else.
const WORK_TREE: &str = "--work-tree=.";

/// The variable whose empty value [`reading`] gives to settings.
const NO_FILTER: &str = "NUKESH_NO_FILTER";

/// More filters than anyone sets up. Each costs git time, and the list
/// of them has to fit in a command line.
const MOST_FILTERS: usize = 100;

/// git with the options that let it read the files of `repo` and start
/// nothing, where `settings` is what [`settings_command`] printed.
/// Nothing for a repository that is not to be read: one with more than
/// [`MOST_FILTERS`] filters, or one that has no files or has them in
/// another folder. A linked worktree's files are its own, whatever the
/// settings it shares say.
///
/// Every filter (gitattributes(5)) is off, the person's own too: Git
/// LFS's takes names of programs from the repository. A file that git
/// can tell by its size and time alone needs no filter.
///
/// A partial clone leaves renames out, for which git would need the
/// contents of files that are gone.
fn reading(repo: &Repo, settings: &[u8]) -> Option<Command> {
    let mut filters = BTreeSet::new();
    let (mut partial, mut bare, mut elsewhere) = (false, false, false);
    for setting in settings.split(|&b| b == 0) {
        // A setting with no value is a yes.
        let end = setting.iter().position(|&b| b == b'\n').unwrap_or(setting.len());
        let (key, value) = (&setting[..end], setting.get(end + 1..).unwrap_or(b"true"));
        if key == b"core.bare" {
            bare = ![&b""[..], b"0", b"no", b"off", b"false"]
                .iter()
                .any(|no| value.eq_ignore_ascii_case(no));
        }
        if key == b"core.worktree" {
            let files = repo.dir.join(OsStr::from_bytes(value));
            elsewhere = files.canonicalize().ok() != repo.work.canonicalize().ok();
        }
        partial |= key == b"extensions.partialclone"
            || key.starts_with(b"remote.") && key.ends_with(b".promisor");
        if let Some(rest) = key.strip_prefix(b"filter.")
            && let Some(dot) = rest.iter().rposition(|&b| b == b'.')
        {
            filters.insert(&rest[..dot]);
        }
    }
    let linked = repo.dir != repo.common;
    if filters.len() > MOST_FILTERS || !linked && (bare || elsewhere) {
        return None;
    }
    let mut command = command(&repo.work);
    command.arg(WORK_TREE).env(NO_FILTER, "");
    for name in filters {
        // An empty program is none, and an empty `required` is no. A
        // filter's name may hold any character, `=` too: `--config-env`
        // takes what comes before its last `=` as the key, where `-c`
        // stops at the first.
        for key in ["clean", "smudge", "process", "required"] {
            let mut option = OsString::from("--config-env=filter.");
            option.push(OsStr::from_bytes(name));
            option.push(format!(".{key}={NO_FILTER}"));
            command.arg(option);
        }
    }
    if partial {
        command.args(["-c", "diff.renames=false", "-c", "status.renames=false"]);
    }
    Some(command)
}

/// `git status` as the prompt and Tab read it, in `repo` with `settings`.
fn status_command(repo: &Repo, settings: &[u8]) -> Option<Command> {
    let mut command = reading(repo, settings)?;
    command.args(["status", "--porcelain=v2", "--branch", "-z", "--ignore-submodules=dirty"]);
    Some(command)
}

/// What `command` prints, or nothing if it fails or takes longer than
/// [`ANSWER_WAIT`].
fn printed(command: Command) -> Option<Vec<u8>> {
    match Run::start(command)?.progress(Instant::now() + ANSWER_WAIT, &Reaped::default()) {
        Progress::Ended(text) => text,
        Progress::Going(run) => {
            run.stop();
            None
        }
    }
}

/// Runs `git status` in `repo` and returns what it says.
pub fn run_status(repo: &Repo) -> Option<Status> {
    let settings = printed(settings_command(repo))?;
    let text = printed(status_command(repo, &settings)?)?;
    Some(parse_status(&String::from_utf8_lossy(&text)))
}

/// What is staged in `repo`, as a diff git makes itself, without the
/// programs that show some files another way.
pub fn staged_diff(repo: &Repo) -> Option<String> {
    let settings = printed(settings_command(repo))?;
    let mut command = reading(repo, &settings)?;
    command.args([
        "diff",
        "--cached",
        "--stat",
        "-p",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--submodule=short",
    ]);
    Some(String::from_utf8_lossy(&printed(command)?).into_owned())
}

/// The status of `repo`'s work tree, waiting for `git status` at most
/// `wait`; after that, what was found the last time, while the run goes
/// on and leaves its answer for the next prompt. One run goes on in a
/// work tree at a time. `reaped` holds the wait statuses of children
/// the shell's job control took.
pub fn status(repo: &Repo, wait: Duration, reaped: &Reaped) -> Option<Status> {
    let until = Instant::now() + wait;
    FOUND.with_borrow_mut(|found| {
        // The runs left by earlier prompts, here or in other work trees.
        let running = std::mem::take(&mut found.running);
        for (work, run) in running {
            found.take(&work, run.progress(Instant::now(), reaped));
        }
        let run = match found.running.remove(&repo.work) {
            Some(run) => Some(run),
            None => Run::status(repo, until, reaped),
        };
        match run {
            Some(run) => found.take(&repo.work, run.progress(until, reaped)),
            None => {
                found.last.remove(&repo.work);
            }
        }
        found.last(&repo.work)
    })
}

/// The process groups of the runs that go on behind the prompts, as kill(2)
/// takes them: what a hang-up ends with the shell.
pub fn behind() -> Vec<i32> {
    FOUND.with_borrow(|found| found.running.values().filter_map(Run::group).collect())
}

/// Ends the runs that go on behind the prompts, as the shell ends.
pub fn end_behind() {
    let running = FOUND.with_borrow_mut(|found| std::mem::take(&mut found.running));
    running.into_values().for_each(Run::stop);
}

/// The status, at once if it is fresh enough for Tab's words.
pub fn status_now(repo: &Repo) -> Option<Status> {
    let fresh = FOUND.with_borrow(|found| {
        found
            .last
            .get(&repo.work)
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .map(|(status, _)| status.clone())
    });
    if fresh.is_some() {
        return fresh;
    }
    let status = run_status(repo)?;
    FOUND.with_borrow_mut(|found| found.keep(&repo.work, &status));
    Some(status)
}

/// The right prompt's account of a repository, as (colour key, text)
/// pairs: the operation in progress, the branch or tag or commit, how
/// far ahead and behind, the files staged, changed, untracked and in
/// conflict, and the stashes. `plain` keeps to the letters every console
/// font has.
pub fn prompt_parts(
    repo: &Repo,
    status: Option<&Status>,
    plain: bool,
) -> Vec<(&'static str, String)> {
    let mut parts = Vec::new();
    if let Some(operation) = operation(repo) {
        parts.push(("git-state", operation.label()));
    }
    let (mark, tag_mark) = if plain { ("git ", "tag ") } else { ("⎇ ", "➦ ") };
    match head(repo) {
        Some(Head::Branch(name)) => parts.push(("branch", format!("{mark}{name}"))),
        Some(Head::Detached { tag: Some(tag), .. }) => {
            parts.push(("git-state", format!("{tag_mark}{tag}")));
        }
        Some(Head::Detached { short, .. }) => {
            parts.push(("git-state", format!("{tag_mark}{short} (detached)")));
        }
        None => {}
    }
    if let Some(status) = status {
        let (up, down) = if plain { ("^", "v") } else { ("↑", "↓") };
        let mut sync = Vec::new();
        if status.ahead > 0 {
            sync.push(format!("{up}{}", status.ahead));
        }
        if status.behind > 0 {
            sync.push(format!("{down}{}", status.behind));
        }
        if !sync.is_empty() {
            parts.push(("git-sync", sync.join(" ")));
        }
        if status.conflicts > 0 {
            let word = if status.conflicts == 1 { "conflict" } else { "conflicts" };
            parts.push(("git-conflict", format!("!{} {word}", status.conflicts)));
        }
        for (count, sign, key) in [
            (status.staged, '+', "git-staged"),
            (status.changed, '~', "git-changed"),
            (status.untracked, '?', "git-untracked"),
        ] {
            if count > 0 {
                parts.push((key, format!("{sign}{count}")));
            }
        }
    }
    let stashes = stashes(repo);
    if stashes > 0 {
        parts.push((
            "git-stash",
            if plain { format!("stash {stashes}") } else { format!("≡{stashes}") },
        ));
    }
    if status.is_some_and(Status::clean) && parts.len() == 1 {
        parts.push(("git-clean", if plain { "clean".into() } else { "✓".into() }));
    }
    parts
}

// What git is asked for: branches, tags, remotes and its commands.

/// Runs git in `dir` and returns its output, or nothing if it fails. For
/// what reads branches, commits and settings, and no files.
pub fn output(dir: &Path, args: &[&str]) -> Option<String> {
    let mut command = command(dir);
    command.args(args);
    Some(String::from_utf8_lossy(&printed(command)?).into_owned())
}

/// A branch, tag or remote branch: its name, the subject of its last
/// commit and how long ago that was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub name: String,
    pub subject: String,
    pub age: String,
}

/// The refs under `kinds` (`refs/heads`, `refs/remotes`, `refs/tags`),
/// the newest commit first.
pub fn refs(repo: &Repo, kinds: &[&str]) -> Vec<Ref> {
    let mut args = vec![
        "for-each-ref",
        "--sort=-committerdate",
        "--format=%(refname:short)%09%(contents:subject)%09%(committerdate:relative)",
    ];
    args.extend_from_slice(kinds);
    output(&repo.work, &args)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next()?.to_string();
            if name.ends_with("/HEAD") || name.is_empty() {
                return None;
            }
            Some(Ref {
                name,
                subject: fields.next().unwrap_or_default().to_string(),
                age: fields.next().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

pub fn remotes(repo: &Repo) -> Vec<String> {
    output(&repo.work, &["remote"]).unwrap_or_default().lines().map(str::to_string).collect()
}

/// The branch a new repository and most remotes call their main one:
/// the upstream's HEAD, or else `main` or `master`, whichever exists.
pub fn main_branch(repo: &Repo) -> String {
    for remote in ["origin", "upstream"] {
        if let Some(text) = read(&repo.common.join(format!("refs/remotes/{remote}/HEAD")))
            && let Some(target) = text.trim().strip_prefix("ref: refs/remotes/")
            && let Some((_, name)) = target.split_once('/')
        {
            return printable(name);
        }
    }
    let exists = |name: &str| {
        repo.common.join("refs/heads").join(name).exists()
            || read(&repo.common.join("packed-refs"))
                .is_some_and(|p| p.lines().any(|l| l.ends_with(&format!(" refs/heads/{name}"))))
    };
    if !exists("main") && exists("master") { "master".into() } else { "main".into() }
}

/// The local branches merged into `into`, but not `into` itself or the
/// one checked out.
pub fn merged_branches(repo: &Repo, into: &str) -> Vec<String> {
    let current = head(repo).and_then(|h| h.branch().map(str::to_string));
    output(&repo.work, &["branch", "--format=%(refname:short)", "--merged", into])
        .unwrap_or_default()
        .lines()
        .filter(|b| *b != into && Some(*b) != current.as_deref())
        .filter(|b| !matches!(*b, "main" | "master" | "develop" | "trunk"))
        .map(str::to_string)
        .collect()
}

/// git's commands and what each does: those with a manual page of their
/// own (`git-<name>.1`), and the aliases in the settings.
pub fn commands(repo: Option<&Repo>, man_dir: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(format!("{man_dir}/man1")) {
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Some(name) = file.strip_prefix("git-").and_then(|n| n.strip_suffix(".1")) else {
                continue;
            };
            if name.contains("--") || name.starts_with("sh-") || HIDDEN.contains(&name) {
                continue;
            }
            let summary = ::explain::manual_summary(man_dir, &format!("git-{name}"))
                .map_or_default(|s| {
                    s.trim_start_matches(&format!("git-{name}"))
                        .trim_start_matches([' ', '-'])
                        .to_string()
                });
            found.push((name.to_string(), summary));
        }
    }
    let dir = repo.map_or_else(|| PathBuf::from("."), |r| r.work.clone());
    for line in output(&dir, &["config", "--get-regexp", r"^alias\."]).unwrap_or_default().lines() {
        if let Some((key, value)) = line.split_once(' ')
            && let Some(name) = key.strip_prefix("alias.")
        {
            found.push((name.to_string(), format!("alias for {value}")));
        }
    }
    found.sort();
    found.dedup_by(|a, b| a.0 == b.0);
    found
}

/// Commands with a page that are not run by name.
const HIDDEN: &[&str] = &["credential-cache--daemon", "mergetool--lib", "web--browse"];

/// The next versions after the newest tag that looks like one: the
/// patch, minor and major steps, keeping its `v` if it has one.
pub fn next_versions(tags: &[String]) -> Vec<(String, &'static str)> {
    let parse = |tag: &str| {
        let (prefix, rest) = match tag.strip_prefix('v') {
            Some(rest) => ("v", rest),
            None => ("", tag),
        };
        let numbers: Vec<u64> = rest.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        (numbers.len() == 3).then(|| (prefix, numbers[0], numbers[1], numbers[2]))
    };
    let newest = tags.iter().filter_map(|t| parse(t)).max_by_key(|&(_, a, b, c)| (a, b, c));
    match newest {
        Some((p, a, b, c)) => vec![
            (format!("{p}{a}.{b}.{}", c + 1), "the next patch: fixes only"),
            (format!("{p}{a}.{}.0", b + 1), "the next minor version: new features"),
            (format!("{p}{}.0.0", a + 1), "the next major version: changes that break"),
        ],
        None => {
            vec![("v0.1.0".into(), "a first version"), ("v1.0.0".into(), "a first stable version")]
        }
    }
}

// Fixes, warnings, undos and the next command.

/// A git command that failed, corrected: a mistyped command, a first
/// push of a branch without an upstream, a branch name one typo away,
/// and a pull that cannot merge on its own.
pub fn fix(dir: &Path, words: &[&str], status: i32, man_dir: &str) -> Option<String> {
    if words.first().map(|w| w.rsplit('/').next().unwrap_or(w)) != Some("git") || words.len() < 2 {
        return None;
    }
    let repo = find(dir);
    let sub = words[1];
    let rest = words[2..].join(" ");
    let with = |name: &str| {
        if rest.is_empty() { format!("git {name}") } else { format!("git {name} {rest}") }
    };
    let known: Vec<(String, String)> = commands(repo.as_ref(), man_dir);
    if status == 1 && !sub.starts_with('-') && !known.iter().any(|(n, _)| n == sub) {
        let best = known
            .iter()
            .map(|(name, _)| (crate::suggest::distance(sub, name), name))
            .filter(|(d, name)| *d <= 2 && *d < name.len())
            .min_by_key(|(d, name)| (*d, name.len()))?;
        return Some(with(best.1));
    }
    let repo = repo?;
    match (sub, status) {
        ("push", 128) if words.len() == 2 => {
            let branch = head(&repo)?.branch()?.to_string();
            let remote = remotes(&repo).into_iter().next()?;
            Some(format!("git push -u {} {}", quote(&remote), quote(&branch)))
        }
        ("pull", 128) if words.len() == 2 => Some("git pull --rebase".into()),
        ("switch" | "checkout", 128 | 1) if words.len() == 3 => {
            let typed = words[2];
            let names: Vec<String> = refs(&repo, &["refs/heads", "refs/remotes"])
                .into_iter()
                .map(|r| match r.name.split_once('/') {
                    Some((remote, name)) if remotes(&repo).iter().any(|x| x == remote) => {
                        name.to_string()
                    }
                    _ => r.name,
                })
                .collect();
            let best = names
                .iter()
                .filter(|n| *n != typed)
                .map(|n| (crate::suggest::distance(&typed.to_lowercase(), &n.to_lowercase()), n))
                .filter(|(d, _)| *d <= 2)
                .min_by_key(|(d, n)| (*d, n.len()))?;
            Some(format!("git {sub} {}", quote(best.1)))
        }
        ("commit", 1) if !words.iter().any(|w| *w == "-a" || *w == "--all") => {
            let status = run_status(&repo)?;
            (status.staged == 0 && status.changed > 0).then(|| {
                let mut fixed =
                    words.iter().map(std::string::ToString::to_string).collect::<Vec<_>>();
                fixed.insert(2, "-a".into());
                fixed.join(" ")
            })
        }
        _ => None,
    }
}

/// What the empty line suggests after a git command that worked, when
/// the record has nothing better: a commit after `git add`, a push after
/// a commit, `--follow-tags` after a tag, the `--continue` once the last
/// conflict is resolved, and the branches a pull or switch left merged.
pub fn next_after(dir: &Path, last: &str) -> Option<String> {
    // In a list (`echo both >f; git add f`), the git command it ends with.
    let last = if last.trim_start().starts_with("git ") {
        last
    } else {
        last.rsplit([';', '&', '|']).next().unwrap_or(last)
    };
    let words: Vec<&str> = last.split_whitespace().collect();
    if words.first() != Some(&"git") || words.len() < 2 {
        return None;
    }
    let repo = find(dir)?;
    if let Some(operation) = operation(&repo)
        && operation != Operation::Bisect
        && words[1] == "add"
    {
        let status = run_status(&repo)?;
        return (status.conflicts == 0).then(|| format!("git {} --continue", operation.command()));
    }
    match words[1] {
        "add" => Some("git commit -m \"\"".into()),
        "commit" if !words.contains(&"--amend") => {
            let status = run_status(&repo)?;
            if status.upstream.is_some() || !remotes(&repo).is_empty() {
                Some("git push".into())
            } else {
                None
            }
        }
        "tag" if words.len() > 2 && !words.contains(&"-d") && !words.contains(&"-l") => {
            (!remotes(&repo).is_empty()).then(|| "git push --follow-tags".into())
        }
        "pull" | "switch" | "checkout" | "merge" | "fetch" => {
            let main = main_branch(&repo);
            if head(&repo)?.branch()? != main {
                return None;
            }
            let merged = merged_branches(&repo, &main);
            let merged: Vec<String> = merged.iter().map(|name| quote(name)).collect();
            (!merged.is_empty()).then(|| format!("git branch -d {}", merged.join(" ")))
        }
        _ => None,
    }
}

/// Before a git command runs, what it should know: a commit on a
/// detached head belongs to no branch, and a commit straight to the main
/// branch of a repository shared with others is noted.
pub fn guardrail(dir: &Path, line: &str) -> Option<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    if words.first() != Some(&"git")
        || words.get(1) != Some(&"commit")
        || words.contains(&"--amend")
    {
        return None;
    }
    let repo = find(dir)?;
    if operation(&repo).is_some() {
        return None;
    }
    match head(&repo)? {
        Head::Detached { short, .. } => Some(format!(
            "note: HEAD is detached at {short}, so this commit will be on no branch. \
             To keep it, make one first: git switch -c <name>"
        )),
        Head::Branch(name) if name == main_branch(&repo) && !remotes(&repo).is_empty() => {
            Some(format!("note: committing straight to {name}"))
        }
        Head::Branch(_) => None,
    }
}

/// What a command would lose in a repository, told with its numbers.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Losses {
    /// What was looked at: a general warning about one of these says no
    /// more than `says`, which is without a sentence where nothing is lost.
    pub settled: Vec<Stake>,
    pub says: Vec<String>,
}

impl Losses {
    fn settle(&mut self, stake: Stake, says: impl IntoIterator<Item = String>) {
        self.settled.push(stake);
        self.says.extend(says);
    }
}

/// What a git command would lose in the repository at `dir`, for Alt+E:
/// the files a hard reset or a restore throws away and the commits it
/// moves past, what a forced push replaces, the files a clean deletes,
/// the commits a branch deleted with -D still has, and the stashes a
/// clear or drop loses.
pub fn losses(dir: &Path, words: &[String]) -> Losses {
    let mut out = Losses::default();
    let Some(repo) = find(dir) else { return out };
    // What the shell would expand names something else than it reads.
    if words.iter().any(|w| w.contains(['\'', '"', '\\', '$', '`', '*', '?', '{'])) {
        return out;
    }
    let (_, words) = subcommand_words(words);
    let Some((sub, args)) = words.split_first() else { return out };
    let has = |o: &str| args.iter().any(|a| a == o);
    match sub.as_str() {
        "reset" if has("--hard") => {
            if let Some(status) = run_status(&repo) {
                let files: Vec<String> = status
                    .files
                    .into_iter()
                    .filter(|(_, state)| state != "??")
                    .map(|(path, _)| path)
                    .collect();
                let says = (!files.is_empty()).then(|| {
                    let count = counted(files.len(), "file", "files");
                    format!("Throws away the changes in {count} for good: {}", listed(&files))
                });
                out.settle(Stake::Uncommitted, says);
            }
            let target = args.iter().find(|a| !a.starts_with('-')).map_or("HEAD", String::as_str);
            if let Some(n) = commits(&repo, target, "HEAD").filter(|n| *n > 0) {
                let branch = head(&repo).and_then(|h| h.branch().map(str::to_string));
                let what = branch.unwrap_or("HEAD".to_string());
                let count = counted(n, "commit", "commits");
                out.says.push(format!(
                    "Moves {what} back {count}; they stay findable for 90 days with git reflog"
                ));
            }
        }
        "restore" | "checkout" => {
            if let Some(files) = written_over(&repo, dir, sub, args) {
                let says = (!files.is_empty()).then(|| {
                    format!("Throws away the changes not committed in {}", listed(&files))
                });
                out.settle(Stake::Uncommitted, says);
            }
        }
        "push" => pushed_over(&repo, args, &mut out),
        "clean" => {
            if let Some(files) = cleaned(dir, args) {
                let says = (!files.is_empty()).then(|| {
                    let count = counted(files.len(), "file", "files");
                    format!("Deletes {count} Git does not track, for good: {}", listed(&files))
                });
                out.settle(Stake::Untracked, says);
            }
        }
        "branch" if has("-D") || (has("-d") && has("--force")) => {
            let main = main_branch(&repo);
            let names: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
            let lost: Vec<Option<usize>> =
                names.iter().map(|name| commits(&repo, &main, name)).collect();
            let says = names.iter().zip(&lost).filter_map(|(name, n)| {
                let n = n.filter(|n| *n > 0)?;
                let count = counted(n, "commit", "commits");
                Some(format!(
                    "Deletes {name}, which has {count} not in {main}; git reflog finds them for a while"
                ))
            });
            if lost.iter().all(Option::is_some) {
                out.settle(Stake::Branch, says);
            } else {
                out.says.extend(says);
            }
        }
        "stash" if args.first().is_some_and(|a| a == "clear") => {
            let n = stashes(&repo);
            let says = (n > 0).then(|| format!("Deletes {}", counted(n, "stash", "stashes")));
            out.settle(Stake::Stash, says);
        }
        "stash" if args.first().is_some_and(|a| a == "drop") => out.settle(
            Stake::Stash,
            ["Deletes the stash; git fsck --unreachable can still find it for a while".into()],
        ),
        _ => {}
    }
    out
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The first names of `files`, and how many more there are.
fn listed(files: &[String]) -> String {
    let shown = files.iter().take(4).map(|file| printable(file)).collect::<Vec<_>>().join(", ");
    match files.len().saturating_sub(4) {
        0 => shown,
        more => format!("{shown}, and {more} more"),
    }
}

/// How many commits `to` has that `from` does not.
fn commits(repo: &Repo, from: &str, to: &str) -> Option<usize> {
    let range = format!("{from}..{to}");
    let count = output(&repo.work, &["rev-list", "--count", "--end-of-options", &range])?;
    count.trim().parse().ok()
}

/// The changed files that `git restore` or `git checkout` puts back; `None`
/// where that cannot be told from the words.
fn written_over(repo: &Repo, dir: &Path, sub: &str, args: &[String]) -> Option<Vec<String>> {
    let (before, after) = match args.iter().position(|a| a == "--") {
        Some(at) => (&args[..at], &args[at + 1..]),
        None => (args, &args[args.len()..]),
    };
    let mut names: Vec<&str> = Vec::new();
    for word in before {
        match word.as_str() {
            "-q" | "--quiet" | "-f" | "--force" | "-W" | "--worktree" => {}
            option if option.starts_with('-') => return None,
            name => names.push(name),
        }
    }
    let mut paths: Vec<&str> = after.iter().map(String::as_str).collect();
    // `git checkout HEAD~1 -- file` takes the file from a commit, which
    // loses what is staged too.
    let commit = sub == "checkout" && !after.is_empty() && !names.is_empty();
    if sub == "restore" || names == ["."] {
        paths.append(&mut names);
    }
    if paths.is_empty() {
        return None;
    }
    // One with Git's own signs (gitglossary(7), pathspec) is not a path
    // alone, so it does not go below the folder's.
    if paths.iter().any(|path| path.starts_with(':')) {
        return None;
    }
    let below = dir.strip_prefix(&repo.work).ok()?;
    let settings = printed(settings_command(repo))?;
    // And not `git diff`, which writes the index whatever its options say, and
    // so runs the repository's hook.
    let mut command = status_command(repo, &settings)?;
    command.args(["--untracked-files=no", "--"]);
    command.args(paths.into_iter().map(|path| below.join(path)));
    let status = parse_status(&String::from_utf8_lossy(&printed(command)?));
    let lost = status.files.into_iter().filter(|(_, state)| commit || !state.ends_with(' '));
    Some(lost.map(|(path, _)| path).collect())
}

/// The files that `git clean` deletes, as its dry run lists them; `None`
/// with an option that is not known to leave it one.
fn cleaned(dir: &Path, args: &[String]) -> Option<Vec<String>> {
    // A name in a script of its own stands as it is, and not as numbers.
    let mut dry = vec!["-c", "core.quotePath=false", "clean", "-n"];
    let (mut force, mut paths) = (false, Vec::new());
    let mut words = args.iter().map(String::as_str);
    for word in words.by_ref() {
        match word {
            "--" => break,
            "-q" | "--quiet" => {}
            "--force" => force = true,
            option if option.starts_with('-') => {
                for letter in option[1..].chars() {
                    match letter {
                        'f' => force = true,
                        'd' => dry.push("-d"),
                        'x' => dry.push("-x"),
                        'X' => dry.push("-X"),
                        'q' => {}
                        _ => return None,
                    }
                }
            }
            path => paths.push(path),
        }
    }
    if !force {
        return None;
    }
    dry.push("--");
    dry.extend(paths);
    dry.extend(words);
    let text = output(dir, &dry)?;
    Some(text.lines().filter_map(|l| l.strip_prefix("Would remove ")).map(str::to_string).collect())
}

/// What a forced `git push` writes over, branch by branch.
fn pushed_over(repo: &Repo, args: &[String], out: &mut Losses) {
    let has = |o: &str| args.iter().any(|a| a == o);
    let force = has("-f") || has("--force");
    if ["-d", "--delete", "--all", "--branches", "--mirror", "--tags"].into_iter().any(has) {
        return;
    }
    let branch = head(repo).and_then(|h| h.branch().map(str::to_string));
    let mut named = args.iter().filter(|a| !a.starts_with('-')).map(String::as_str);
    let remote = named.next().unwrap_or("origin");
    let named: Vec<&str> = named.collect();
    let mut over: Vec<(&str, &str)> = Vec::new();
    for spec in &named {
        let name = spec.strip_prefix('+');
        // One that is deleted, or not forced, writes over nothing.
        if (!force && name.is_none()) || name.unwrap_or(spec).starts_with(':') {
            continue;
        }
        let name = name.unwrap_or(spec);
        over.push(name.split_once(':').unwrap_or((name, name)));
    }
    if named.is_empty() && force {
        over.push(("HEAD", "HEAD"));
    }
    if over.is_empty() {
        return;
    }
    let mut known = true;
    for (from, to) in over {
        let short = |name: &str| match (name.strip_prefix("refs/heads/").unwrap_or(name), &branch) {
            ("HEAD", Some(branch)) => branch.clone(),
            (name, _) => name.to_string(),
        };
        let theirs = format!("{remote}/{}", short(to));
        let Some(n) = commits(repo, from, &theirs) else {
            known = false;
            continue;
        };
        let lost = if n == 0 {
            "nothing there is missing here now".to_string()
        } else {
            let count = counted(n, "commit", "commits");
            format!("{count} there that you don't have will be lost")
        };
        out.says.push(format!("Replaces {theirs} with your {}: {lost}", short(from)));
    }
    if known {
        out.settle(
            Stake::RemoteHistory,
            ["Safer: git push --force-with-lease, which stops if someone else pushed".into()],
        );
    }
}

/// How to undo what a git command does, for Alt+E.
pub fn undo(dir: &Path, words: &[String]) -> Option<String> {
    let (_, words) = subcommand_words(words);
    let sub = words.first()?.as_str();
    let args = &words[1..];
    let has = |o: &str| args.iter().any(|a| a == o);
    let branch = find(dir).and_then(|r| head(&r)).and_then(|h| h.branch().map(str::to_string));
    Some(match sub {
        "add" => "git restore --staged <files> unstages them; the changes stay".into(),
        "commit" if has("--amend") => {
            "git reset --soft HEAD@{1} goes back to the commit before the amend".into()
        }
        "commit" => "git reset --soft HEAD~1 undoes the commit and keeps its changes staged".into(),
        "reset" if has("--hard") => {
            "git reset --hard HEAD@{1} goes back, but changes not committed are gone".into()
        }
        "reset" => "git reset HEAD@{1} goes back to where HEAD was".into(),
        "merge" | "rebase" | "pull" if has("--abort") || has("--continue") => return None,
        "merge" | "pull" => {
            "git reset --hard ORIG_HEAD, or git merge --abort while it stops on a conflict".into()
        }
        "rebase" => "git rebase --abort while it runs; after, git reset --hard ORIG_HEAD".into(),
        "cherry-pick" => {
            "git cherry-pick --abort while it runs; after, git reset --hard HEAD~1".into()
        }
        "switch" | "checkout" => "git switch - goes back to where you were".into(),
        "stash" if args.first().is_none_or(|a| a == "push") => {
            "git stash pop brings the changes back".into()
        }
        "stash" if args.first().is_some_and(|a| a == "pop") => {
            "git stash push puts them away again".into()
        }
        "branch" if has("-d") || has("-D") => {
            "git reflog shows where it was: git branch <name> <commit> brings it back".into()
        }
        "branch" => "git branch -d <name> deletes it".into(),
        "tag" if has("-d") => {
            "git tag <name> <commit> makes it again; git reflog does not keep tags".into()
        }
        "tag" => {
            "git tag -d <name> deletes it; if pushed, git push origin :refs/tags/<name> too".into()
        }
        "push" => match branch {
            Some(b) => format!(
                "A push can't be taken back for others; git revert <commit> and push again is the safe undo on {b}"
            ),
            None => {
                "A push can't be taken back for others; git revert <commit> and push again".into()
            }
        },
        "restore" | "clean" => "There is no undo: what is thrown away was never committed".into(),
        "rm" => "git restore --staged --worktree <files> brings them back".into(),
        "mv" => "git mv <new> <old> moves it back".into(),
        _ => return None,
    })
}

/// A repository's state in plain words, and the next step, for Alt+E
/// on an empty line.
pub fn describe(dir: &Path) -> Option<String> {
    let repo = find(dir)?;
    let head = head(&repo)?;
    let status = run_status(&repo);
    let mut lines = Vec::new();
    let mut next: Option<String> = None;
    match &head {
        Head::Branch(name) => {
            let upstream = status.as_ref().and_then(|s| s.upstream.clone());
            match (upstream, &status) {
                (Some(up), Some(s)) if s.ahead > 0 && s.behind > 0 => {
                    lines.push(format!(
                        "You are on {name}, which has {} commits {up} doesn't, and {up} has {} you don't.",
                        s.ahead, s.behind
                    ));
                    next.get_or_insert("git pull --rebase, then git push".into());
                }
                (Some(up), Some(s)) if s.ahead > 0 => {
                    lines.push(format!("You are on {name}, {} commits ahead of {up}.", s.ahead));
                    next.get_or_insert("git push".into());
                }
                (Some(up), Some(s)) if s.behind > 0 => {
                    lines.push(format!("You are on {name}, {} commits behind {up}.", s.behind));
                    next.get_or_insert("git pull".into());
                }
                (Some(up), _) => {
                    lines.push(format!("You are on {name}, up to date with {up} as last fetched."));
                }
                (None, Some(_)) => {
                    lines.push(format!("You are on {name}, which is not pushed anywhere yet."));
                }
                // Git gave no answer, and the files say nothing of a push.
                (None, None) => lines.push(format!("You are on {name}.")),
            }
        }
        Head::Detached { short, tag } => {
            let at =
                tag.as_ref().map_or_else(|| format!("commit {short}"), |t| format!("the tag {t}"));
            lines.push(format!(
                "HEAD is detached at {at}: you are looking at a commit, not on a branch. \
                 Commits made here belong to no branch."
            ));
            next.get_or_insert(
                "git switch - to go back, or git switch -c <name> to start a branch here".into(),
            );
        }
    }
    if let Some(operation) = operation(&repo) {
        let conflicts = status.as_ref().map_or(0, |s| s.conflicts);
        let what = match &operation {
            Operation::Rebase { step, total } if *total > 0 => {
                format!("A rebase stopped at commit {step} of {total}")
            }
            Operation::Rebase { .. } => "A rebase is under way".into(),
            Operation::Merge => "A merge is under way".into(),
            Operation::CherryPick => "A cherry-pick is under way".into(),
            Operation::Revert => "A revert is under way".into(),
            Operation::Bisect => "A bisect is under way: git is helping you find a commit".into(),
            Operation::Apply => "git am is applying patches".into(),
        };
        let command = operation.command();
        if operation == Operation::Bisect {
            lines.push(format!("{what}."));
            next =
                Some("git bisect good or git bisect bad, then git bisect reset when done".into());
        } else if conflicts > 0 {
            let word = if conflicts == 1 { "file is" } else { "files are" };
            lines.push(format!("{what}: {conflicts} {word} in conflict."));
            next = Some(format!(
                "fix the files, git add them, then git {command} --continue (or git {command} --abort)"
            ));
        } else {
            lines.push(format!("{what}, with no conflicts left."));
            next = Some(format!("git {command} --continue"));
        }
    }
    if let Some(s) = &status {
        let mut counts = Vec::new();
        for (n, one, many) in [
            (s.staged, "file staged for the next commit", "files staged for the next commit"),
            (s.changed, "file changed and not staged", "files changed and not staged"),
            (s.untracked, "new file git does not track yet", "new files git does not track yet"),
        ] {
            if n > 0 {
                counts.push(format!("{n} {}", if n == 1 { one } else { many }));
            }
        }
        if counts.is_empty() && s.conflicts == 0 {
            lines.push("Nothing has changed since the last commit.".into());
        } else if !counts.is_empty() {
            lines.push(format!("{}.", capitalise(&counts.join(", "))));
            if s.staged > 0 {
                next.get_or_insert("git commit (Alt+C opens the commit sheet)".into());
            } else if s.changed + s.untracked > 0 {
                next.get_or_insert("git add <files>, then git commit".into());
            }
        }
    }
    let n = stashes(&repo);
    if n > 0 {
        let word = if n == 1 { "stash" } else { "stashes" };
        lines.push(format!("{n} {word} put away (git stash list)."));
    }
    if let Some(next) = next {
        lines.push(format!("Next: {next}"));
    }
    Some(lines.join("\n"))
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A reminder of stashes a month old, once for each repository a
/// session enters.
pub fn reminder(
    dir: &Path,
    now: i64,
    told: &mut std::collections::HashSet<PathBuf>,
) -> Option<String> {
    let repo = find(dir)?;
    if !told.insert(repo.work.clone()) {
        return None;
    }
    let oldest = oldest_stash(&repo)?;
    let days = (now - oldest) / 86_400;
    (days >= 30).then(|| {
        let n = stashes(&repo);
        let word = if n == 1 { "stash" } else { "stashes" };
        format!("note: {n} {word} here, the oldest from {days} days ago (git stash list)")
    })
}

/// The oh-my-zsh git plugin's most used abbreviations (its MIT names),
/// which `[git] abbreviations = true` turns on.
pub const ABBREVIATIONS: &[(&str, &str)] = &[
    ("g", "git"),
    ("ga", "git add"),
    ("gaa", "git add --all"),
    ("gb", "git branch"),
    ("gc", "git commit"),
    ("gcm", "git commit -m"),
    ("gco", "git checkout"),
    ("gcb", "git checkout -b"),
    ("gsw", "git switch"),
    ("gswc", "git switch -c"),
    ("gd", "git diff"),
    ("gds", "git diff --staged"),
    ("gf", "git fetch"),
    ("gl", "git pull"),
    ("gp", "git push"),
    ("glo", "git log --oneline --decorate"),
    ("glog", "git log --oneline --decorate --graph"),
    ("gst", "git status"),
    ("gss", "git status --short"),
    ("gsta", "git stash push"),
    ("gstp", "git stash pop"),
    ("grb", "git rebase"),
    ("gm", "git merge"),
    ("gcl", "git clone"),
];

#[cfg(test)]
mod tests {
    use std::os::unix::fs::OpenOptionsExt;

    use super::*;

    /// git in `dir` with a name to commit as and none of this
    /// computer's settings.
    fn git_in(dir: &Path, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "T")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "T")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn git(dir: &Path, args: &[&str]) {
        let ok = git_in(dir, args).status().unwrap().success();
        assert!(ok, "git {args:?}");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nukesh-git-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn porcelain_v2_is_counted() {
        let text = "# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0\
                    # branch.ab +2 -1\0\
                    1 M. N... 100644 100644 100644 a b src/a.rs\0\
                    1 .M N... 100644 100644 100644 a b src/b.rs\0\
                    2 R. N... 100644 100644 100644 a b R100 new.rs\0old.rs\0\
                    u UU N... 100644 100644 100644 100644 a b c clash.rs\0\
                    ? notes.txt\0";
        let s = parse_status(text);
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (2, 1));
        assert_eq!((s.staged, s.changed, s.untracked, s.conflicts), (2, 1, 1, 1));
        assert_eq!(s.files[2], ("new.rs".to_string(), "R ".to_string()));
        assert_eq!(s.files[3], ("clash.rs".to_string(), "UU".to_string()));
        assert_eq!(s.files[4], ("notes.txt".to_string(), "??".to_string()));
    }

    #[test]
    fn versions_follow_the_newest_tag() {
        let tags = vec!["v1.2.3".to_string(), "v1.10.0".to_string(), "nightly".to_string()];
        let next: Vec<String> = next_versions(&tags).into_iter().map(|v| v.0).collect();
        assert_eq!(next, ["v1.10.1", "v1.11.0", "v2.0.0"]);
        assert_eq!(next_versions(&[])[0].0, "v0.1.0");
    }

    #[test]
    fn a_repository_is_read_without_git() {
        let dir = scratch("read");
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("f"), "one\n").unwrap();
        git(&dir, &["add", "f"]);
        git(&dir, &["commit", "-q", "-m", "First"]);
        std::fs::create_dir(dir.join("sub")).unwrap();
        let repo = find(&dir.join("sub")).unwrap();
        assert_eq!(repo.work, dir);
        assert_eq!(head(&repo), Some(Head::Branch("main".into())));
        git(&dir, &["tag", "-a", "-m", "One", "v1"]);
        git(&dir, &["pack-refs", "--all"]);
        git(&dir, &["checkout", "-q", "--detach"]);
        assert!(matches!(head(&repo), Some(Head::Detached { tag: Some(t), .. }) if t == "v1"));
        git(&dir, &["switch", "-q", "main"]);
        std::fs::write(dir.join("f"), "two\n").unwrap();
        git(&dir, &["stash", "-q"]);
        assert_eq!(stashes(&repo), 1);
        assert!(oldest_stash(&repo).is_some());
        // A conflict stops a merge.
        git(&dir, &["switch", "-q", "-c", "side"]);
        std::fs::write(dir.join("f"), "side\n").unwrap();
        git(&dir, &["commit", "-q", "-am", "Side"]);
        git(&dir, &["switch", "-q", "main"]);
        std::fs::write(dir.join("f"), "main\n").unwrap();
        git(&dir, &["commit", "-q", "-am", "Main"]);
        // It fails, at the conflict.
        let _ = git_in(&dir, &["merge", "-q", "side"]).status();
        assert_eq!(operation(&repo), Some(Operation::Merge));
        let status = run_status(&repo).unwrap();
        assert_eq!(status.conflicts, 1);
        let parts = prompt_parts(&repo, Some(&status), true);
        assert_eq!(parts[0], ("git-state", "MERGING".to_string()));
        assert!(parts.contains(&("git-conflict", "!1 conflict".to_string())));
        assert!(describe(&dir).unwrap().contains("1 file is in conflict"));
        git(&dir, &["merge", "--abort"]);
        assert_eq!(merged_branches(&repo, "main"), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Writes a program to `path` that leaves `path` with `.ran` added and
    /// then copies its input, and returns its path as a setting's value.
    fn program(path: &Path) -> String {
        use std::os::unix::fs::PermissionsExt;
        let name = path.to_str().unwrap();
        std::fs::write(path, format!("#!/bin/sh\n: >'{name}.ran'\ncat\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        name.to_string()
    }

    /// The programs of `programs` that ran since the last call.
    fn ran(programs: &Path) -> Vec<String> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(programs).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "ran") {
                std::fs::remove_file(&path).unwrap();
                names.push(path.file_stem().unwrap().to_str().unwrap().to_string());
            }
        }
        names.sort();
        names
    }

    /// Signs the commit `name` in `dir`, in form only, and returns the
    /// commit that makes.
    fn signed(dir: &Path, name: &str) -> String {
        let commit = output(dir, &["cat-file", "commit", name]).unwrap();
        let (headers, message) = commit.split_once("\n\n").unwrap();
        let signature = "-----BEGIN PGP SIGNATURE-----\n \n x\n -----END PGP SIGNATURE-----";
        std::fs::write(
            dir.join(".git/signed"),
            format!("{headers}\ngpgsig {signature}\n\n{message}"),
        )
        .unwrap();
        output(dir, &["hash-object", "-t", "commit", "-w", ".git/signed"]).unwrap().trim().into()
    }

    #[test]
    fn hints_run_no_program_that_a_repository_sets_up() {
        let dir = scratch("programs");
        let work = dir.join("work");
        let programs = dir.join("programs");
        std::fs::create_dir(&work).unwrap();
        std::fs::create_dir(&programs).unwrap();
        let sub = work.join("sub");
        std::fs::create_dir(&sub).unwrap();
        for folder in [&sub, &work] {
            git(folder, &["init", "-q", "-b", "main"]);
            for name in ["same", "staged"] {
                std::fs::write(folder.join(name), "one\n").unwrap();
            }
            git(folder, &["add", "."]);
            git(folder, &["commit", "-q", "-m", "First"]);
        }
        std::fs::write(work.join("staged"), "two\n").unwrap();
        git(&work, &["stash", "-q"]);
        let stash = signed(&work, "stash@{0}");
        git(&work, &["stash", "drop", "-q"]);
        git(&work, &["stash", "store", "-m", "Signed", &stash]);
        std::fs::write(work.join("staged"), "two\n").unwrap();
        git(&work, &["add", "staged"]);
        std::fs::write(work.join("new"), "x\n").unwrap();

        let repo = find(&work).unwrap();
        let expected = Status {
            staged: 1,
            untracked: 1,
            files: vec![("staged".into(), "M ".into()), ("new".into(), "??".into())],
            ..Status::default()
        };
        // An answer, and a list of settings, from before the programs.
        let waited = status(&repo, Duration::from_mins(1), &Reaped::default());
        assert_eq!(waited, Some(expected.clone()));

        // Two filters, one with a name that has an `=`, as the one that
        // is used.
        std::fs::write(work.join(".git/info/attributes"), "* filter=a=b.c diff=shown\n").unwrap();
        for key in [
            "core.fsmonitor",
            "filter.a=b.c.clean",
            "filter.other.process",
            "diff.shown.textconv",
            "diff.external",
            "gpg.program",
        ] {
            git(&work, &["config", key, &program(&programs.join(key))]);
        }
        git(&work, &["config", "filter.a=b.c.required", "true"]);
        git(&work, &["config", "log.showSignature", "true"]);
        std::fs::create_dir_all(work.join(".git/hooks")).unwrap();
        let hook = program(&programs.join("post-index-change"));
        std::os::unix::fs::symlink(hook, work.join(".git/hooks/post-index-change")).unwrap();
        std::fs::write(sub.join(".git/info/attributes"), "* filter=inner\n").unwrap();
        let inner = program(&programs.join("filter.inner.clean"));
        git(&sub, &["config", "filter.inner.clean", &inner]);
        // Written again with what it held, so that git has to read it.
        for folder in [&sub, &work] {
            std::fs::remove_file(folder.join("same")).unwrap();
            std::fs::write(folder.join("same"), "one\n").unwrap();
        }

        let waited = status(&repo, Duration::from_mins(1), &Reaped::default());
        assert_eq!(waited, Some(expected.clone()));
        assert_eq!(ran(&programs), [""; 0], "the prompt");
        assert_eq!(run_status(&repo), Some(expected));
        assert_eq!(ran(&programs), [""; 0], "Tab and Alt+E");
        assert!(staged_diff(&repo).unwrap().contains("-one\n+two\n"));
        assert_eq!(ran(&programs), [""; 0], "the commit sheet");
        let stashes = output(&work, &["stash", "list", "--format=%gd %gs"]);
        assert_eq!(stashes.as_deref(), Some("stash@{0} Signed\n"));
        assert_eq!(ran(&programs), [""; 0], "the stashes");
        for (line, says) in [
            ("git clean -f", Some("Deletes 1 file Git does not track, for good: new")),
            ("git restore .", None),
            ("git checkout HEAD -- .", Some("Throws away the changes not committed in staged")),
        ] {
            let words: Vec<String> = line.split(' ').map(String::from).collect();
            let losses = losses(&work, &words);
            assert_eq!(losses.settled.len(), 1, "{line}");
            assert_eq!(losses.says, says.map_or(vec![], |says| vec![says.to_string()]), "{line}");
            assert_eq!(ran(&programs), [""; 0], "{line}");
        }

        // git itself runs them, so they were there to run. Without the
        // filter's other half, `required` would end a diff before that.
        git(&work, &["config", "--unset", "filter.a=b.c.required"]);
        for args in [
            &["status"][..],
            &["diff", "--cached"],
            &["diff", "--cached", "--no-ext-diff"],
            &["--no-pager", "stash", "list"],
        ] {
            // Some fail, as `cat` is no file watcher and checks nothing.
            let _ = git_in(&work, args).status();
        }
        let all = [
            "core.fsmonitor",
            "diff.external",
            "diff.shown.textconv",
            "filter.a=b.c.clean",
            "filter.inner.clean",
            "gpg.program",
            "post-index-change",
        ];
        assert_eq!(ran(&programs), all);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repository whose settings differ with the folder git reads them
    /// from, and that puts its files where git would read others.
    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "a path by way of /proc/self is Linux's")]
    fn settings_are_read_from_where_status_reads_them() {
        let dir = scratch("elsewhere");
        let [work, files, programs] = ["work", "files", "programs"].map(|name| dir.join(name));
        std::fs::create_dir(&files).unwrap();
        std::fs::create_dir(&programs).unwrap();
        git(&dir, &["init", "-q", "-b", "main", "--separate-git-dir=real", "work"]);
        std::fs::write(files.join("f"), "one\n").unwrap();
        git(&files, &["--git-dir=../real", "--work-tree=.", "add", "f"]);
        let clean = program(&programs.join("clean"));
        let more = format!("[filter \"x\"]\n\tclean = {clean}\n");
        std::fs::write(files.join("more"), more).unwrap();
        std::fs::write(dir.join("real/info/attributes"), "* filter=x\n").unwrap();
        // git itself goes by the first `core.worktree` here, as it takes
        // none from a file that another names.
        std::fs::write(dir.join("real/here"), "[core]\n\tworktree = ../work\n").unwrap();
        for (key, value) in [
            ("core.worktree", files.to_str().unwrap()),
            ("include.path", "here"),
            ("include.path", "/proc/self/cwd/more"),
        ] {
            git(&work, &["config", "--add", key, value]);
        }
        std::fs::remove_file(files.join("f")).unwrap();
        std::fs::write(files.join("f"), "one\n").unwrap();

        let repo = find(&work).unwrap();
        assert!(run_status(&repo).is_some());
        assert_eq!(ran(&programs), [""; 0]);
        git(&work, &["status"]);
        assert_eq!(ran(&programs), ["clean"]);

        // `git config` alone would read this file instead.
        let settings = settings_command(&repo);
        assert!(settings.get_envs().any(|set| set == (OsStr::new("GIT_CONFIG"), None)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn some_repositories_have_no_status() {
        let dir = scratch("none");
        git(&dir, &["init", "-q", "-b", "main"]);
        let names = |count: usize| {
            let names = (0..count).map(|n| format!("filter.{n}.clean\0filter.{n}.smudge\0"));
            names.collect::<String>().into_bytes()
        };
        let repo = find(&dir).unwrap();
        assert!(reading(&repo, &names(MOST_FILTERS)).is_some());
        assert!(reading(&repo, &names(MOST_FILTERS + 1)).is_none());
        assert!(reading(&repo, b"filter.clean\0core.bare\nFalse\0").is_some());

        // One with no files, or with them in another folder, unless it is
        // a linked worktree, whose files are its own.
        let linked = Repo { common: dir.clone(), ..repo.clone() };
        for other in [&b"core.bare\0"[..], b"core.bare\ntrue\0", b"core.worktree\n/\0"] {
            assert!(reading(&repo, other).is_none());
            assert!(reading(&linked, other).is_some());
        }
        assert!(reading(&repo, b"core.worktree\n../../\0core.worktree\n..\0").is_some());

        // An empty `.git` in a folder of it is none.
        std::fs::create_dir_all(dir.join("folder/.git")).unwrap();
        assert_eq!(find(&dir.join("folder")), Some(repo.clone()));

        // One whose status was known, and now its settings never end.
        assert!(status(&repo, Duration::from_mins(1), &Reaped::default()).is_some());
        let pipe = dir.join("pipe");
        assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        git(&dir, &["config", "include.path", pipe.to_str().unwrap()]);
        let asked = Instant::now();
        assert_eq!(status(&repo, Duration::ZERO, &Reaped::default()), None);
        assert!(asked.elapsed() >= SETTINGS_WAIT);
        assert!(!has_a_reader(&pipe), "its git is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether something reads `pipe`, or waits to.
    fn has_a_reader(pipe: &Path) -> bool {
        let mut writer = std::fs::OpenOptions::new();
        match writer.write(true).custom_flags(libc::O_NONBLOCK).open(pipe) {
            Ok(_) => true,
            Err(error) if error.raw_os_error() == Some(libc::ENXIO) => false,
            Err(error) => panic!("{}: {error}", pipe.display()),
        }
    }

    /// A repository with a file that git has to read to tell whether it
    /// changed, and a pipe that nobody writes to, which lies in `.git`, as
    /// git counts no file there.
    fn with_a_pipe(name: &str) -> (PathBuf, Repo, PathBuf) {
        let dir = scratch(name);
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("file"), "one\n").unwrap();
        git(&dir, &["add", "file"]);
        git(&dir, &["commit", "-q", "-m", "First"]);
        std::fs::write(dir.join("file"), "two\n").unwrap();
        let pipe = dir.join(".git/pipe");
        assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let repo = find(&dir).unwrap();
        (dir, repo, pipe)
    }

    #[test]
    fn a_setting_that_names_a_pipe_does_not_hold_the_shell() {
        let (dir, repo, pipe) = with_a_pipe("settings-pipe");
        let config = std::fs::read_to_string(dir.join(".git/config")).unwrap();
        assert_eq!(run_status(&repo).map(|status| status.changed), Some(1));
        for (section, key) in
            [("core", "excludesFile"), ("core", "attributesFile"), ("include", "path")]
        {
            let trap = format!("{config}[{section}]\n{key} = {}\n", pipe.display());
            std::fs::write(dir.join(".git/config"), trap).unwrap();

            // The question of Alt+E, which goes on with what it can tell, and
            // that of Tab.
            let asked = Instant::now();
            let told = describe(&dir).unwrap();
            assert_eq!(told, "You are on main.", "{key}");
            assert!(asked.elapsed() >= ANSWER_WAIT, "{key} has git wait");
            let mut shell = crate::shell::Shell::new("test", false);
            shell.set_var("PWD", dir.to_str().unwrap());
            shell.complete_line("git add ", 8);
            assert!(asked.elapsed() < 10 * ANSWER_WAIT, "{key}: {:?}", asked.elapsed());
            assert!(!has_a_reader(&pipe), "{key}: no git is left");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_a_git_that_takes_too_long_started_ends_with_it() {
        let (dir, _, pipe) = with_a_pipe("started");
        let alias = format!("alias.wait=!cat '{}'; :", pipe.display());
        assert_eq!(output(&dir, &["-c", &alias, "wait"]), None);
        // The shell waits for git's own end alone. A reader that is found
        // here is let go by the look itself, so there is one look.
        std::thread::sleep(Duration::from_millis(200));
        assert!(!has_a_reader(&pipe));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_status_behind_the_prompts_ends_with_the_shell() {
        let (dir, repo, pipe) = with_a_pipe("behind");
        git(&dir, &["config", "core.excludesFile", pipe.to_str().unwrap()]);
        assert_eq!(status(&repo, Duration::from_millis(300), &Reaped::default()), None);
        let [group] = behind()[..] else { panic!("it goes on for the next prompt") };
        sys::kill(group, 0).unwrap();
        end_behind();
        assert_eq!(behind(), [0; 0]);
        assert!(!has_a_reader(&pipe));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pipe_in_the_place_of_a_repository_s_file_is_not_read() {
        let (dir, repo, pipe) = with_a_pipe("file-pipe");
        let head_file = dir.join(".git/HEAD");
        std::fs::rename(&pipe, &head_file).unwrap();
        assert_eq!(head(&repo), None);
        std::fs::rename(&head_file, dir.join(".git/commondir")).unwrap();
        std::fs::write(&head_file, "ref: refs/heads/main\n").unwrap();
        assert_eq!(find(&dir), Some(repo));
        std::fs::rename(dir.join(".git/commondir"), &pipe).unwrap();
        let folder = dir.join("folder");
        std::fs::create_dir(&folder).unwrap();
        std::fs::rename(&pipe, folder.join(".git")).unwrap();
        assert_eq!(find(&folder), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_partial_clone_is_read_without_a_fetch() {
        let dir = scratch("partial");
        let (work, programs) = (dir.join("work"), dir.join("programs"));
        std::fs::create_dir(&work).unwrap();
        std::fs::create_dir(&programs).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("old"), "one\ntwo\nthree\n").unwrap();
        git(&work, &["add", "old"]);
        git(&work, &["commit", "-q", "-m", "First"]);
        let blob = output(&work, &["rev-parse", "HEAD:old"]).unwrap();
        let (folder, file) = blob.trim().split_at(2);
        std::fs::remove_file(work.join(".git/objects").join(folder).join(file)).unwrap();
        git(&work, &["rm", "-q", "--cached", "old"]);
        std::fs::write(work.join("old"), "one\ntwo\nfour\n").unwrap();
        std::fs::rename(work.join("old"), work.join("new")).unwrap();
        git(&work, &["add", "new"]);
        let ssh = format!("{} </dev/null", program(&programs.join("ssh")));
        for (key, value) in [
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("remote.origin.promisor", "true"),
            ("remote.origin.url", "ssh://computer/folder"),
            ("core.sshCommand", &ssh),
        ] {
            git(&work, &["config", key, value]);
        }

        let repo = find(&work).unwrap();
        assert_eq!(run_status(&repo).map(|s| s.staged), Some(2));
        assert_eq!(staged_diff(&repo), None);
        assert_eq!(ran(&programs), [""; 0]);
        let _ = git_in(&work, &["status"]).status();
        assert_eq!(ran(&programs), ["ssh"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_branchs_name_is_no_option() {
        let dir = scratch("option");
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "First"]);
        git(&dir, &["branch", "old"]);
        std::fs::create_dir_all(dir.join(".git/refs/remotes/origin")).unwrap();
        std::fs::write(
            dir.join(".git/refs/remotes/origin/HEAD"),
            "ref: refs/remotes/origin/--output=kept\n",
        )
        .unwrap();
        let delete: Vec<String> = ["git", "branch", "-D", "old"].map(String::from).to_vec();
        assert_eq!(losses(&dir, &delete), Losses::default());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_in_head_is_shown_without_control_characters() {
        let dir = scratch("names");
        std::fs::create_dir(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/a\x1b[7mb\n").unwrap();
        let repo = find(&dir).unwrap();
        assert_eq!(head(&repo), Some(Head::Branch("$'a\\E[7mb'".into())));
        let found = parse_status("# branch.upstream origin/a\x1b[7mb\0");
        assert_eq!(found.upstream.as_deref(), Some("$'origin/a\\E[7mb'"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn warnings_carry_the_numbers() {
        let dir = scratch("warn");
        git(&dir, &["init", "-q", "-b", "main"]);
        for n in 1..=3 {
            std::fs::write(dir.join("f"), format!("{n}\n")).unwrap();
            git(&dir, &["add", "f"]);
            git(&dir, &["commit", "-q", "-m", &format!("C{n}")]);
        }
        std::fs::write(dir.join("f"), "changed\n").unwrap();
        std::fs::write(dir.join("junk"), "x\n").unwrap();
        let words = |line: &str| line.split(' ').map(str::to_string).collect::<Vec<_>>();
        let says = |line: &str| losses(&dir, &words(line)).says;
        assert_eq!(
            says("git reset --hard HEAD~2"),
            [
                "Throws away the changes in 1 file for good: f",
                "Moves main back 2 commits; they stay findable for 90 days with git reflog"
            ]
        );
        assert_eq!(says("git clean -fd"), ["Deletes 1 file Git does not track, for good: junk"]);
        // What follows `--` is a path, whatever it looks like.
        std::fs::write(dir.join("-x"), "").unwrap();
        std::fs::write(dir.join("süß"), "").unwrap();
        assert_eq!(
            says("git clean -f -- -x süß"),
            ["Deletes 2 files Git does not track, for good: -x, süß"]
        );
        for name in ["-x", "süß"] {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        assert!(undo(&dir, &words("git commit -m x")).unwrap().contains("reset --soft HEAD~1"));
        assert_eq!(guardrail(&dir, "git commit -m x"), None);
        git(&dir, &["checkout", "-q", "--detach"]);
        assert!(guardrail(&dir, "git commit -m x").unwrap().contains("detached"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn losses_are_those_of_what_the_command_names() {
        let dir = scratch("losses");
        git(&dir, &["init", "-q", "-b", "main"]);
        for name in ["a", "b"] {
            std::fs::write(dir.join(name), "one\n").unwrap();
        }
        git(&dir, &["add", "a", "b"]);
        git(&dir, &["commit", "-q", "-m", "One"]);
        git(&dir, &["branch", "side"]);
        // What was last fetched: the remote's main is a commit ahead.
        std::fs::write(dir.join("a"), "theirs\n").unwrap();
        git(&dir, &["commit", "-q", "-am", "Theirs"]);
        git(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
        let of =
            |line: &str| losses(&dir, &line.split(' ').map(str::to_string).collect::<Vec<_>>());

        let clean = of("git reset --hard");
        assert_eq!((clean.settled, clean.says), (vec![Stake::Uncommitted], vec![]));
        for name in ["a", "b"] {
            std::fs::write(dir.join(name), "two\n").unwrap();
        }
        assert_eq!(of("git checkout -- a").says, ["Throws away the changes not committed in a"]);
        assert_eq!(of("git restore b").says, ["Throws away the changes not committed in b"]);
        assert_eq!(of("git restore .").says, ["Throws away the changes not committed in a, b"]);
        // Nothing is looked at that the words do not tell for sure.
        for line in ["git restore 'a", "git checkout main", "git restore --staged a"] {
            assert_eq!(of(line), Losses::default(), "{line}");
        }

        let push = of("git push -f origin main");
        assert_eq!(push.settled, [Stake::RemoteHistory]);
        assert_eq!(
            push.says[0],
            "Replaces origin/main with your main: 1 commit there that you don't have will be lost"
        );
        assert_eq!(of("git push -f").says, push.says);
        assert_eq!(
            of("git push -f origin +side:main").says[0].split(':').next().unwrap(),
            "Replaces origin/main with your side"
        );
        // A branch that is deleted is written over by nothing, and one never
        // fetched is not known.
        for line in ["git push -f origin :main", "git push origin main", "git push -f origin side"]
        {
            assert_eq!(of(line), Losses::default(), "{line}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
