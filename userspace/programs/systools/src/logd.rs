// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! logd(8): keeps the system's log (ADR 0210).
//!
//! The kernel log is the one place everything is written to: the kernel's
//! own records, the lines programs write to it, and the lines of the
//! services' output, which Spark copies there after each service's name.
//! logd reads every record from `/devices/kmsg` as it comes, and appends
//! it as a line of JSON to the file of its day (in UTC) under
//! `/system/state/log`, so the log outlives the kernel's ring and the
//! boot. A record of Spark's process, number 1, whose text starts with a
//! name and `: ` is that service's line: the kernel sets the process, so
//! no other program can pass its lines off as a service's.
//!
//! Programs read the log through logd, never from the files: log(1)
//! sends a request, a line of JSON, to `/system/live/log/query` and
//! reads the records that match, a line of JSON each, until logd closes
//! the connection, or for as long as it follows the log.
//!
//! Started again, logd goes on from the last record of this boot it kept,
//! so no record is kept twice; a record the kernel's ring lost before
//! logd read it is counted in a record of logd's own.
//!
//! A security event, a record of the authpriv or auth facility that the
//! kernel or Spark wrote (a service's line with `<86>` in front, ADR
//! 0211), is kept in the audit log too, in files of its own under
//! `audit`, which logd keeps for longer. logd trims both (logtrim(8)).

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sysapi::net::receive_now;
use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Caught};

use crate::args::{Arg, Args};
use crate::logtrim::{Limits, Policy, Trimmed};
use crate::util::{self, Fail, fail};
use crate::wake::{Poke, Wake};
use crate::{df, dmesg, logtrim, proc, sys};

/// Where the log is kept.
pub const DIRECTORY: &str = "/system/state/log";
/// Where logd answers requests.
pub const QUERY: &str = "/system/live/log/query";
/// The directory of the audit log, in the log's.
pub const AUDIT: &str = "audit";
/// The boot's number, made by the first logd of each boot.
const BOOT_FILE: &str = "/system/live/log/boot";
/// The name of the day file logd writes to, for a logd started again to
/// find where it left off.
const WRITING: &str = "/system/live/log/writing";
/// Where the kernel log is read.
const KMSG: &str = "/devices/kmsg";
/// Spark's process, whose lines name the services.
const SPARK: u64 = 1;
/// How long written records wait, at most, before they are flushed to
/// the disk.
const SYNC_AFTER: Duration = Duration::from_secs(5);
/// The most requests answered at once; more are refused, so that their
/// threads fit in logd's memory.
const CLIENTS_MAX: usize = 32;
/// A day, in nanoseconds.
const DAY_NS: u64 = 86_400 * 1_000_000_000;
/// How much logd writes between two trims, at most.
const TRIM_AFTER: u64 = 64 << 20;
/// The facilities of security events: auth and authpriv.
const AUTH: u8 = 4;
const AUTHPRIV: u8 = 10;

/// One record of the log, as a line of a day's file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// When it was made: RFC 3339, in UTC, to the microsecond.
    pub time: String,
    /// The boot it was made in.
    pub boot: String,
    /// Its number in the kernel's sequence of that boot.
    pub seq: u64,
    /// error, warning, info or debug.
    pub level: String,
    /// kernel, service or program.
    pub from: String,
    /// The service's name, or the program's; `kernel` for the kernel's.
    pub name: String,
    /// The process of the program that wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<u64>,
    /// The user that program acted for, as the kernel gave it: a user
    /// who is not root reads only the records of their own programs
    /// (ADR 0252).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<u32>,
    /// Whether it is a security event, kept in the audit log too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub audit: bool,
    /// What it says.
    pub text: String,
}

impl Record {
    /// The record of kernel log line `line` of boot `boot`, which started
    /// at `boot_ns` since the epoch.
    fn of(line: &dmesg::Line, boot: &str, boot_ns: u64) -> Record {
        let level = match line.level {
            0..=3 => "error",
            4 => "warning",
            7 => "debug",
            _ => "info",
        };
        let (from, name, process, user, text) = match line.process {
            // Spark's line: `name: text`, a service's or Spark's own.
            Some(SPARK) => {
                let text = after_stamp(&line.text);
                match text.split_once(": ") {
                    Some((name, rest)) if is_name(name) => {
                        ("service", name.to_string(), None, None, rest.to_string())
                    }
                    _ => ("service", "spark".to_string(), None, None, text.to_string()),
                }
            }
            Some(process) => {
                let (name, text) = stamp(&line.text);
                ("program", name.to_string(), Some(process), line.user, text.to_string())
            }
            None => ("kernel", "kernel".to_string(), None, None, line.text.clone()),
        };
        // The kernel's and Spark's; any other program's is a claim.
        let audit = matches!(line.facility, AUTH | AUTHPRIV)
            && line.process.is_none_or(|process| process == SPARK);
        Record {
            time: rfc3339(boot_ns + line.usec * 1000),
            boot: boot.to_string(),
            seq: line.seq,
            level: level.to_string(),
            from: from.to_string(),
            name,
            process,
            user,
            audit,
            text,
        }
    }

    /// A record of logd's own: a security event if `audit`.
    fn own(text: String, boot: &str, seq: u64, level: &str, audit: bool) -> Record {
        Record {
            time: rfc3339(util::now_ns()),
            boot: boot.to_string(),
            seq,
            level: level.to_string(),
            from: "service".to_string(),
            name: "logd".to_string(),
            process: None,
            user: None,
            audit,
            text,
        }
    }

    /// Its time, in nanoseconds since the epoch.
    pub fn time_ns(&self) -> u64 {
        parse_rfc3339(&self.time).unwrap_or(0)
    }

    /// Its level's number: 3 for errors to 7 for debugging.
    pub fn level_number(&self) -> u8 {
        level_number(&self.level).unwrap_or(6)
    }
}

/// A level's number by its name or syslog(3)'s: error 3, warning 4,
/// info 6, debug 7, and the names syslog(3) has besides.
pub fn level_number(name: &str) -> Option<u8> {
    Some(match name {
        "emerg" | "emergency" | "0" => 0,
        "alert" | "1" => 1,
        "crit" | "critical" | "2" => 2,
        "err" | "error" | "3" => 3,
        "warn" | "warning" | "4" => 4,
        "notice" | "5" => 5,
        "info" | "6" => 6,
        "debug" | "7" => 7,
        _ => return None,
    })
}

/// Whether `name` can be a service's: what Spark accepts for a service
/// file's name, without blanks or `:`.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@'))
}

/// Whether `text`, a line of Spark's, names service `name` as a word,
/// not as part of a longer name: "started nginx (...)", "nginx's health
/// check", "it requires nginx, which ...", but not "nginx2". `log -s`
/// takes these lines too, as journalctl's `-u` takes systemd's about a
/// unit (ADR 0471).
fn names_service(text: &str, name: &str) -> bool {
    let bytes = text.as_bytes();
    let part = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@');
    text.match_indices(name).any(|(at, _)| {
        let end = at + name.len();
        let before = at == 0 || !part(bytes[at - 1]);
        // A full stop ends a sentence; one between letters is the name's.
        let after = match bytes.get(end) {
            None => true,
            Some(b'.') => bytes.get(end + 1).is_none_or(|&b| !part(b)),
            Some(&b) => !part(b),
        };
        before && after
    })
}

/// The text of a program's line after the kernel's `name[thread]: `.
fn after_stamp(text: &str) -> &str {
    stamp(text).1
}

/// The name the kernel put before a program's line, `name[thread]: ` from
/// the kernel log capability or `name: ` from `/devices/kmsg`, and the
/// text after it.
fn stamp(text: &str) -> (&str, &str) {
    match text.split_once(": ") {
        Some((head, rest)) => match head.split_once('[') {
            Some((name, thread)) if thread.ends_with(']') => (name, rest),
            _ => (head, rest),
        },
        None => ("?", text),
    }
}

