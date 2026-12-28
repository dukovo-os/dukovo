// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One reading of the computer: the kernel's counters in `/processes`
//! (radix-proc(5)) and `/kernel` (radix-sysfs(5)), and the processor's power
//! from metricsd(8), as only it may read that.
//!
//! What is not there or does not read is `None` or left out, and never zero.
//! When a tile says that a number is missing, `cat` the file named here.

use std::collections::HashSet;
use std::fs::{self, Metadata, OpenOptions};
use std::io::Read;
use std::ops::RangeInclusive;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// The most bytes read of one file. `/processes/stat` of a computer with 256
/// processors has a tenth of it.
const FILE_MOST: u64 = 256 * 1024;

/// The most disks, cards, chips and filesystems looked at.
const PARTS_MOST: usize = 64;

/// The limits that a sensor can have, in degrees. Some chips name 0 or 255
/// where they have none.
const LIMITS: RangeInclusive<f64> = 45.0..=150.0;

/// The most sensors of a kind that a chip has.
const SENSORS_MOST: u32 = 32;

/// The filesystems that hold a person's files, as metricsd(8) has them.
const FILESYSTEMS: [&str; 7] = ["btrfs", "ext4", "xfs", "fat", "vfat", "ntfs", "exfat"];

/// How old what metricsd(8) wrote may be, in seconds: it writes each minute.
const FRESH: u64 = 150;

/// Where everything is, so that a test reads a tree of its own.
#[derive(Clone, Debug)]
pub struct Sources {
    /// The kernel's `/processes` and `/kernel`.
    pub processes: PathBuf,
    pub kernel: PathBuf,
    /// The values that metricsd(8) wrote last.
    pub metrics: PathBuf,
    /// The launchers of the system's programs, and the folders of bundles.
    pub launchers: PathBuf,
    pub applications: Vec<PathBuf>,
    /// The number of this process.
    pub own: u64,
}

impl Sources {
    /// Where the system has them.
    pub fn system() -> Sources {
        let home = std::env::home_dir().map(|home| home.join("applications"));
        Sources {
            processes: "/processes".into(),
            kernel: "/kernel".into(),
            metrics: "/system/live/metrics/now".into(),
            launchers: launchers::DIR.into(),
            applications: [Some("/applications".into()), home].into_iter().flatten().collect(),
            own: std::process::id().into(),
        }
    }
}

/// A process, as its `status` says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Process {
    /// Unique since the computer started.
    pub number: u64,
    /// The file name of its program, which its maker chose.
    pub name: String,
    /// The path of its program, where the kernel knows it.
    pub program: Option<String>,
    pub parent: u64,
    /// Its resource domain, which says whose it is.
    pub domain: String,
    pub terminal: bool,
    /// The number of the account that it runs as.
    pub user: u32,
    /// Whether a signal stopped it.
    pub stopped: bool,
    /// Whether it has ended and waits for its parent to take note.
    pub zombie: bool,
    pub started_ns: u64,
    pub cpu_ns: u64,
    /// The bytes of it in memory.
    pub resident: u64,
    /// What it has read from disks and written to them.
    pub disk: u64,
}

/// The memory, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What programs may still have: what is free, and what the kernel gives
    /// back of the files that it keeps.
    pub available: u64,
    pub swap_used: u64,
}

/// The counters of a disk since the start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Disk {
    pub name: String,
    pub busy_ms: u64,
    pub bytes: u64,
}

/// The counters of the network's cards together, and the speed of the
/// fastest in bytes a second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub received: u64,
    pub sent: u64,
    pub speed: Option<u64>,
}

/// The sensors, in degrees Celsius.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heat {
    /// The hottest one's.
    pub celsius: f64,
    /// Those of the one that is nearest its limit, and that limit, where its
    /// part slows down or turns itself off. A disk of 80 degrees may be there
    /// while a processor of 90 is not.
    pub nearest: Option<(f64, f64)>,
}

/// A place with files, and its room in bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volume {
    pub place: String,
    pub size: u64,
    pub free: u64,
}

/// What was read at one moment.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    /// Nanoseconds since the kernel started.
    pub at_ns: u64,
    pub cores: u32,
    /// The time all processors worked, and did nothing.
    pub busy_ns: Option<u64>,
    pub idle_ns: Option<u64>,
    /// What went to swap and came back, in bytes.
    pub swapped: Option<u64>,
    /// The speed of the first processor.
    pub hertz: Option<f64>,
    pub memory: Option<Memory>,
    pub disks: Vec<Disk>,
    pub network: Option<Network>,
    pub heat: Option<Heat>,
    /// The turns a minute of the fastest fan.
    pub fan: Option<u32>,
    pub watts: Option<f64>,
    pub volumes: Vec<Volume>,
    pub processes: Vec<Process>,
}

