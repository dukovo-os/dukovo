// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The hooks of `config.json`, run as runc runs them (runtime-spec's
//! `config.md`, "POSIX-platform Hooks"): each a program by its path, with
//! its `args` (the first is its name) and its `env`, or Hull's own
//! environment when it has none, the container's state on its standard
//! input, and killed when its `timeout` passes.
//!
//! `prestart`, `createRuntime` and `createContainer` run in `create`,
//! with the state `created`, as runtime-spec's lifecycle has it once the
//! container is made (runc gives them `creating`), `startContainer` in
//! `start` before the program, `poststart` after it and `poststop` in
//! `delete`. A failed hook of the first four fails its
//! command; one of the last two is a warning, as runc has it. Hull runs
//! every hook in the person's own root and numbers, `createContainer` and
//! `startContainer` too, which runc runs in the container's.
//!
//! A hook that fails says so as runc says it, `error running <kind> hook
//! #N: ...`, with what it wrote, so the line Podman shows names the hook.
//!
//! A hook need not read its input, and one that does not may have ended
//! before Hull writes it: SIGPIPE is ignored for that write, which then
//! fails and is let go, as Go's runc has it for a pipe that is not its
//! standard output, so that the hook's end is not Hull's.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::config::Hook;

/// How often a hook with a timeout is looked at.
const POLL: Duration = Duration::from_millis(10);

/// Runs `hooks`, of the kind `kind` (`config.json`'s name), in order,
/// each with `state` on its standard input, until one fails.
///
/// # Errors
///
/// The first that could not start, ended badly or ran past its timeout.
pub fn run(kind: &str, hooks: &[Hook], state: &str) -> Result<(), String> {
    for (index, hook) in hooks.iter().enumerate() {
        run_one(hook, state).map_err(|why| format!("error running {kind} hook #{index}: {why}"))?;
    }
    Ok(())
}

/// Runs `hooks` and gives each failure as a warning line, for the kinds
/// whose failure stops nothing.
#[must_use]
pub fn run_warning(kind: &str, hooks: &[Hook], state: &str) -> Vec<String> {
    hooks
        .iter()
        .enumerate()
        .filter_map(|(index, hook)| {
            run_one(hook, state)
                .err()
                .map(|why| format!("error running {kind} hook #{index}: {why}"))
        })
        .collect()
}

fn run_one(hook: &Hook, state: &str) -> Result<(), String> {
    let mut command = Command::new(&hook.path);
    if let Some((name, rest)) = hook.args.split_first() {
        command.arg0(name).args(rest);
    }
    if !hook.env.is_empty() {
        command.env_clear();
        for entry in &hook.env {
            let (name, value) = entry.split_once('=').unwrap_or((entry, ""));
            command.env(name, value);
        }
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // A group of its own, so that what it started ends with it at its
    // timeout and lets go of the pipes its output is read from.
    command.process_group(0);
    let mut child = command.spawn().map_err(|error| format!("{}: {error}", hook.path))?;
    if let Some(mut input) = child.stdin.take() {
        // A hook that does not read its input may have ended already: the
        // write then fails, rather than end Hull with SIGPIPE.
        let pipe = sysapi::signal::save(libc::SIGPIPE).ok();
        let _ = sysapi::signal::ignore(libc::SIGPIPE);
        let _ = input.write_all(state.as_bytes());
        drop(input);
        if let Some(pipe) = pipe {
            let _ = pipe.restore();
        }
    }
    // A hook writes little; what it writes is read once it has ended, or
    // read now in threads, so that a full pipe does not hold it.
    let output = |stream: Option<Box<dyn Read + Send>>| {
        let (sender, text) = mpsc::channel();
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut stream) = stream {
                let _ = stream.read_to_string(&mut text);
            }
            // No one waits any more past the hook's timeout.
            let _ = sender.send(text);
        });
        text
    };
    let out = output(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let err = output(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let limit = hook
        .timeout
        .filter(|&seconds| seconds > 0)
        .map(|seconds| Duration::from_secs(u64::try_from(seconds).unwrap_or(u64::MAX)));
    let begun = Instant::now();
    let left = |limit: Duration| limit.saturating_sub(begun.elapsed());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => match limit {
                None => break child.wait().map_err(|error| error.to_string())?,
                Some(limit) if left(limit).is_zero() => return Err(time_out(&mut child, limit)),
                Some(_) => std::thread::sleep(POLL),
            },
            Err(error) => return Err(error.to_string()),
        }
    };
    // The output ends with the last process that holds it, which may be
    // one the hook left behind.
    let mut texts = [String::new(), String::new()];
    for (text, pipe) in texts.iter_mut().zip([out, err]) {
        let read = match limit {
            None => pipe.recv().map_err(RecvTimeoutError::from),
            Some(limit) => pipe.recv_timeout(left(limit)),
        };
        match (read, limit) {
            (Ok(read), _) => *text = read,
            (Err(RecvTimeoutError::Timeout), Some(limit)) => {
                return Err(time_out(&mut child, limit));
            }
            (Err(_), _) => {}
        }
    }
    let [stdout, stderr] = texts;
    if status.success() {
        return Ok(());
    }
    Err(format!("{status}, stdout: {}, stderr: {}", stdout.trim_end(), stderr.trim_end()))
}

