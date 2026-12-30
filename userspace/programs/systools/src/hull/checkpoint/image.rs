// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A checkpoint's image, format 1 (ADR 0952, hull(1)): the files `hull
//! checkpoint` writes in its image folder, and the reader `hull restore`
//! checks them with before it makes anything.
//!
//! An image is a folder. `hull.json` ([`Header`]) says what made it and
//! what it holds: the format, Hull's version and the kernel's record
//! version, the container's ID, the options, the container's clocks, the
//! CPU it ran on, the page size, the vDSO and the process tree.
//! `process-N.rec` and `thread-N-T.rec` are the kernel's records of process
//! N and its thread T (radix-checkpoint(2)), as the kernel wrote them.
//! `memory-N.json` ([`Memory`]) lists process N's mappings and where each
//! one's pages are: in `pages-N.img`, the process's own, page by page; in
//! `shared-K.img`, the pages of the shared memory whose token is K; in
//! another process's, which a fork shared; or in the parent image, a
//! pre-dump's, which `hull.json` names. A System V segment's pages are the
//! segment's, which `ipc.json` carries. `files.json` ([`Files`]) lists the
//! open files by token, with their records and the descriptors that hold
//! them, and `files.img` holds their queues' bytes, the content of deleted
//! and memory files and each System V segment's bytes, whole. `sockets.json`
//! holds the network sockets' records, `ipc.json` the System V objects',
//! `linuxd.json` linuxd's netlink sockets, which the files on them are
//! joined to by node number ([`linuxd`]), `mapped.json` the SHA-256 of each
//! file a mapping maps, and `stats-dump` the times, as CRIU writes them
//! (`stats.rs`).
//!
//! An image is untrusted input. [`Image::read`] reads each file with a
//! bound on its size, checks each number against what it must agree with,
//! and reads each record with radix-checkpoint's readers; the kernel
//! checks each record again as it applies it. Every failure starts with
//! the name of the file it is in.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;

use radix_abi::address_space::{PAGE_SIZE, USER_START, USER_TOP};
use radix_abi::checkpoint::RECORD_VERSION;
use radix_abi::number_space::NUMBER_LIMIT;
use radix_checkpoint::file::{FileKind, FileRecord};
use radix_checkpoint::ipc::{IpcKind, IpcRecord};
use radix_checkpoint::process::ProcessRecord;
use radix_checkpoint::socket::SocketRecord;
use radix_checkpoint::thread::ThreadRecord;
use radix_checkpoint::{MAX, RecordError};
use serde::{Deserialize, Serialize};
use sysapi::dir::{Dir, same};

use super::linuxd;
use crate::hull::plan;
use crate::util::strip_os_error;

/// The format this Hull writes, and the newest it reads.
pub const FORMAT: u32 = 1;

/// The image's description.
pub const HEADER: &str = "hull.json";
/// The open files.
pub const FILES: &str = "files.json";
/// The bytes of the open files' queues and contents, and of the System V
/// segments.
pub const FILES_DATA: &str = "files.img";
/// The network sockets' records.
pub const SOCKETS: &str = "sockets.json";
/// The System V objects' records.
pub const IPC: &str = "ipc.json";
/// The SHA-256 of each file a mapping maps.
pub const MAPPED: &str = "mapped.json";
/// linuxd's state.
pub const LINUXD: &str = "linuxd.json";

/// The most pre-dump images a chain may hold behind its last image.
pub const CHAIN_MAX: usize = 16;

/// The most bytes of a deleted file's content an image carries, as CRIU's
/// default ghost limit: a larger one refuses the checkpoint.
pub const CONTENT_MAX: u64 = 1 << 20;

/// The most bytes of a memory file an image carries.
pub const MEMORY_FILE_MAX: u64 = 1 << 32;

/// The most bytes of a JSON file of an image that a reader takes.
const JSON_MAX: u64 = 64 << 20;

/// The most threads a process of an image may have.
const THREADS_MAX: usize = 1 << 16;

/// The most bytes of a vDSO build ID: radix-address-space(2)'s `map_vdso`
/// takes no more.
const BUILD_ID_MAX: usize = 64;

/// The highest descriptor number an image may name: the kernel's slots
/// end long before it.
const FD_MAX: u32 = 1 << 24;

/// The network space settings a checkpoint carries, which a container's
/// programs may have changed through linuxd (radix-network-space(2)'s
/// `setting`).
pub const SETTINGS: [&str; 4] =
    ["ip_forward", "ping_group_range", "ip_unprivileged_port_start", "ip_local_port_range"];

/// The record of process `pid`.
#[must_use]
pub fn process_name(pid: u32) -> String {
    format!("process-{pid}.rec")
}

/// The record of thread `tid` of process `pid`.
#[must_use]
pub fn thread_name(pid: u32, tid: u32) -> String {
    format!("thread-{pid}-{tid}.rec")
}

/// Process `pid`'s mappings.
#[must_use]
pub fn memory_name(pid: u32) -> String {
    format!("memory-{pid}.json")
}

/// Process `pid`'s own pages.
#[must_use]
pub fn pages_name(pid: u32) -> String {
    format!("pages-{pid}.img")
}

/// The pages of the shared memory whose token is `token`.
#[must_use]
pub fn shared_name(token: u64) -> String {
    format!("shared-{token:016x}.img")
}

/// `hull.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// [`FORMAT`] when it was written.
    pub format: u32,
    /// The version of Hull that wrote it.
    pub hull: String,
    /// The version of the kernel's records in it (radix-checkpoint(2)'s
    /// RECORD_VERSION).
    pub records: u32,
    /// The container's ID.
    pub id: String,
    /// What `hull checkpoint` was asked.
    pub options: Options,
    /// The pre-dump image this one's unchanged pages are in, as
    /// `--parent-path` named it: relative to this image's folder.
    pub parent: Option<String>,
    /// The container's clocks when it was frozen.
    pub clocks: Clocks,
    /// The processor it ran on.
    pub cpu: Cpu,
    /// The size of a page.
    pub page_size: u64,
    /// The vDSO its programs had, if any had one.
    pub vdso: Option<Vdso>,
    /// The container's processes, parents before their children.
    pub processes: Vec<ProcessEntry>,
    /// The network space's settings, [`SETTINGS`], for a container with a
    /// space of its own.
    pub settings: Vec<Setting>,
}

