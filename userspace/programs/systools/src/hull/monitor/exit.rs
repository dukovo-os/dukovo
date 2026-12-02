// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a container ends, as conmon records it: the exit status, the files
//! that say so, the exit command, and what `--timeout` and `--exit-delay`
//! do.
//!
//! Podman waits for the files, not for the monitor's process
//! (`libpod/oci_conmon_common.go`: `ExitFilePath`, `OOMKilled`,
//! `PersistDirectoryPath`):
//!
//! - `PERSIST-DIR/exit` and `EXIT-DIR/CID` hold the status as decimal text
//!   with no newline, the first written before the second, both made as
//!   `g_file_set_contents` makes a file: whole, by a rename.
//! - `PERSIST-DIR/oom` and `BUNDLE/oom` are empty files, made when the
//!   cgroup's `memory.events` counts a new `oom` or `oom_kill`
//!   ([`OomWatch`]).
//! - The exit command runs once the files are written, after the exit
//!   delay, with no arguments but its own ([`exit_command`]).
//!
//! A status is the exit code, or 128 and the signal's number for a process
//! a signal ended. A container killed for `--timeout` is status -1 and the
//! message [`TIMED_OUT_MESSAGE`], which an exec session's sync line carries.

use super::args::Options;

/// What an exec session's sync line says when `--timeout` killed it.
pub const TIMED_OUT_MESSAGE: &str = "command timed out";

/// A file the monitor writes whole, by writing a temporary file in the same
/// folder and renaming it over the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitFile {
    /// Where the file goes.
    pub path: String,
    /// What it holds.
    pub contents: String,
}

fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

/// The exit status `wait_status`, as `waitpid` gave it, means: the exit
/// code, 128 plus the signal for a process a signal ended, and -1 for
/// anything else.
pub fn exit_status(wait_status: i32) -> i32 {
    if libc::WIFEXITED(wait_status) {
        libc::WEXITSTATUS(wait_status)
    } else if libc::WIFSIGNALED(wait_status) {
        128 + libc::WTERMSIG(wait_status)
    } else {
        -1
    }
}

/// The exit files of a container whose status is `status`, in the order
/// they are written: the persist folder's, then the exit folder's.
pub fn exit_files(options: &Options, status: i32) -> Vec<ExitFile> {
    let contents = status.to_string();
    let persist = options.persist_dir.as_deref().filter(|folder| !folder.is_empty());
    let exit_dir = options.exit_dir.as_deref().filter(|folder| !folder.is_empty());
    let mut files = Vec::new();
    if let Some(folder) = persist {
        files.push(ExitFile { path: join(folder, "exit"), contents: contents.clone() });
    }
    if let Some(folder) = exit_dir {
        files.push(ExitFile { path: join(folder, &options.cid), contents });
    }
    files
}

/// The mode of the exit and oom files before the umask, which is 022.
pub const FILE_MODE: u32 = 0o666;

/// The empty files that say the container ran out of memory: in the
/// persist folder, and in the bundle.
pub fn oom_files(options: &Options) -> Vec<String> {
    [options.persist_dir.as_deref(), Some(options.bundle.as_str())]
        .into_iter()
        .flatten()
        .filter(|folder| !folder.is_empty())
        .map(|folder| join(folder, "oom"))
        .collect()
}

/// What the cgroup's `memory.events` has said so far, to tell a new out-of-
/// memory event from one already reported. Both counters start at 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OomWatch {
    last_oom: i64,
    last_oom_kill: i64,
}

impl OomWatch {
    /// Reads the text of `memory.events`. For each counter that is above 0
    /// and has changed since the last look, `create` is called to make the
    /// oom files; the counter is remembered only when it gave `true`. The
    /// result is whether any counter was taken in, and when it is `false`
    /// conmon stops watching.
    ///
    /// A line is `oom_kill N` or `oom N`, and is skipped if it is too short
    /// to hold a number, a newline counted, or has no number.
    pub fn observe(&mut self, memory_events: &str, mut create: impl FnMut() -> bool) -> bool {
        let mut taken = false;
        for line in memory_events.split_inclusive('\n') {
            let (rest, counter) =
                if line.len() >= "oom_kill N\n".len() && line.starts_with("oom_kill ") {
                    (&line["oom_kill ".len()..], &mut self.last_oom_kill)
                } else if line.len() >= "oom N\n".len() && line.starts_with("oom ") {
                    (&line["oom ".len()..], &mut self.last_oom)
                } else {
                    continue;
                };
            let Some(value) = leading_number(rest) else { continue };
            if value != 0 && value != *counter && create() {
                *counter = value;
                taken = true;
            }
        }
        taken
    }
}

/// `strtol` in base 10: white space, a sign, digits, and anything after.
fn leading_number(text: &str) -> Option<i64> {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
    let unsigned = trimmed.strip_prefix(['-', '+']).unwrap_or(trimmed);
    let length = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    if length == 0 {
        return None;
    }
    let digits = &unsigned[..length];
    let value = digits.parse::<i64>().unwrap_or(i64::MAX);
    Some(if trimmed.starts_with('-') { -value } else { value })
}

