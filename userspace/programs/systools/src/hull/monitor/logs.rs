// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `k8s-file` container log, written as conmon writes it, which is the
//! format Podman reads back for `podman logs` and the Kubernetes CRI's:
//!
//! ```text
//! 2026-11-30T10:15:42.123456789+01:00 stdout F a whole line
//! 2026-11-30T10:15:43.000000001+01:00 stderr P the start of a line
//! ```
//!
//! Each line is the time in the monitor's zone with nine digits of
//! nanoseconds, the stream, `F` for a line that ended in a newline or `P`
//! for a partial one, and the text. A partial line, the end of a read that
//! had no newline, gets a newline of its own in the log; the rest of the
//! line is the next record, with its own time, so `podman logs` joins
//! the `P` records up to the next `F`.
//!
//! A log that would pass `--log-size-max` is truncated: the next record goes
//! to a fresh file that replaces the old one. With `--log-rotate` the old
//! file is kept as `LOG.1` and the older backups move up, [`rotation_plan`].
//! `--log-global-size-max` stops the writing for good. A log that cannot be
//! made anew grows past its size, and that is tried again after each tenth
//! of the size: a container that fills the disk writes as fast as it likes,
//! and neither the tries nor the warnings, one for a row of failures, are
//! to follow each of its lines.
//!
//! The `none` driver writes nothing and `passthrough` leaves the streams to
//! the container, so neither has code here. `journald` is refused when the
//! options are read.
//!
//! The file is reached through [`LogFile`], so that tests write to memory.

use std::fmt::Write as _;
use std::io;

use super::Stream;
use super::args::Options;

/// The size conmon assumes for the time, stream and trailing space that
/// start each record, 43 bytes, plus the byte it counts for the string's
/// end. Rotation counts a record as its line plus this plus the two bytes
/// of `F ` or `P `.
const PREFIX_ALLOWANCE: i64 = 44;
/// The longest start of a record: conmon's buffer for it holds 43 bytes.
const PREFIX_MAX: usize = 43;

/// The time a record carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timestamp {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    nanos: u32,
    offset: i32,
}

impl Timestamp {
    /// The time `seconds` after the Unix epoch and `nanos` nanoseconds into
    /// the second, in a zone `utc_offset` seconds east of UTC, which the
    /// caller reads from the system as conmon reads `tm_gmtoff`.
    pub fn from_unix(seconds: i64, nanos: u32, utc_offset: i32) -> Self {
        let local = seconds + i64::from(utc_offset);
        let days = local.div_euclid(86_400);
        let in_day = local.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        Timestamp {
            year,
            month,
            day,
            hour: u32::try_from(in_day / 3600).unwrap_or(0),
            minute: u32::try_from(in_day % 3600 / 60).unwrap_or(0),
            second: u32::try_from(in_day % 60).unwrap_or(0),
            nanos,
            offset: utc_offset,
        }
    }

    /// The start of a record: the time, the stream and a space.
    fn prefix(&self, stream: Stream) -> String {
        let sign = if self.offset < 0 { '-' } else { '+' };
        let offset = self.offset.unsigned_abs();
        let mut text = String::new();
        // Writing to a String cannot fail.
        let _ = write!(
            text,
            "{}-{:02}-{:02}T{:02}:{:02}:{:02}.{:09}{sign}{:02}:{:02} {} ",
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            self.nanos,
            offset / 3600,
            offset % 3600 / 60,
            stream.name(),
        );
        // conmon's buffer holds 43 bytes; a year of five digits loses the
        // last.
        text.truncate(PREFIX_MAX);
        text
    }
}

/// Year, month and day of the day `days` after 1970-01-01 in the proleptic
/// Gregorian calendar.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = u32::try_from(day_of_year - (153 * month_index + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if month_index < 10 { month_index + 3 } else { month_index - 9 })
        .unwrap_or(1);
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// What a full log is made into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    /// A new file replaces the log, and the old content is gone: the new
    /// file is made as `LOG.tmp`, truncated, and renamed over `LOG`.
    Truncate,
    /// The log becomes `LOG.1` after the older backups have moved up
    /// ([`rotation_plan`]), and a new file takes its name.
    Rotate {
        /// `--log-max-files`.
        max_files: u32,
    },
}