/// The options of the checkpoint an image is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    /// `--leave-running`.
    pub leave_running: bool,
    /// `--tcp-established`.
    pub tcp_established: bool,
    /// `--file-locks`.
    pub file_locks: bool,
    /// `--pre-dump`: the image holds memory alone, for a later checkpoint
    /// to name as its parent.
    pub pre_dump: bool,
}

/// The container's clocks, each as its programs read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clocks {
    /// CLOCK_MONOTONIC, in nanoseconds.
    pub monotonic_ns: u64,
    /// CLOCK_BOOTTIME, in nanoseconds.
    pub boottime_ns: u64,
    /// CLOCK_REALTIME, in nanoseconds since 1970: no restore moves it,
    /// and it says how long the container was away.
    pub realtime_ns: u64,
}

/// The processor an image's programs ran on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cpu {
    /// The extended state components its threads' records hold (XCR0),
    /// which the kernel checks against this processor's at restore.
    pub xsave: u64,
    /// The features of [`FEATURES`] it has, which a program built for an
    /// x86-64 psABI level may use without asking.
    pub features: Vec<String>,
}

/// The features the x86-64 psABI levels v2, v3 and v4 name, as std's
/// feature detection names them.
pub const FEATURES: [&str; 20] = [
    "cmpxchg16b",
    "popcnt",
    "sse3",
    "sse4.1",
    "sse4.2",
    "ssse3",
    "avx",
    "avx2",
    "bmi1",
    "bmi2",
    "f16c",
    "fma",
    "lzcnt",
    "movbe",
    "xsave",
    "avx512f",
    "avx512bw",
    "avx512cd",
    "avx512dq",
    "avx512vl",
];

impl Cpu {
    /// The features of `self` that a processor with `has` lacks.
    #[must_use]
    pub fn lacking<'a>(&'a self, has: &[String]) -> Vec<&'a str> {
        let has: BTreeSet<&str> = has.iter().map(String::as_str).collect();
        self.features.iter().map(String::as_str).filter(|feature| !has.contains(feature)).collect()
    }
}

/// The features of [`FEATURES`] this processor has.
#[must_use]
#[cfg(target_arch = "x86_64")]
pub fn features() -> Vec<String> {
    use std::arch::is_x86_feature_detected as has;
    let found = [
        has!("cmpxchg16b"),
        has!("popcnt"),
        has!("sse3"),
        has!("sse4.1"),
        has!("sse4.2"),
        has!("ssse3"),
        has!("avx"),
        has!("avx2"),
        has!("bmi1"),
        has!("bmi2"),
        has!("f16c"),
        has!("fma"),
        has!("lzcnt"),
        has!("movbe"),
        has!("xsave"),
        has!("avx512f"),
        has!("avx512bw"),
        has!("avx512cd"),
        has!("avx512dq"),
        has!("avx512vl"),
    ];
    FEATURES.iter().zip(found).filter(|(_, has)| *has).map(|(name, _)| (*name).into()).collect()
}

/// No processor but x86-64's has a psABI level Hull checks.
#[must_use]
#[cfg(not(target_arch = "x86_64"))]
pub fn features() -> Vec<String> {
    Vec::new()
}

/// The vDSO an image's programs had (ADR 0955): a restore onto another
/// build maps this kernel's at the same place if its entry table holds at
/// least `entries` entries, and lets no thread go on inside it but in the
/// table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vdso {
    /// Its build ID, in hexadecimal: empty where the kernel does not name
    /// it, which a restore takes as another build than any, so that no
    /// thread inside the vDSO goes on.
    pub build_id: String,
    /// How many entries its table has: 0 where the build ID is not known.
    pub entries: u32,
}

impl Vdso {
    /// The build ID's bytes.
    ///
    /// # Errors
    ///
    /// When it is not hexadecimal, or longer than the kernel takes.
    pub fn build_id(&self) -> Result<Vec<u8>, String> {
        let text = &self.build_id;
        if !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("the vDSO's build ID {text:?} is not hexadecimal"));
        }
        if !text.len().is_multiple_of(2) || text.len() / 2 > BUILD_ID_MAX {
            return Err(format!("the vDSO's build ID {text:?} is not of whole bytes up to 64"));
        }
        // Each pair of hexadecimal digits is one byte, and ASCII.
        let digit = |byte: u8| char::from(byte).to_digit(16).map_or(0, |digit| digit as u8);
        Ok(text.as_bytes().chunks(2).map(|pair| digit(pair[0]) << 4 | digit(pair[1])).collect())
    }
}

/// `bytes` in hexadecimal, as [`Vdso::build_id`] reads it.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(2 * bytes.len()), |mut text, byte| {
        // A String takes every write.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Copies `size` bytes of `from` at `offset` to `to` at `at`, a piece at a
/// time.
///
/// # Errors
///
/// What a read or a write failed with; a file that ends first is
/// [`std::io::ErrorKind::UnexpectedEof`].
pub fn copy_range(from: &File, offset: u64, to: &File, at: u64, size: u64) -> std::io::Result<()> {
    const PIECE: u64 = 1 << 16;
    let mut piece = vec![0u8; PIECE.min(size) as usize];
    let mut done = 0;
    while done < size {
        let len = (size - done).min(PIECE) as usize;
        from.read_exact_at(&mut piece[..len], offset + done)?;
        to.write_all_at(&piece[..len], at + done)?;
        done += len as u64;
    }
    Ok(())
}