/// The civil date of `days` since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`).
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Days since 1970-01-01 of a civil date (`days_from_civil`).
pub fn days(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `ns` since the epoch as RFC 3339 in UTC, to the microsecond.
pub fn rfc3339(ns: u64) -> String {
    let secs = (ns / 1_000_000_000) as i64;
    let (year, month, day) = civil(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        ns % 1_000_000_000 / 1000
    )
}

/// Nanoseconds since the epoch of an RFC 3339 time in UTC, as
/// [`rfc3339`] writes it.
pub fn parse_rfc3339(text: &str) -> Option<u64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date = date.splitn(3, '-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: u32 = date.next()?.parse().ok()?;
    let day: u32 = date.next()?.parse().ok()?;
    let (time, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut time = time.splitn(3, ':');
    let h: u64 = time.next()?.parse().ok()?;
    let m: u64 = time.next()?.parse().ok()?;
    let s: u64 = time.next()?.parse().ok()?;
    let digits = fraction.len().min(9);
    let fraction: u64 = fraction.get(..digits)?.parse().ok()?;
    let ns = fraction * 10u64.pow(9 - digits as u32);
    let days = u64::try_from(days(year, month, day)).ok()?;
    Some(((days * 86_400 + h * 3600 + m * 60 + s) * 1_000_000_000) + ns)
}

/// The name of the file of the day `ns` since the epoch falls on.
pub fn day_file(ns: u64) -> String {
    let (year, month, day) = civil((ns / 1_000_000_000 / 86_400) as i64);
    format!("{year:04}-{month:02}-{day:02}.jsonl")
}

/// The log's day files in `dir`, oldest first.
pub fn day_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(is_day_file))
        .collect();
    files.sort();
    files
}

/// This boot's number: the one logd made at its first start since boot,
/// or a new one, 16 random bytes in hexadecimal.
fn boot_number() -> io::Result<String> {
    if let Ok(text) = fs::read_to_string(BOOT_FILE) {
        let text = text.trim();
        if text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(text.to_string());
        }
    }
    let mut bytes = [0u8; 16];
    File::open("/devices/urandom")?.read_exact(&mut bytes)?;
    let number = bytes.iter().fold(String::new(), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    });
    fs::write(BOOT_FILE, format!("{number}\n"))?;
    Ok(number)
}

