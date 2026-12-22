// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The worker's `run`: an action's command, run as the person (ADR 0515).
//!
//! The command is a list of words that admind's action made, never text
//! for a shell. Its program is found only in `/system/commands` and
//! `/applications/commands`, as authd finds an elevated one, so a word
//! that names a path, or a program of the person's own, is refused. It
//! runs with the worker's own environment, no terminal, and input that
//! holds the secrets and the documents the action takes, if any, and then
//! ends (ADR 0561, 0567); its output and its error output are kept as
//! admind's elevated ones are.
//! At most 8 run at once for a worker; another waits up to 5 seconds for
//! one of them to end before it is refused (ADM-105), since a page's reads
//! come together and those of the page before may still run. A program
//! that is in neither folder is ADM-129, said as authd says it of an
//! elevated one.
//!
//! Each command leads a process group of its own, and has 30 seconds, after
//! which its group is sent SIGTERM and then killed: a command that others do
//! the work of, as `containers` has hull do it, leaves none of them behind.
//! What ends the worker does not reach those groups, so the worker hangs
//! them up as it ends ([`Running::hang_up`]).

use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::unix::pipe::Receiver;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::admind::actions::Secret;
use crate::admind::actions::secret::INPUT_LIMIT;
use crate::admind::errors::{Kind, NOT_FOUND};
use crate::admind::link::Fault;
use crate::admind::run::{RUN_TIME, exit_code, read_both, typed_and_ended};

/// Where a command's program may be, in the order they are looked in.
const PROGRAM_FOLDERS: [&str; 2] = ["/system/commands", "/applications/commands"];

/// The most commands a worker runs at once.
const RUNNING_MAX: usize = 8;

/// How long a command waits for a place among those before it is refused.
const PLACE_WAIT: Duration = Duration::from_secs(5);

/// How long a command whose time is up has after SIGTERM, before what is
/// left of its group is killed.
const TERM_GRACE: Duration = Duration::from_secs(1);

/// The most words of a command, and bytes of them, as authd allows an
/// elevated one.
const WORDS_MAX: usize = 64;
const BYTES_MAX: usize = 32 * 1024;

thread_local! {
    /// The places among the commands this worker runs at once, given in
    /// the order they were asked for. The worker is one thread.
    static PLACES: Arc<Semaphore> = Arc::new(Semaphore::new(RUNNING_MAX));
}

/// The commands this worker runs.
pub(super) static RUNNING: Running = Running::new();

/// Commands that run, each by the number of the process group it leads.
pub(super) struct Running(Mutex<BTreeSet<i32>>);

impl Running {
    /// No command.
    const fn new() -> Running {
        Running(Mutex::new(BTreeSet::new()))
    }

    fn groups(&self) -> MutexGuard<'_, BTreeSet<i32>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts `command` as the leader of a group of its own.
    fn start(&self, command: &mut Command) -> io::Result<Child> {
        // Held while it starts, so that a hang-up misses none.
        let mut groups = self.groups();
        let child = command.process_group(0).spawn()?;
        groups.insert(group_of(&child));
        Ok(child)
    }

    /// Notes that the command of `group` has ended.
    fn ended(&self, group: i32) {
        self.groups().remove(&group);
    }

    /// Hangs up every command that runs, and those it started. None starts
    /// while what this gives is held: a worker that ends holds it to its end.
    pub(super) fn hang_up(&self) -> MutexGuard<'_, BTreeSet<i32>> {
        let groups = self.groups();
        for &group in &*groups {
            signal_group(group, libc::SIGHUP);
        }
        groups
    }
}

/// The group that `child`, which [`Running::start`] started, leads.
fn group_of(child: &Child) -> i32 {
    i32::try_from(child.id()).expect("a process's number is an i32")
}

/// Sends `signal` to each process of `group`. One with none left is gone,
/// as the signal was to make it.
fn signal_group(group: i32, signal: libc::c_int) {
    let _ = sysapi::process::kill(-group, signal);
}