/// Ends a hook, with all it started, that did not end in `limit`: what is
/// said of it.
fn time_out(child: &mut Child, limit: Duration) -> String {
    // It may have ended since; the wait below reaps it.
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        let _ = sysapi::process::kill(-group, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    format!("timeout after {} seconds", limit.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(script: &str) -> Hook {
        Hook {
            path: "/bin/sh".into(),
            args: vec!["sh".into(), "-c".into(), script.into()],
            env: Vec::new(),
            timeout: None,
        }
    }

    #[test]
    fn a_hook_reads_the_state_on_its_input() {
        let check = hook(r#"read -r line; [ "$line" = '{"id":"x"}' ]"#);
        run("prestart", &[check], r#"{"id":"x"}"#).unwrap();
    }

    #[test]
    fn a_failed_hook_is_named_by_its_kind_and_number_with_its_output() {
        let hooks = [hook("true"), hook("echo out; echo err >&2; exit 3")];
        let failed = run("createRuntime", &hooks, "{}").unwrap_err();
        assert!(failed.starts_with("error running createRuntime hook #1: "), "{failed}");
        assert!(failed.contains("stdout: out, stderr: err"), "{failed}");
    }

    #[test]
    fn a_hook_with_an_environment_has_that_one_alone() {
        let mut only = hook(r#"[ "$A" = b ] && [ -z "$HOME" ]"#);
        only.env = vec!["A=b".into()];
        run("prestart", &[only], "{}").unwrap();
        // Without one, Hull's own.
        let inherits = hook(r#"[ -n "$PATH" ]"#);
        run("prestart", &[inherits], "{}").unwrap();
    }

    #[test]
    fn a_hook_past_its_timeout_is_killed() {
        let mut slow = hook("sleep 5");
        slow.timeout = Some(1);
        let begun = Instant::now();
        let failed = run("poststart", &[slow], "{}").unwrap_err();
        assert!(failed.contains("timeout after 1 seconds"), "{failed}");
        assert!(begun.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn a_hook_that_leaves_a_process_with_its_output_is_waited_for_until_its_timeout() {
        let mut leaves = hook("sleep 60 &");
        leaves.timeout = Some(1);
        let begun = Instant::now();
        let failed = run("poststart", &[leaves], "{}").unwrap_err();
        assert!(failed.contains("timeout after 1 seconds"), "{failed}");
        assert!(begun.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn warnings_go_on_past_a_failure() {
        let warned = run_warning("poststop", &[hook("exit 1"), hook("exit 2")], "{}");
        assert_eq!(warned.len(), 2);
        assert!(warned[1].starts_with("error running poststop hook #1"));
    }

    #[test]
    fn a_hook_that_reads_none_of_its_input_ends_well_and_the_next_runs() {
        // More than a pipe holds, so the write finds the hook gone.
        let state = format!(r#"{{"id":"{}"}}"#, "x".repeat(1 << 20));
        let quick = hook("exec 0<&-; exit 0");
        let after = hook("read -r line; [ ${#line} -gt 1000 ]");
        run("poststart", &[quick, after], &state).unwrap();
    }

    #[test]
    fn a_hook_that_cannot_start_says_its_path() {
        let mut missing = hook("true");
        missing.path = "/no/such/hook".into();
        let failed = run("prestart", &[missing], "{}").unwrap_err();
        assert!(failed.contains("/no/such/hook"), "{failed}");
    }
}