/// Where the log's bytes go. The monitor's implementation owns the file
/// descriptor opened for append.
pub trait LogFile {
    /// Appends `bytes`, all of them or an error.
    ///
    /// # Errors
    ///
    /// Whatever the write gave.
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;

    /// Starts a new file as `how` says. The next `append` goes to it.
    ///
    /// # Errors
    ///
    /// Whatever stopped the new file from being made; the old one is still
    /// the log.
    fn restart(&mut self, how: Restart) -> io::Result<()>;
}

/// The renames a rotation makes, in order, for the log at `path`.
///
/// conmon moves each backup `LOG.N-1` to `LOG.N` from the highest `N` down
/// to 2, then the log to `LOG.1`, then the new file `LOG.new` to `LOG`. It
/// always starts at `.2` or higher, so a `--log-max-files` of 1 still keeps
/// a second backup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RotationPlan {
    /// `(from, to)`, highest first. A missing `from` is not an error.
    pub shifts: Vec<(String, String)>,
    /// The log's name, and the backup name it takes.
    pub retire: (String, String),
    /// The new file's name, and the log's name it takes.
    pub install: (String, String),
}

/// The renames for a rotation of `path` that keeps `max_files` backups.
pub fn rotation_plan(path: &str, max_files: u32) -> RotationPlan {
    let top = max_files.max(2);
    RotationPlan {
        shifts: (2..=top)
            .rev()
            .map(|n| (format!("{path}.{}", n - 1), format!("{path}.{n}")))
            .collect(),
        retire: (path.to_owned(), format!("{path}.1")),
        install: (format!("{path}.new"), path.to_owned()),
    }
}

/// The `k8s-file` writer for one container.
pub struct K8sLog<F> {
    file: F,
    written: i64,
    total: i64,
    size_max: i64,
    global_size_max: i64,
    restart: Restart,
    /// The size, by `written`, at which a new file is tried again after one
    /// could not be made; 0 when the last one could.
    retry_at: i64,
    /// Whether the last write to the log failed.
    write_failed: bool,
    warnings: Vec<String>,
}

impl<F: LogFile> K8sLog<F> {
    /// A writer for `file`, which holds `initial_size` bytes already (the
    /// log is opened for append, and both limits count what it holds).
    pub fn new(file: F, initial_size: u64, options: &Options) -> Self {
        let size = i64::try_from(initial_size).unwrap_or(i64::MAX);
        let restart = if options.log_rotate {
            Restart::Rotate { max_files: u32::try_from(options.log_max_files).unwrap_or(1) }
        } else {
            Restart::Truncate
        };
        K8sLog {
            file,
            written: size,
            total: size,
            size_max: options.log_size_max,
            global_size_max: options.log_global_size_max,
            restart,
            retry_at: 0,
            write_failed: false,
            warnings: Vec::new(),
        }
    }

    /// Writes what the container wrote to `stream`, as many records as
    /// `data` has lines, all stamped `at`.
    ///
    /// A write that fails is a warning, the first of a row alone, and the
    /// bytes are lost.
    pub fn write(&mut self, stream: Stream, data: &[u8], at: &Timestamp) {
        let prefix = at.prefix(stream);
        let mut pending = Vec::new();
        let mut rest = data;
        while !rest.is_empty() {
            let (line_len, partial) = split_line(rest);
            let cost = i64::try_from(line_len)
                .unwrap_or(i64::MAX)
                .saturating_add(PREFIX_ALLOWANCE + 1 + i64::from(partial));
            if self.global_size_max > 0 && self.total >= self.global_size_max {
                break;
            }
            let full = self.size_max > 0 && self.written.saturating_add(cost) > self.size_max;
            if full && self.written >= self.retry_at {
                self.flush(&mut pending);
                let said = self.retry_at != 0;
                if let Err(why) = self.start_new()
                    && !said
                {
                    self.warnings.push(why);
                }
            }
            pending.extend_from_slice(prefix.as_bytes());
            pending.extend_from_slice(if partial { b"P " } else { b"F " });
            pending.extend_from_slice(&rest[..line_len]);
            if partial {
                pending.push(b'\n');
            }
            self.written = self.written.saturating_add(cost);
            self.total = self.total.saturating_add(cost);
            rest = &rest[line_len..];
        }
        self.flush(&mut pending);
    }