/// Whether `name` is a day file's: `YYYY-MM-DD.jsonl`.
pub fn is_day_file(name: &str) -> bool {
    name.len() == 16
        && name.as_bytes()[10..] == *b".jsonl"
        && name[..10].bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// The sequence number of the last record of boot `boot` the log in `dir`
/// keeps: the last of this boot's lines in day file `name`, the one a
/// logd of this boot wrote to last, which `WRITING` names.
fn last_kept(dir: &Path, name: &str, boot: &str) -> Option<u64> {
    if !is_day_file(name) {
        return None;
    }
    let mut file = File::open(dir.join(name)).ok()?;
    // Read back from the end, a piece at a time: the record looked for
    // is almost always the last line.
    let mut end = file.metadata().ok()?.len();
    let mut carried: Vec<u8> = Vec::new();
    while end > 0 {
        let start = end.saturating_sub(64 * 1024);
        let mut piece = vec![0u8; (end - start) as usize];
        file.seek(SeekFrom::Start(start)).ok()?;
        file.read_exact(&mut piece).ok()?;
        piece.extend_from_slice(&carried);
        // The piece's first line may have begun before it.
        let whole = match start {
            0 => 0,
            _ => piece.iter().position(|&b| b == b'\n').map_or(piece.len(), |at| at + 1),
        };
        for line in piece[whole..].split(|&b| b == b'\n').rev() {
            if let Ok(record) = serde_json::from_slice::<Record>(line)
                && record.boot == boot
            {
                return Some(record.seq);
            }
        }
        carried = piece[..whole].to_vec();
        end = start;
    }
    None
}

/// What the writer and the requests share: how many records were written,
/// which followers wait on.
struct Shared {
    written: Mutex<u64>,
    changed: Condvar,
}

/// Set by SIGTERM: logd flushes what it wrote and ends.
static STOP: Caught = Caught::new();
/// Set by SIGHUP: logd reads its settings again and trims.
static RELOAD: Caught = Caught::new();

/// A day file being appended to.
#[derive(Default)]
struct Day {
    name: String,
    file: Option<File>,
}

impl Day {
    /// Appends `line` to the file of day `name` in `dir`; returns whether
    /// it began writing to that file.
    fn append(&mut self, dir: &Path, name: &str, line: &[u8]) -> io::Result<bool> {
        let begun = self.file.is_none() || self.name != name;
        if begun {
            if let Some(file) = self.file.take() {
                let _ = file.sync_data();
            }
            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .mode(0o640)
                .open(dir.join(name))?;
            // A line a logd that ended was writing is ended, so that the
            // next one stands on its own.
            let len = file.metadata()?.len();
            if len > 0 {
                let mut last = [0u8; 1];
                file.seek(SeekFrom::Start(len - 1))?;
                file.read_exact(&mut last)?;
                if last[0] != b'\n' {
                    file.write_all(b"\n")?;
                }
            }
            self.file = Some(file);
            self.name = name.to_string();
        }
        if let Some(file) = self.file.as_mut() {
            file.write_all(line)?;
        }
        Ok(begun)
    }

    fn sync(&self) {
        if let Some(file) = &self.file {
            let _ = file.sync_data();
        }
    }
}

/// The day files records are appended to: the log's, and the audit log's
/// for security events.
struct Writer {
    dir: PathBuf,
    log: Day,
    audit: Day,
    /// When the first record not flushed to the disk yet was written.
    dirty: Option<Instant>,
    /// What was written since the last trim, in bytes.
    since_trim: u64,
}

impl Writer {
    fn new(dir: PathBuf) -> Writer {
        Writer { dir, log: Day::default(), audit: Day::default(), dirty: None, since_trim: 0 }
    }

    /// Appends `record` to the file of its day, and a security event to
    /// the audit log's first: a logd that ends between keeps it twice
    /// rather than not at all. Returns whether it began another day's
    /// file of the log.
    fn append(&mut self, record: &Record) -> io::Result<bool> {
        let name = day_file(record.time_ns());
        let mut line = serde_json::to_string(record).map_err(io::Error::other)?;
        line.push('\n');
        if record.audit {
            self.audit.append(&self.dir.join(AUDIT), &name, line.as_bytes())?;
        }
        let begun = self.log.append(&self.dir, &name, line.as_bytes())?;
        if begun {
            let _ = fs::write(WRITING, format!("{name}\n"));
        }
        self.dirty.get_or_insert_with(Instant::now);
        self.since_trim += line.len() as u64;
        Ok(begun)
    }

    /// Flushes what was written to the disk.
    fn sync(&mut self) {
        if self.dirty.take().is_some() {
            self.log.sync();
            self.audit.sync();
        }
    }

    /// Flushes what was written to the disk if the first of it has waited
    /// long enough.
    fn sync_due(&mut self) {
        if self.dirty.is_some_and(|since| since.elapsed() >= SYNC_AFTER) {
            self.sync();
        }
    }

    /// How long until [`Writer::sync_due`] has something to flush; None
    /// when all that was written is on the disk.
    fn sync_wait(&self) -> Option<Duration> {
        self.dirty.map(|since| SYNC_AFTER.saturating_sub(since.elapsed()))
    }

    /// Removes the day files `policy` has no room for, or only says which
    /// if `dry_run`, never the ones being written. A removal is a security
    /// event, saying `why`.
    fn trim(&mut self, policy: &Policy, dry_run: bool, why: &str) -> Trimmed {
        if !dry_run {
            self.since_trim = 0;
        }
        let audit_dir = self.dir.join(AUDIT);
        let list = |dir: &Path| -> Vec<(String, u64)> {
            day_files(dir)
                .iter()
                .filter_map(|path| {
                    let name = path.file_name()?.to_str()?.to_string();
                    Some((name, fs::metadata(path).ok()?.len()))
                })
                .collect()
        };
        let (log, audit) = (list(&self.dir), list(&audit_dir));
        let total: u64 = log.iter().chain(&audit).map(|f| f.1).sum();
        let today = (util::now_ns() / DAY_NS) as i64;
        let writing = [self.log.name.as_str(), self.audit.name.as_str()];
        let mut trimmed = Trimmed::default();
        for (name, bytes) in logtrim::plan(&log, &audit, today, policy, &writing) {
            if dry_run || fs::remove_file(self.dir.join(&name)).is_ok() {
                trimmed.files.push(name);
                trimmed.bytes += bytes;
            }
        }
        trimmed.left = total - trimmed.bytes;
        if !dry_run && !trimmed.files.is_empty() {
            // Through Spark, as logd's line: a security event of a
            // service, with its place in the kernel's sequence.
            eprintln!(
                "<86>logd: trimmed the log {why}: removed {} ({}), {} to {}",
                plural(trimmed.files.len(), "day file"),
                util::human(trimmed.bytes, false),
                trimmed.files[0],
                trimmed.files[trimmed.files.len() - 1],
            );
        }
        trimmed
    }
}

/// `n` things, as English says it.
fn plural(n: usize, thing: &str) -> String {
    if n == 1 { format!("1 {thing}") } else { format!("{n} {thing}s") }
}

/// A trim a request asks for: by `policy` (the settings' when None), or
/// only what it would remove; and where to send the answer.
struct TrimAsk {
    policy: Option<Policy>,
    dry_run: bool,
    by: u64,
    answer: mpsc::Sender<Trimmed>,
}

/// The policy `limits` set for the log in `dir`.
fn settings_policy(limits: &Limits, dir: &Path) -> Policy {
    let size = df::statvfs(dir.as_os_str()).map_or(0, |space| space.size);
    let days = |days: u64| (days > 0).then_some(days);
    Policy {
        days: days(limits.keep_days),
        audit_days: days(limits.audit_keep_days),
        cap: limits.cap(size),
        log_cap: 0,
    }
}

/// The limits the settings file sets, saying what is wrong in it.
fn read_limits() -> Limits {
    let (limits, wrong) = Limits::read();
    for wrong in wrong {
        eprintln!("<4>logd: {wrong}");
    }
    limits
}

/// logd(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let mut dir = PathBuf::from(DIRECTORY);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "directory" => dir = PathBuf::from(args.value()?),
            other => return Err(args.unknown(&other)),
        }
    }
    // A reader that goes away must not end logd: the write to it fails
    // instead.
    let _ = signal::ignore(libc::SIGPIPE);
    let wake = Wake::on_each(&[&STOP, &RELOAD]).map_err(|e| util::failed(&"a pipe", e))?;
    let poke = wake.poke().map_err(|e| util::failed(&"a pipe", e))?;
    for (number, caught) in [(libc::SIGTERM, &STOP), (libc::SIGHUP, &RELOAD)] {
        let _ = signal::catch(number, caught, 0);
    }
    let query_dir = Path::new(QUERY).parent().unwrap_or(Path::new("/"));
    for path in [dir.as_path(), &dir.join(AUDIT), query_dir] {
        fs::create_dir_all(path).map_err(|e| util::failed(&path.display(), e))?;
    }
    let boot = boot_number().map_err(|e| util::failed(&BOOT_FILE, e))?;
    let boot_ns = proc::stat().map_or(0, |s| s.boot_time_ns);
    let mut kmsg = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(KMSG)
        .map_err(|e| util::failed(&KMSG, e))?;
    // None at logd's first start since boot.
    let after =
        fs::read_to_string(WRITING).ok().and_then(|name| last_kept(&dir, name.trim(), &boot));

    let _ = fs::remove_file(QUERY);
    let listener = UnixListener::bind(QUERY).map_err(|e| util::failed(&QUERY, e))?;
    // Everyone may ask: logd answers each user with what they may read.
    if let Err(e) = fs::set_permissions(QUERY, fs::Permissions::from_mode(0o666)) {
        eprintln!("logd: {QUERY}: only root can ask: {}", util::strip_os_error(&e));
    }
    let shared = Arc::new(Shared { written: Mutex::new(0), changed: Condvar::new() });
    let (trims, asked) = mpsc::channel();
    let answering = Answering { dir: dir.clone(), boot: boot.clone(), boot_ns, trims, poke };
    {
        let shared = shared.clone();
        let answering = Arc::new(answering);
        thread::spawn(move || {
            static CLIENTS: AtomicUsize = AtomicUsize::new(0);
            for mut stream in listener.incoming().flatten() {
                if CLIENTS.fetch_add(1, Ordering::AcqRel) >= CLIENTS_MAX {
                    CLIENTS.fetch_sub(1, Ordering::AcqRel);
                    let _ = refuse(&mut stream, "logd is busy; try again".into());
                    continue;
                }
                let (shared, answering) = (shared.clone(), answering.clone());
                // Small stacks: an answer reads a line at a time.
                let spawned = thread::Builder::new().stack_size(256 * 1024).spawn(move || {
                    serve(&stream, &shared, &answering);
                    CLIENTS.fetch_sub(1, Ordering::AcqRel);
                });
                if spawned.is_err() {
                    CLIENTS.fetch_sub(1, Ordering::AcqRel);
                }
            }
        });
    }
    match after {
        Some(seq) => eprintln!("logd: keeping the log in {}, after record {seq}", dir.display()),
        None => eprintln!("logd: keeping the log in {}", dir.display()),
    }

    let mut limits = read_limits();
    let mut writer = Writer::new(dir);
    writer.trim(&settings_policy(&limits, &writer.dir), false, "as its settings say");
    let mut buffer = vec![0u8; 4096];
    let mut next = after.map_or(0, |seq| seq + 1);
    let mut failing = false;
    loop {
        if STOP.is_set() {
            writer.sync();
            return Ok(0);
        }
        if RELOAD.take() {
            limits = read_limits();
            writer.trim(&settings_policy(&limits, &writer.dir), false, "as its settings say");
        }
        while let Ok(ask) = asked.try_recv() {
            let TrimAsk { policy, dry_run, by, answer } = ask;
            let (policy, why) = match policy {
                Some(policy) => (policy, format!("to the limits process {by} asked for")),
                None => (
                    settings_policy(&limits, &writer.dir),
                    format!("as its settings say, asked by process {by}"),
                ),
            };
            let _ = answer.send(writer.trim(&policy, dry_run, &why));
        }
        match kmsg.read(&mut buffer) {
            Ok(0) => {
                wait_for_work(&kmsg, &wake, writer.sync_wait());
                writer.sync_due();
            }
            Ok(n) => {
                let Some(line) = dmesg::parse(&buffer[..n]) else { continue };
                if line.seq < next {
                    continue;
                }
                let mut records = Vec::with_capacity(2);
                if line.seq > next {
                    // Numbered as the last one lost, so that a logd started
                    // again goes on from the record after them. Lost records
                    // can be security events: so is this.
                    let text = format!(
                        "{} records of the kernel log were lost before logd read them",
                        line.seq - next
                    );
                    records.push(Record::own(text, &boot, line.seq - 1, "warning", true));
                }
                records.push(Record::of(&line, &boot, boot_ns));
                next = line.seq + 1;
                let mut begun = false;
                for record in &records {
                    match writer.append(record) {
                        Ok(new_day) => {
                            begun |= new_day;
                            failing = false;
                        }
                        Err(err) => {
                            // Said once, not for each record: what logd says
                            // comes back to it as a record.
                            if !failing {
                                eprintln!(
                                    "<3>logd: cannot write to {}: {err}",
                                    writer.dir.display()
                                );
                            }
                            failing = true;
                            writer.log.file = None;
                            writer.audit.file = None;
                        }
                    }
                }
                if failing {
                    continue;
                }
                *shared.written.lock().unwrap_or_else(PoisonError::into_inner) += 1;
                shared.changed.notify_all();
                writer.sync_due();
                // A day begins, or much was written: room is made.
                if begun || writer.since_trim >= TRIM_AFTER {
                    writer.trim(
                        &settings_policy(&limits, &writer.dir),
                        false,
                        "as its settings say",
                    );
                }
            }
            // Records were lost from the ring; the next one read shows
            // how many.
            Err(e) if e.raw_os_error() == Some(libc::EPIPE) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                wait_for_work(&kmsg, &wake, writer.sync_wait());
                writer.sync_due();
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(util::failed(&KMSG, e)),
        }
    }
}

/// Waits for the kernel's log `kmsg` to have a record, for `wake` (a
/// signal, or a trim that was asked for), or for `time` to pass: none
/// waits for as long as the others take, which is what a logd with all it
/// wrote on the disk does.
fn wait_for_work(kmsg: &File, wake: &Wake, time: Option<Duration>) {
    let mut fds = [PollFd::new(kmsg.as_fd(), libc::POLLIN), PollFd::new(wake.fd(), libc::POLLIN)];
    // A wait that failed is as one that ended: the writer looks at
    // everything again.
    let polled = poll::poll(&mut fds, time);
    wake.after(&polled, fds[1].revents());
}