/// A process of an image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessEntry {
    /// Its number in the container.
    pub pid: u32,
    /// Its parent's, 0 for process 1, whose parent is the keeper.
    pub parent: u32,
    /// Its threads' numbers, in the order they were made.
    pub threads: Vec<u32>,
    /// Its machine number when it was saved, by which the next image of
    /// a pre-dump chain tells it from a process that took its number
    /// since: only the same process's pages may be left to the parent.
    pub machine: u64,
}

/// A setting of the network space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// One of [`SETTINGS`].
    pub name: String,
    /// Its text, as the kernel showed it.
    pub value: String,
}

/// `memory-N.json`: a process's mappings, in order of address.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    pub regions: Vec<Region>,
}

/// One mapping, as radix-address-space(2)'s `regions` gave it, with where
/// its pages are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    /// Its first address.
    pub start: u64,
    /// The address past its last.
    pub end: u64,
    /// The radix-address-space(2) rights it is mapped with.
    pub rights: u64,
    /// For a mapping of a file or of shared pages, the offset of its first
    /// page there.
    pub offset: u64,
    /// For shared pages, their token: mappings with one token map the same
    /// pages. For a shared mapping of a file, the number its node had.
    pub token: u64,
    /// What it maps.
    pub kind: Mapping,
    /// radix-checkpoint(2)'s RegionFlags.
    pub flags: u32,
    /// The path in the container's view of the file it maps.
    pub path: Option<String>,
    /// The name `PR_SET_VMA_ANON_NAME` gave it.
    pub name: Option<String>,
    /// Where its pages are, in order of address. Pages no run names hold
    /// zeros, or for a mapping of a file what the file holds there.
    pub runs: Vec<Run>,
}

impl Region {
    /// How many bytes it maps.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.end - self.start
    }

    /// Whether `address` is in it.
    #[must_use]
    pub fn holds(&self, address: u64) -> bool {
        (self.start..self.end).contains(&address)
    }
}

/// The stretches of `start` to `end` that one mapping each of `regions`,
/// which are in order, or none holds whole: where each starts and ends, and
/// its mapping.
pub fn stretches(
    regions: &[Region],
    start: u64,
    end: u64,
) -> impl Iterator<Item = (u64, u64, Option<&Region>)> {
    let mut at = start;
    std::iter::from_fn(move || {
        if at >= end {
            return None;
        }
        let next = regions.get(regions.partition_point(|region| region.end <= at));
        let (to, held) = match next {
            Some(region) if region.start <= at => (region.end, next),
            Some(region) => (region.start, None),
            None => (end, None),
        };
        let from = std::mem::replace(&mut at, to.min(end));
        Some((from, at, held))
    })
}

/// What a mapping maps: radix-checkpoint(2)'s RegionKind, but `other`,
/// which no image holds, as a checkpoint refuses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mapping {
    PrivateAnonymous,
    PrivateFile,
    SharedAnonymous,
    MemoryFile,
    Segment,
    /// A shared mapping of a file on a disk or in a tmpfs, whose pages are
    /// the file's: the image has only where it is, and a restore maps the
    /// file its path leads to.
    SharedFile,
    Vdso,
    /// The clock page and the clock offsets page below the vDSO, which
    /// `map_vdso` maps with it.
    Clock,
}

impl Mapping {
    /// Whether its pages are shared ones, written once to `shared-K.img`
    /// whatever process maps them.
    #[must_use]
    pub fn shared(self) -> bool {
        matches!(self, Mapping::SharedAnonymous | Mapping::MemoryFile | Mapping::Segment)
    }
}

/// A run of a mapping's pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// Its first page's address.
    pub address: u64,
    /// How many pages.
    pub pages: u64,
    /// Where they are.
    pub from: Source,
}

/// Where a run's pages are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    /// In this image's pages file, from its page `at`: `pages-N.img` for
    /// private memory, `shared-K.img` for shared memory.
    Image { at: u64 },
    /// The same pages, until either side writes, as process `process`'s at
    /// `address`: what a fork left.
    Process { process: u32, address: u64 },
    /// Unchanged since the parent image, which has them.
    Parent,
}

/// A place in `files.img`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extent {
    pub offset: u64,
    pub size: u64,
}

impl Extent {
    /// Whether it lies within a file of `len` bytes.
    #[must_use]
    pub fn within(&self, len: u64) -> bool {
        self.offset.checked_add(self.size).is_some_and(|end| end <= len)
    }
}

/// `files.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Files {
    pub files: Vec<OpenFile>,
}

/// An open file description, and every descriptor that holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenFile {
    /// Its token, which its record has too.
    pub token: u64,
    /// The kernel's record of it (radix-checkpoint(2)).
    #[serde(with = "base64_bytes")]
    pub record: Vec<u8>,
    /// Its queues' bytes in `files.img`, as many as the record counts.
    pub data: Option<Extent>,
    /// The content of a deleted file or a memory file in `files.img`.
    pub content: Option<Extent>,
    /// The descriptors that hold it: none for a file only in flight on a
    /// Unix socket.
    pub holders: Vec<Holder>,
    /// For a pipe or socket whose other end is outside the container:
    /// which of process 1's standard descriptors it was, which a restore
    /// gives the new runtime's of that number.
    pub stdio: Option<u32>,
    /// For a terminal whose other end is outside the container and which is
    /// none of process 1's standard descriptors: that the terminal is
    /// theirs, the container's console, as a shell opens it again through
    /// `/dev/tty`. A restore opens the new console again for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub console: bool,
    /// For a Unix socket bound to a name: what the name showed, if a
    /// socket's name was still there.
    pub name_access: Option<NameAccess>,
    /// For a file opened through `/proc/self` or `/proc/thread-self`: the
    /// process whose own folder that was, if a process of the container's
    /// still has the file in its own ([`proc_self_as`]). A fork or a socket
    /// passes the description on, so its holders do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opener: Option<u32>,
}