    /// Starts a new log file, as the `ctl` fifo's message 2 asks for. A
    /// failure is a warning and the old file stays the log: conmon ends for
    /// a truncation that fails, which would leave the container with no
    /// monitor to record its end.
    pub fn reopen(&mut self) {
        if let Err(why) = self.start_new() {
            self.warnings.push(why);
        }
    }

    fn start_new(&mut self) -> Result<(), String> {
        match self.file.restart(self.restart) {
            Ok(()) => {
                self.written = 0;
                self.retry_at = 0;
                Ok(())
            }
            Err(error) => {
                self.retry_at = self.written.saturating_add((self.size_max / 10).max(1));
                let what = match self.restart {
                    Restart::Truncate => "truncate",
                    Restart::Rotate { .. } => "rotate",
                };
                Err(format!("Cannot {what} the log file: {error}"))
            }
        }
    }

    /// The warnings since the last call, for the monitor to log.
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// The bytes counted against `--log-size-max`: what the current file
    /// holds, by conmon's count.
    #[cfg(test)]
    pub fn bytes_written(&self) -> i64 {
        self.written
    }

    fn flush(&mut self, pending: &mut Vec<u8>) {
        if pending.is_empty() {
            return;
        }
        let written = self.file.append(pending);
        if let Err(error) = &written
            && !self.write_failed
        {
            self.warnings.push(format!("failed to flush buffer to log: {error}"));
        }
        self.write_failed = written.is_err();
        pending.clear();
    }
}

