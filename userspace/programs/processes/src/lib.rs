// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one reader of the kernel's `/processes` (radix-proc(5)), Linux's
//! `/proc`: its `key: value` files, and the `key=value` lines of a process's
//! `threads` and `files`.
//!
//! `ps` and `top`, System monitor and the desktop's battery list read it by
//! this crate. A name in it was chosen by whoever wrote the program, so a
//! file is read up to a bound ([`read`]), and a line that is not known, or
//! that does not read, leaves the rest as it is. When a number is wrong,
//! `cat` the file and compare it with the parser of the same name here.

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::ffi::OsStringExt;
use std::path::Path;

use radix_abi::process::LoginKind;

pub use sysapi::mounts::{Mount, mounts, parse_mounts, unescape};

/// Where the kernel's `/processes` is.
pub const PROC: &str = "/processes";

/// The most bytes read of a file about the whole computer or of a `status`.
/// `stat` of a computer with 256 processors has a sixteenth of it.
const FILE_MOST: u64 = 1 << 20;

/// The most bytes read of a file that is as long as a process makes it: its
/// arguments, its threads, its open files.
const LIST_MOST: u64 = 64 << 20;

/// A process, as its `status` describes it.
#[derive(Clone, Debug, Default)]
pub struct Process {
    /// Its number, which no other process has until the computer restarts.
    pub number: u64,
    /// The file name of its program, which its maker chose.
    pub name: String,
    /// `created`, `running` or `exited` (radix-process(2)'s states).
    pub state: String,
    /// How many threads it has.
    pub threads: u64,
    /// The name of its resource domain, which is its service's for a
    /// service's process.
    pub domain: String,
    /// Its domain's path below the root (ADR 0630): `services/sshd`,
    /// `people/alice`, `people/alice/linux-7`.
    pub domain_path: String,
    /// What tells that domain from every other, also from one of the same
    /// path and those of earlier boots, as the kernel writes it; empty from
    /// a kernel that does not.
    pub domain_id: String,
    /// The user it acts for (ADR 0214).
    pub user: u32,
    /// Its group.
    pub user_group: u32,
    /// The process that made it, or that took it over.
    pub parent: u64,
    /// Its process group.
    pub group: u64,
    /// Its session, by the number of the process that began it.
    pub session: u64,
    /// Its controlling terminal, as `pts/N`.
    pub terminal: Option<String>,
    /// That terminal's foreground process group, 0 for none.
    pub terminal_group: Option<u64>,
    /// What it is doing: running, sleeping, disk, stopped or zombie.
    pub run: String,
    /// When it was made, in nanoseconds since boot.
    pub started_ns: u64,
    /// The processor time of its own code, in nanoseconds.
    pub user_ns: u64,
    /// The kernel's processor time for it, in nanoseconds.
    pub system_ns: u64,
    /// Its scheduling policy: other, batch, idle, fifo, rr or deadline.
    pub policy: String,
    /// Its priority under a real-time policy.
    pub priority: i64,
    /// How nice it is to others: -20 to 19.
    pub nice: i64,
    /// The class of its disk requests.
    pub io_class: String,
    /// The level within that class.
    pub io_level: u32,
    /// The address space that it has mapped.
    pub virtual_kib: u64,
    /// What of it is in memory.
    pub resident_kib: u64,
    /// The page faults that needed no disk.
    pub minor_faults: u64,
    /// The page faults that waited for a disk.
    pub major_faults: u64,
    /// The bytes that it read, from wherever they came.
    pub read_bytes: u64,
    /// The bytes that it wrote, wherever they went.
    pub written_bytes: u64,
    /// The bytes that a disk read for it.
    pub disk_read_bytes: u64,
    /// The bytes of it that a disk wrote.
    pub disk_written_bytes: u64,
    /// How often it gave up a processor to wait.
    pub voluntary_switches: u64,
    /// How often a processor was taken from it.
    pub involuntary_switches: u64,
    /// Whether another process traces it.
    pub traced: bool,
    /// Whether it may make machine code as it runs (memory.jit).
    pub jit: bool,
    /// Whether it asked for memory that is writable and executable
    /// without memory.jit and was refused.
    pub jit_refused: bool,
    /// The path that its program was started by, if the kernel knows it.
    pub program: Option<OsString>,
    /// Its working directory, if the kernel knows it.
    pub directory: Option<OsString>,
    /// Its login session's number, 0 for none (ADR 1121).
    pub login: u64,
    /// That login session's kind; `None` for one this does not know.
    pub login_kind: Option<LoginKind>,
}