/// `path`, which a program opened through `/proc/self` or
/// `/proc/thread-self`, with those taken as process `pid`'s own folder and
/// its first thread's, as linuxd's links read for it; none for a path
/// through neither. The kernel keeps the path the program named, links
/// and all, and those links lead to the process that looks: from the
/// keeper, which has no number in the container, to none.
#[must_use]
pub fn proc_self_as(path: &[u8], pid: u32) -> Option<Vec<u8>> {
    let links = [
        (b"/proc/self".as_slice(), format!("/proc/{pid}")),
        (b"/proc/thread-self".as_slice(), format!("/proc/{pid}/task/{pid}")),
    ];
    links.into_iter().find_map(|(link, target)| {
        let rest = path.strip_prefix(link)?;
        (rest.is_empty() || rest.starts_with(b"/")).then(|| [target.as_bytes(), rest].concat())
    })
}

/// The owner, group and mode a bound Unix socket's name showed in the
/// container's view at the checkpoint, which a restore gives the name it
/// makes again, as CRIU does: made by the keeper, the name would show the
/// keeper's, and a connect needs the write bit the program's own had.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameAccess {
    /// The owner, as the container's user map numbers it.
    pub owner: u32,
    /// The group, likewise.
    pub group: u32,
    /// The permission bits, `st_mode & 07777`.
    pub mode: u32,
}

/// A descriptor that holds an open file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Holder {
    /// The process's number in the container.
    pub process: u32,
    /// The descriptor's number.
    pub fd: u32,
}

/// `sockets.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sockets {
    pub sockets: Vec<Connection>,
}

/// A network socket's connection, listener or bound socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    /// The token of the open file it is.
    pub token: u64,
    /// The kernel's socket record (radix-checkpoint(2)).
    #[serde(with = "base64_bytes")]
    pub record: Vec<u8>,
    /// The bytes it had to read and to send, in `files.img`.
    pub data: Option<Extent>,
}

/// `ipc.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ipc {
    pub objects: Vec<IpcObject>,
}

/// A System V segment or semaphore set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IpcObject {
    /// The kernel's ipc record (radix-checkpoint(2)), whose processes are
    /// named by their machine numbers when it was written.
    #[serde(with = "base64_bytes")]
    pub record: Vec<u8>,
    /// A segment's bytes in `files.img`, all its pages from the first:
    /// none for a semaphore set.
    pub data: Option<Extent>,
}

/// `mapped.json`: the SHA-256, in hexadecimal, of each file a mapping maps,
/// by its path in the container's view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapped {
    pub files: BTreeMap<String, String>,
}

/// Bytes as base64 text, for records in JSON.
mod base64_bytes {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = <&str>::deserialize(deserializer)?;
        STANDARD.decode(text).map_err(serde::de::Error::custom)
    }
}

/// A process of an image, read and checked.
#[derive(Debug, Clone)]
pub struct Process {
    /// Its number and its parent's, and its threads'.
    pub entry: ProcessEntry,
    /// Its record: empty in a pre-dump.
    pub record: Vec<u8>,
    /// Its threads' records, in the order of `entry.threads`: none in a
    /// pre-dump.
    pub threads: Vec<Vec<u8>>,
    pub memory: Memory,
    /// Whether it had ended and waited for its parent (a zombie): its
    /// record says how, and it has no threads or memory.
    pub ended: bool,
}

/// An image, read and checked.
#[derive(Debug, Clone)]
pub struct Image {
    pub header: Header,
    /// In the order of `hull.json`, parents first.
    pub processes: Vec<Process>,
    /// None in a pre-dump.
    pub files: Vec<OpenFile>,
    pub sockets: Vec<Connection>,
    pub ipc: Vec<IpcObject>,
    pub mapped: BTreeMap<String, String>,
    /// linuxd's state: one without sockets in a pre-dump.
    pub linuxd: linuxd::State,
}

/// The words a record reader's refusal is said in.
#[must_use]
pub fn record_error(error: RecordError) -> String {
    match error {
        RecordError::Truncated => "it ends before its length".into(),
        RecordError::Magic => "it is no checkpoint record".into(),
        RecordError::Version => "it is of another version".into(),
        RecordError::Kind => "it is of another kind".into(),
        RecordError::Length => "its length is wrong".into(),
        RecordError::Entry => "an entry runs past its end".into(),
        RecordError::Padding => "its padding is not zeros".into(),
        RecordError::Full => "it is too long".into(),
        RecordError::Tag(tag) => format!("it has field {tag}, which no record of its kind has"),
        RecordError::Size(tag) => format!("its field {tag} has the wrong size"),
        RecordError::Twice(tag) => format!("its field {tag} is there twice"),
        RecordError::Missing(tag) => format!("it lacks field {tag}"),
        RecordError::Invalid(tag) => format!("its field {tag} has a value no restore takes"),
    }
}

/// The bytes of the file `name` of `dir`, which holds at most `max`.
fn read_bytes(dir: &Dir, name: &str, max: u64) -> Result<Vec<u8>, String> {
    dir.read(name, max).map(|(bytes, _)| bytes).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!("{name}: the image has no such file")
        } else {
            format!("{name}: {}", strip_os_error(&error))
        }
    })
}

/// The JSON file `name` of `dir`.
fn read_json<T: for<'de> Deserialize<'de>>(dir: &Dir, name: &str) -> Result<T, String> {
    let bytes = read_bytes(dir, name, JSON_MAX)?;
    serde_json::from_slice(&bytes).map_err(|error| format!("{name}: {error}"))
}