/// What metricsd's lines of the BMC's event log start with (ADR 0661).
/// The source `bmc` is these. A line is `BMC event log, record ID, WHEN:
/// WHAT`: the record's number in the BMC's log, when the BMC logged it
/// (RFC 3339 in UTC, `start +HH:MM:SS` when its clock was not set, or `no
/// time`), and what happened. The console reads the three back.
pub const BMC_LINE: &str = "BMC event log, record ";

/// The starts of the kernel's lines of hardware errors, the source
/// `hardware` with its PCIe lines ([`is_pcie_error`]): the errors the
/// firmware reports (`Hardware error: ...` and `Hardware error before
/// this boot: ...`, ADR 0662), the machine-check banks' errors, the
/// pages they retire, and the start and end of a storm of corrected
/// errors (`Machine check: CPU 3 bank 7: ...`).
const HARDWARE_LINES: [&str; 5] = [
    "Hardware error",
    "Machine check: CPU ",
    "Machine check: the page ",
    "Machine check: a storm ",
    "Machine check: the storm ",
];

/// A source of records that is neither a service nor the kernel as a
/// whole, which log(1)'s `--source` names (ADR 0667).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The BMC's event log, as metricsd logs each new entry.
    Bmc,
    /// The kernel's lines of hardware errors: machine checks, the
    /// firmware's error records, and PCIe errors.
    Hardware,
}

impl Source {
    /// The sources.
    pub const ALL: [Source; 2] = [Source::Bmc, Source::Hardware];

    /// Their names, as `--source` takes them, in the same order.
    pub const NAMES: [&str; 2] = ["bmc", "hardware"];

    /// The source named `name`.
    pub fn named(name: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|source| source.name() == name)
    }

    /// Its name, as `--source` takes it.
    pub fn name(self) -> &'static str {
        match self {
            Source::Bmc => "bmc",
            Source::Hardware => "hardware",
        }
    }

    /// The source `record` is one of, if any.
    pub fn of(record: &Record) -> Option<Source> {
        Source::ALL.into_iter().find(|source| source.has(record))
    }

    /// Whether `record` is one of the source's.
    pub fn has(self, record: &Record) -> bool {
        match self {
            Source::Bmc => {
                record.from == "service"
                    && record.name == "metricsd"
                    && record.text.starts_with(BMC_LINE)
            }
            Source::Hardware => {
                record.from == "kernel"
                    && (HARDWARE_LINES.iter().any(|start| record.text.starts_with(start))
                        || is_pcie_error(&record.text))
            }
        }
    }
}

/// Whether `text` is one of the kernel's lines of a PCIe error (ADR
/// 0663): `PCIe: ` and then a function's address (`0000:3b:00.0 (8086:1572)
/// corrected error: ...`, `0000:3a:00.0 contained an error below it ...`),
/// the link that was reset after one (`the link of 0000:3a:00.0 was reset
/// ...`) or a count of what was left out (`4 more errors of 0000:3b:00.0
/// ...`, `4 more lines about 0000:3a:00.0 ...`), and not the lines that
/// say how the errors are read.
fn is_pcie_error(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("PCIe: ") else { return false };
    let rest = rest.strip_prefix("the link of ").unwrap_or(rest);
    let word = rest.split(' ').next().unwrap_or("");
    let is_address = || {
        let mut parts = word.split([':', '.']);
        let mut part = |len: usize| {
            parts.next().is_some_and(|p| p.len() == len && p.bytes().all(|b| b.is_ascii_hexdigit()))
        };
        part(4) && part(2) && part(2) && part(1) && parts.next().is_none()
    };
    let is_left_out = || {
        !word.is_empty()
            && word.bytes().all(|b| b.is_ascii_digit())
            && [" more errors of ", " more lines about "]
                .iter()
                .any(|what| rest[word.len()..].starts_with(what))
    };
    is_address() || is_left_out()
}

/// A request to logd, as log(1) sends it: a line of JSON.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    /// What it asks for: `records` (the default), `boots`, `usage` or
    /// `trim`.
    pub ask: String,
    /// The audit log's records, not the log's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub audit: bool,
    /// The boots: `all`, or the number of one, or how far back from this
    /// one (`0`, `-1`); this boot when empty.
    pub boot: String,
    /// Only these services, and the records of `names`.
    pub services: Vec<String>,
    /// Only these services or programs, by name (a program's is the name
    /// it gave its thread), and the records of `services`.
    pub names: Vec<String>,
    /// Only the kernel's own records.
    pub kernel: bool,
    /// Only the records of one source that is neither a service nor the
    /// kernel as a whole (ADR 0667).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// Only records of this level or a more urgent one (its number).
    pub level: Option<u8>,
    /// Only records made at or after this time (nanoseconds since the epoch).
    pub since: Option<u64>,
    /// Only records made before this time.
    pub until: Option<u64>,
    /// Only records whose text an extended regular expression matches,
    /// ignoring case unless it has a capital letter, as journalctl's
    /// `--grep` does.
    pub grep: Option<String>,
    /// Only the last this many.
    pub lines: Option<usize>,
    /// Then new records as they come, until the connection closes.
    pub follow: bool,
    /// For `trim`: keep the log's records of this many days, and no more
    /// than these bytes of the log; the settings' limits without either.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_days: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_bytes: Option<u64>,
    /// For `trim`: only say what would be removed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
}

/// What logd answers a request with when it cannot: a line of JSON.
#[derive(Serialize, Deserialize)]
pub struct Refusal {
    pub error: String,
}

/// A boot the log keeps records of, for `log --list-boots`.
#[derive(Serialize, Deserialize)]
pub struct Boot {
    pub boot: String,
    pub first: String,
    pub last: String,
    pub records: u64,
}

/// How much the log takes, for `log --disk-usage`: the audit log's
/// among it.
#[derive(Serialize, Deserialize)]
pub struct Usage {
    pub bytes: u64,
    pub files: u64,
    #[serde(default)]
    pub audit_bytes: u64,
}

/// What every request is answered from.
struct Answering {
    dir: PathBuf,
    boot: String,
    /// When this boot started, in nanoseconds since the epoch.
    boot_ns: u64,
    /// Where trims are asked of the writer, which makes them.
    trims: mpsc::Sender<TrimAsk>,
    /// Wakes the writer, which waits for the kernel's log, to take an
    /// ask.
    poke: Poke,
}

/// Sends `error` as the answer.
fn refuse(out: &mut impl Write, error: String) -> io::Result<()> {
    let mut line = serde_json::to_vec(&Refusal { error }).map_err(io::Error::other)?;
    line.push(b'\n');
    out.write_all(&line)?;
    out.flush()
}

/// Answers the request on `stream`.
fn serve(stream: &UnixStream, shared: &Shared, answering: &Answering) {
    let mut line = String::new();
    // A request is one short line; one that never ends is cut off.
    if BufReader::new(stream.take(64 * 1024)).read_line(&mut line).is_err() {
        return;
    }
    let mut out = io::BufWriter::new(stream);
    let request: Request = match serde_json::from_str(line.trim()) {
        Ok(request) => request,
        Err(err) => {
            let _ = refuse(&mut out, format!("not a request: {err}"));
            return;
        }
    };
    // Root reads every record; anyone else only their own programs',
    // and neither the audit log nor what the log takes (ADR 0252).
    let reader = peer_user(stream);
    let answered = match request.ask.as_str() {
        "" | "records" if request.audit && reader != 0 => Err(for_administrators("the audit log")),
        "" | "records" => records(&mut out, &request, reader, shared, answering),
        "boots" => boots(&mut out, &answering.dir),
        "usage" if reader != 0 => Err(for_administrators("the log's size")),
        "usage" => usage(&mut out, &answering.dir),
        "trim" if reader != 0 => Err(for_administrators("trimming the log")),
        "trim" => trim(&mut out, &request, stream, answering),
        other => Err(Answer::Refused(format!("logd does not know '{other}'"))),
    };
    match answered {
        Ok(()) => {
            let _ = out.flush();
        }
        Err(Answer::Refused(error)) => {
            let _ = refuse(&mut out, error);
        }
        Err(Answer::Gone) => {}
    }
}

