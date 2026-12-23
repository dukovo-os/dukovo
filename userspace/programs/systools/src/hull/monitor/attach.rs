// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Podman and the monitor say to each other on the attach socket and
//! the `ctl` fifo (`libpod/oci_conmon_attach_common.go`,
//! `oci_conmon_common.go`).
//!
//! **The attach socket** is a `SOCK_SEQPACKET` Unix socket, `attach` in the
//! bundle folder (`--full-attach`; without it, behind a symlink in
//! `--socket-dir-path`). The monitor accepts any number of clients.
//!
//! - To a client the monitor sends one record for each read of the
//!   container's output: the byte 2 for standard output or 3 for standard
//!   error ([`Stream::byte`]), then up to [`STDIO_READ_SIZE`] bytes, so a
//!   record is at most [`RECORD_MAX`] bytes. A seqpacket socket keeps the
//!   records apart. A container with a terminal has one stream, 2.
//! - From a client the monitor reads raw bytes, at most
//!   [`CLIENT_READ_SIZE`] at a time, and writes them to the container's
//!   input as they come: no framing, no stream byte. The client's end of
//!   input (a read of 0 bytes or a hang-up) closes the container's input
//!   when `-i` was given and `--leave-stdin-open` was not
//!   ([`client_end_closes_stdin`]); a terminal's input is never closed.
//!
//! **The ctl fifo** is `ctl` in the bundle folder. Podman writes `1 HEIGHT
//! WIDTH\n` to resize the terminal (`AttachResize`, height first), and
//! conmon takes `2 H W\n` to reopen the log files, with a height and a
//! width that mean nothing but must be there. [`CtlParser`] reads it as
//! conmon's `read_from_ctrl_buffer` does.
//!
//! Podman on Dukovo also drives the container's health check timer there
//! ([`super::health`]), with three lines of hull-monitor's own, numbered
//! past conmon's to leave it room: `11 MILLISECONDS STARTUP\n` sets the
//! timer, `12 0 0\n` starts it and `13 STARTUP 0\n` stops it, where STARTUP
//! is 1 for the startup check's timer and 0 for the regular one.

use std::time::Duration;

use super::Stream;
use super::args::Options;
use crate::hull::unix::SUN_PATH_MAX;

/// The most the monitor reads from a container's stream in one go.
pub const STDIO_READ_SIZE: usize = 8192;
/// The longest record on the attach socket: the stream byte and a read.
#[cfg(test)]
pub const RECORD_MAX: usize = STDIO_READ_SIZE + 1;
/// The most the monitor reads from a client in one go.
pub const CLIENT_READ_SIZE: usize = 32768;
/// The size of the buffer the `ctl` fifo is read into.
pub const CTL_BUFFER: usize = 200;
/// The name of the attach socket in its folder.
pub const ATTACH: &str = "attach";
/// The largest height or width a resize may ask for.
pub const WINDOW_SIZE_MAX: i32 = 1000;

/// The record that carries `data`, which the container wrote to `stream`.
/// `None` when `data` is more than a read can give, [`STDIO_READ_SIZE`].
pub fn record(stream: Stream, data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > STDIO_READ_SIZE {
        return None;
    }
    let mut record = Vec::with_capacity(data.len() + 1);
    record.push(stream.byte());
    record.extend_from_slice(data);
    Some(record)
}

/// The stream and the data of a record as the monitor sends it, as a
/// client reads it. `None` for a record that is empty, too long or marked
/// with another byte.
#[cfg(test)]
pub fn split_record(record: &[u8]) -> Option<(Stream, &[u8])> {
    let (&first, data) = record.split_first()?;
    if record.len() > RECORD_MAX {
        return None;
    }
    Some((Stream::from_byte(first)?, data))
}

/// Whether a client that has gone closes the container's input.
pub fn client_end_closes_stdin(options: &Options) -> bool {
    options.stdin && !options.leave_stdin_open
}

/// Where the attach socket is made and how a client is told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocketPlace {
    /// The socket's own path.
    pub path: String,
    /// The symlink to make, as `(link, target)`, when `--full-attach` is
    /// not given: `SOCKET-DIR/UUID` to the bundle. The monitor removes it
    /// first, and again when it ends.
    pub symlink: Option<(String, String)>,
}