/// How many bytes the plain file `name` of `dir` holds.
fn file_size(dir: &Dir, name: &str) -> Result<u64, String> {
    let stat = dir
        .stat_at(name)
        .map_err(|error| format!("{name}: {}", strip_os_error(&error)))?
        .ok_or_else(|| format!("{name}: the image has no such file"))?;
    if stat.st_mode & libc::S_IFMT != libc::S_IFREG {
        return Err(format!("{name}: not a plain file"));
    }
    u64::try_from(stat.st_size).map_err(|_| format!("{name}: its size is not a size"))
}

/// How many whole pages the pages file `name` of `dir` holds.
fn pages_in(dir: &Dir, name: &str) -> Result<u64, String> {
    let size = file_size(dir, name)?;
    if !size.is_multiple_of(PAGE_SIZE) {
        return Err(format!("{name}: {size} bytes are not whole pages"));
    }
    Ok(size / PAGE_SIZE)
}

/// Reads `hull.json` of the image in `dir`, and checks what can be checked
/// of it alone.
///
/// # Errors
///
/// A file that cannot be read, is no header, or is of a format or record
/// version this Hull does not read, each said with `hull.json:` first.
pub fn read_header(dir: &Dir) -> Result<Header, String> {
    let header: Header = read_json(dir, HEADER).map_err(|why| {
        // A newer format's fields are unknown to this one: say which
        // format it is when that much reads.
        match read_json::<serde_json::Value>(dir, HEADER).ok().and_then(|v| v["format"].as_u64()) {
            Some(format) if format > u64::from(FORMAT) => format!("{HEADER}: {}", newer(format)),
            _ => why,
        }
    })?;
    check_header(&header).map_err(|why| format!("{HEADER}: {why}"))?;
    Ok(header)
}

/// Whether `path`, a parent image's as `--parent-path` gives it and
/// `hull.json` names it, is `../NAME`: a folder beside the image's own, as
/// Podman keeps its pre-checkpoint. An image is untrusted, and names no
/// other folder for a restore to read.
#[must_use]
pub fn is_sibling(path: &str) -> bool {
    path.strip_prefix("../").is_some_and(|name| {
        !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0'])
    })
}

/// The refusal of an image of a format after [`FORMAT`].
fn newer(format: u64) -> String {
    format!(
        "the image is of format {format}, which a newer Hull writes; this one reads format {FORMAT}"
    )
}

fn check_header(header: &Header) -> Result<(), String> {
    if header.format == 0 {
        return Err("format 0 is no format".into());
    }
    if header.format > FORMAT {
        return Err(newer(header.format.into()));
    }
    if header.records != RECORD_VERSION {
        return Err(format!(
            "its kernel records are of version {}, and this kernel reads version {RECORD_VERSION}",
            header.records
        ));
    }
    if header.page_size != PAGE_SIZE {
        let size = header.page_size;
        return Err(format!("its pages are of {size} bytes, and this machine's of {PAGE_SIZE}"));
    }
    crate::hull::state::check_id(&header.id).map_err(|failure| failure.message)?;
    if let Some(parent) = &header.parent
        && !is_sibling(parent)
    {
        return Err(format!("its parent {parent:?} is not ../NAME, a folder beside the image's"));
    }
    if let Some(vdso) = &header.vdso {
        vdso.build_id()?;
    }
    for Setting { name, value } in &header.settings {
        if !SETTINGS.contains(&name.as_str()) {
            return Err(format!("its network setting {name:?} is not one Hull sets"));
        }
        if plan::setting_value_of(name, value).is_none() {
            return Err(format!(
                "its network setting {name} is {value:?}, which no bundle's linux.sysctl may set"
            ));
        }
    }
    check_tree(&header.processes)
}

/// Checks the process tree: numbers in range and each once, a parent that
/// comes before its child, process 1 alone with its parent outside the
/// container, and the threads of each.
fn check_tree(processes: &[ProcessEntry]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for entry in processes {
        let pid = entry.pid;
        if pid == 0 || pid >= NUMBER_LIMIT || !seen.insert(pid) {
            return Err(format!("process {pid} is not a number a process may have, or is twice"));
        }
        match (pid, entry.parent) {
            (1, 0) => {}
            (_, 0) => {
                return Err(format!("process {pid}'s parent is outside the container"));
            }
            (_, parent) if !seen.contains(&parent) || parent == pid => {
                return Err(format!("process {pid}'s parent {parent} does not come before it"));
            }
            _ => {}
        }
        let mut threads = BTreeSet::new();
        if entry.threads.len() > THREADS_MAX {
            return Err(format!("process {pid} has more than {THREADS_MAX} threads"));
        }
        for &tid in &entry.threads {
            if tid == 0 || tid >= NUMBER_LIMIT || !threads.insert(tid) {
                return Err(format!("process {pid}'s thread {tid} is no number, or is twice"));
            }
        }
    }
    if !processes.is_empty() && !seen.contains(&1) {
        return Err("it has no process 1".into());
    }
    Ok(())
}

impl Image {
    /// Reads the image in `dir` whole, checking each file as the module
    /// says, but the pages, which a restore reads as it loads them.
    ///
    /// # Errors
    ///
    /// The first thing wrong, said with the name of its file first.
    pub fn read(dir: &Dir) -> Result<Image, String> {
        let header = read_header(dir)?;
        let full = !header.options.pre_dump;
        let mut processes = Vec::with_capacity(header.processes.len());
        let pids: BTreeSet<u32> = header.processes.iter().map(|entry| entry.pid).collect();
        let mut before = BTreeSet::new();
        let mut shared = BTreeMap::new();
        for entry in &header.processes {
            let (record, threads, ended) =
                if full { read_records(dir, entry)? } else { (Vec::new(), Vec::new(), false) };
            let name = memory_name(entry.pid);
            let memory: Memory = read_json(dir, &name)?;
            if ended && (!threads.is_empty() || !memory.regions.is_empty()) {
                return Err(format!(
                    "{}: it had ended, and the image gives it threads or memory",
                    process_name(entry.pid)
                ));
            }
            let pages = pages_in(dir, &pages_name(entry.pid))?;
            let context = Context { before: &before, parent: header.parent.is_some(), pages };
            check_memory(dir, &memory, &context, &mut shared, header.vdso.is_some())
                .map_err(|why| format!("{name}: {why}"))?;
            before.insert(entry.pid);
            let entry = entry.clone();
            processes.push(Process { entry, record, threads, memory, ended });
        }
        let mut image = Image {
            header,
            processes,
            files: Vec::new(),
            sockets: Vec::new(),
            ipc: Vec::new(),
            mapped: BTreeMap::new(),
            linuxd: linuxd::State::default(),
        };
        if full {
            image.read_rest(dir, &pids)?;
        }
        Ok(image)
    }