/// The user the process at the other end of `stream` acts for, as the
/// kernel gives it; a user no one is if it cannot say.
fn peer_user(stream: &UnixStream) -> u32 {
    let slot = sys::slot_of(stream.as_raw_fd());
    radix_abi::file::socket_state(&sys::SYS, slot).map_or(u32::MAX, |state| state.user)
}

/// The refusal of what only root may ask, saying how an administrator
/// asks for it.
fn for_administrators(what: &str) -> Answer {
    Answer::Refused(format!("{what} is for administrators: run it with elevate"))
}

/// Why a request was not answered in full.
enum Answer {
    /// It cannot be: the reason.
    Refused(String),
    /// The asker went away.
    Gone,
}

impl From<io::Error> for Answer {
    fn from(_: io::Error) -> Answer {
        Answer::Gone
    }
}

/// Calls `f` with each record of the day files `files`, in order, from
/// `start` bytes into the first; returns the file read last and where its
/// last whole line ends, for a follower to go on from.
fn each_record(
    files: &[PathBuf],
    start: u64,
    mut f: impl FnMut(Record) -> Result<(), Answer>,
) -> Result<Option<(PathBuf, u64)>, Answer> {
    let mut end = None;
    for (i, path) in files.iter().enumerate() {
        let Ok(mut file) = File::open(path) else { continue };
        let mut offset = if i == 0 { start } else { 0 };
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::new(file);
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line)?;
            // A line still being written is read once it is whole.
            if n == 0 || !line.ends_with('\n') {
                break;
            }
            offset += n as u64;
            if let Ok(record) = serde_json::from_str::<Record>(&line) {
                f(record)?;
            }
        }
        end = Some((path.clone(), offset));
    }
    Ok(end)
}

/// The boots the log in `dir` keeps, oldest first: each one's number,
/// first and last record and count.
fn list_boots(dir: &Path) -> Result<Vec<Boot>, Answer> {
    let mut boots: Vec<Boot> = Vec::new();
    each_record(&day_files(dir), 0, |record| {
        match boots.iter_mut().find(|b| b.boot == record.boot) {
            Some(boot) => {
                boot.last = record.time;
                boot.records += 1;
            }
            None => boots.push(Boot {
                boot: record.boot,
                first: record.time.clone(),
                last: record.time,
                records: 1,
            }),
        }
        Ok(())
    })?;
    boots.sort_by(|a, b| a.first.cmp(&b.first));
    Ok(boots)
}

/// The boot a request's `boot` names, or None for all of them.
fn which_boot(request: &Request, answering: &Answering) -> Result<Option<String>, Answer> {
    match request.boot.as_str() {
        "" | "0" => Ok(Some(answering.boot.clone())),
        "all" => Ok(None),
        offset if offset.starts_with('-') => {
            let back: usize = offset[1..]
                .parse()
                .map_err(|_| Answer::Refused(format!("'{offset}' is not a boot")))?;
            let boots = list_boots(&answering.dir)?;
            let at = boots.iter().position(|b| b.boot == answering.boot).unwrap_or(boots.len());
            at.checked_sub(back)
                .and_then(|i| boots.get(i))
                .map(|b| Some(b.boot.clone()))
                .ok_or_else(|| Answer::Refused(format!("the log keeps no boot {offset}")))
        }
        number if number.len() == 32 && number.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(Some(number.to_ascii_lowercase()))
        }
        other => Err(Answer::Refused(format!("'{other}' is not a boot"))),
    }
}

/// The directory of the day files `request` reads: the audit log's, or
/// the log's.
fn records_dir(request: &Request, answering: &Answering) -> PathBuf {
    if request.audit { answering.dir.join(AUDIT) } else { answering.dir.clone() }
}

/// The day files that can hold records `request` asks for: from the day
/// of `since`, or the day before this boot's for this boot's records (a
/// clock set back after boot can put them there), to the day of `until`.
fn files_for(request: &Request, boot: Option<&str>, answering: &Answering) -> Vec<PathBuf> {
    let mut from = request.since.map(day_file);
    if boot == Some(answering.boot.as_str()) {
        from = from.max(Some(day_file(answering.boot_ns.saturating_sub(DAY_NS))));
    }
    let to = request.until.map(day_file);
    day_files(&records_dir(request, answering))
        .into_iter()
        .filter(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            from.as_deref().is_none_or(|from| name >= from)
                && to.as_deref().is_none_or(|to| name <= to)
        })
        .collect()
}

/// What a request for records chooses.
struct Choice<'a> {
    request: &'a Request,
    /// The user asking: root's are every record, anyone else's only
    /// those of the programs that acted for them.
    reader: u32,
    /// The boot (None: any).
    boot: Option<String>,
    grep: Option<util::Regex>,
}

impl Choice<'_> {
    /// Whether `record` is one asked for.
    fn wants(&self, record: &Record) -> bool {
        let request = self.request;
        (self.reader == 0 || record.from == "program" && record.user == Some(self.reader))
            && self.boot.as_ref().is_none_or(|b| record.boot == *b)
            && (request.services.is_empty() && request.names.is_empty()
                || record.from == "service" && request.services.contains(&record.name)
                || record.from == "service"
                    && record.name == "spark"
                    && request.services.iter().any(|name| names_service(&record.text, name))
                || request.names.contains(&record.name))
            && (!request.kernel || record.from == "kernel")
            && request.source.is_none_or(|source| source.has(record))
            && request.level.is_none_or(|level| record.level_number() <= level)
            && (request.since.is_none() && request.until.is_none() || {
                let time = record.time_ns();
                request.since.is_none_or(|since| time >= since)
                    && request.until.is_none_or(|until| time < until)
            })
            && self.grep.as_ref().is_none_or(|grep| grep.is_match(&record.text))
    }
}

/// A record as a reader gets it: with the [`Source`] it is one of, so
/// that a reader that shows it need not know each source's lines. The
/// kept files do not hold the source, so a record of an older boot is
/// marked as well.
#[derive(Serialize)]
pub struct Sent<'a> {
    /// The record.
    #[serde(flatten)]
    pub record: &'a Record,
    /// The source it is one of, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

