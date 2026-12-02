// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the monitor says down the sync pipe, and how it learns the pipes'
//! numbers.
//!
//! Podman gives the monitor two (three for an exec with attach) seqpacket
//! pairs, named in the environment as `_OCI_SYNCPIPE`, `_OCI_STARTPIPE` and
//! `_OCI_ATTACHPIPE` (`libpod/oci_conmon_common.go`, `createOCIContainer`).
//! It reads one line of JSON from the sync pipe, `{"data": N, "message":
//! TEXT}` with the message optional (`readConmonPipeData`). A negative `data`
//! is a failure, and Podman shows the message as the runtime's error.
//!
//! The key before the number depends on the API version: `data` from
//! version 1, which Podman 6.2.1 always passes; `exit_code` for the legacy
//! exec and `pid` for the legacy create. The line is conmon's format string
//! `{"KEY": N}\n` or `{"KEY": N, "message": "TEXT"}\n`, so the text before
//! the colon has one space after it and the comma one after it.
//!
//! The start pipe carries one byte from Podman, once it has put the monitor
//! in its cgroup (`moveConmonToCgroupAndSignal`). The monitor must not fork
//! or run the runtime until it has read it. [`start_pipe`] says when to wait.

use super::args::Options;

/// How much of the runtime's standard error the monitor reads for the
/// message of a failed create: conmon's `BUF_SIZE - 1`.
pub const RUNTIME_ERROR_MAX: usize = 8191;

fn key(options: &Options) -> &'static str {
    if options.api_version >= 1 {
        "data"
    } else if options.exec {
        "exit_code"
    } else {
        "pid"
    }
}

/// The line that says `value`, with `message` when it holds anything.
/// The message is the bytes the runtime wrote, which need not be text.
pub fn report(options: &Options, value: i32, message: Option<&[u8]>) -> Vec<u8> {
    let mut line = format!("{{\"{}\": {value}", key(options)).into_bytes();
    match message.map(until_nul) {
        Some(text) if !text.is_empty() => {
            line.extend_from_slice(b", \"message\": \"");
            escape(text, &mut line);
            line.extend_from_slice(b"\"}\n");
        }
        _ => line.extend_from_slice(b"}\n"),
    }
    line
}

/// The text of a C string in `bytes`: what comes before the first NUL.
fn until_nul(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    &bytes[..end]
}

/// Escapes `text` for a JSON string as conmon does: a slash is escaped too,
/// the usual controls have their letters, other controls and DEL are
/// `\u00xx` in lower case, and bytes from 0x80 pass as they are.
fn escape(text: &[u8], out: &mut Vec<u8>) {
    for &byte in text {
        match byte {
            b'\\' | b'"' => out.extend_from_slice(&[b'\\', byte]),
            b'/' => out.extend_from_slice(b"\\/"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0c => out.extend_from_slice(b"\\f"),
            0..=0x1f | 0x7f => out.extend_from_slice(format!("\\u00{byte:02x}").as_bytes()),
            _ => out.push(byte),
        }
    }
}

/// The line that gives the container's process ID once the runtime's
/// create succeeded and the pid file is read. A legacy exec gets none:
/// its one line is the exit code, which old Podman reads first.
pub fn pid_report(options: &Options, pid: i32) -> Option<Vec<u8>> {
    (options.api_version >= 1 || !options.exec).then(|| report(options, pid, None))
}

/// The line that says the create failed: `-1` and what the runtime wrote on
/// its standard error (up to [`RUNTIME_ERROR_MAX`] bytes), which Podman
/// shows to the person.
pub fn create_failure(options: &Options, runtime_stderr: &[u8]) -> Vec<u8> {
    let read = &runtime_stderr[..runtime_stderr.len().min(RUNTIME_ERROR_MAX)];
    report(options, -1, Some(read))
}

/// The line that ends an exec session: the command's exit status, or `-1`
/// and a message when the session was killed (see [`super::exit`]).
pub fn exec_exit_report(options: &Options, status: i32, message: Option<&str>) -> Vec<u8> {
    report(options, status, message.map(str::as_bytes))
}

/// The descriptor number `name` holds in the environment (`value`), if the
/// variable is set. The text is read as `strtol` reads base 10, so an empty
/// value is descriptor 0 and a stray character is an error with conmon's
/// text.
///
/// # Errors
///
/// The line conmon prints, `[conmon:e]: unable to parse NAME` and the
/// reason, when the value is not a number.
pub fn pipe_fd_from_env(name: &str, value: Option<&str>) -> Result<Option<i32>, String> {
    let Some(text) = value else { return Ok(None) };
    let digits = text.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
    let unsigned = digits.strip_prefix(['-', '+']).unwrap_or(digits);
    let number_len = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    let fail = |reason: &str| Err(format!("[conmon:e]: unable to parse {name} {reason}"));
    if !text.is_empty() && (number_len == 0 || number_len != unsigned.len()) {
        // strtol sets no errno for text that holds no number.
        return fail("Success");
    }
    if text.is_empty() {
        return Ok(Some(0));
    }
    let sign = if digits.starts_with('-') { "-" } else { "" };
    match format!("{sign}{unsigned}").parse::<i32>() {
        Ok(fd) => Ok(Some(fd)),
        Err(_) => fail("Numerical result out of range"),
    }
}

/// What the monitor does with the start pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartPipe {
    /// Block on one read of the pipe before anything else. conmon waits
    /// only for a descriptor above 0.
    pub wait: bool,
    /// Close the pipe after that read. An exec with attach keeps it.
    pub close_after_wait: bool,
    /// The process that runs the runtime waits for a second byte before it
    /// runs the exec, so that Podman can attach first and no output is
    /// lost.
    pub runtime_waits: bool,
}