    /// The files of a full image beyond the processes': files, sockets,
    /// System V objects, the mapped files' digests and linuxd's state.
    fn read_rest(&mut self, dir: &Dir, pids: &BTreeSet<u32>) -> Result<(), String> {
        let data_len = file_size(dir, FILES_DATA)?;
        let files: Files = read_json(dir, FILES)?;
        check_files(&files, pids, data_len).map_err(|why| format!("{FILES}: {why}"))?;
        let sockets: Sockets = read_json(dir, SOCKETS)?;
        check_sockets(&sockets, &files, data_len).map_err(|why| format!("{SOCKETS}: {why}"))?;
        let ipc: Ipc = read_json(dir, IPC)?;
        let segments = check_ipc(&ipc, data_len).map_err(|why| format!("{IPC}: {why}"))?;
        check_segments(&self.processes, &segments)?;
        let mapped: Mapped = read_json(dir, MAPPED)?;
        check_mapped(&mapped).map_err(|why| format!("{MAPPED}: {why}"))?;
        let linuxd: linuxd::State = read_json(dir, LINUXD)?;
        linuxd.check().map_err(|why| format!("{LINUXD}: {why}"))?;
        self.files = files.files;
        self.sockets = sockets.sockets;
        self.ipc = ipc.objects;
        self.mapped = mapped.files;
        self.linuxd = linuxd;
        Ok(())
    }

    /// The process numbered `pid`.
    #[must_use]
    pub fn process(&self, pid: u32) -> Option<&Process> {
        self.processes.iter().find(|process| process.entry.pid == pid)
    }
}

/// A process's record, its threads' records, and whether it had ended.
type Records = (Vec<u8>, Vec<Vec<u8>>, bool);

/// The records of process `entry` and its threads, each read and checked
/// against the tree, and whether the process had ended.
fn read_records(dir: &Dir, entry: &ProcessEntry) -> Result<Records, String> {
    let name = process_name(entry.pid);
    let record = read_bytes(dir, &name, MAX as u64)?;
    let read =
        ProcessRecord::read(&record).map_err(|why| format!("{name}: {}", record_error(why)))?;
    if read.numbers.pid != entry.pid || read.numbers.parent != entry.parent {
        return Err(format!(
            "{name}: it is of process {} with parent {}, where {HEADER} has {} with parent {}",
            read.numbers.pid, read.numbers.parent, entry.pid, entry.parent
        ));
    }
    let mut threads = Vec::with_capacity(entry.threads.len());
    for &tid in &entry.threads {
        let name = thread_name(entry.pid, tid);
        let record = read_bytes(dir, &name, MAX as u64)?;
        let read =
            ThreadRecord::read(&record).map_err(|why| format!("{name}: {}", record_error(why)))?;
        if read.number != tid {
            return Err(format!("{name}: it is of thread {}", read.number));
        }
        threads.push(record);
    }
    let ended = read.ended.is_some();
    Ok((record, threads, ended))
}

/// What a process's runs are checked against.
struct Context<'a> {
    /// The image's processes before this one, which a restore has made
    /// when it makes this one: the only ones whose pages it may share.
    before: &'a BTreeSet<u32>,
    /// Whether the image has a parent, which runs may name.
    parent: bool,
    /// How many pages the process's own pages file holds.
    pages: u64,
}

/// Checks a process's mappings: in order, apart, whole pages within user
/// memory, each with what its kind needs, and its runs within it and
/// within the files they name. Notes how many pages each shared pages
/// file holds in `shared`.
fn check_memory(
    dir: &Dir,
    memory: &Memory,
    context: &Context<'_>,
    shared: &mut BTreeMap<u64, u64>,
    vdso: bool,
) -> Result<(), String> {
    let mut last_end = USER_START;
    for region in &memory.regions {
        let Region { start, end, .. } = *region;
        if start < last_end || end <= start || end > USER_TOP || !whole_pages(start, end) {
            return Err(format!("the mapping {start:#x}-{end:#x} is out of order or of no pages"));
        }
        last_end = end;
        let of_file = matches!(region.kind, Mapping::PrivateFile | Mapping::SharedFile);
        if of_file && region.path.is_none() {
            return Err(format!("the mapping at {start:#x} maps a file and names none"));
        }
        if region.kind == Mapping::Vdso && !vdso {
            return Err(format!("the mapping at {start:#x} is a vDSO, and the image names none"));
        }
        let pageless = matches!(
            region.kind,
            Mapping::Segment | Mapping::SharedFile | Mapping::Vdso | Mapping::Clock
        );
        if pageless && !region.runs.is_empty() {
            return Err(format!("the mapping at {start:#x} has pages, which its kind has not"));
        }
        let pages = if region.kind.shared() && has_image_runs(region) {
            let name = shared_name(region.token);
            match shared.get(&region.token) {
                Some(&pages) => pages,
                None => {
                    let pages = pages_in(dir, &name)?;
                    shared.insert(region.token, pages);
                    pages
                }
            }
        } else {
            context.pages
        };
        check_runs(region, context, pages)?;
    }
    Ok(())
}