/// The length of the first line of `data`, its newline included, and
/// whether it is partial: `data` has no newline, so the line is all of it.
fn split_line(data: &[u8]) -> (usize, bool) {
    match data.iter().position(|&byte| byte == b'\n') {
        Some(newline) => (newline + 1, false),
        None => (data.len(), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Memory {
        content: Vec<u8>,
        backups: Vec<Vec<u8>>,
        restarts: Vec<Restart>,
        /// How often a new file was asked for and refused.
        refused: usize,
        refuse_restart: bool,
        refuse_append: bool,
    }

    impl LogFile for Memory {
        fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
            if self.refuse_append {
                return Err(io::Error::other("disk full"));
            }
            self.content.extend_from_slice(bytes);
            Ok(())
        }

        fn restart(&mut self, how: Restart) -> io::Result<()> {
            if self.refuse_restart {
                self.refused += 1;
                return Err(io::Error::other("no room"));
            }
            self.restarts.push(how);
            let old = std::mem::take(&mut self.content);
            if matches!(how, Restart::Rotate { .. }) {
                self.backups.insert(0, old);
            }
            Ok(())
        }
    }

    fn options(extra: &[&str]) -> Options {
        use super::super::args::{Invocation, parse};
        let mut args = vec!["-c", "c", "-u", "u", "-r", "/r", "-l", "k8s-file:/log"];
        args.extend(extra);
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, "/w") {
            Ok(Invocation::Run(options)) => *options,
            other => panic!("{other:?}"),
        }
    }

    fn log(extra: &[&str]) -> K8sLog<Memory> {
        K8sLog::new(Memory::default(), 0, &options(extra))
    }

    fn noon() -> Timestamp {
        Timestamp::from_unix(1_700_000_000, 123_456_789, 3600)
    }

    fn content(log: &K8sLog<Memory>) -> String {
        String::from_utf8(log.file.content.clone()).expect("the test lines are text")
    }

    const STAMP: &str = "2023-11-14T23:13:20.123456789+01:00";

    #[test]
    fn a_whole_line_is_one_full_record() {
        let mut log = log(&[]);
        log.write(Stream::Stdout, b"hello\n", &noon());
        assert_eq!(content(&log), format!("{STAMP} stdout F hello\n"));
    }

    #[test]
    fn the_stream_is_named() {
        let mut log = log(&[]);
        log.write(Stream::Stderr, b"oops\n", &noon());
        assert_eq!(content(&log), format!("{STAMP} stderr F oops\n"));
    }

    #[test]
    fn a_read_that_ends_in_the_middle_of_a_line_is_a_partial_record_with_a_newline_added() {
        let mut log = log(&[]);
        log.write(Stream::Stdout, b"start of a li", &noon());
        log.write(Stream::Stdout, b"ne\n", &noon());
        assert_eq!(content(&log), format!("{STAMP} stdout P start of a li\n{STAMP} stdout F ne\n"));
    }

    #[test]
    fn a_buffer_with_several_lines_and_a_partial_end_splits_at_the_newlines() {
        let mut log = log(&[]);
        log.write(Stream::Stdout, b"one\ntwo\n\nthr", &noon());
        assert_eq!(
            content(&log),
            format!(
                "{STAMP} stdout F one\n{STAMP} stdout F two\n{STAMP} stdout F \n{STAMP} stdout P thr\n"
            )
        );
    }

    #[test]
    fn a_buffer_of_nothing_writes_nothing() {
        let mut log = log(&[]);
        log.write(Stream::Stdout, b"", &noon());
        assert_eq!(content(&log), "");
        assert!(log.file.restarts.is_empty());
    }

    #[test]
    fn a_line_with_bytes_that_are_not_text_is_kept_as_it_came() {
        let mut log = log(&[]);
        log.write(Stream::Stdout, b"\xff\0\x1b[0m\n", &noon());
        let mut expected = format!("{STAMP} stdout F ").into_bytes();
        expected.extend_from_slice(b"\xff\0\x1b[0m\n");
        assert_eq!(log.file.content, expected);
    }

    #[test]
    fn the_time_is_in_the_zone_it_is_given() {
        let at = |offset| Timestamp::from_unix(0, 0, offset).prefix(Stream::Stdout);
        assert_eq!(at(0), "1970-01-01T00:00:00.000000000+00:00 stdout ");
        assert_eq!(at(-19_800), "1969-12-31T18:30:00.000000000-05:30 stdout ");
        assert_eq!(at(45_900), "1970-01-01T12:45:00.000000000+12:45 stdout ");
        let leap = Timestamp::from_unix(1_709_164_800 + 86_399, 7, 0).prefix(Stream::Stderr);
        assert_eq!(leap, "2024-02-29T23:59:59.000000007+00:00 stderr ");
        let end = Timestamp::from_unix(1_735_689_599, 999_999_999, 0).prefix(Stream::Stdout);
        assert_eq!(end, "2024-12-31T23:59:59.999999999+00:00 stdout ");
    }

    #[test]
    fn a_prefix_is_the_43_bytes_conmon_reserves() {
        assert_eq!(noon().prefix(Stream::Stdout).len(), PREFIX_MAX);
        let far = Timestamp::from_unix(253_402_300_800, 0, 0).prefix(Stream::Stdout);
        assert_eq!(far.len(), PREFIX_MAX);
        assert!(far.starts_with("10000-01-01T00:00:00.000000000+00:00 stdout"), "{far}");
    }

    #[test]
    fn a_log_that_would_pass_its_size_is_truncated_before_the_record_that_does_not_fit() {
        let mut log = log(&["--log-size-max", "99"]);
        // A record of a line of 5 bytes counts 50, so one fits and a second does not.
        log.write(Stream::Stdout, b"abcd\n", &noon());
        assert_eq!(log.bytes_written(), 50);
        log.write(Stream::Stdout, b"efgh\n", &noon());
        assert_eq!(log.file.restarts, vec![Restart::Truncate]);
        assert_eq!(content(&log), format!("{STAMP} stdout F efgh\n"));
        assert_eq!(log.bytes_written(), 50);
    }

    #[test]
    fn a_record_counts_its_line_plus_forty_five_and_a_partial_one_more() {
        let mut log = log(&[]);
        log.write(Stream::Stdout, b"abcd\n", &noon());
        assert_eq!(log.bytes_written(), 5 + 45);
        log.write(Stream::Stdout, b"xy", &noon());
        assert_eq!(log.bytes_written(), 5 + 45 + 2 + 45 + 1);
    }

    #[test]
    fn a_buffer_that_crosses_the_limit_is_split_between_the_files() {
        let mut log = log(&["--log-size-max", "120"]);
        log.write(Stream::Stdout, b"a\nb\nc\n", &noon());
        assert_eq!(log.file.restarts.len(), 1);
        assert_eq!(content(&log), format!("{STAMP} stdout F c\n"));
        assert_eq!(log.bytes_written(), 2 + 45);
    }

    #[test]
    fn what_was_written_before_the_restart_reaches_the_old_file() {
        let mut log = log(&["--log-rotate", "--log-size-max", "100"]);
        log.write(Stream::Stdout, b"a\nb\nc\n", &noon());
        let joined: Vec<u8> = log.file.backups.concat();
        let old = String::from_utf8(joined).unwrap();
        assert_eq!(old, format!("{STAMP} stdout F a\n{STAMP} stdout F b\n"));
        assert_eq!(content(&log), format!("{STAMP} stdout F c\n"));
    }

    #[test]
    fn a_size_of_zero_or_less_is_no_limit() {
        for size in ["0", "-1"] {
            let mut log = log(&["--log-size-max", size]);
            for _ in 0..50 {
                log.write(Stream::Stdout, b"line\n", &noon());
            }
            assert!(log.file.restarts.is_empty());
        }
    }

    #[test]
    fn a_log_that_starts_full_is_counted_from_its_size() {
        let mut log = K8sLog::new(Memory::default(), 90, &options(&["--log-size-max", "100"]));
        log.write(Stream::Stdout, b"a\n", &noon());
        assert_eq!(log.file.restarts, vec![Restart::Truncate]);
        assert_eq!(log.bytes_written(), 47);
    }

    #[test]
    fn rotation_is_asked_for_with_the_number_of_backups() {
        let mut log = log(&["--log-rotate", "--log-max-files", "4", "--log-size-max", "60"]);
        log.write(Stream::Stdout, b"a\nb\n", &noon());
        assert_eq!(log.file.restarts, vec![Restart::Rotate { max_files: 4 }]);
    }

    #[test]
    fn a_rotation_that_fails_leaves_the_log_and_warns() {
        let mut log = log(&["--log-rotate", "--log-size-max", "60"]);
        log.file.refuse_restart = true;
        log.write(Stream::Stdout, b"a\nb\n", &noon());
        assert_eq!(content(&log), format!("{STAMP} stdout F a\n{STAMP} stdout F b\n"));
        let warnings = log.take_warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("Cannot rotate the log file: no room"), "{warnings:?}");
        assert!(log.take_warnings().is_empty());
    }

    #[test]
    fn a_truncation_that_fails_leaves_the_log_and_warns() {
        let mut log = log(&["--log-size-max", "60"]);
        log.file.refuse_restart = true;
        log.write(Stream::Stdout, b"a\nb\n", &noon());
        assert_eq!(content(&log), format!("{STAMP} stdout F a\n{STAMP} stdout F b\n"));
        assert_eq!(log.take_warnings(), ["Cannot truncate the log file: no room"]);
    }

    #[test]
    fn a_log_that_cannot_be_made_anew_is_tried_after_each_tenth_and_told_of_once() {
        let mut log = log(&["--log-size-max", "4700"]);
        log.file.refuse_restart = true;
        // Each record counts 47: 100 fill the log, and ten are a tenth.
        for _ in 0..141 {
            log.write(Stream::Stdout, b"a\n", &noon());
        }
        assert_eq!(log.file.refused, 5);
        assert_eq!(log.take_warnings(), ["Cannot truncate the log file: no room"]);
        assert_eq!(content(&log).lines().count(), 141);
        // One asked for is told of each time.
        log.reopen();
        log.reopen();
        assert_eq!(log.take_warnings().len(), 2);
        // Once it can be made, the size holds again, and so does the news of
        // the next failure.
        log.file.refuse_restart = false;
        for _ in 0..10 {
            log.write(Stream::Stdout, b"a\n", &noon());
        }
        assert_eq!((log.file.restarts.len(), log.take_warnings().len()), (0, 0));
        log.write(Stream::Stdout, b"a\n", &noon());
        assert_eq!((log.file.restarts.len(), log.bytes_written()), (1, 47));
        log.file.refuse_restart = true;
        for _ in 0..100 {
            log.write(Stream::Stdout, b"a\n", &noon());
        }
        assert_eq!((log.file.refused, log.take_warnings().len()), (8, 1));
    }

    #[test]
    fn a_row_of_writes_that_fail_is_told_of_once() {
        let mut log = log(&[]);
        for refuse in [true, true, false, true, true] {
            log.file.refuse_append = refuse;
            log.write(Stream::Stdout, b"a\n", &noon());
        }
        assert_eq!(log.take_warnings().len(), 2);
        assert_eq!(content(&log).lines().count(), 1);
    }

    #[test]
    fn a_write_that_fails_is_a_warning_and_the_bytes_are_lost() {
        let mut log = log(&[]);
        log.file.refuse_append = true;
        log.write(Stream::Stdout, b"a\n", &noon());
        assert_eq!(
            log.take_warnings(),
            vec![String::from("failed to flush buffer to log: disk full")]
        );
        assert_eq!(log.bytes_written(), 2 + 45);
    }

    #[test]
    fn the_global_limit_stops_the_writing_once_it_is_reached() {
        let mut log = log(&["--log-global-size-max", "100", "--log-size-max", "60"]);
        for _ in 0..10 {
            log.write(Stream::Stdout, b"a\n", &noon());
        }
        // Two records of 47 bytes are 94; the third is written because the
        // total was not yet 100 when it started, the fourth is not.
        assert_eq!(log.total, 141);
        assert_eq!(content(&log).matches("stdout F a\n").count(), 1);
        assert_eq!(log.file.restarts.len(), 2);
    }

    #[test]
    fn the_ctl_fifos_reopen_starts_a_new_file_and_counts_from_zero() {
        let mut log = log(&[]);
        log.write(Stream::Stdout, b"a\n", &noon());
        log.reopen();
        assert_eq!(log.bytes_written(), 0);
        assert_eq!(log.file.restarts, vec![Restart::Truncate]);
        assert_eq!(log.total, 47);
    }

    #[test]
    fn a_rotation_moves_each_backup_up_then_the_log_then_the_new_file() {
        let plan = rotation_plan("/var/log/c.log", 3);
        let shifts: Vec<(&str, &str)> =
            plan.shifts.iter().map(|(from, to)| (from.as_str(), to.as_str())).collect();
        assert_eq!(
            shifts,
            vec![
                ("/var/log/c.log.2", "/var/log/c.log.3"),
                ("/var/log/c.log.1", "/var/log/c.log.2")
            ]
        );
        assert_eq!(plan.retire, (String::from("/var/log/c.log"), String::from("/var/log/c.log.1")));
        assert_eq!(
            plan.install,
            (String::from("/var/log/c.log.new"), String::from("/var/log/c.log"))
        );
    }

    #[test]
    fn one_backup_still_moves_dot_one_to_dot_two() {
        let plan = rotation_plan("l", 1);
        assert_eq!(plan.shifts, vec![(String::from("l.1"), String::from("l.2"))]);
        assert_eq!(rotation_plan("l", 0).shifts, plan.shifts);
    }

    #[test]
    fn the_stream_bytes_and_names_are_podmans() {
        assert_eq!(Stream::Stdout.byte(), 2);
        assert_eq!(Stream::Stderr.byte(), 3);
        assert_eq!(Stream::from_byte(3), Some(Stream::Stderr));
        assert_eq!(Stream::from_byte(1), None);
    }
}