/// The start pipe's rules for the descriptor `fd` (`None` when
/// `_OCI_STARTPIPE` is not set) and whether this is an exec with attach.
pub fn start_pipe(fd: Option<i32>, exec_attach: bool) -> StartPipe {
    let usable = fd.is_some_and(|fd| fd > 0);
    StartPipe {
        wait: usable,
        close_after_wait: usable && !exec_attach,
        runtime_waits: usable && exec_attach,
    }
}

#[cfg(test)]
mod tests {
    use super::super::args::{Invocation, parse};
    use super::*;

    fn options(extra: &[&str]) -> Options {
        let mut args = vec!["-c", "c", "-u", "u", "-r", "/r", "-l", "none"];
        args.extend(extra);
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, "/w") {
            Ok(Invocation::Run(options)) => *options,
            other => panic!("{other:?}"),
        }
    }

    fn text(line: Vec<u8>) -> String {
        String::from_utf8(line).expect("the lines in these tests are text")
    }

    #[test]
    fn the_pid_goes_down_the_pipe_as_data() {
        let current = options(&["--api-version", "1"]);
        assert_eq!(text(pid_report(&current, 4242).unwrap()), "{\"data\": 4242}\n");
    }

    #[test]
    fn the_legacy_keys_are_pid_and_exit_code() {
        assert_eq!(text(pid_report(&options(&[]), 7).unwrap()), "{\"pid\": 7}\n");
        let legacy_exec = options(&["-e", "--exec-process-spec", "/p"]);
        assert_eq!(pid_report(&legacy_exec, 7), None);
        assert_eq!(text(exec_exit_report(&legacy_exec, 3, None)), "{\"exit_code\": 3}\n");
    }

    #[test]
    fn a_failed_create_is_minus_one_and_the_runtimes_words() {
        let current = options(&["--api-version", "1"]);
        let line = create_failure(&current, b"runc create failed: unable to start container\n");
        assert_eq!(
            text(line),
            "{\"data\": -1, \"message\": \"runc create failed: unable to start container\\n\"}\n"
        );
    }

    #[test]
    fn the_message_is_escaped_as_conmon_escapes_it() {
        let current = options(&["--api-version", "1"]);
        let line =
            report(&current, -1, Some(b"a\"b\\c/d\ne\rf\tg\x08h\x0ci\x01j\x1fk\x7fl\xc3\xa9"));
        assert_eq!(
            text(line),
            "{\"data\": -1, \"message\": \"a\\\"b\\\\c\\/d\\ne\\rf\\tg\\bh\\fi\\u0001j\\u001fk\\u007fl\u{e9}\"}\n"
        );
    }

    #[test]
    fn bytes_that_are_not_text_pass_through_unchanged() {
        let current = options(&["--api-version", "1"]);
        let line = report(&current, -1, Some(b"\xff\xfe"));
        assert_eq!(line, b"{\"data\": -1, \"message\": \"\xff\xfe\"}\n");
    }

    #[test]
    fn an_empty_message_or_one_that_starts_with_nul_is_left_out() {
        let current = options(&["--api-version", "1"]);
        assert_eq!(text(report(&current, -1, Some(b""))), "{\"data\": -1}\n");
        assert_eq!(text(report(&current, -1, Some(b"\0hidden"))), "{\"data\": -1}\n");
        assert_eq!(text(create_failure(&current, b"")), "{\"data\": -1}\n");
    }

    #[test]
    fn a_message_ends_at_the_first_nul_and_is_cut_at_the_buffer() {
        let current = options(&["--api-version", "1"]);
        assert_eq!(
            text(report(&current, -1, Some(b"abc\0def"))),
            "{\"data\": -1, \"message\": \"abc\"}\n"
        );
        let long = vec![b'x'; RUNTIME_ERROR_MAX + 100];
        let line = create_failure(&current, &long);
        assert_eq!(line.len(), "{\"data\": -1, \"message\": \"\"}\n".len() + RUNTIME_ERROR_MAX);
    }

    #[test]
    fn an_exec_that_ran_out_of_time_says_so() {
        let current = options(&["--api-version", "1", "-e", "--exec-process-spec", "/p"]);
        assert_eq!(
            text(exec_exit_report(&current, -1, Some(super::super::exit::TIMED_OUT_MESSAGE))),
            "{\"data\": -1, \"message\": \"command timed out\"}\n"
        );
        assert_eq!(text(exec_exit_report(&current, 137, None)), "{\"data\": 137}\n");
        assert_eq!(text(exec_exit_report(&current, 0, None)), "{\"data\": 0}\n");
    }

    #[test]
    fn the_pipe_numbers_come_from_the_environment() {
        assert_eq!(pipe_fd_from_env("_OCI_SYNCPIPE", None), Ok(None));
        assert_eq!(pipe_fd_from_env("_OCI_SYNCPIPE", Some("3")), Ok(Some(3)));
        assert_eq!(pipe_fd_from_env("_OCI_STARTPIPE", Some(" 12")), Ok(Some(12)));
        assert_eq!(pipe_fd_from_env("_OCI_STARTPIPE", Some("-1")), Ok(Some(-1)));
        assert_eq!(pipe_fd_from_env("_OCI_STARTPIPE", Some("+4")), Ok(Some(4)));
        // strtol takes the empty text as 0.
        assert_eq!(pipe_fd_from_env("_OCI_SYNCPIPE", Some("")), Ok(Some(0)));
    }

    #[test]
    fn a_pipe_number_that_is_not_one_is_refused_with_conmons_words() {
        assert_eq!(
            pipe_fd_from_env("_OCI_SYNCPIPE", Some("3x")),
            Err(String::from("[conmon:e]: unable to parse _OCI_SYNCPIPE Success"))
        );
        assert_eq!(
            pipe_fd_from_env("_OCI_ATTACHPIPE", Some("fd")),
            Err(String::from("[conmon:e]: unable to parse _OCI_ATTACHPIPE Success"))
        );
        assert_eq!(
            pipe_fd_from_env("_OCI_SYNCPIPE", Some("99999999999")),
            Err(String::from(
                "[conmon:e]: unable to parse _OCI_SYNCPIPE Numerical result out of range"
            ))
        );
    }

    #[test]
    fn the_monitor_waits_for_the_start_byte_when_there_is_a_start_pipe() {
        assert_eq!(
            start_pipe(Some(4), false),
            StartPipe { wait: true, close_after_wait: true, runtime_waits: false }
        );
        assert_eq!(
            start_pipe(Some(5), true),
            StartPipe { wait: true, close_after_wait: false, runtime_waits: true }
        );
    }

    #[test]
    fn descriptor_zero_and_a_missing_pipe_are_not_waited_for() {
        let none = StartPipe { wait: false, close_after_wait: false, runtime_waits: false };
        assert_eq!(start_pipe(None, false), none);
        assert_eq!(start_pipe(Some(0), true), none);
        assert_eq!(start_pipe(Some(-1), false), none);
    }
}