/// Whether `start` and `end` are page boundaries.
fn whole_pages(start: u64, end: u64) -> bool {
    start.is_multiple_of(PAGE_SIZE) && end.is_multiple_of(PAGE_SIZE)
}

/// Whether any run of `region` is in this image's pages.
fn has_image_runs(region: &Region) -> bool {
    region.runs.iter().any(|run| matches!(run.from, Source::Image { .. }))
}

/// Checks a mapping's runs: in order and apart within it, each from a
/// place it may come from: `pages` pages of a pages file, another process
/// of the image, or the parent image.
fn check_runs(region: &Region, context: &Context<'_>, pages: u64) -> Result<(), String> {
    let mut next = region.start;
    for run in &region.runs {
        let Run { address, pages: count, from } = *run;
        let end = count.checked_mul(PAGE_SIZE).and_then(|size| address.checked_add(size));
        let Some(end) = end.filter(|&end| {
            count > 0 && address >= next && end <= region.end && address.is_multiple_of(PAGE_SIZE)
        }) else {
            return Err(format!("a run at {address:#x} is outside its mapping or out of order"));
        };
        next = end;
        match from {
            Source::Image { at } if at.checked_add(count).is_none_or(|last| last > pages) => {
                return Err(format!("the run at {address:#x} is past the end of its pages"));
            }
            Source::Process { process, address: theirs } => {
                if region.kind.shared() || !context.before.contains(&process) {
                    return Err(format!(
                        "the run at {address:#x} shares the pages of process {process}, which \
                         it cannot"
                    ));
                }
                if !theirs.is_multiple_of(PAGE_SIZE) {
                    return Err(format!("the run at {address:#x} names {theirs:#x}, no page"));
                }
            }
            Source::Parent if !context.parent => {
                return Err(format!("the run at {address:#x} is in a parent image it has not"));
            }
            Source::Image { .. } | Source::Parent => {}
        }
    }
    Ok(())
}

/// Checks the open files: each token once, each record whole and of its
/// token, its bytes where `files.img` has them, and each descriptor of a
/// process of the image, held once.
fn check_files(files: &Files, pids: &BTreeSet<u32>, data_len: u64) -> Result<(), String> {
    let mut tokens = BTreeSet::new();
    let mut held = BTreeSet::new();
    for file in &files.files {
        let token = file.token;
        if !tokens.insert(token) {
            return Err(format!("the file {token:#x} is there twice"));
        }
        let record = file_record(file)?;
        if record.data_size() != file.data.map_or(0, |data| data.size) {
            return Err(format!("the file {token:#x}'s bytes are not as many as its record says"));
        }
        for extent in [file.data, file.content].into_iter().flatten() {
            if !extent.within(data_len) {
                return Err(format!(
                    "the file {token:#x}'s bytes are past the end of {FILES_DATA}"
                ));
            }
        }
        if let Some(content) = file.content {
            // A memory file's content is its whole size; a deleted file's is
            // bounded as CRIU bounds it.
            let fits = match record.memory {
                Some(memory) => content.size == memory.size && content.size <= MEMORY_FILE_MAX,
                None => content.size <= CONTENT_MAX,
            };
            if !fits {
                return Err(format!("the file {token:#x}'s content is not of a size it can have"));
            }
        }
        if file.stdio.is_some_and(|n| n > 2) {
            return Err(format!("the file {token:#x} is no standard descriptor"));
        }
        if file.console && (file.stdio.is_some() || record.kind != FileKind::Terminal) {
            return Err(format!("the file {token:#x} is no other opening of the console"));
        }
        if let Some(pid) = file.opener.filter(|pid| !pids.contains(pid)) {
            return Err(format!(
                "the file {token:#x} was opened by process {pid}, which is not the image's"
            ));
        }
        for holder in &file.holders {
            if !pids.contains(&holder.process) || holder.fd >= FD_MAX || !held.insert(*holder) {
                return Err(format!(
                    "descriptor {} of process {} is no descriptor of the image's, or is held \
                     twice",
                    holder.fd, holder.process
                ));
            }
        }
    }
    Ok(())
}

/// The record of `file`, read and checked against its token.
///
/// # Errors
///
/// What makes it no file record, or one of another file.
pub fn file_record(file: &OpenFile) -> Result<FileRecord<'_>, String> {
    let token = file.token;
    let record = FileRecord::read(&file.record)
        .map_err(|why| format!("the file {token:#x}'s record: {}", record_error(why)))?;
    if record.token != token {
        return Err(format!("the file {token:#x}'s record is of the file {:#x}", record.token));
    }
    Ok(record)
}

/// Checks the network sockets: each of a network socket of the files, once,
/// with its record whole and its bytes where `files.img` has them.
fn check_sockets(sockets: &Sockets, files: &Files, data_len: u64) -> Result<(), String> {
    let inet: BTreeSet<u64> = files
        .files
        .iter()
        .filter(|file| file_record(file).is_ok_and(|record| record.kind == FileKind::Inet))
        .map(|file| file.token)
        .collect();
    let mut seen = BTreeSet::new();
    for socket in &sockets.sockets {
        let token = socket.token;
        if !inet.contains(&token) || !seen.insert(token) {
            return Err(format!("the socket {token:#x} is no network socket's, or is twice"));
        }
        let record = SocketRecord::read(&socket.record)
            .map_err(|why| format!("the socket {token:#x}'s record: {}", record_error(why)))?;
        let size = socket.data.map_or(0, |data| data.size);
        if record.data_len() != size || socket.data.is_some_and(|data| !data.within(data_len)) {
            return Err(format!("the socket {token:#x}'s bytes are not where its record says"));
        }
    }
    if let Some(token) = inet.difference(&seen).next() {
        return Err(format!("the network socket {token:#x} has no record"));
    }
    Ok(())
}