/// The program the monitor runs after the container's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitCommand {
    /// The program's path and its arguments, the path first; it is run by
    /// path, with no search of the environment's `PATH`.
    pub argv: Vec<String>,
    /// Seconds to wait before running it, 0 for none.
    pub delay_seconds: u32,
}

/// The exit command, if `--exit-command` was given.
pub fn exit_command(options: &Options) -> Option<ExitCommand> {
    let program = options.exit_command.as_ref()?;
    let mut argv = vec![program.clone()];
    argv.extend(options.exit_command_args.iter().cloned());
    Some(ExitCommand { argv, delay_seconds: u32::try_from(options.exit_delay).unwrap_or(0) })
}

/// Seconds after which the container is killed, if `--timeout` asks for it:
/// a value of 0 or less asks for nothing.
pub fn timeout_seconds(options: &Options) -> Option<u32> {
    u32::try_from(options.timeout).ok().filter(|&seconds| seconds > 0)
}

/// What the monitor does when the main loop has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    /// Kill the container's process group, [`kill_target`]. Only a timeout
    /// does, and only if the container's process is still known.
    pub kill: bool,
    /// Read what is left in the container's output pipes. A timeout does not:
    /// a process that holds the pipes open would hold the monitor too.
    pub drain_output: bool,
    /// What the exit files and an exec session's sync line carry.
    pub status: i32,
    /// The sync line's message.
    pub message: Option<&'static str>,
}

/// What follows from the loop's end. `timed_out` is whether the timer
/// fired, `container_pid` the container's process while it is alive, or 0
/// or less once it has gone, and `wait_status` the status its end gave.
///
/// A timer that fired after the process went does nothing: the status is
/// the process's own.
pub fn ending(timed_out: bool, container_pid: i32, wait_status: i32) -> Ending {
    if timed_out && container_pid > 0 {
        return Ending {
            kill: true,
            drain_output: false,
            status: -1,
            message: Some(TIMED_OUT_MESSAGE),
        };
    }
    Ending {
        kill: false,
        drain_output: !timed_out,
        status: exit_status(wait_status),
        message: None,
    }
}

/// Whom to kill for a timeout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KillTarget {
    /// Every process of the group, by `kill(-group)`.
    Group(i32),
    /// The container's process alone.
    Process(i32),
}

/// The target of the kill. A group of 1 or less is no group to signal: -1
/// would be every process the monitor may signal.
pub fn kill_target(container_pid: i32, process_group: i32) -> KillTarget {
    if process_group > 1 {
        KillTarget::Group(process_group)
    } else {
        KillTarget::Process(container_pid)
    }
}

#[cfg(test)]
mod tests {
    use super::super::args::{Invocation, parse};
    use super::*;