/// The first `most` bytes of the file `path`. What a person's own folder has
/// in a file's place, such as a pipe that nobody writes to, is not waited for.
pub fn bytes(path: &Path, most: u64) -> Option<Vec<u8>> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    file.metadata().ok().filter(Metadata::is_file)?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The text of `path`, no more than [`FILE_MOST`] of it.
pub fn text(path: &Path) -> Option<String> {
    bytes(path, FILE_MOST).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The number that `path` holds.
fn number<T: FromStr>(path: &Path) -> Option<T> {
    text(path)?.trim().parse().ok()
}

/// The names in the folder `path`, in order.
fn names(path: &Path) -> Vec<String> {
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    let mut names: Vec<String> =
        entries.filter_map(|entry| entry.file_name().into_string().ok()).take(PARTS_MOST).collect();
    names.sort_unstable();
    names
}

/// `it` as this window has it.
pub fn process(it: processes::Process) -> Process {
    Process {
        number: it.number,
        stopped: it.run == "stopped",
        zombie: it.zombie(),
        cpu_ns: it.cpu_ns(),
        resident: it.resident_kib.saturating_mul(1024),
        disk: it.disk_read_bytes.saturating_add(it.disk_written_bytes),
        program: it.program.map(|program| program.to_string_lossy().into_owned()),
        name: it.name,
        parent: it.parent,
        domain: it.domain_path,
        terminal: it.terminal.is_some(),
        user: it.user,
        started_ns: it.started_ns,
    }
}

/// The processes; one that ends meanwhile is left out.
pub fn processes(folder: &Path) -> Vec<Process> {
    let numbers = processes::numbers_in(folder).unwrap_or_default();
    let read = |number: u64| processes::process_in(folder, number).ok().map(process);
    numbers.into_iter().filter_map(read).collect()
}

/// Reads the computer.
pub fn read(from: &Sources) -> Reading {
    let of_processes = |name: &str| bytes(&from.processes.join(name), FILE_MOST);
    let stat = of_processes("stat").map(|text| processes::parse_stat(&text));
    let stat = stat.as_ref().filter(|stat| stat.online > 0);
    let mounts = of_processes("mounts").unwrap_or_default();
    let (heat, fan) = heat(&from.kernel.join("class/hwmon"), &from.kernel.join("class/thermal"));
    let policy = from.kernel.join("devices/system/cpu/cpufreq/policy0/scaling_cur_freq");
    Reading {
        at_ns: of_processes("uptime").map_or(0, |text| processes::parse_uptime(&text)),
        cores: stat.map_or(0, |stat| stat.online),
        busy_ns: stat.map(|stat| stat.all.user_ns.saturating_add(stat.all.system_ns)),
        idle_ns: stat.map(|stat| stat.all.idle_ns),
        swapped: stat.map(|stat| stat.swap_ins.saturating_add(stat.swap_outs).saturating_mul(4096)),
        hertz: number::<f64>(&policy).map(|kilohertz| kilohertz * 1000.0),
        memory: of_processes("meminfo").and_then(|text| memory(&text)),
        disks: disks(&from.kernel.join("block")),
        network: network(&from.kernel.join("class/net")),
        heat,
        fan,
        watts: watts(&from.metrics),
        volumes: volumes(&String::from_utf8_lossy(&mounts), &from.kernel.join("fs/space")),
        processes: processes(&from.processes),
    }
}

fn memory(text: &[u8]) -> Option<Memory> {
    let of = |kib: u64| kib.saturating_mul(1024);
    let memory = processes::parse_memory(text);
    (memory.total > 0).then(|| Memory {
        total: of(memory.total),
        available: of(memory.available()),
        swap_used: of(memory.swap_used()),
    })
}

/// The disks that keep a `stat`: a partition's numbers are in its disk's.
fn disks(block: &Path) -> Vec<Disk> {
    let disk = |name: String| {
        let folder = block.join(&name);
        if folder.join("partition").exists() {
            return None;
        }
        // Linux's fields: reads, merged, sectors, time, the same of writes,
        // requests in flight, and the time with one.
        let stat = text(&folder.join("stat"))?;
        let field = |at| stat.split_whitespace().nth(at)?.parse::<u64>().ok();
        let sectors = field(2)?.saturating_add(field(6)?);
        Some(Disk { name, busy_ms: field(9)?, bytes: sectors.saturating_mul(512) })
    };
    names(block).into_iter().filter_map(disk).collect()
}

/// The cards with a link of their own; `lo` never leaves the computer.
fn network(net: &Path) -> Option<Network> {
    let mut all: Option<Network> = None;
    for name in names(net).iter().filter(|name| *name != "lo") {
        let count = |file: &str| number::<u64>(&net.join(name).join("statistics").join(file));
        let Some((received, sent)) = count("rx_bytes").zip(count("tx_bytes")) else { continue };
        let megabits = number::<i64>(&net.join(name).join("speed"));
        let speed = megabits.and_then(|m| u64::try_from(m).ok()).map(|m| m * 1_000_000 / 8);
        let all = all.get_or_insert_default();
        all.received = all.received.saturating_add(received);
        all.sent = all.sent.saturating_add(sent);
        all.speed = all.speed.max(speed);
    }
    all
}

/// The sensors' heat, and the turns of the fastest fan.
fn heat(hwmon: &Path, thermal: &Path) -> (Option<Heat>, Option<u32>) {
    let degrees = |path: PathBuf| number::<f64>(&path).map(|thousandths| thousandths / 1000.0);
    let (mut all, mut fastest) = (None::<Heat>, None);
    let mut take = |celsius: f64, limit: Option<f64>| {
        let all = all.get_or_insert(Heat { celsius, nearest: None });
        all.celsius = all.celsius.max(celsius);
        let limit = limit.filter(|limit| LIMITS.contains(limit));
        let left = |(celsius, limit): (f64, f64)| limit - celsius;
        if let Some(limit) = limit
            && all.nearest.is_none_or(|before| limit - celsius < left(before))
        {
            all.nearest = Some((celsius, limit));
        }
    };
    for chip in names(hwmon).into_iter().map(|name| hwmon.join(name)) {
        for at in 1..=SENSORS_MOST {
            let of = |kind: &str, what: &str| chip.join(format!("{kind}{at}_{what}"));
            let works = |kind| number::<u32>(&of(kind, "fault")).is_none_or(|fault| fault == 0);
            if let Some(celsius) = degrees(of("temp", "input")).filter(|_| works("temp")) {
                take(celsius, degrees(of("temp", "crit")));
            } else if at > 2 && !of("temp", "label").exists() {
                // A chip numbers its sensors from 1 and may leave out the
                // second.
                break;
            }
        }
        for at in 1..=SENSORS_MOST {
            let Some(turns) = number::<u32>(&chip.join(format!("fan{at}_input"))) else { break };
            fastest = fastest.max(Some(turns));
        }
    }
    for zone in names(thermal).iter().filter(|name| name.starts_with("thermal_zone")) {
        if let Some(celsius) = degrees(thermal.join(zone).join("temp")) {
            take(celsius, None);
        }
    }
    (all, fastest)
}

/// The watts of the processors together, as metricsd(8) wrote them last: only
/// the superuser may read their counters.
fn watts(metrics: &Path) -> Option<f64> {
    let written = fs::metadata(metrics).ok()?.modified().ok()?;
    if written.elapsed().is_ok_and(|age| age.as_secs() > FRESH) {
        return None;
    }
    let text = text(metrics)?;
    let of = |line: &str| line.strip_prefix("cpu.power{")?.split_once("} ")?.1.parse::<f64>().ok();
    let watts: Vec<f64> = text.lines().filter_map(of).filter(|watts| watts.is_finite()).collect();
    (!watts.is_empty()).then(|| watts.iter().sum())
}

/// The filesystems with files that can be written, each once, though it be
/// mounted in several places.
fn volumes(mounts: &str, space: &Path) -> Vec<Volume> {
    let space = text(space).unwrap_or_default();
    let mut seen = HashSet::new();
    let volume = |line: &str| {
        let mut fields = line.split(' ');
        let (from, place, kind) = (fields.next()?, fields.next()?, fields.next()?);
        if !FILESYSTEMS.contains(&kind) || fields.next()? != "rw" || !seen.insert(from.to_owned()) {
            return None;
        }
        let room = space.lines().find_map(|line| line.strip_prefix(place)?.strip_prefix(' '))?;
        let mut room = room.split(' ').map(|word| word.parse::<u64>().unwrap_or(0));
        let (block, blocks, free) = (room.next()?, room.next()?, room.next()?);
        let place = sysapi::mounts::unescape(place.as_bytes());
        let place = String::from_utf8_lossy(&place).into_owned();
        let size = block.saturating_mul(blocks);
        (size > 0).then_some(Volume { place, size, free: block.saturating_mul(free) })
    };
    mounts.lines().filter_map(volume).take(PARTS_MOST).collect()
}