/// Checks the System V objects: each record whole and each number once, a
/// segment's pages whole in `files.img` and a set without bytes. The
/// tokens of the segments' pages, which the processes' mappings of them
/// name.
fn check_ipc(ipc: &Ipc, data_len: u64) -> Result<BTreeSet<u64>, String> {
    let mut ids = BTreeSet::new();
    let mut segments = BTreeSet::new();
    for (index, object) in ipc.objects.iter().enumerate() {
        let record = IpcRecord::read(&object.record)
            .map_err(|why| format!("object {index}'s record: {}", record_error(why)))?;
        let id = record.head.id;
        if !ids.insert((record.head.kind == IpcKind::Segment, id)) {
            return Err(format!("object {index} has the number {id} of another"));
        }
        let whole = record.head.size.div_ceil(PAGE_SIZE).checked_mul(PAGE_SIZE);
        let fits = match (record.head.kind, object.data) {
            (IpcKind::Segment, Some(data)) => Some(data.size) == whole && data.within(data_len),
            (IpcKind::Set, None) => true,
            _ => false,
        };
        if !fits {
            return Err(format!("object {index}'s bytes are not its pages in {FILES_DATA}"));
        }
        if record.head.kind == IpcKind::Segment {
            let token = record.pages.ok_or_else(|| format!("segment {id} has no pages token"))?;
            segments.insert(token);
        }
    }
    Ok(segments)
}

/// Checks that each process maps only the System V segments of `segments`.
fn check_segments(processes: &[Process], segments: &BTreeSet<u64>) -> Result<(), String> {
    for process in processes {
        let maps = process.memory.regions.iter().filter(|r| r.kind == Mapping::Segment);
        if let Some(region) = maps.into_iter().find(|r| !segments.contains(&r.token)) {
            return Err(format!(
                "{}: the segment mapped at {:#x} is not in {IPC}",
                memory_name(process.entry.pid),
                region.start
            ));
        }
    }
    Ok(())
}

/// Checks the mapped files' digests: absolute paths, SHA-256 in
/// hexadecimal.
fn check_mapped(mapped: &Mapped) -> Result<(), String> {
    for (path, digest) in &mapped.files {
        let hex = digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !path.starts_with('/') || !hex {
            return Err(format!("{path:?} has no SHA-256, or is no absolute path"));
        }
    }
    Ok(())
}

/// Checks that `parent`, the header of the image a checkpoint or image of
/// container `id` names as its parent, can be one: a pre-dump of the same
/// container.
///
/// # Errors
///
/// What makes it no parent.
pub fn check_parent(id: &str, parent: &Header) -> Result<(), String> {
    if !parent.options.pre_dump {
        return Err("the parent image is no pre-dump".into());
    }
    if parent.id != id {
        return Err(format!("the parent image is of container {}, and this one {id}", parent.id));
    }
    Ok(())
}

/// Checks `parents`, the folders of the parent image a checkpoint names and
/// of that image's own parents, against the folder `image` it writes to.
///
/// # Errors
///
/// `image` among them, whose files the checkpoint would write over, and more
/// parents than a restore follows.
pub fn check_chain(image: &Dir, parents: &[Dir]) -> Result<(), String> {
    if parents.len() > CHAIN_MAX {
        return Err(format!("with it the image has more than {CHAIN_MAX} parent images"));
    }
    let own = image.stat().map_err(said("--image-path"))?;
    for parent in parents {
        if same(&own, &parent.stat().map_err(said("a parent image"))?) {
            return Err("it is the folder of --image-path, or an image whose parent that is".into());
        }
    }
    Ok(())
}

/// An error with the name of the file it befell.
fn said(name: &str) -> impl Fn(std::io::Error) -> String {
    move |error| format!("{name}: {}", strip_os_error(&error))
}

/// An image folder as a checkpoint writes it: each file made anew, for its
/// owner alone to read, as the image holds the container's memory.
#[derive(Debug)]
pub struct Folder {
    dir: Dir,
    /// The names of the files made in it.
    made: RefCell<BTreeSet<String>>,
}

impl Folder {
    #[must_use]
    pub fn new(dir: Dir) -> Folder {
        Folder { dir, made: RefCell::default() }
    }

    /// The folder.
    #[must_use]
    pub fn dir(&self) -> &Dir {
        &self.dir
    }

    /// Makes the file `name`, in place of one that was there, open to
    /// write.
    ///
    /// # Errors
    ///
    /// What the folder refused, with the file's name.
    pub fn create(&self, name: &str) -> Result<File, String> {
        self.remove(name)?;
        let file = self.dir.create_new(name, 0o600).map_err(said(name))?;
        self.made.borrow_mut().insert(name.into());
        Ok(File::from(file))
    }

    /// Removes the file `name`, if it is there.
    ///
    /// # Errors
    ///
    /// As [`Folder::create`].
    pub fn remove(&self, name: &str) -> Result<(), String> {
        if self.dir.stat_at(name).map_err(said(name))?.is_some() {
            self.dir.unlink(name).map_err(said(name))?;
        }
        Ok(())
    }

    /// Removes every file made in it.
    ///
    /// # Errors
    ///
    /// As [`Folder::create`], for the first that stayed; the rest went.
    pub fn remove_made(&self) -> Result<(), String> {
        let mut done = Ok(());
        for name in self.made.take() {
            done = done.and(self.remove(&name));
        }
        done
    }

    /// Writes `bytes` as the file `name`.
    ///
    /// # Errors
    ///
    /// As [`Folder::create`], and what the write failed with.
    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.create(name)?.write_all(bytes).map_err(said(name))
    }

    /// Writes `value` as the JSON file `name`.
    ///
    /// # Errors
    ///
    /// As [`Folder::write`].
    pub fn json<T: Serialize>(&self, name: &str, value: &T) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(value).map_err(|error| format!("{name}: {error}"))?;
        self.write(name, &text)
    }
}

#[cfg(test)]
mod tests;