impl Process {
    /// Its CPU time, in nanoseconds.
    pub fn cpu_ns(&self) -> u64 {
        self.user_ns.saturating_add(self.system_ns)
    }

    /// The service it is a process of, if its domain is a service's own.
    pub fn service(&self) -> Option<&str> {
        service_of(&self.domain_path)
    }

    /// Whether it is a zombie: ended, and not reaped.
    pub fn zombie(&self) -> bool {
        self.run == "zombie"
    }

    /// ps(1)'s state letter.
    pub fn state_letter(&self) -> char {
        run_letter(&self.run)
    }
}

/// ps(1)'s state letter for a `run` value.
pub fn run_letter(run: &str) -> char {
    match run {
        "running" => 'R',
        "disk" => 'D',
        "stopped" => 'T',
        "zombie" => 'Z',
        "new" => 'I',
        "dead" => 'X',
        _ => 'S',
    }
}

/// The `key: value` lines of `text`, values as bytes.
fn pairs(text: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    text.split(|&b| b == b'\n').filter_map(|line| {
        let colon = line.windows(2).position(|w| w == b": ")?;
        Some((&line[..colon], &line[colon + 2..]))
    })
}

/// A number at the start of a value (`12 KiB` is 12).
fn number<T: std::str::FromStr + Default>(value: &[u8]) -> T {
    let text = String::from_utf8_lossy(value);
    text.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or_default()
}

/// The service whose own domain `path` is: `services/NAME`. The last name
/// of a path alone says nothing of a service, as a person names the
/// domains they make below their own (ADR 0630).
pub fn service_of(path: &str) -> Option<&str> {
    path.strip_prefix("services/").filter(|name| !name.contains('/'))
}

/// Parses the `status` of the process whose directory is `directory`. Its
/// number is that name, which the kernel alone picks, and not what a line
/// of the file says.
pub fn parse_status(directory: u64, text: &[u8]) -> Process {
    let mut p = Process { number: directory, ..Process::default() };
    for (key, value) in pairs(text) {
        let text = || String::from_utf8_lossy(value).into_owned();
        match key {
            b"name" => p.name = String::from_utf8_lossy(&unescape(value)).into_owned(),
            b"state" => p.state = text(),
            b"threads" => p.threads = number(value),
            b"domain" => {
                p.domain_path = String::from_utf8_lossy(&unescape(value)).into_owned();
                p.domain = p.domain_path.rsplit('/').next().unwrap_or_default().to_string();
            }
            b"domain_id" => p.domain_id = text(),
            b"user" => p.user = number(value),
            b"user_group" => p.user_group = number(value),
            b"parent" => p.parent = number(value),
            b"group" => p.group = number(value),
            b"session" => p.session = number(value),
            b"terminal" => p.terminal = (value != b"none").then(text),
            b"terminal_group" => p.terminal_group = Some(number(value)),
            b"run" => p.run = text(),
            b"started_ns" => p.started_ns = number(value),
            b"user_ns" => p.user_ns = number(value),
            b"system_ns" => p.system_ns = number(value),
            b"policy" => p.policy = text(),
            b"priority" => p.priority = number(value),
            b"nice" => p.nice = number(value),
            b"io_class" => p.io_class = text(),
            b"io_level" => p.io_level = number(value),
            b"virtual_memory" => p.virtual_kib = number(value),
            b"resident_memory" => p.resident_kib = number(value),
            b"minor_faults" => p.minor_faults = number(value),
            b"major_faults" => p.major_faults = number(value),
            b"read_bytes" => p.read_bytes = number(value),
            b"written_bytes" => p.written_bytes = number(value),
            b"disk_read_bytes" => p.disk_read_bytes = number(value),
            b"disk_written_bytes" => p.disk_written_bytes = number(value),
            b"voluntary_switches" => p.voluntary_switches = number(value),
            b"involuntary_switches" => p.involuntary_switches = number(value),
            b"traced" => p.traced = value == b"yes",
            b"jit" => (p.jit, p.jit_refused) = (value == b"yes", value == b"refused"),
            b"program" => p.program = Some(OsString::from_vec(unescape(value))),
            b"directory" => p.directory = Some(OsString::from_vec(unescape(value))),
            b"login" => {
                let text = text();
                let (login, kind) = text.split_once(' ').unwrap_or_default();
                p.login = login.parse().unwrap_or(0);
                p.login_kind = LoginKind::ALL.into_iter().find(|known| known.name() == kind);
            }
            _ => {}
        }
    }
    if p.run.is_empty() {
        p.run = if p.state == "exited" { "zombie".into() } else { "sleeping".into() };
    }
    p
}