/// A place among the commands that run at once, waited for at most
/// `wait`, and given back when it goes; ADM-105 when none came.
async fn place(wait: Duration) -> Result<OwnedSemaphorePermit, Fault> {
    let places = PLACES.with(Arc::clone);
    match tokio::time::timeout(wait, places.acquire_owned()).await {
        Ok(Ok(place)) => Ok(place),
        Ok(Err(_)) | Err(_) => {
            Err(Fault::new(Kind::Wait, "too many commands at once for this session"))
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    argv: Vec<String>,
    /// What the command reads on its input: the secrets of the action.
    #[serde(default)]
    input: Option<Secret>,
}

/// `run {argv, input?}` -> `{status, output, errors}`.
pub async fn run(params: Value) -> Result<Value, Fault> {
    // serde's words are not given: they could quote the input.
    let Params { argv, input } = serde_json::from_value(params).map_err(|_| {
        Fault::new(Kind::BadRequest, "run takes argv, a list of words, and input, text")
    })?;
    run_in(&argv, input.as_ref(), &PROGRAM_FOLDERS, RUN_TIME).await
}

/// Runs `argv`, its program found in `folders`, with `input` on its
/// standard input, for at most `limit`.
async fn run_in(
    argv: &[String],
    input: Option<&Secret>,
    folders: &[&str],
    limit: Duration,
) -> Result<Value, Fault> {
    check(argv)?;
    if input.is_some_and(|input| input.bytes().len() > INPUT_LIMIT) {
        return Err(Fault::new(
            Kind::BadRequest,
            format!("a command's input is at most {INPUT_LIMIT} bytes"),
        ));
    }
    let program = find(&argv[0], folders)
        .ok_or_else(|| Fault::new(Kind::NoProgram, format!("{}{NOT_FOUND}", argv[0])))?;
    let _place = place(PLACE_WAIT).await?;
    let internal = |err: std::io::Error| Fault::new(Kind::Internal, format!("{}: {err}", argv[0]));
    // The input is written to a pipe of its own, and the pipe is closed:
    // before the command starts when the pipe holds it all, and as it runs
    // when it does not (ADR 0567), by a writer that ends with it.
    let (stdin, typing) = match input {
        Some(input) => {
            let (reading, typed) = std::io::pipe().map_err(internal)?;
            let typing = typed_and_ended(typed, Some(input)).map_err(internal)?;
            (Stdio::from(reading), Some(typing))
        }
        None => (Stdio::null(), None),
    };
    let mut command = Command::new(&program);
    command.args(&argv[1..]).stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = RUNNING.start(&mut command).map_err(internal)?;
    let group = group_of(&child);
    let output = child.stdout.take().map(OwnedFd::from).expect("piped");
    let errors = child.stderr.take().map(OwnedFd::from).expect("piped");
    let output = Receiver::from_file(File::from(output)).map_err(internal)?;
    let errors = Receiver::from_file(File::from(errors)).map_err(internal)?;
    let (output, errors) = match tokio::time::timeout(limit, read_both(output, errors)).await {
        Ok(read) => read.map_err(internal)?,
        Err(_) => {
            // The group's number stays its own until the command is waited
            // for, so both signals come before that.
            signal_group(group, libc::SIGTERM);
            tokio::time::sleep(TERM_GRACE).await;
            signal_group(group, libc::SIGKILL);
            let _ = tokio::task::spawn_blocking(move || child.wait()).await;
            RUNNING.ended(group);
            if let Some(typing) = typing {
                typing.ended().await;
            }
            let why = format!("{} did not end in {} seconds", argv[0], limit.as_secs());
            return Err(Fault::new(Kind::Internal, why));
        }
    };
    // Its output has closed, so it has ended or is ending: the wait is
    // short, and off the thread that answers the link.
    let status = tokio::task::spawn_blocking(move || child.wait()).await;
    RUNNING.ended(group);
    // It has ended: so does the writer of its input, before the answer.
    if let Some(typing) = typing {
        typing.ended().await;
    }
    let status = status
        .map_err(|err| Fault::new(Kind::Internal, format!("waiting for {}: {err}", argv[0])))?
        .map_err(internal)?;
    let status = std::os::unix::process::ExitStatusExt::into_raw(status);
    Ok(json!({
        "status": exit_code(status),
        "output": String::from_utf8_lossy(&output),
        "errors": String::from_utf8_lossy(&errors),
    }))
}

/// Whether `argv` can be a command: a program's name and at most 63
/// arguments, 32 KiB in all, none holding a NUL.
fn check(argv: &[String]) -> Result<(), Fault> {
    let bad = |why: &str| Err(Fault::new(Kind::BadRequest, why.to_string()));
    if argv.is_empty() || argv.len() > WORDS_MAX {
        return bad("a command is a program and at most 63 arguments");
    }
    if argv.iter().map(String::len).sum::<usize>() > BYTES_MAX {
        return bad("a command is at most 32 KiB");
    }
    if argv.iter().any(|word| word.contains('\0')) {
        return bad("a command's words hold no NUL");
    }
    Ok(())
}

/// The program `name` names in `folders`: a bare name, found as a file in
/// the first folder that has it. A name with a `/`, `.` or `..` is no
/// program's.
fn find(name: &str, folders: &[&str]) -> Option<PathBuf> {
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return None;
    }
    folders.iter().map(|folder| Path::new(folder).join(name)).find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_a_bare_name_in_the_folders_only() {
        let dir = std::env::temp_dir().join(format!("admind-run-{}", std::process::id()));
        let (first, second) = (dir.join("first"), dir.join("second"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("tool"), b"").unwrap();
        std::fs::write(first.join("both"), b"").unwrap();
        std::fs::write(second.join("both"), b"").unwrap();
        std::fs::create_dir_all(first.join("folder")).unwrap();
        let folders = [first.to_str().unwrap(), second.to_str().unwrap()];
        assert_eq!(find("tool", &folders), Some(second.join("tool")));
        assert_eq!(find("both", &folders), Some(first.join("both")));
        for name in ["", ".", "..", "missing", "folder", "../second/tool", "/bin/sh", "first/both"]
        {
            assert_eq!(find(name, &folders), None, "{name:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_command_waits_for_a_place_while_eight_run_and_is_refused_after_the_wait() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let wait = Duration::from_secs(5);
            let mut held = Vec::new();
            for _ in 0..RUNNING_MAX {
                held.push(place(wait).await.unwrap());
            }
            // A ninth waits, and has the place the first gives back.
            let ninth = tokio::spawn(place(wait));
            tokio::task::yield_now().await;
            assert!(!ninth.is_finished());
            drop(held.remove(0));
            held.push(ninth.await.unwrap().unwrap());
            // With eight held, another is refused when its wait is over.
            let fault = place(Duration::from_millis(50)).await.unwrap_err();
            assert_eq!(fault.id, Kind::Wait.id());
            assert_eq!(fault.detail, "too many commands at once for this session");
            drop(held);
            assert!(place(Duration::ZERO).await.is_ok());
        });
    }

    #[test]
    fn the_lab_s_missing_command_is_in_neither_folder_of_commands() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let program = crate::admind::actions::lab::MISSING_PROGRAM;
        let fault = runtime.block_on(run(json!({ "argv": [program, "--json"] }))).unwrap_err();
        assert_eq!(fault.id, Kind::NoProgram.id());
        assert_eq!(fault.detail, format!("{program}: command not found"));
    }

    #[test]
    fn the_checks_command_is_in_neither_folder_of_commands_yet() {
        // checks.last runs it. This test is the one to change, with the
        // route's in routes/tests/act.rs, when the command is installed.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let program = crate::admind::actions::checks::PROGRAM;
        let fault =
            runtime.block_on(run(json!({ "argv": [program, "--last", "--json"] }))).unwrap_err();
        assert_eq!(fault.id, Kind::NoProgram.id());
        assert_eq!(fault.detail, "dukovo-check: command not found");
    }

    #[test]
    fn a_command_reads_its_input_and_then_its_end_and_without_one_reads_its_end_at_once() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("admind-input-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("lines");
        // Each line read, and how the input ended: `cat` waits for its end.
        std::fs::write(
            &tool,
            "#!/bin/sh\nwhile read -r line; do echo \"[$line]\"; done\ncat\necho end\n",
        )
        .unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let folders = [dir.to_str().unwrap()];
        let argv = vec!["lines".to_string()];
        let (current, new) =
            (Secret::from("old one".to_string()), Secret::from("n\u{e9}w".to_string()));
        let input = Secret::lines(&[&current, &new]);
        let ran = runtime.block_on(run_in(&argv, Some(&input), &folders, RUN_TIME)).unwrap();
        assert_eq!(ran["output"], "[old one]\n[n\u{e9}w]\nend\n");
        let ran = runtime.block_on(run_in(&argv, None, &folders, RUN_TIME)).unwrap();
        assert_eq!(ran["output"], "end\n");
        // The call admind makes: its input is text in the JSON.
        let call = json!({ "argv": ["lines"], "input": "one\n" });
        let params: Params = serde_json::from_value(call).unwrap();
        assert_eq!(params.input.unwrap().bytes(), b"one\n");
        // One that is more than any action takes is refused before anything
        // runs.
        let long = Secret::from("x".repeat(INPUT_LIMIT + 1));
        let refused = runtime.block_on(run_in(&argv, Some(&long), &folders, RUN_TIME)).unwrap_err();
        assert_eq!(refused.id, Kind::BadRequest.id());
        // What run does not take is refused without quoting it.
        let wrong = runtime.block_on(run(json!({ "argv": ["lines"], "input": 5 }))).unwrap_err();
        assert!(!wrong.detail.contains('5'), "{}", wrong.detail);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_command_that_writes_before_it_reads_a_large_input_never_stalls() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("admind-large-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 1 MiB of output before it reads any input, and then the count of
        // what it read; and one that reads none of it.
        let tool = dir.join("large");
        std::fs::write(
            &tool,
            "#!/bin/sh
head -c 1048576 /dev/zero
wc -c >&2
",
        )
        .unwrap();
        let deaf = dir.join("deaf");
        std::fs::write(
            &deaf,
            "#!/bin/sh
echo done
",
        )
        .unwrap();
        for program in [&tool, &deaf] {
            std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let folders = [dir.to_str().unwrap()];
        let input = Secret::from("k".repeat(INPUT_LIMIT));
        let ran =
            runtime.block_on(run_in(&["large".into()], Some(&input), &folders, RUN_TIME)).unwrap();
        assert_eq!(ran["status"], 0);
        assert_eq!(ran["output"].as_str().unwrap().len(), 1 << 20);
        assert_eq!(ran["errors"].as_str().unwrap().trim(), INPUT_LIMIT.to_string());
        // A command that ends before reading it is no fault: its status says.
        let ran =
            runtime.block_on(run_in(&["deaf".into()], Some(&input), &folders, RUN_TIME)).unwrap();
        assert_eq!((ran["status"].as_i64(), ran["output"].as_str()), (Some(0), Some("done\n")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_command_has_a_program_and_limits() {
        let words = |n: usize| vec!["w".to_string(); n];
        assert!(check(&words(1)).is_ok());
        assert!(check(&words(64)).is_ok());
        assert!(check(&[]).is_err());
        assert!(check(&words(65)).is_err());
        assert!(check(&["a".repeat(BYTES_MAX + 1)]).is_err());
        assert!(check(&["a\0b".to_string()]).is_err());
    }

    #[test]
    fn a_command_s_status_output_and_errors_come_back() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("admind-ran-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("tool");
        std::fs::write(&tool, "#!/bin/sh\necho out \"$1\"\necho err >&2\nexit 3\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let folders = [dir.to_str().unwrap()];
        let argv = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
        let ran =
            runtime.block_on(run_in(&argv(&["tool", "a b"]), None, &folders, RUN_TIME)).unwrap();
        assert_eq!(ran, json!({ "status": 3, "output": "out a b\n", "errors": "err\n" }));
        let missing =
            runtime.block_on(run_in(&argv(&["nothing"]), None, &folders, RUN_TIME)).unwrap_err();
        assert_eq!(missing.id, Kind::NoProgram.id());
        assert_eq!(missing.detail, "nothing: command not found");
        // A path is no program's name, and is said the same.
        let path =
            runtime.block_on(run_in(&argv(&["/bin/sh"]), None, &folders, RUN_TIME)).unwrap_err();
        assert_eq!(path.id, Kind::NoProgram.id());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Whether the process whose number is in the file at `path` runs still.
    fn runs(path: &Path) -> bool {
        let number: i32 = std::fs::read_to_string(path).unwrap().trim().parse().unwrap();
        // One that has ended and that no one has waited for yet has no
        // command line.
        std::fs::read(format!("/proc/{number}/cmdline")).is_ok_and(|line| !line.is_empty())
    }

    #[test]
    fn a_command_whose_time_is_up_ends_with_all_it_started_even_what_ignores_sigterm() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("admind-late-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("late");
        // It has two others work for it, one of which SIGTERM does not end,
        // and waits.
        let script = "#!/bin/sh\ncd \"$1\" || exit 1\nsleep 60 & echo $! >one\n\
                      (trap '' TERM; exec sleep 60) & echo $! >two\n\
                      trap 'echo ended >ended; exit' TERM\n\
                      echo ready >ready\nwait\n";
        std::fs::write(&tool, script).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let place = dir.to_str().unwrap();
        let argv = ["late".to_string(), place.to_string()];
        let fault =
            runtime.block_on(run_in(&argv, None, &[place], Duration::from_secs(1))).unwrap_err();
        assert_eq!(fault.detail, "late did not end in 1 seconds");
        assert!(dir.join("ready").exists());
        // SIGTERM came first, and SIGKILL ended what it did not.
        assert!(dir.join("ended").exists());
        for other in ["one", "two"] {
            for _ in 0..100 {
                if !runs(&dir.join(other)) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(!runs(&dir.join(other)), "{other}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_worker_that_ends_hangs_up_the_commands_that_run_and_no_other() {
        use std::os::unix::process::ExitStatusExt as _;
        let running = Running::new();
        let sleep = || {
            let mut command = Command::new("sleep");
            command.arg("60");
            command
        };
        let (mut one, mut other) =
            (running.start(&mut sleep()).unwrap(), running.start(&mut sleep()).unwrap());
        running.ended(group_of(&other));
        drop(running.hang_up());
        assert_eq!(one.wait().unwrap().signal(), Some(libc::SIGHUP));
        assert!(other.try_wait().unwrap().is_none());
        other.kill().unwrap();
        other.wait().unwrap();
    }
}