    fn options(extra: &[&str]) -> Options {
        let mut args = vec!["-c", "ctr1", "-u", "u", "-r", "/r", "-l", "none", "-b", "/run/ctr1"];
        args.extend(extra);
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, "/w") {
            Ok(Invocation::Run(options)) => *options,
            other => panic!("{other:?}"),
        }
    }

    fn file(path: &str, contents: &str) -> ExitFile {
        ExitFile { path: path.to_owned(), contents: contents.to_owned() }
    }

    #[test]
    fn the_status_is_the_exit_code_or_128_and_the_signal() {
        assert_eq!(exit_status(0), 0);
        assert_eq!(exit_status(3 << 8), 3);
        assert_eq!(exit_status(255 << 8), 255);
        assert_eq!(exit_status(9), 137);
        assert_eq!(exit_status(15 | 0x80), 143);
        // A process that only stopped has not ended.
        assert_eq!(exit_status(0x137f), -1);
    }

    #[test]
    fn the_exit_files_hold_the_status_with_no_newline_persist_dir_first() {
        let opts = options(&["--persist-dir", "/run/persist/ctr1", "--exit-dir", "/run/exits"]);
        assert_eq!(
            exit_files(&opts, 137),
            vec![file("/run/persist/ctr1/exit", "137"), file("/run/exits/ctr1", "137")]
        );
        assert_eq!(exit_files(&opts, -1)[0].contents, "-1");
    }

    #[test]
    fn a_folder_that_is_not_given_gets_no_file() {
        assert_eq!(exit_files(&options(&[]), 0), vec![]);
        assert_eq!(
            exit_files(&options(&["--exit-dir", "/exits/"]), 0),
            vec![file("/exits/ctr1", "0")]
        );
        assert_eq!(exit_files(&options(&["--persist-dir", "/"]), 0), vec![file("/exit", "0")]);
    }

    #[test]
    fn the_oom_file_is_made_in_the_persist_folder_and_in_the_bundle() {
        assert_eq!(
            oom_files(&options(&["--persist-dir", "/run/persist/ctr1"])),
            vec![String::from("/run/persist/ctr1/oom"), String::from("/run/ctr1/oom")]
        );
        assert_eq!(oom_files(&options(&[])), vec![String::from("/run/ctr1/oom")]);
    }

    fn watch(text: &str, watch: &mut OomWatch) -> (bool, u32) {
        let mut made = 0;
        let taken = watch.observe(text, || {
            made += 1;
            true
        });
        (taken, made)
    }

    #[test]
    fn a_counter_that_rises_makes_the_oom_files_once() {
        let mut oom = OomWatch::default();
        let events = "low 0\nhigh 0\nmax 0\noom 0\noom_kill 0\n";
        assert_eq!(watch(events, &mut oom), (false, 0));
        let killed = "low 0\nhigh 0\nmax 1\noom 1\noom_kill 1\n";
        assert_eq!(watch(killed, &mut oom), (true, 2));
        assert_eq!(watch(killed, &mut oom), (false, 0));
        let again = "oom 1\noom_kill 2\n";
        assert_eq!(watch(again, &mut oom), (true, 1));
    }

    #[test]
    fn the_counters_are_remembered_only_when_the_files_were_made() {
        let mut oom = OomWatch::default();
        assert!(!oom.observe("oom_kill 1\n", || false));
        assert!(oom.observe("oom_kill 1\n", || true));
        assert!(!oom.observe("oom_kill 1\n", || panic!("already reported")));
    }

    #[test]
    fn lines_that_are_too_short_or_not_numbers_are_skipped() {
        let mut oom = OomWatch::default();
        // The last line lacks its newline, which conmon counts in the length.
        assert_eq!(watch("oom_kill x\noom_kill\noom_kill \noom_kill 1", &mut oom), (false, 0));
        assert_eq!(watch("oomkill 1\nmax 1\n", &mut oom), (false, 0));
        assert_eq!(watch("oom 7 trailing\n", &mut oom), (true, 1));
    }

    #[test]
    fn the_exit_command_is_the_program_and_its_arguments_in_order() {
        let opts = options(&[
            "--exit-command",
            "/usr/bin/podman",
            "--exit-command-arg",
            "--root",
            "--exit-command-arg",
            "/var/lib/c",
            "--exit-command-arg",
            "container",
            "--exit-command-arg",
            "cleanup",
            "--exit-command-arg",
            "ctr1",
        ]);
        let command = exit_command(&opts).unwrap();
        assert_eq!(
            command.argv,
            ["/usr/bin/podman", "--root", "/var/lib/c", "container", "cleanup", "ctr1"]
        );
        assert_eq!(command.delay_seconds, 0);
    }

    #[test]
    fn the_exit_delay_waits_before_the_exit_command_and_without_one_does_nothing() {
        let with = options(&["--exit-command", "/p", "--exit-delay", "5"]);
        assert_eq!(exit_command(&with).unwrap().delay_seconds, 5);
        assert_eq!(exit_command(&options(&["--exit-delay", "5"])), None);
    }

    #[test]
    fn a_negative_exit_delay_never_reaches_the_command() {
        let args: Vec<String> =
            ["-c", "c", "-u", "u", "-r", "/r", "-l", "none", "--exit-delay", "-1"]
                .map(String::from)
                .to_vec();
        assert_eq!(
            parse(&args, "/w").unwrap_err().to_string(),
            "[conmon:e]: Delay before invoking exit command must be greater than or equal to 0"
        );
    }

    #[test]
    fn a_timeout_of_zero_or_less_sets_no_timer() {
        assert_eq!(timeout_seconds(&options(&[])), None);
        assert_eq!(timeout_seconds(&options(&["--timeout", "0"])), None);
        assert_eq!(timeout_seconds(&options(&["-T", "-3"])), None);
        assert_eq!(timeout_seconds(&options(&["--timeout=30"])), Some(30));
    }

    #[test]
    fn a_container_still_running_at_its_timeout_is_killed_and_ends_as_minus_one() {
        let ending = ending(true, 4242, 0);
        assert_eq!(
            ending,
            Ending {
                kill: true,
                drain_output: false,
                status: -1,
                message: Some("command timed out")
            }
        );
    }

    #[test]
    fn a_timer_that_fires_after_the_process_has_gone_changes_nothing() {
        let late = ending(true, -1, 3 << 8);
        assert_eq!(late.status, 3);
        assert!(!late.kill);
        assert_eq!(late.message, None);
        assert!(!late.drain_output, "the output is still not read after a timeout");
    }

    #[test]
    fn a_container_that_ends_by_itself_is_read_to_the_end() {
        let normal = ending(false, -1, 9);
        assert_eq!(normal, Ending { kill: false, drain_output: true, status: 137, message: None });
    }

    #[test]
    fn the_whole_group_is_killed_unless_it_is_init_or_unknown() {
        assert_eq!(kill_target(4242, 4242), KillTarget::Group(4242));
        assert_eq!(kill_target(4242, 1), KillTarget::Process(4242));
        assert_eq!(kill_target(4242, 0), KillTarget::Process(4242));
        assert_eq!(kill_target(4242, -1), KillTarget::Process(4242));
    }
}