/// The first `most` bytes of the file at `path`.
///
/// # Errors
///
/// If it does not open or read.
pub fn read(path: impl AsRef<Path>, most: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Process `number`.
///
/// # Errors
///
/// If there is none.
pub fn process(number: u64) -> io::Result<Process> {
    process_in(Path::new(PROC), number)
}

/// Process `number` of `folder`, the kernel's [`PROC`] or a tree like it.
///
/// # Errors
///
/// If there is none.
pub fn process_in(folder: &Path, number: u64) -> io::Result<Process> {
    let text = read(folder.join(number.to_string()).join("status"), FILE_MOST)?;
    Ok(parse_status(number, &text))
}

/// The numbers of the processes the kernel holds, in order.
///
/// # Errors
///
/// If the kernel's [`PROC`] does not read.
pub fn numbers() -> io::Result<Vec<u64>> {
    numbers_in(Path::new(PROC))
}

/// The numbers of the processes in `folder`, the kernel's [`PROC`] or a tree
/// like it, in order.
///
/// # Errors
///
/// If the folder does not read.
pub fn numbers_in(folder: &Path) -> io::Result<Vec<u64>> {
    let mut numbers: Vec<u64> = fs::read_dir(folder)?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    numbers.sort_unstable();
    Ok(numbers)
}

/// Every process the kernel holds, by number; those that end while they
/// are read are left out.
///
/// # Errors
///
/// If the kernel's [`PROC`] does not read.
pub fn processes() -> io::Result<Vec<Process>> {
    Ok(numbers()?.into_iter().filter_map(|number| process(number).ok()).collect())
}

/// The most files of code that are kept of one process.
const PROGRAM_FILES_MOST: usize = 512;

/// The node numbers of the files that process `number` of `folder`, the
/// kernel's `/processes`, runs code from, as its `maps` has them. None are
/// given for a process that is not the reader's to see, or that has ended.
#[must_use]
pub fn program_files_in(folder: &Path, number: u64) -> Vec<u64> {
    let maps = read(folder.join(number.to_string()).join("maps"), LIST_MOST);
    maps.map_or_else(|_| Vec::new(), |maps| parse_program_files(&maps))
}

/// The node numbers of the files that `maps` maps to be run.
#[must_use]
pub fn parse_program_files(maps: &[u8]) -> Vec<u64> {
    let mut files: Vec<u64> = maps
        .split(|&byte| byte == b'\n')
        .filter_map(|line| {
            // The range, the access, the offset, the device, the node.
            let mut words = line.split(|&byte| byte == b' ').filter(|word| !word.is_empty());
            let access = words.nth(1)?;
            let node = std::str::from_utf8(words.nth(2)?).ok()?.parse().ok()?;
            (access.get(2) == Some(&b'x') && node != 0).then_some(node)
        })
        .collect();
    files.sort_unstable();
    files.dedup();
    files.truncate(PROGRAM_FILES_MOST);
    files
}

/// The arguments process `number`'s program started with.
pub fn cmdline(number: u64) -> Vec<OsString> {
    let Ok(bytes) = read(format!("{PROC}/{number}/cmdline"), LIST_MOST) else { return Vec::new() };
    let bytes = bytes.strip_suffix(b"\0").unwrap_or(&bytes);
    if bytes.is_empty() {
        return Vec::new();
    }
    bytes.split(|&b| b == 0).map(|arg| OsString::from_vec(arg.to_vec())).collect()
}

/// The `key=value` fields of a line, the last one's value running to the
/// end of the line (it may hold spaces: a name, a path).
fn fields<'a>(line: &'a [u8], last: &[u8]) -> Vec<(&'a [u8], &'a [u8])> {
    let mut out = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let Some(eq) = rest.iter().position(|&b| b == b'=') else { break };
        let key = &rest[..eq];
        let after = &rest[eq + 1..];
        if key == last {
            out.push((key, after));
            break;
        }
        let end = after.iter().position(|&b| b == b' ').unwrap_or(after.len());
        out.push((key, &after[..end]));
        rest = after.get(end + 1..).unwrap_or(&[]);
    }
    out
}