/// Where the attach socket of the container or exec session `options` names
/// goes. `None` for a legacy exec, which has no bundle, and so no socket.
pub fn socket_place(options: &Options) -> Option<SocketPlace> {
    if options.bundle.is_empty() {
        return None;
    }
    if options.full_attach {
        return Some(SocketPlace { path: format!("{}/{ATTACH}", options.bundle), symlink: None });
    }
    let uuid = options.cuuid.as_deref()?;
    let mut link = format!("{}/{uuid}", options.socket_dir_path);
    // A link as long as the socket's path would stop the socket's own name
    // from fitting beside it, so conmon makes the link one byte shorter.
    if link.len() == SUN_PATH_MAX - 1 {
        link.truncate(SUN_PATH_MAX - 2);
    }
    Some(SocketPlace {
        path: format!("{link}/{ATTACH}"),
        symlink: Some((link, options.bundle.clone())),
    })
}

/// What a line on the `ctl` fifo asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtlMessage {
    /// Set the terminal's size, rows then columns.
    Resize {
        /// Rows.
        height: u16,
        /// Columns.
        width: u16,
    },
    /// Reopen the log files, as a log rotation tool asks.
    ReopenLogs,
    /// Set the health check timer, in place of any before.
    HealthTimer {
        /// How long after a check ends the next one starts.
        every: Duration,
        /// Whether it is the startup check's timer.
        startup: bool,
    },
    /// Start the health check timer: a check runs at once.
    HealthStart,
    /// Stop the health check timer if it is the startup one or not, as
    /// `startup` says.
    HealthStop {
        /// Whether the startup check's timer is the one to stop.
        startup: bool,
    },
}

/// `11 MILLISECONDS STARTUP`: set the health check timer.
pub const CTL_HEALTH_TIMER: i32 = 11;
/// `12 0 0`: start the health check timer.
pub const CTL_HEALTH_START: i32 = 12;
/// `13 STARTUP 0`: stop the health check timer.
pub const CTL_HEALTH_STOP: i32 = 13;

/// A line the monitor cannot use. The text is what conmon warns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CtlError {
    /// There are not three numbers.
    Format,
    /// The first number names no message.
    Type(i32),
    /// The height or the width is negative or above [`WINDOW_SIZE_MAX`].
    Size(i32, i32),
    /// A health check line whose interval is not above zero or whose
    /// startup flag is neither 0 nor 1: its three numbers.
    Health(i32, i32, i32),
    /// A whole buffer without a newline in it, which is dropped.
    NoNewline,
}

impl std::fmt::Display for CtlError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CtlError::Format => out.write_str("Invalid control message format"),
            CtlError::Type(kind) => write!(out, "Invalid control message type: {kind}"),
            CtlError::Size(height, width) => write!(
                out,
                "Invalid window size: {height}x{width} (must be between 0 and {WINDOW_SIZE_MAX})"
            ),
            CtlError::Health(kind, first, second) => {
                write!(out, "Invalid health check message: {kind} {first} {second}")
            }
            CtlError::NoNewline => out.write_str("Could not find newline in entire buffer"),
        }
    }
}

/// Reads the `ctl` fifo's bytes line by line, as conmon does.
///
/// conmon reads into a buffer of [`CTL_BUFFER`] bytes and keeps the end of
/// a line it has only half of. A line that is wrong ends the handling of
/// that read: the lines after it in the same read are dropped, as is the
/// half line that started it, and a half line that fills the buffer is
/// dropped too: kept, it would leave no room to read its end. Its numbers are read with `sscanf`, which
/// takes a newline for white space, so a line with too few numbers borrows
/// from the next.
#[derive(Debug, Default)]
pub struct CtlParser {
    half_line: Vec<u8>,
}

impl CtlParser {
    /// A parser with nothing kept.
    pub fn new() -> Self {
        CtlParser::default()
    }

    /// How many bytes the next read from the fifo may take.
    pub fn room(&self) -> usize {
        CTL_BUFFER - 1 - self.half_line.len()
    }

    /// Takes what the fifo gave, at most [`CtlParser::room`] bytes, and
    /// gives what each complete line made of it, up to the first line that
    /// is wrong.
    pub fn feed(&mut self, read: &[u8]) -> Vec<Result<CtlMessage, CtlError>> {
        let mut buffer = self.half_line.clone();
        buffer.extend_from_slice(read);
        let mut outcome = Vec::new();
        let mut line_start = 0;
        while let Some(length) = buffer[line_start..].iter().position(|&byte| byte == b'\n') {
            match read_line(&buffer[line_start..]) {
                Ok(message) => outcome.push(Ok(message)),
                Err(error) => {
                    outcome.push(Err(error));
                    self.half_line.clear();
                    return outcome;
                }
            }
            line_start += length + 1;
        }
        if buffer.len() - line_start >= CTL_BUFFER - 1 {
            outcome.push(Err(CtlError::NoNewline));
            self.half_line.clear();
        } else {
            self.half_line = buffer[line_start..].to_vec();
        }
        outcome
    }
}