impl<'a> Sent<'a> {
    /// `record`, with its source.
    pub fn of(record: &'a Record) -> Sent<'a> {
        Sent { record, source: Source::of(record) }
    }
}

/// Writes `record` as a line of JSON, with its source.
fn send(out: &mut impl Write, record: &Record) -> Result<(), Answer> {
    serde_json::to_writer(&mut *out, &Sent::of(record)).map_err(|_| Answer::Gone)?;
    out.write_all(b"\n")?;
    Ok(())
}

/// Answers a request for records: those kept, then, to a follower, new
/// ones as they are written.
fn records(
    out: &mut io::BufWriter<&UnixStream>,
    request: &Request,
    reader: u32,
    shared: &Shared,
    answering: &Answering,
) -> Result<(), Answer> {
    let grep = match &request.grep {
        Some(pattern) => {
            let ignore_case = !pattern.chars().any(char::is_uppercase);
            Some(util::Regex::new(pattern, ignore_case).map_err(Answer::Refused)?)
        }
        None => None,
    };
    let choice = Choice { request, reader, boot: which_boot(request, answering)?, grep };
    let files = files_for(request, choice.boot.as_deref(), answering);
    let mut seen = *shared.written.lock().unwrap_or_else(PoisonError::into_inner);
    // For the last few, count them first, then skip the rest: two reads
    // of the files, but no more memory however many are asked for.
    let mut skip = 0;
    if let Some(lines) = request.lines {
        let mut count = 0usize;
        each_record(&files, 0, |record| {
            count += usize::from(choice.wants(&record));
            Ok(())
        })?;
        skip = count.saturating_sub(lines);
    }
    let end = each_record(&files, 0, |record| {
        if choice.wants(&record) {
            if skip > 0 {
                skip -= 1;
            } else {
                send(out, &record)?;
            }
        }
        Ok(())
    })?;
    out.flush()?;
    if !request.follow {
        return Ok(());
    }
    let (mut path, mut offset) = end.unwrap_or_default();
    loop {
        {
            let written = shared.written.lock().unwrap_or_else(PoisonError::into_inner);
            let (written, _) = shared
                .changed
                .wait_timeout_while(written, Duration::from_secs(10), |w| *w == seen)
                .unwrap_or_else(PoisonError::into_inner);
            seen = *written;
        }
        // New records are in the file followed, or in newer ones.
        let newer: Vec<PathBuf> = day_files(&records_dir(request, answering))
            .into_iter()
            .filter(|f| *f >= path)
            .collect();
        let start = if newer.first() == Some(&path) { offset } else { 0 };
        if let Some(end) = each_record(&newer, start, |record| {
            if choice.wants(&record) {
                send(out, &record)?;
            }
            Ok(())
        })? {
            (path, offset) = end;
        }
        out.flush()?;
        // A follower that went away is found by the next write; one that
        // waits long is looked for here.
        if peer_gone(out.get_ref()) {
            return Err(Answer::Gone);
        }
    }
}

/// Whether the other end of `stream` closed it.
fn peer_gone(stream: &UnixStream) -> bool {
    let mut entry = [PollFd::new(stream.as_fd(), libc::POLLIN)];
    if !poll::poll(&mut entry, Some(Duration::ZERO)).is_ok_and(|ready| ready > 0) {
        return false;
    }
    // Readable: the end, or bytes a follower should not have sent, which
    // are dropped.
    let mut byte = [0u8; 64];
    match receive_now(stream, &mut byte) {
        Ok(got) => got == 0,
        Err(error) => error.kind() != io::ErrorKind::WouldBlock,
    }
}

/// Answers a request for the boots the log keeps.
fn boots(out: &mut io::BufWriter<&UnixStream>, dir: &Path) -> Result<(), Answer> {
    for boot in list_boots(dir)? {
        serde_json::to_writer(&mut *out, &boot).map_err(|_| Answer::Gone)?;
        out.write_all(b"\n")?;
    }
    Ok(())
}

/// Answers a request for the space the log takes.
fn usage(out: &mut io::BufWriter<&UnixStream>, dir: &Path) -> Result<(), Answer> {
    let (log, audit) = (day_files(dir), day_files(&dir.join(AUDIT)));
    let bytes = |files: &[PathBuf]| -> u64 {
        files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum()
    };
    let audit_bytes = bytes(&audit);
    let usage = Usage {
        bytes: bytes(&log) + audit_bytes,
        files: (log.len() + audit.len()) as u64,
        audit_bytes,
    };
    serde_json::to_writer(&mut *out, &usage).map_err(|_| Answer::Gone)?;
    out.write_all(b"\n")?;
    Ok(())
}

/// Answers a request to trim the log: asks the writer, which trims it
/// between two records, saying which process asked.
fn trim(
    out: &mut io::BufWriter<&UnixStream>,
    request: &Request,
    stream: &UnixStream,
    answering: &Answering,
) -> Result<(), Answer> {
    let policy = (request.keep_days.is_some() || request.keep_bytes.is_some()).then(|| Policy {
        days: request.keep_days,
        log_cap: request.keep_bytes.unwrap_or(0),
        ..Policy::default()
    });
    let slot = sys::slot_of(stream.as_raw_fd());
    let by = radix_abi::file::socket_state(&sys::SYS, slot).map_or(0, |state| state.peer);
    let (answer, answered) = mpsc::channel();
    let ask = TrimAsk { policy, dry_run: request.dry_run, by, answer };
    if answering.trims.send(ask).is_err() {
        return Err(Answer::Refused("logd is ending".into()));
    }
    answering.poke.wake();
    let trimmed = answered
        .recv_timeout(Duration::from_secs(60))
        .map_err(|_| Answer::Refused("logd did not trim in time".into()))?;
    serde_json::to_writer(&mut *out, &trimmed).map_err(|_| Answer::Gone)?;
    out.write_all(b"\n")?;
    Ok(())
}

/// What the log takes now, as logd says it: to root only.
pub fn disk_usage() -> Result<Usage, Fail> {
    let mut usage: Option<Usage> = None;
    let request = Request { ask: "usage".into(), ..Request::default() };
    ask(&request, |line| {
        usage = serde_json::from_str(line).ok();
        Ok(false)
    })?;
    usage.ok_or_else(|| fail("logd did not say".into()))
}

/// Sends `request` to logd and calls `each` with each line of the answer
/// until logd closes the connection or `each` says to stop.
pub fn ask(
    request: &Request,
    mut each: impl FnMut(&str) -> Result<bool, Fail>,
) -> Result<(), Fail> {
    let mut stream = UnixStream::connect(QUERY).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
            fail(format!("logd is not running ({QUERY}: {})", util::strip_os_error(&e)))
        }
        _ => util::failed(&QUERY, e),
    })?;
    let mut line = serde_json::to_string(request).map_err(|e| fail(e.to_string()))?;
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| util::failed(&QUERY, e))?;
    for line in BufReader::new(stream).lines() {
        let line = line.map_err(|e| util::failed(&QUERY, e))?;
        if let Ok(refusal) = serde_json::from_str::<Refusal>(&line) {
            return Err(fail(refusal.error));
        }
        if !each(&line)? {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, process: Option<u64>, level: u8) -> dmesg::Line {
        dmesg::Line {
            level,
            facility: u8::from(process.is_some()),
            seq: 7,
            process,
            user: process.map(|_| 1001),
            usec: 2_500_000,
            text: text.to_string(),
        }
    }

    #[test]
    fn times() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000000Z");
        let ns = 1_793_395_501_123_456_000;
        assert_eq!(rfc3339(ns), "2026-10-30T21:25:01.123456Z");
        assert_eq!(parse_rfc3339(&rfc3339(ns)), Some(ns));
        assert_eq!(parse_rfc3339("2000-02-29T12:00:00Z"), Some(951_825_600_000_000_000));
        assert_eq!(parse_rfc3339("2000-02-29T12:00:00.12345678éZ"), None);
        assert_eq!(day_file(ns), "2026-10-30.jsonl");
        for day in [-1, 0, 59, 365, 11_016, 20_756, 100_000] {
            let (y, m, d) = civil(day);
            assert_eq!(days(y, m, d), day);
        }
    }

    #[test]
    fn who_wrote_a_record() {
        let boot = "00112233445566778899aabbccddeeff";
        let service = Record::of(&line("spark[1]: volumed: watching", Some(1), 6), boot, 1000);
        assert_eq!((service.from.as_str(), service.name.as_str()), ("service", "volumed"));
        assert_eq!(service.text, "watching");
        assert_eq!(service.time, "1970-01-01T00:00:02.500001Z");
        let spark = Record::of(&line("spark[1]: spark: started", Some(1), 6), boot, 0);
        assert_eq!((spark.name.as_str(), spark.text.as_str()), ("spark", "started"));
        // A program that names itself after a service is still a program.
        let fake = Record::of(&line("volumed[9]: volumed: lies", Some(42), 3), boot, 0);
        assert_eq!((fake.from.as_str(), fake.name.as_str()), ("program", "volumed"));
        assert_eq!((fake.process, fake.user, fake.level.as_str()), (Some(42), Some(1001), "error"));
        assert_eq!(fake.text, "volumed: lies");
        let written = Record::of(&line("logtest: marker", Some(5), 4), boot, 0);
        assert_eq!((written.name.as_str(), written.text.as_str()), ("logtest", "marker"));
        let kernel = Record::of(&line("ahci: port 0 up", None, 6), boot, 0);
        assert_eq!((kernel.from.as_str(), kernel.text.as_str()), ("kernel", "ahci: port 0 up"));
        let json = serde_json::to_string(&kernel).unwrap();
        assert!(!json.contains("process") && !json.contains("audit") && !json.contains("user"));
        // A service's line is Spark's, whoever the service runs as.
        assert_eq!(service.user, None);
        assert!(serde_json::to_string(&fake).unwrap().contains(r#""process":42,"user":1001"#));
        // Security events: the kernel's and Spark's; a program's is a claim.
        let event = |text: &str, process| {
            Record::of(&dmesg::Line { facility: AUTHPRIV, ..line(text, process, 6) }, boot, 0)
        };
        let cleared = event("kmsg: the kernel log was cleared by process 9 (dmesg)", None);
        assert!(cleared.audit && cleared.from == "kernel");
        let asked = event("spark[1]: spark: asked to stop volumed, by process 9", Some(1));
        assert!(asked.audit && asked.name == "spark");
        assert!(serde_json::to_string(&asked).unwrap().contains(r#""audit":true"#));
        assert!(!event("sudo[4]: sudo: root opened a session", Some(42)).audit);
        assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), kernel);
    }

    #[test]
    fn requests_choose() {
        let boot = "b";
        let record = Record::of(&line("spark[1]: volumed: up 2 disks", Some(1), 4), boot, 0);
        let mut request = Request::default();
        fn choose<'a>(request: &'a Request, boot: Option<&str>, grep: Option<&str>) -> Choice<'a> {
            Choice {
                request,
                reader: 0,
                boot: boot.map(str::to_string),
                grep: grep.map(|g| util::Regex::new(g, true).unwrap()),
            }
        }
        assert!(choose(&request, Some(boot), None).wants(&record));
        assert!(!choose(&request, Some("other"), None).wants(&record));
        assert!(choose(&request, None, Some("UP [0-9]")).wants(&record));
        assert!(!choose(&request, None, Some("down")).wants(&record));
        request.names = vec!["netd".into()];
        assert!(!choose(&request, None, None).wants(&record));
        request.services = vec!["volumed".into()];
        assert!(choose(&request, None, None).wants(&record));
        // A program that named its thread after a service is not it.
        let program = Record { from: "program".into(), process: Some(9), ..record.clone() };
        assert!(!choose(&request, None, None).wants(&program));
        request.services.clear();
        request.names = vec!["volumed".into()];
        assert!(choose(&request, None, None).wants(&program));
        request.level = Some(3);
        assert!(!choose(&request, None, None).wants(&record));
        request.level = Some(4);
        assert!(choose(&request, None, None).wants(&record));
        request.until = Some(1);
        assert!(!choose(&request, None, None).wants(&record));
        request.until = None;
        request.kernel = true;
        assert!(!choose(&request, None, None).wants(&record));
        assert!(serde_json::from_str::<Request>(r#"{"bogus":1}"#).is_err());
    }

    #[test]
    fn a_service_s_records_take_spark_s_lines_that_name_it() {
        let spark = |text: &str| Record {
            from: "service".into(),
            name: "spark".into(),
            text: text.into(),
            ..Record::default()
        };
        let request = Request { services: vec!["nginx".into()], ..Request::default() };
        let choice = Choice { request: &request, reader: 0, boot: None, grep: None };
        for text in [
            "started nginx (/applications/org.nginx.nginx/bin/nginx) as process 57",
            "nginx is ready (listening) 10.4 s after its start",
            "nginx's health check passes again",
            "stopping lab-web: it requires nginx, which was stopped",
            "asked to stop nginx, by process 812",
            "gave up on nginx after 3 failed starts in a row; `service nginx start` tries again",
            "not starting web: it requires nginx.",
        ] {
            assert!(choice.wants(&spark(text)), "{text}");
        }
        for text in ["started nginx2 (x) as process 5", "started lab-nginx (x)", "nginx.conf read"]
        {
            assert!(!choice.wants(&spark(text)), "{text}");
        }
        // Another program's line that names it is that program's.
        let other = Record { name: "logd".into(), ..spark("nginx is ready") };
        assert!(!choice.wants(&other));
    }

    #[test]
    fn users_read_their_own_programs_records() {
        let request = Request::default();
        let reading = |reader| Choice { request: &request, reader, boot: None, grep: None };
        let theirs = Record::of(&line("logger[3]: bob: hello", Some(58), 6), "b", 0);
        let others = Record { user: Some(1000), ..theirs.clone() };
        let service = Record::of(&line("spark[1]: authd: bob signed in", Some(1), 6), "b", 0);
        let kernel = Record::of(&line("ahci: port 0 up", None, 6), "b", 0);
        let older = Record { user: None, ..theirs.clone() };
        for record in [&theirs, &others, &service, &kernel, &older] {
            assert!(reading(0).wants(record));
        }
        assert!(reading(1001).wants(&theirs));
        for record in [&others, &service, &kernel, &older] {
            assert!(!reading(1001).wants(record));
        }
        // No one is user u32::MAX: one logd cannot place reads nothing.
        assert!(!reading(u32::MAX).wants(&theirs));
    }

    #[test]
    fn going_on_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("logd-test-{}", std::process::id()));
        fs::create_dir_all(dir.join(AUDIT)).unwrap();
        let name = "2026-10-30.jsonl";
        let mut text = String::new();
        let mut seq = 0;
        // Enough lines that the last of this boot's is read back from
        // pieces, after another boot's, with a line cut short at the end.
        for boot in ["old", "this"] {
            for _ in 0..2000 {
                let record = Record::of(&line("ahci: up", None, 6), boot, 0);
                text.push_str(&serde_json::to_string(&Record { seq, ..record }).unwrap());
                text.push('\n');
                seq += 1;
            }
        }
        text.push_str(r#"{"time":"2026-10-30T"#);
        fs::write(dir.join(name), &text).unwrap();
        assert_eq!(last_kept(&dir, name, "this"), Some(3999));
        assert_eq!(last_kept(&dir, name, "old"), Some(1999));
        assert_eq!(last_kept(&dir, name, "none"), None);
        assert_eq!(last_kept(&dir, "../x.jsonl", "this"), None);
        // The line cut short is ended before the next is appended.
        let mut writer = Writer::new(dir.clone());
        let record = Record::of(&line("ahci: up", None, 6), "this", 1_793_395_501_000_000_000);
        writer.append(&Record { seq: 4000, ..record.clone() }).unwrap();
        writer.sync();
        assert_eq!(writer.log.name, name);
        assert_eq!(last_kept(&dir, name, "this"), Some(4000));
        let text = fs::read_to_string(dir.join(name)).unwrap();
        let last = r#"{"time":"2026-10-30T21:25:03.500000Z","boot":"this","seq":4000,"level":"info","from":"kernel","name":"kernel","text":"ahci: up"}"#;
        assert!(text.ends_with(&format!("T\n{last}\n")));
        // A security event goes to the audit log's file of its day too.
        let event = Record { seq: 4001, audit: true, ..record.clone() };
        writer.append(&event).unwrap();
        writer.sync();
        let audit = fs::read_to_string(dir.join(AUDIT).join(name)).unwrap();
        assert_eq!(audit.lines().count(), 1);
        assert!(audit.contains(r#""seq":4001"#));
        assert_eq!(last_kept(&dir, name, "this"), Some(4001));
        fs::remove_dir_all(&dir).unwrap();
        assert!(is_day_file(name) && !is_day_file("2026-10-3x.jsonl"));
    }

    #[test]
    fn the_bmc_s_source_is_metricsd_s_lines_of_its_event_log() {
        let request = Request { source: Some(Source::Bmc), ..Request::default() };
        let choice = Choice { request: &request, reader: 0, boot: None, grep: None };
        let text = "spark[1]: metricsd: BMC event log, record 420, 2026-12-01T16:14:01Z: Drive 4: \
                    the drive failed.";
        let bmc = Record::of(&line_of(text), "b", 0);
        assert!(choice.wants(&bmc));
        assert_eq!(Source::of(&bmc), Some(Source::Bmc));
        for text in [
            "spark[1]: metricsd: the BMC answers again",
            "spark[1]: metricsd: BMC event logs are read every minute",
            "spark[1]: alertd: BMC event log, record 420, no time: fan 1",
        ] {
            let record = Record::of(&line_of(text), "b", 0);
            assert!(!choice.wants(&record), "{text}");
            assert_eq!(Source::of(&record), None, "{text}");
        }
        // A program cannot pass for metricsd, nor the kernel.
        let program =
            Record::of(&line("metricsd[9]: metricsd: BMC event log, record 1", Some(9), 3), "b", 0);
        assert!(!choice.wants(&program));
        let kernel = Record::of(&line("BMC event log, record 1", None, 3), "b", 0);
        assert!(!choice.wants(&kernel));
        assert!(serde_json::to_string(&request).unwrap().contains(r#""source":"bmc""#));
        let back: Request = serde_json::from_str(r#"{"source":"hardware"}"#).unwrap();
        assert_eq!(back.source, Some(Source::Hardware));
        assert!(serde_json::from_str::<Request>(r#"{"source":"disks"}"#).is_err());
        assert_eq!(Source::named("bmc"), Some(Source::Bmc));
        assert_eq!(Source::named("BMC"), None);
        assert_eq!(Source::ALL.map(Source::name), Source::NAMES);
    }

    #[test]
    fn a_reader_is_sent_the_source_of_a_record_and_a_kept_file_is_not() {
        let text = "spark[1]: metricsd: BMC event log, record 7, no time: OEM record, type 0xC1";
        let bmc = Record::of(&line_of(text), "b", 0);
        let mut out = Vec::new();
        assert!(send(&mut out, &bmc).is_ok());
        let sent: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(sent["source"], "bmc");
        assert_eq!(sent["text"], "BMC event log, record 7, no time: OEM record, type 0xC1");
        assert_eq!(serde_json::from_slice::<Record>(&out).unwrap(), bmc);
        assert!(!serde_json::to_string(&bmc).unwrap().contains("source"));
        let other = Record::of(&line_of("spark[1]: metricsd: started"), "b", 0);
        out.clear();
        assert!(send(&mut out, &other).is_ok());
        assert!(!String::from_utf8(out).unwrap().contains("source"));
    }

    /// A line of Spark's, process 1, at level 3.
    fn line_of(text: &str) -> dmesg::Line {
        line(text, Some(SPARK), 3)
    }

    #[test]
    fn the_hardware_source_is_the_kernel_s_lines_of_hardware_errors() {
        let request = Request { source: Some(Source::Hardware), ..Request::default() };
        let choice = Choice { request: &request, reader: 0, boot: None, grep: None };
        let kernel = |text: &str| Record::of(&line(text, None, 4), "b", 0);
        for text in [
            "Hardware error: corrected, from GHES 0, DIMM A1: memory read error",
            "Hardware error before this boot: fatal, processor 2: internal error",
            "Hardware error: the page at 0x3f2a1c000 is out of use for good",
            "Machine check: CPU 12 bank 7: corrected memory error ×3",
            "Machine check: CPU 3 bank 1: 4 more corrected errors in a minute were left out",
            "Machine check: the page at 0x1000 leaves use for good once freed",
            "Machine check: a storm of corrected errors (more than 64 interrupts in a second)",
            "Machine check: the storm of corrected errors is over",
            "PCIe: 0000:3b:00.0 (15b3:1015) corrected error: receiver error; via 0000:3a:00.0",
            "PCIe: 0000:3a:00.0 contained an error below it (fatal, from 0000:3b:00.0): link down",
            "PCIe: the link of 0000:3a:00.0 was reset after the fatal error, and what is behind it \
             runs again",
            "PCIe: 12 more errors of 0000:3b:00.0 in 64 minutes were left out of the log",
            "PCIe: 12 more lines about 0000:3a:00.0 in 64 minutes were left out of the log",
        ] {
            assert!(choice.wants(&kernel(text)), "{text}");
        }
        for text in [
            "Machine check: 22 banks on each CPU, read at boot and every 300 s",
            "Machine check: off (the CPU has no machine-check architecture, or `mce=off`)",
            "PCIe: no memory to watch the ports; their errors are not read",
            "PCIe: could not start the thread `pcie-aer`: 12; PCIe errors are not read",
            "PCIe: 0000:3b:00 no function",
            "PCIe: 12 errors",
            "PCI: ACPI host bridge PCI0 keeps AER: PCIe errors come through the firmware",
            "Hardware errors are counted",
        ] {
            let wanted = text.starts_with("Hardware error");
            assert_eq!(choice.wants(&kernel(text)), wanted, "{text}");
        }
        // A service's line that says the same is not the kernel's.
        let service = Record::of(&line_of("spark[1]: ras: Hardware error: x"), "b", 0);
        assert!(!choice.wants(&service));
    }

    /// The format strings of the kernel's log lines in `file` (under
    /// kernel/radix/src) that start with one of `starts`: each
    /// `info!`, `warn!` and `error!`'s first string, its escaped line
    /// breaks joined as Rust joins them.
    fn kernel_lines(file: &str, starts: &[&str]) -> Vec<String> {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../kernel/radix/src").join(file);
        let source = fs::read_to_string(&path).unwrap();
        let mut found = Vec::new();
        for (at, _) in source
            .match_indices('!')
            .filter(|(at, _)| ["info", "warn", "error"].iter().any(|m| source[..*at].ends_with(m)))
        {
            let rest = source[at + 1..].trim_start();
            let Some(rest) = rest.strip_prefix('(') else { continue };
            let Some(rest) = rest.trim_start().strip_prefix('"') else { continue };
            let mut text = String::new();
            let mut chars = rest.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some('\n') => {
                            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                                chars.next();
                            }
                        }
                        Some('n') => text.push('\n'),
                        Some(other) => text.push(other),
                        None => break,
                    },
                    c => text.push(c),
                }
            }
            if starts.iter().any(|start| text.starts_with(start)) {
                found.push(text);
            }
        }
        found
    }

    /// `format` with each `{...}` filled as the kernel fills it: an
    /// address, a count, a CPU, a bank, a page; any other word.
    fn filled(format: &str) -> String {
        let mut out = String::new();
        let mut rest = format;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let close = rest[open..].find('}').unwrap() + open;
            let name = rest[open + 1..close].split(':').next().unwrap();
            out.push_str(match name {
                "" | "address" | "via" | "source" => "0000:3b:00.0",
                "left_out" | "cpu" | "bank" | "banks" | "seconds" => "7",
                "page" => "0x1000",
                "vendor" | "device" => "8086",
                _ => "word",
            });
            rest = &rest[close + 1..];
        }
        out + rest
    }

    #[test]
    fn the_hardware_source_takes_each_of_the_kernel_s_lines_of_an_error() {
        let kernel = |text: &str| Record::of(&line(text, None, 4), "b", 0);
        let mut seen = 0;
        for file in KERNEL_ERROR_FILES {
            for format in kernel_lines(file, &["Hardware error", "Machine check", "PCIe"]) {
                let error = !QUIET_KERNEL_LINES.contains(&format.as_str());
                assert_eq!(
                    Source::Hardware.has(&kernel(&filled(&format))),
                    error,
                    "{file}: {format:?} is {}a line of an error",
                    if error { "" } else { "not " }
                );
                seen += 1;
            }
        }
        assert!(seen >= 30, "only {seen} lines found: did the files move?");
        for format in QUIET_KERNEL_LINES {
            let found = KERNEL_ERROR_FILES
                .iter()
                .any(|file| kernel_lines(file, &[format]).iter().any(|line| line == format));
            assert!(found, "{format:?} is no longer the kernel's");
        }
    }

    /// The kernel's files that log hardware errors, under kernel/radix/src.
    const KERNEL_ERROR_FILES: [&str; 6] =
        ["apei.rs", "mce.rs", "pcie/aer.rs", "pcie/dpc.rs", "pcie/mod.rs", "pcie/recover.rs"];

    /// Their lines that start as a hardware error's do but say how the
    /// errors are read, not of one. Every other line of theirs that
    /// starts so is the source `hardware`'s: a new line is one or the
    /// other, and this test says which.
    const QUIET_KERNEL_LINES: [&str; 12] = [
        "Machine check: off (the CPU has no machine-check architecture, or `mce=off`)",
        "Machine check: `mce-poll` takes 1 to 86400 seconds; using {DEFAULT_SECONDS}",
        "Machine check: {banks} banks{kind} on each CPU, read at boot and every {seconds} s, and \
         when {how} says they corrected errors",
        "Machine check: {banks} banks{kind} on each CPU, read at boot and every {seconds} s",
        "Machine check: could not start the thread that reads the banks: {err}",
        "Machine check: the firmware handles the errors of banks {mask:#x} first",
        "PCIe: no memory to watch the ports; their errors are not read",
        "PCIe: the kernel handles PCIe errors, but no root port reports them",
        "PCIe: could not start the thread `pcie-aer`: {err}; PCIe errors are not read",
        "PCIe: AER watches {roots} root port{}, {contained} with DPC, and {functions} function{} \
         below {}",
        "PCIe: no memory to list the PCIe functions",
        "PCIe: no memory to keep {}; its errors are not watched",
    ];
}