/// A thread, as its process's `threads` describes it.
#[derive(Clone, Debug, Default)]
pub struct Thread {
    /// Its number.
    pub number: u64,
    /// What it is doing, as [`Process::run`] says it.
    pub run: String,
    /// The processor that it ran on last.
    pub cpu: u32,
    /// The processor time of its own code, in nanoseconds.
    pub user_ns: u64,
    /// The kernel's processor time for it, in nanoseconds.
    pub system_ns: u64,
    /// How often it gave up a processor to wait.
    pub voluntary_switches: u64,
    /// How often a processor was taken from it.
    pub involuntary_switches: u64,
    /// Its scheduling policy.
    pub policy: String,
    /// Its priority under a real-time policy.
    pub priority: i64,
    /// How nice it is to others: -20 to 19.
    pub nice: i64,
    /// What it waits for, if it does.
    pub waits: Option<String>,
    /// The name that its program gave it.
    pub name: String,
}

/// Parses a process's `threads`.
pub fn parse_threads(text: &[u8]) -> Vec<Thread> {
    let mut threads = Vec::new();
    for line in text.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
        let mut t = Thread::default();
        for (key, value) in fields(line, b"name") {
            let text = || String::from_utf8_lossy(value).into_owned();
            match key {
                b"number" => t.number = number(value),
                b"run" => t.run = text(),
                b"cpu" => t.cpu = number(value),
                b"user_ns" => t.user_ns = number(value),
                b"system_ns" => t.system_ns = number(value),
                b"voluntary_switches" => t.voluntary_switches = number(value),
                b"involuntary_switches" => t.involuntary_switches = number(value),
                b"policy" => t.policy = text(),
                b"priority" => t.priority = number(value),
                b"nice" => t.nice = number(value),
                b"waits" => t.waits = Some(text()),
                b"name" => t.name = String::from_utf8_lossy(&unescape(value)).into_owned(),
                _ => {}
            }
        }
        threads.push(t);
    }
    threads
}

/// Process `number`'s threads.
pub fn threads(number: u64) -> Vec<Thread> {
    read(format!("{PROC}/{number}/threads"), LIST_MOST)
        .map_or(Vec::new(), |text| parse_threads(&text))
}

/// A capability a process holds, as its `files` describes it.
#[derive(Clone, Debug, Default)]
pub struct Held {
    /// Its file descriptor, if its slot is one's.
    pub fd: Option<u32>,
    /// Its slot, if it is not a descriptor's.
    pub slot: Option<u32>,
    /// A file's kind (file, directory, char, block, pipe, socket, link),
    /// or the kind of object another capability names.
    pub kind: String,
    /// `r`, `w`, `rw` or `-`, for a file or directory.
    pub access: Option<String>,
    /// What the process may do with it.
    pub rights: String,
    /// The file's number in its filesystem, or the object's.
    pub id: u64,
    /// The file's bytes.
    pub size: u64,
    /// The kind of its filesystem.
    pub fs: String,
    /// The number of the mount that it is on.
    pub mount: u64,
    /// Where the next read or write is.
    pub offset: Option<u64>,
    /// Whether the path was too long to keep whole: it is its start.
    pub cut: bool,
    /// The path that it was opened by.
    pub path: Option<OsString>,
}

impl Held {
    /// Whether it is a file or directory.
    pub fn is_file(&self) -> bool {
        self.access.is_some()
    }
}

/// Parses a process's `files`.
pub fn parse_files(text: &[u8]) -> Vec<Held> {
    let mut held = Vec::new();
    for line in text.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
        let mut h = Held::default();
        for (key, value) in fields(line, b"path") {
            let text = || String::from_utf8_lossy(value).into_owned();
            match key {
                b"fd" => h.fd = Some(number(value)),
                b"slot" => h.slot = Some(number(value)),
                b"kind" => h.kind = text(),
                b"access" => h.access = Some(text()),
                b"rights" => h.rights = text(),
                b"id" => h.id = number(value),
                b"size" => h.size = number(value),
                b"fs" => h.fs = text(),
                b"mount" => h.mount = number(value),
                b"offset" => h.offset = Some(number(value)),
                b"cut" => h.cut = value == b"yes",
                b"path" => h.path = Some(OsString::from_vec(unescape(value))),
                _ => {}
            }
        }
        held.push(h);
    }
    held
}