/// The three numbers `sscanf("%d %d %d")` finds at the start of `text`.
fn three_numbers(text: &[u8]) -> Vec<i32> {
    let mut numbers = Vec::new();
    let mut at = 0;
    while numbers.len() < 3 {
        while text.get(at).is_some_and(u8::is_ascii_whitespace) || text.get(at) == Some(&0x0b) {
            at += 1;
        }
        let negative = text.get(at) == Some(&b'-');
        if matches!(text.get(at), Some(b'-' | b'+')) {
            at += 1;
        }
        let first = at;
        let mut value: i64 = 0;
        while let Some(digit) = text.get(at).filter(|byte| byte.is_ascii_digit()) {
            value = value.saturating_mul(10).saturating_add(i64::from(digit - b'0'));
            at += 1;
        }
        if at == first {
            break;
        }
        let signed = if negative { -value } else { value };
        numbers.push(i32::try_from(signed).unwrap_or(if negative { i32::MIN } else { i32::MAX }));
    }
    numbers
}

fn read_line(text: &[u8]) -> Result<CtlMessage, CtlError> {
    let &[kind, height, width] = three_numbers(text).as_slice() else {
        return Err(CtlError::Format);
    };
    if matches!(kind, CTL_HEALTH_TIMER | CTL_HEALTH_START | CTL_HEALTH_STOP) {
        return read_health_line(kind, height, width);
    }
    if kind != 1 && kind != 2 {
        return Err(CtlError::Type(kind));
    }
    let range = 0..=WINDOW_SIZE_MAX;
    if !range.contains(&height) || !range.contains(&width) {
        return Err(CtlError::Size(height, width));
    }
    if kind == 2 {
        return Ok(CtlMessage::ReopenLogs);
    }
    // Both are between 0 and 1000, which a `u16` holds.
    Ok(CtlMessage::Resize {
        height: u16::try_from(height).unwrap_or(u16::MAX),
        width: u16::try_from(width).unwrap_or(u16::MAX),
    })
}