/// What process `number` holds.
///
/// # Errors
///
/// If the file does not open or read.
pub fn files(number: u64) -> io::Result<Vec<Held>> {
    Ok(parse_files(&read(format!("{PROC}/{number}/files"), LIST_MOST)?))
}

/// What a CPU has done, in nanoseconds, and its switches.
#[derive(Clone, Copy, Debug, Default)]
pub struct CpuTimes {
    /// The time of programs' own code.
    pub user_ns: u64,
    /// The kernel's time.
    pub system_ns: u64,
    /// The time with nothing to do.
    pub idle_ns: u64,
    /// How often it went from one thread to another.
    pub switches: u64,
}

/// `/processes/stat`.
#[derive(Clone, Debug, Default)]
pub struct Stat {
    /// Each online CPU's times, by number.
    pub cpus: Vec<(u32, CpuTimes)>,
    /// Their sums.
    pub all: CpuTimes,
    /// How many CPUs are online.
    pub online: u32,
    /// Threads ready to run.
    pub running: u64,
    /// Threads waiting for a disk.
    pub disk_waiting: u64,
    /// The requests that read from a disk.
    pub disk_reads: u64,
    /// What they read, in sectors of 512 bytes.
    pub disk_read_sectors: u64,
    /// The requests that wrote to a disk.
    pub disk_writes: u64,
    /// What they wrote, in sectors of 512 bytes.
    pub disk_written_sectors: u64,
    /// Pages read back from swap since boot.
    pub swap_ins: u64,
    /// Pages written to swap since boot.
    pub swap_outs: u64,
    /// When the system started, in nanoseconds since the epoch.
    pub boot_time_ns: u64,
}

/// Parses `/processes/stat`.
pub fn parse_stat(text: &[u8]) -> Stat {
    let mut stat = Stat::default();
    for (key, value) in pairs(text) {
        if let Some(cpu) = key.strip_prefix(b"cpu").and_then(|n| std::str::from_utf8(n).ok())
            && let Ok(cpu) = cpu.parse()
        {
            let mut times = CpuTimes::default();
            for (key, value) in fields(value, b"") {
                match key {
                    b"user_ns" => times.user_ns = number(value),
                    b"system_ns" => times.system_ns = number(value),
                    b"idle_ns" => times.idle_ns = number(value),
                    b"switches" => times.switches = number(value),
                    _ => {}
                }
            }
            stat.cpus.push((cpu, times));
            continue;
        }
        match key {
            b"cpus" => stat.online = number(value),
            b"user_ns" => stat.all.user_ns = number(value),
            b"system_ns" => stat.all.system_ns = number(value),
            b"idle_ns" => stat.all.idle_ns = number(value),
            b"switches" => stat.all.switches = number(value),
            b"running" => stat.running = number(value),
            b"disk_waiting" => stat.disk_waiting = number(value),
            b"disk_reads" => stat.disk_reads = number(value),
            b"disk_read_sectors" => stat.disk_read_sectors = number(value),
            b"disk_writes" => stat.disk_writes = number(value),
            b"disk_written_sectors" => stat.disk_written_sectors = number(value),
            b"swap_ins" => stat.swap_ins = number(value),
            b"swap_outs" => stat.swap_outs = number(value),
            b"boot_time_ns" => stat.boot_time_ns = number(value),
            _ => {}
        }
    }
    stat
}

/// `/processes/stat`, now.
///
/// # Errors
///
/// If the file does not open or read.
pub fn stat() -> io::Result<Stat> {
    Ok(parse_stat(&read(format!("{PROC}/stat"), FILE_MOST)?))
}

/// The lines of a `/processes/meminfo`: memory in KiB, by key (`total`,
/// `free`, `page_cache` and the other owners).
pub fn parse_meminfo(text: &[u8]) -> Vec<(String, u64)> {
    pairs(text)
        .map(|(key, value)| (String::from_utf8_lossy(key).into_owned(), number(value)))
        .collect()
}

/// Memory as free(1) shows it, in KiB.
#[derive(Clone, Copy, Debug, Default)]
pub struct Memory {
    /// All that the computer has.
    pub total: u64,
    /// What nothing uses.
    pub free: u64,
    /// The page cache, which the kernel can drop for programs.
    pub cache: u64,
    /// The swap areas' room.
    pub swap_total: u64,
    /// What of that room is free.
    pub swap_free: u64,
}

impl Memory {
    /// What is in use, besides the cache.
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free).saturating_sub(self.cache)
    }

    /// What programs can still have: what is free, and the cache.
    pub fn available(&self) -> u64 {
        self.free.saturating_add(self.cache)
    }

    /// The swap in use.
    pub fn swap_used(&self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }
}

/// The system's memory.
///
/// # Errors
///
/// If the file does not open or read.
pub fn memory() -> io::Result<Memory> {
    Ok(parse_memory(&read(format!("{PROC}/meminfo"), FILE_MOST)?))
}

/// The memory a `meminfo` describes.
pub fn parse_memory(text: &[u8]) -> Memory {
    let info = parse_meminfo(text);
    let get = |key: &str| info.iter().find(|(k, _)| k == key).map_or(0, |(_, v)| *v);
    Memory {
        total: get("total"),
        free: get("free"),
        cache: get("page_cache"),
        swap_total: get("swap_total"),
        swap_free: get("swap_free"),
    }
}

/// The load averages over 1, 5 and 15 minutes.
pub fn loadavg() -> [f64; 3] {
    read(format!("{PROC}/loadavg"), FILE_MOST).map_or([0.0; 3], |text| parse_loadavg(&text))
}

/// The load averages a `loadavg` holds.
pub fn parse_loadavg(text: &[u8]) -> [f64; 3] {
    let mut averages = [0.0; 3];
    for (key, value) in pairs(text) {
        let slot = match key {
            b"load_1" => 0,
            b"load_5" => 1,
            b"load_15" => 2,
            _ => continue,
        };
        averages[slot] = String::from_utf8_lossy(value).trim().parse().unwrap_or(0.0);
    }
    averages
}

/// Nanoseconds since boot.
pub fn uptime_ns() -> u64 {
    read(format!("{PROC}/uptime"), FILE_MOST).map_or(0, |text| parse_uptime(&text))
}

/// The nanoseconds since boot that an `uptime` holds.
pub fn parse_uptime(text: &[u8]) -> u64 {
    pairs(text).find(|(key, _)| *key == b"uptime_ns").map_or(0, |(_, value)| number(value))
}