/// One of the health check timer's lines, whose numbers are `first` and
/// `second`.
fn read_health_line(kind: i32, first: i32, second: i32) -> Result<CtlMessage, CtlError> {
    let flag = |number: i32| match number {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    let refused = CtlError::Health(kind, first, second);
    match kind {
        CTL_HEALTH_TIMER => {
            let startup = flag(second).ok_or(refused.clone())?;
            let milliseconds = u64::try_from(first).ok().filter(|&number| number > 0);
            let every = Duration::from_millis(milliseconds.ok_or(refused)?);
            Ok(CtlMessage::HealthTimer { every, startup })
        }
        CTL_HEALTH_STOP => Ok(CtlMessage::HealthStop { startup: flag(first).ok_or(refused)? }),
        _ => Ok(CtlMessage::HealthStart),
    }
}

#[cfg(test)]
mod tests {
    use super::super::args::{Invocation, parse};
    use super::*;

    fn options(extra: &[&str]) -> Options {
        let mut args = vec!["-c", "c", "-u", "uuid1", "-r", "/r", "-l", "none"];
        args.extend(extra);
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, "/w") {
            Ok(Invocation::Run(options)) => *options,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_record_is_the_stream_byte_then_the_data() {
        assert_eq!(record(Stream::Stdout, b"hi\n"), Some(vec![2, b'h', b'i', b'\n']));
        assert_eq!(record(Stream::Stderr, b"x"), Some(vec![3, b'x']));
        assert_eq!(record(Stream::Stdout, b""), Some(vec![2]));
    }

    #[test]
    fn a_record_holds_one_read_and_no_more() {
        assert_eq!(RECORD_MAX, 8193);
        let full = vec![b'a'; STDIO_READ_SIZE];
        assert_eq!(record(Stream::Stdout, &full).map(|record| record.len()), Some(RECORD_MAX));
        let over = vec![b'a'; STDIO_READ_SIZE + 1];
        assert_eq!(record(Stream::Stdout, &over), None);
    }

    #[test]
    fn a_record_is_read_back_as_podman_reads_it() {
        assert_eq!(split_record(&[2, b'o', b'k']), Some((Stream::Stdout, &b"ok"[..])));
        assert_eq!(split_record(&[3]), Some((Stream::Stderr, &b""[..])));
        assert_eq!(split_record(&[]), None);
        assert_eq!(split_record(&[1, b'x']), None);
        assert_eq!(split_record(&[4, b'x']), None);
        assert_eq!(split_record(&vec![2; RECORD_MAX + 1]), None);
    }

    #[test]
    fn a_client_that_goes_closes_the_input_only_for_i_without_leave_stdin_open() {
        assert!(client_end_closes_stdin(&options(&["-i"])));
        assert!(!client_end_closes_stdin(&options(&["-i", "--leave-stdin-open"])));
        assert!(!client_end_closes_stdin(&options(&["-t"])));
        assert!(!client_end_closes_stdin(&options(&[])));
    }

    #[test]
    fn with_full_attach_the_socket_is_in_the_bundle() {
        let place = socket_place(&options(&["-b", "/run/ctr1", "--full-attach"])).unwrap();
        assert_eq!(place.path, "/run/ctr1/attach");
        assert_eq!(place.symlink, None);
    }

    #[test]
    fn without_it_a_link_in_the_socket_folder_leads_to_the_bundle() {
        let place = socket_place(&options(&["-b", "/run/ctr1"])).unwrap();
        assert_eq!(place.path, "/var/run/crio/uuid1/attach");
        assert_eq!(
            place.symlink,
            Some((String::from("/var/run/crio/uuid1"), String::from("/run/ctr1")))
        );
        let elsewhere = socket_place(&options(&["-b", "/b", "--socket-dir-path", "/s"])).unwrap();
        assert_eq!(elsewhere.path, "/s/uuid1/attach");
    }

    #[test]
    fn a_link_one_byte_short_of_the_address_is_made_a_byte_shorter() {
        let link_of = |length: usize| {
            // The link is the folder, a slash and the five-byte UUID.
            let folder = format!("/{}", "d".repeat(length - "/uuid1".len() - 1));
            let place =
                socket_place(&options(&["-b", "/b", "--socket-dir-path", &folder])).unwrap();
            let (link, _) = place.symlink.unwrap();
            assert_eq!(place.path, format!("{link}/attach"));
            link.len()
        };
        assert_eq!(link_of(SUN_PATH_MAX - 1), SUN_PATH_MAX - 2);
        assert_eq!(link_of(SUN_PATH_MAX - 2), SUN_PATH_MAX - 2);
        assert_eq!(link_of(SUN_PATH_MAX), SUN_PATH_MAX);
    }

    #[test]
    fn a_legacy_exec_has_no_socket() {
        assert_eq!(socket_place(&options(&["-e", "--exec-process-spec", "/p"])), None);
    }

    fn resize(height: u16, width: u16) -> Result<CtlMessage, CtlError> {
        Ok(CtlMessage::Resize { height, width })
    }

    #[test]
    fn a_resize_is_height_then_width_as_podman_writes_it() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(b"1 24 80\n"), vec![resize(24, 80)]);
        assert_eq!(parser.feed(b"1 0 0\n1 1000 1000\n"), vec![resize(0, 0), resize(1000, 1000)]);
    }

    #[test]
    fn two_reopens_the_log_and_its_numbers_mean_nothing() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(b"2 0 0\n"), vec![Ok(CtlMessage::ReopenLogs)]);
        assert_eq!(parser.feed(b"2 7 9\n"), vec![Ok(CtlMessage::ReopenLogs)]);
    }

    #[test]
    fn a_line_that_comes_in_pieces_is_read_when_its_newline_arrives() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(b"1 2"), vec![]);
        assert_eq!(parser.room(), CTL_BUFFER - 1 - 3);
        assert_eq!(parser.feed(b"4 8"), vec![]);
        assert_eq!(parser.feed(b"0\n1 5"), vec![resize(24, 80)]);
        assert_eq!(parser.feed(b" 6\n"), vec![resize(5, 6)]);
        assert_eq!(parser.room(), CTL_BUFFER - 1);
    }

    #[test]
    fn a_bad_line_is_named_and_ends_the_read() {
        let mut parser = CtlParser::new();
        let outcome = parser.feed(b"1 10 20\n9 1 1\n1 30 40\n");
        assert_eq!(outcome, vec![resize(10, 20), Err(CtlError::Type(9))]);
        // The line after the bad one went with the read.
        assert_eq!(parser.feed(b"1 5 6\n"), vec![resize(5, 6)]);
    }

    #[test]
    fn the_messages_conmon_warns_with() {
        assert_eq!(CtlError::Format.to_string(), "Invalid control message format");
        assert_eq!(CtlError::Type(9).to_string(), "Invalid control message type: 9");
        assert_eq!(
            CtlError::Size(1001, 5).to_string(),
            "Invalid window size: 1001x5 (must be between 0 and 1000)"
        );
        assert_eq!(CtlError::NoNewline.to_string(), "Could not find newline in entire buffer");
    }

    #[test]
    fn a_line_without_three_numbers_is_a_format_error() {
        for line in [&b"\n"[..], b"x\n", b"1\n", b"1 24\n", b"1 24 x\n", b"2\n", b"- 1 2\n"] {
            let mut parser = CtlParser::new();
            assert_eq!(parser.feed(line), vec![Err(CtlError::Format)], "{line:?}");
        }
    }

    #[test]
    fn a_line_with_too_few_numbers_takes_them_from_the_next_as_sscanf_does() {
        let mut parser = CtlParser::new();
        // The first line reads 1, 2 and the 3 that starts the next line.
        assert_eq!(parser.feed(b"1 2\n3 4 5\n"), vec![resize(2, 3), Err(CtlError::Type(3))]);
    }

    #[test]
    fn extra_text_after_the_numbers_is_ignored() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(b"1 24 80 and more\n"), vec![resize(24, 80)]);
    }

    #[test]
    fn a_type_other_than_one_or_two_is_named() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(b"0 1 1\n"), vec![Err(CtlError::Type(0))]);
        assert_eq!(parser.feed(b"3 1 1\n"), vec![Err(CtlError::Type(3))]);
        assert_eq!(parser.feed(b"-1 1 1\n"), vec![Err(CtlError::Type(-1))]);
    }

    #[test]
    fn a_size_outside_zero_to_a_thousand_is_named_for_both_types() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(b"1 1001 80\n"), vec![Err(CtlError::Size(1001, 80))]);
        assert_eq!(parser.feed(b"1 24 -1\n"), vec![Err(CtlError::Size(24, -1))]);
        assert_eq!(parser.feed(b"2 0 1001\n"), vec![Err(CtlError::Size(0, 1001))]);
        assert_eq!(parser.feed(b"1 99999999999 1\n"), vec![Err(CtlError::Size(i32::MAX, 1))]);
    }

    #[test]
    fn the_health_check_timer_is_set_started_and_stopped_as_podman_writes_it() {
        let mut parser = CtlParser::new();
        assert_eq!(
            parser.feed(b"11 30000 0\n12 0 0\n13 1 0\n"),
            vec![
                Ok(CtlMessage::HealthTimer { every: Duration::from_secs(30), startup: false }),
                Ok(CtlMessage::HealthStart),
                Ok(CtlMessage::HealthStop { startup: true }),
            ]
        );
        assert_eq!(
            parser.feed(b"11 1500 1\n13 0 0\n"),
            vec![
                Ok(CtlMessage::HealthTimer { every: Duration::from_millis(1500), startup: true }),
                Ok(CtlMessage::HealthStop { startup: false }),
            ]
        );
    }

    #[test]
    fn a_health_check_line_with_no_interval_or_a_bad_flag_is_named() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(b"11 0 0\n"), vec![Err(CtlError::Health(11, 0, 0))]);
        assert_eq!(parser.feed(b"11 -5 0\n"), vec![Err(CtlError::Health(11, -5, 0))]);
        assert_eq!(parser.feed(b"11 1000 2\n"), vec![Err(CtlError::Health(11, 1000, 2))]);
        assert_eq!(parser.feed(b"13 7 0\n"), vec![Err(CtlError::Health(13, 7, 0))]);
        assert_eq!(CtlError::Health(13, 7, 0).to_string(), "Invalid health check message: 13 7 0");
    }

    #[test]
    fn a_half_line_that_fills_the_buffer_over_two_reads_is_dropped() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(&[b'1'; 100]), vec![]);
        let rest = vec![b'1'; parser.room()];
        assert_eq!(parser.feed(&rest), vec![Err(CtlError::NoNewline)]);
        assert_eq!(parser.room(), CTL_BUFFER - 1);
    }

    #[test]
    fn a_wrong_line_takes_its_first_half_with_it() {
        let mut parser = CtlParser::new();
        assert_eq!(parser.feed(b"9 1"), vec![]);
        assert_eq!(parser.feed(b" 1\n"), vec![Err(CtlError::Type(9))]);
        assert_eq!(parser.feed(b"1 3 4\n"), vec![resize(3, 4)]);
    }

    #[test]
    fn a_full_buffer_without_a_newline_is_dropped() {
        let mut parser = CtlParser::new();
        let full = vec![b'1'; CTL_BUFFER - 1];
        assert_eq!(parser.room(), CTL_BUFFER - 1);
        assert_eq!(parser.feed(&full), vec![Err(CtlError::NoNewline)]);
        assert_eq!(parser.room(), CTL_BUFFER - 1);
        assert_eq!(parser.feed(b"1 3 4\n"), vec![resize(3, 4)]);
    }
}