/// The number of the process that runs this program.
pub fn own_number() -> u64 {
    std::process::id() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lines() {
        let p = parse_status(
            12,
            b"number: 12\nname: nukesh\nstate: running\nthreads: 1\nuser: 1000\nuser_group: 100\n\
              parent: 1\ngroup: 12\n\
              session: 12\nterminal: pts/0\nterminal_group: 12\nrun: sleeping\nstarted_ns: 5000\nuser_ns: 10\n\
              system_ns: 20\nnice: -5\nresident_memory: 1024 KiB\ntraced: no\njit: yes\n\
              directory: /home/a b\nlogin: 412 screen\n",
        );
        assert_eq!(p.number, 12);
        assert_eq!(p.name, "nukesh");
        assert_eq!((p.user, p.user_group, p.group), (1000, 100, 12));
        assert_eq!(p.terminal.as_deref(), Some("pts/0"));
        assert_eq!(p.terminal_group, Some(12));
        assert_eq!(p.cpu_ns(), 30);
        assert_eq!(p.nice, -5);
        assert_eq!(p.resident_kib, 1024);
        assert!(p.jit && !p.jit_refused);
        assert!(parse_status(1, b"jit: refused\n").jit_refused);
        assert_eq!(p.directory, Some(OsString::from("/home/a b")));
        let escaped = parse_status(1, b"name: a\\012b\ndirectory: /x\\134\\012y\n");
        assert_eq!(escaped.name, "a\nb");
        assert_eq!(escaped.directory, Some(OsString::from("/x\\\ny")));
        assert_eq!(p.state_letter(), 'S');
        assert!(parse_status(1, b"terminal: none\n").terminal.is_none());
        assert_eq!((p.login, p.login_kind), (412, Some(LoginKind::Screen)));
        let none = parse_status(1, b"login: 0 none\n");
        assert_eq!((none.login, none.login_kind), (0, Some(LoginKind::None)));
    }

    #[test]
    fn a_domain_is_read_as_its_path_and_its_name() {
        let person = parse_status(1, b"domain: people/alice/linux-7\ndomain_id: 41-1832004113\n");
        assert_eq!(
            (person.domain_path.as_str(), person.domain.as_str(), person.domain_id.as_str()),
            ("people/alice/linux-7", "linux-7", "41-1832004113")
        );
        let service = parse_status(1, b"domain: services/sshd\n");
        assert_eq!(
            (service.domain_path.as_str(), service.domain.as_str()),
            ("services/sshd", "sshd")
        );
        let root = parse_status(1, b"domain: system\n");
        assert_eq!((root.domain_path.as_str(), root.domain.as_str()), ("system", "system"));
    }

    #[test]
    fn a_service_is_told_by_the_whole_path_of_its_domain() {
        let service = |domain: &str| {
            let status = format!("name: x\ndomain: {domain}\n");
            parse_status(7, status.as_bytes()).service().map(str::to_string)
        };
        assert_eq!(service("services/sshd").as_deref(), Some("sshd"));
        for domain in ["people/sshd", "people/alice/sshd", "services/sshd/web", "sshd", "services"]
        {
            assert_eq!(service(domain), None, "{domain}");
        }
    }

    /// Nothing written into a file by whoever named what it describes
    /// makes one process pass for another.
    #[test]
    fn a_process_is_the_one_its_directory_names() {
        let p = parse_status(412, b"number: 412\ndomain: people/alice/x\nnumber: 1\n");
        assert_eq!(p.number, 412);
        let p = parse_status(412, b"domain: people/alice/x\\012number: 1\n");
        assert_eq!((p.number, p.domain.as_str()), (412, "x\nnumber: 1"));
        assert_eq!(p.service(), None);
    }

    #[test]
    fn thread_and_file_lines() {
        let t = parse_threads(
            b"number=12 run=sleeping cpu=1 user_ns=5 system_ns=6 voluntary_switches=7 \
              involuntary_switches=8 policy=other priority=0 nice=0 waits=pipe_read name=a b\n",
        );
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].cpu, 1);
        assert_eq!(t[0].waits.as_deref(), Some("pipe_read"));
        assert_eq!(t[0].name, "a b");
        let f = parse_files(
            b"slot=4 kind=process rights=read+write\n\
              fd=1 kind=file access=w id=7 size=10 fs=tmpfs mount=2 rights=write offset=3 \
              path=/tmp/x y\n",
        );
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].slot, Some(4));
        assert!(!f[0].is_file());
        assert_eq!(f[1].fd, Some(1));
        assert_eq!(f[1].offset, Some(3));
        assert_eq!(f[1].path, Some(OsString::from("/tmp/x y")));
    }

    #[test]
    fn stat_lines() {
        let s = parse_stat(
            b"cpu0: user_ns=1 system_ns=2 idle_ns=3 switches=4\ncpu1: user_ns=5 system_ns=6 \
              idle_ns=7 switches=8\ncpus: 2\nuser_ns: 6\nsystem_ns: 8\nidle_ns: 10\n\
              switches: 12\nrunning: 1\ndisk_reads: 9\nboot_time_ns: 100\n",
        );
        assert_eq!(s.cpus.len(), 2);
        assert_eq!(s.cpus[1].1.idle_ns, 7);
        assert_eq!((s.all.user_ns, s.all.system_ns, s.all.idle_ns), (6, 8, 10));
        assert_eq!(s.disk_reads, 9);
        assert_eq!(s.boot_time_ns, 100);
    }
}

#[cfg(test)]
mod program_files_tests {
    #[test]
    fn only_the_files_that_code_runs_from_count() {
        let maps = b"00400000-00401000 r--p 00000000 00:00 7    /system/commands/a\n\
            00401000-00402000 r-xp 00001000 00:00 8    /system/commands/a\n\
            00402000-00403000 r-xp 00001000 00:00 8    /system/commands/a\n\
            7fff0000-7fff1000 r-xp 00000000 00:00 0    [vdso]\nnot a line\n";
        assert_eq!(super::parse_program_files(maps), [8]);
    }
}
