// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the computer has, for the installer's screens to offer: its disks
//! and what is on them, its network cards, its memory, and the keyboard
//! layouts and time zones Dukovo knows. Everything is read from the
//! kernel's files (radix-sysfs(5), radix-proc(5)) and the system's
//! resources when the screens start; the tests make a [`Machine`] by hand.

use std::fs;
use std::path::Path;

use sysapi::terminal;

use crate::answers::Profile;
use crate::disks;
use crate::windows::{self, Windows};

/// Where the kernel lists disks and partitions.
const BLOCK: &str = "/kernel/block";

/// Where the kernel lists network interfaces.
const NET: &str = "/kernel/class/net";

/// The tz database's list of time zones, one a country or region.
const ZONES: &str = "/system/resources/zoneinfo/zone1970.tab";

/// The kernel's memory counts.
const MEMINFO: &str = "/processes/meminfo";

/// Which TPM the kernel drives: there only with a TPM 2.0 (radix-sysfs(5)).
const TPM: &str = "/kernel/tpm/version";

/// A disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskInfo {
    /// Its name in `/devices`: `vda`, `nvme0n1`.
    pub name: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Its model, as it gives it, or nothing.
    pub model: String,
    /// Whether it spins: `Some(false)` for an SSD.
    pub rotational: Option<bool>,
    /// The kinds of its partitions, as `/kernel/block/<name>/parttype`
    /// gives them: a GPT type's GUID in lowercase or an MBR byte.
    pub partitions: Vec<String>,
    /// Whether it is the install stick this system runs from.
    pub stick: bool,
    /// The size of its logical sectors, in bytes: 512 or 4096.
    pub sector_size: u32,
    /// Its partition table, as rdisk(8) reads it, if it has one: what the
    /// free-space layout and the rdisk screen work from.
    pub table: Option<disk::Table>,
    /// Windows on it, if it is there, for the layout next to it.
    pub windows: Option<Windows>,
}

/// What a disk holds, as far as its partitions' kinds tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// No partitions.
    Nothing,
    /// Windows: a Microsoft reserved, basic data or recovery partition.
    Windows,
    /// A Dukovo root.
    Dukovo,
    /// A Linux filesystem.
    Linux,
    /// Partitions of other kinds.
    Other,
}

/// GPT types that mean Windows is there: Microsoft reserved, basic data
/// and Windows recovery, and NTFS's MBR byte.
const WINDOWS_KINDS: [&str; 4] = [
    "e3c9e316-0b5c-4db8-817d-f92df00215ae",
    "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7",
    "de94bba4-06d1-4d40-a16a-bfd50179d6ac",
    "0x07",
];

/// The GPT type of a Dukovo root (ADR 0137).
const DUKOVO_ROOT: &str = "90c9a303-3954-4174-8f8b-ee75a92a9eb0";

/// GPT types of Linux filesystems, root and home, and Linux's MBR byte.
const LINUX_KINDS: [&str; 4] = [
    "0fc63daf-8483-4772-8e79-3d69d8477de4",
    "4f68bce3-e8cd-4db1-96e7-fbcaf984b709",
    "933ac7e1-2eb4-4f13-b844-0e14e2aef915",
    "0x83",
];

impl DiskInfo {
    /// How many logical sectors it has.
    #[must_use]
    pub fn sectors(&self) -> u64 {
        self.bytes / u64::from(self.sector_size.max(1))
    }

    /// What it holds. Windows is named first: a disk with Windows and a
    /// Linux partition is still the disk Windows starts from.
    #[must_use]
    pub fn holds(&self) -> Holds {
        let has =
            |kinds: &[&str]| self.partitions.iter().any(|kind| kinds.contains(&kind.as_str()));
        if self.partitions.is_empty() {
            Holds::Nothing
        } else if has(&WINDOWS_KINDS) {
            Holds::Windows
        } else if has(&[DUKOVO_ROOT]) {
            Holds::Dukovo
        } else if has(&LINUX_KINDS) {
            Holds::Linux
        } else {
            Holds::Other
        }
    }
}

/// A network card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// Its name: `net0`.
    pub name: String,
    /// Its model, as its driver gives it, or nothing.
    pub model: String,
    /// Whether a cable is in and the link is up.
    pub carrier: bool,
    /// The speed it negotiated, in megabits a second, if it says.
    pub speed: Option<u32>,
    /// Its IPv4 addresses with their prefixes, as DHCP or the live
    /// system's settings gave them.
    pub addresses: Vec<String>,
}

/// What the computer has.
#[derive(Clone, Debug, Default)]
pub struct Machine {
    /// Its disks, by name, the install stick among them.
    pub disks: Vec<DiskInfo>,
    /// Its network cards, by name.
    pub cards: Vec<Card>,
    /// Its memory, in bytes.
    pub memory: u64,
    /// The keyboard layouts, as (name, what it is called).
    pub layouts: Vec<(String, String)>,
    /// The time zones, by name, sorted, `UTC` first.
    pub zones: Vec<String>,
    /// Whether the firmware's boot entries can be made: the computer
    /// started by UEFI and the kernel reaches its variables, as efiboot(8)
    /// lists them. Installing next to Windows needs one.
    pub boot_entries: bool,
    /// Whether it has a TPM 2.0 that the kernel drives, which can open an
    /// encrypted disk.
    pub tpm: bool,
    /// Whether the installer runs on a serial port, as the install stick's
    /// "Install Dukovo (serial console)" entry starts it: the installed
    /// system then keeps a console there (ADRs 0318 and 0481).
    pub serial_console: bool,
    /// Whether the installer runs with the screen reader, as the install
    /// stick's "Install Dukovo with speech" entry starts it: the kernel
    /// flag `speech` (ADR 0324).
    pub speech: bool,
    /// The edition the install stick's menu entry started the installer
    /// for, Desktop or Server, which the Software page starts on
    /// ([`edition`]).
    pub edition: Option<Profile>,
    /// Whether the firmware has Secure Boot on ([`secure_boot`]).
    pub secure_boot: bool,
    /// Whether the firmware is in setup mode, holding no platform key, so
    /// that `secureboot enroll dukovo` can turn Secure Boot on
    /// ([`setup_mode`]).
    pub setup_mode: bool,
}

impl Machine {
    /// Reads what this computer has.
    #[must_use]
    pub fn probe() -> Machine {
        let stick = disks::live_medium().ok().map(|medium| medium.disk);
        let mut disks = read_disks(Path::new(BLOCK), stick.as_deref());
        for disk in &mut disks {
            // A disk whose table cannot be read is offered as an empty one,
            // which only the guided layout, erasing it, can use.
            disk.table = disks::read_table(&disk.name, disk.bytes, disk.sector_size).ok().flatten();
            if disk.holds() == Holds::Windows && !disk.stick {
                disk.windows = windows::find(disk);
            }
        }
        Machine {
            disks,
            cards: read_cards(Path::new(NET)),
            memory: read_memory(Path::new(MEMINFO)),
            layouts: layouts(),
            zones: read_zones(Path::new(ZONES)),
            boot_entries: boot_entries(),
            tpm: Path::new(TPM).exists(),
            serial_console: on_serial_console(),
            speech: with_speech(),
            edition: edition(),
            secure_boot: secure_boot(),
            setup_mode: setup_mode(),
        }
    }
}

/// The serial port the installer's terminal is, as `ttyS4`, if it is
/// one: serial-console(8) runs the installer on the primary console when
/// that is a serial port's, as `console=ttyS0` makes it (ADR 0480), and on
/// the port Enter is pressed on under `serial-console=any` (ADR 0481).
#[must_use]
pub fn serial_port() -> Option<String> {
    let path = terminal::path(std::io::stdin()).ok()?;
    serial_port_of(path.to_str()?).map(str::to_string)
}

/// The port's name in terminal path `path`, if it is a serial port's:
/// `/devices/ttyS4` is `ttyS4`.
fn serial_port_of(path: &str) -> Option<&str> {
    let name = path.strip_prefix("/devices/")?;
    let digits = name.strip_prefix("ttyS")?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(name)
}

/// Whether the installer's terminal is a serial port.
#[must_use]
pub fn on_serial_console() -> bool {
    serial_port().is_some()
}

/// The speeds a PC's serial port runs at, in baud, with their termios
/// codes: those of Linux's console options and of serial-console(8).
const SPEEDS: &[(u32, libc::speed_t)] = &[
    (300, libc::B300),
    (600, libc::B600),
    (1200, libc::B1200),
    (2400, libc::B2400),
    (4800, libc::B4800),
    (9600, libc::B9600),
    (19200, libc::B19200),
    (38400, libc::B38400),
    (57600, libc::B57600),
    (115_200, libc::B115200),
];

/// The line the installer's terminal runs at, in Linux's console options,
/// whole, as `serial(8)` takes them: `57600n8`. serial-console(8) set the
/// line from the port's `console=` flag, or as the firmware leaves it, so
/// the installed system keeps the console at the line the install ran at.
/// None if the terminal says no line, or one a PC's port does not run.
#[must_use]
pub fn serial_options() -> Option<String> {
    let settings = terminal::attributes(std::io::stdin()).ok()?;
    options_of(terminal::output_speed(&settings), settings.c_cflag)
}

/// The console options for a line of termios speed code `speed` and
/// control flags `cflag`: the speed in baud, `n`, `o` or `e` for the
/// parity, and `7` or `8` data bits.
fn options_of(speed: libc::speed_t, cflag: libc::tcflag_t) -> Option<String> {
    let baud = SPEEDS.iter().find(|(_, code)| *code == speed)?.0;
    let parity = if cflag & libc::PARENB == 0 {
        'n'
    } else if cflag & libc::PARODD != 0 {
        'o'
    } else {
        'e'
    };
    let bits = match cflag & libc::CSIZE {
        libc::CS7 => '7',
        libc::CS8 => '8',
        _ => return None,
    };
    Some(format!("{baud}{parity}{bits}"))
}

/// Whether the kernel has the flag `speech`, as the install stick's
/// "Install Dukovo with speech" entry gives it: the screen reader speaks
/// from the first screen on (ADR 0324).
#[must_use]
pub fn with_speech() -> bool {
    let line = fs::read_to_string("/kernel/cmdline").unwrap_or_default();
    has_flag(&line, "speech")
}

/// The edition the kernel's command line names, as the install stick's
/// "Install Dukovo Desktop" and "Install Dukovo Server" entries give it:
/// `edition=desktop` or `edition=server` (ADR 1063).
#[must_use]
pub fn edition() -> Option<Profile> {
    let line = fs::read_to_string("/kernel/cmdline").unwrap_or_default();
    edition_in(&line)
}

/// The edition of the last `edition=` word among the kernel flags of
/// command line `line`, those before a lone `--`, if it names one.
fn edition_in(line: &str) -> Option<Profile> {
    let word = line
        .split_whitespace()
        .take_while(|word| *word != "--")
        .filter_map(|word| word.strip_prefix("edition="))
        .last()?;
    Profile::from_edition(word)
}

/// Whether this computer runs under a hypervisor, which CPUID's leaf 1
/// says in bit 31 of ECX, as tune(8) finds it: the server preset's
/// performance profile is the virtual machine's then.
#[must_use]
pub fn under_hypervisor() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        let leaf = core::arch::x86_64::__cpuid(1);
        leaf.ecx & (1 << 31) != 0
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Whether the kernel has the flag `repair-startup`, as the install
/// stick's "Repair startup" entry gives it (ADR 0503).
#[must_use]
pub fn repairs_startup() -> bool {
    let line = fs::read_to_string("/kernel/cmdline").unwrap_or_default();
    has_flag(&line, "repair-startup")
}

/// Whether the kernel flags of command line `line`, those before a lone
/// `--`, have `flag`.
fn has_flag(line: &str, flag: &str) -> bool {
    line.split_whitespace().take_while(|word| *word != "--").any(|word| word == flag)
}

/// The kernel flag that keeps a console on the serial port the installer
/// runs on, for the installed system's menu: the live system's own
/// `console=` word for that port, with its speed if it gives one, or
/// plain `console=ttyS4`; `console=ttyS0` when the installer is on none.
#[must_use]
pub fn serial_console_flag() -> String {
    let port = serial_port().unwrap_or_else(|| "ttyS0".to_string());
    let line = fs::read_to_string("/kernel/cmdline").unwrap_or_default();
    console_word(&line, &port).map_or_else(|| format!("console={port}"), str::to_string)
}

/// The last `console=` word for serial port `port`, with or without
/// options, among the kernel flags of command line `line`, those before a
/// lone `--`.
fn console_word<'a>(line: &'a str, port: &str) -> Option<&'a str> {
    line.split_whitespace()
        .take_while(|word| *word != "--")
        .filter(|word| {
            word.strip_prefix("console=")
                .and_then(|value| value.strip_prefix(port))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(','))
        })
        .last()
}

/// Whether efiboot(8) lists the firmware's boot entries: it fails when
/// the computer started by a BIOS, or the firmware's variables are out of
/// the kernel's reach.
#[must_use]
pub fn boot_entries() -> bool {
    std::process::Command::new("/system/commands/efiboot")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Whether the firmware has Secure Boot on, as `efiboot --secure-boot`
/// says: not when the computer started by a BIOS, or the firmware has no
/// Secure Boot.
#[must_use]
pub fn secure_boot() -> bool {
    std::process::Command::new("/system/commands/efiboot")
        .arg("--secure-boot")
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|output| {
            output.status.success() && secure_boot_is_on(&String::from_utf8_lossy(&output.stdout))
        })
}

/// Whether `said`, what `efiboot --secure-boot` prints, says Secure Boot
/// is on.
fn secure_boot_is_on(said: &str) -> bool {
    said.trim() == "SecureBoot: enabled"
}

/// Whether the firmware is in setup mode, as `secureboot status --json`
/// says: it holds no platform key, which is when Secure Boot's keys can be
/// enrolled. Not when the computer started by a BIOS, or the firmware has
/// no Secure Boot.
#[must_use]
pub fn setup_mode() -> bool {
    std::process::Command::new("/system/commands/secureboot")
        .args(["status", "--json"])
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|output| {
            output.status.success() && setup_mode_is_on(&String::from_utf8_lossy(&output.stdout))
        })
}

/// Whether `said`, what `secureboot status --json` prints, says the
/// firmware is in setup mode.
fn setup_mode_is_on(said: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(said)
        .ok()
        .and_then(|status| status.get("setup_mode")?.as_bool())
        .unwrap_or(false)
}

/// Where the kernel lists the PCI functions, each a folder with its
/// `class` (radix-sysfs(5)).
const PCI: &str = "/kernel/bus/pci/devices";

/// The SATA mode of a computer whose disk controller is not in AHCI mode,
/// the setting that hides its disks from systems that do not drive the
/// controller as the vendor made it.
#[derive(Debug, PartialEq, Eq)]
pub enum SataMode {
    /// A RAID controller, PCI class 01:04: Intel's RST mode, for one.
    Raid,
    /// An IDE controller, PCI class 01:01.
    Ide,
}

impl SataMode {
    /// What the firmware's settings call it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            SataMode::Raid => "RAID",
            SataMode::Ide => "IDE",
        }
    }
}

/// How the computer's SATA controller is set, if it is not to AHCI.
#[must_use]
pub fn sata_mode() -> Option<SataMode> {
    let classes: Vec<u32> = fs::read_dir(PCI)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|function| fs::read_to_string(function.path().join("class")).ok())
        .filter_map(|class| u32::from_str_radix(class.trim().trim_start_matches("0x"), 16).ok())
        .collect();
    sata_mode_of(&classes)
}

/// The SATA mode `classes` show, each a PCI function's class, subclass
/// and programming interface in three bytes: a RAID or IDE controller and
/// no AHCI one (class 01:06). A RAID controller beside an AHCI one is a
/// RAID card, whose disks are not the SATA ones.
fn sata_mode_of(classes: &[u32]) -> Option<SataMode> {
    let has =
        |class_and_subclass: u32| classes.iter().any(|class| class >> 8 == class_and_subclass);
    if has(0x0106) {
        None
    } else if has(0x0104) {
        Some(SataMode::Raid)
    } else if has(0x0101) {
        Some(SataMode::Ide)
    } else {
        None
    }
}

/// What the kernel says of `name` in its file `attribute` under `block`,
/// without the newline.
fn attribute(block: &Path, name: &str, attribute: &str) -> Option<String> {
    let text = fs::read_to_string(block.join(name).join(attribute)).ok()?;
    Some(text.trim().to_string())
}

/// The whole disk `name` as the kernel lists it now, with its table: the
/// disk an install changes, read again as it starts.
///
/// # Errors
///
/// If there is no such disk, it is a partition, or its table is damaged.
pub fn read_disk(name: &str) -> Result<DiskInfo, String> {
    if disks::is_partition(name) {
        return Err(format!("{name} is a partition; name its disk, {}", disks::disk_of(name)));
    }
    let stick = disks::live_medium().ok().map(|medium| medium.disk);
    let mut disk = read_disks(Path::new(BLOCK), stick.as_deref())
        .into_iter()
        .find(|disk| disk.name == name)
        .ok_or_else(|| format!("there is no disk {name}: lsblk lists them"))?;
    disk.table = disks::read_table(&disk.name, disk.bytes, disk.sector_size)?;
    if disk.holds() == Holds::Windows {
        disk.windows = windows::find(&disk);
    }
    Ok(disk)
}

/// The whole disks in `block`, each with its partitions' kinds; the disk
/// named `stick` is marked as the install stick. Their tables are read
/// apart, from the disks themselves. Optical drives, whose `disc` file
/// says what is in them, are no disks to install onto, and are left out
/// with the install DVD in one of them.
fn read_disks(block: &Path, stick: Option<&str>) -> Vec<DiskInfo> {
    let mut names: Vec<String> = fs::read_dir(block)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    // What is unlocked on a partition is no disk of its own.
    names.retain(|name| !name.ends_with(sysapi::mounts::UNLOCKED));
    let (partitions, whole): (Vec<&String>, Vec<&String>) =
        names.iter().partition(|name| attribute(block, name, "partition").is_some());
    whole
        .into_iter()
        .filter(|name| attribute(block, name, "disc").is_none())
        .map(|name| {
            let sectors = attribute(block, name, "size").and_then(|s| s.parse::<u64>().ok());
            DiskInfo {
                name: name.clone(),
                bytes: sectors.unwrap_or(0) * 512,
                model: attribute(block, name, "device/model").unwrap_or_default(),
                rotational: attribute(block, name, "queue/rotational").map(|r| r == "1"),
                partitions: partitions
                    .iter()
                    .filter(|part| disks::disk_of(part) == *name)
                    .filter_map(|part| attribute(block, part, "parttype"))
                    .collect(),
                stick: stick == Some(name.as_str()),
                sector_size: attribute(block, name, "queue/logical_block_size")
                    .and_then(|size| size.parse().ok())
                    .unwrap_or(512),
                table: None,
                windows: None,
            }
        })
        // A disk of no size is a card reader with no card in it.
        .filter(|disk| disk.bytes > 0)
        .collect()
}

/// The network cards in `net`: the interfaces whose `link` file says
/// `card`, not the loopback or those made of other interfaces (bridges,
/// VLANs, tunnels).
fn read_cards(net: &Path) -> Vec<Card> {
    let mut cards: Vec<Card> = fs::read_dir(net)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let read = |file: &str| fs::read_to_string(entry.path().join(file)).ok();
            let link = read("link").unwrap_or_default();
            if link.lines().next() != Some("card") {
                return None;
            }
            let model = read("card")
                .unwrap_or_default()
                .lines()
                .find_map(|line| line.strip_prefix("model ").map(str::to_string))
                .unwrap_or_default();
            Some(Card {
                name,
                model,
                carrier: read("carrier").is_some_and(|c| c.trim() == "1"),
                speed: read("speed").and_then(|s| s.trim().parse().ok()),
                addresses: read("ipv4")
                    .unwrap_or_default()
                    .lines()
                    .filter_map(|line| line.split_whitespace().next().map(str::to_string))
                    .collect(),
            })
        })
        .collect();
    cards.sort_by(|a, b| a.name.cmp(&b.name));
    cards
}

/// The memory the kernel manages, in bytes: `total` in `meminfo`, in KiB.
fn read_memory(meminfo: &Path) -> u64 {
    let text = fs::read_to_string(meminfo).unwrap_or_default();
    text.lines()
        .find_map(|line| {
            let mut words = line.split_whitespace();
            (words.next()?.trim_end_matches(':') == "total")
                .then(|| words.next()?.parse::<u64>().ok())
                .flatten()
        })
        .map_or(0, |kib| kib * 1024)
}

/// The memory programs can still have, in KiB: what is free and the page
/// cache, which the kernel drops for them.
#[must_use]
pub fn available_memory_kib() -> u64 {
    available_in(&fs::read_to_string(MEMINFO).unwrap_or_default())
}

fn available_in(meminfo: &str) -> u64 {
    let kib = |line: &str| {
        let mut words = line.split_whitespace();
        let key = words.next()?.trim_end_matches(':');
        matches!(key, "free" | "page_cache").then(|| words.next()?.parse::<u64>().ok()).flatten()
    };
    meminfo.lines().filter_map(kib).sum()
}

/// The time zones in the tz database's `zone1970.tab`, the third column
/// of each line, sorted, with `UTC` first.
fn read_zones(table: &Path) -> Vec<String> {
    let text = fs::read_to_string(table).unwrap_or_default();
    let mut zones: Vec<String> = text
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split('\t').nth(2).map(str::to_string))
        .collect();
    zones.sort();
    zones.dedup();
    zones.insert(0, "UTC".into());
    zones
}

/// Every built-in keyboard layout, as keymap(1) lists them.
fn layouts() -> Vec<(String, String)> {
    keymap::LAYOUTS
        .iter()
        .map(|(name, _)| {
            let shown = keymap::Keymap::builtin(name).map_or_else(|| name.to_string(), |k| k.name);
            (name.to_string(), shown)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_serial_consoles_flag_is_the_live_systems_own() {
        assert_eq!(
            console_word("live install console=ttyS0 console-sign-in=off", "ttyS0"),
            Some("console=ttyS0")
        );
        assert_eq!(
            console_word("console=ttyS0 console=ttyS0,9600n8 quiet", "ttyS0"),
            Some("console=ttyS0,9600n8")
        );
        assert_eq!(
            console_word("console=ttyS1,57600 console=ttyS4,9600", "ttyS4"),
            Some("console=ttyS4,9600")
        );
        // ttyS1 is not ttyS10.
        assert_eq!(console_word("console=ttyS10", "ttyS1"), None);
        assert_eq!(console_word("console=tty0 console=ttyS1", "ttyS0"), None);
        assert_eq!(console_word("live -- console=ttyS0", "ttyS0"), None);
    }

    #[test]
    fn the_terminals_line_is_linuxs_console_options() {
        let line = |speed, cflag| options_of(speed, cflag);
        assert_eq!(line(libc::B115200, libc::CS8).as_deref(), Some("115200n8"));
        assert_eq!(line(libc::B57600, libc::CS8 | libc::CREAD).as_deref(), Some("57600n8"));
        assert_eq!(line(libc::B9600, libc::CS7 | libc::PARENB).as_deref(), Some("9600e7"));
        assert_eq!(
            line(libc::B19200, libc::CS8 | libc::PARENB | libc::PARODD).as_deref(),
            Some("19200o8")
        );
        // A speed no PC port runs, and a character size no console option has.
        assert_eq!(line(libc::B230400, libc::CS8), None);
        assert_eq!(line(libc::B0, libc::CS8), None);
        assert_eq!(line(libc::B9600, libc::CS6), None);
    }

    #[test]
    fn a_raid_or_ide_controller_without_an_ahci_one_is_the_sata_mode_to_change() {
        // A RAID-mode Intel controller, and the NVMe one beside it.
        assert_eq!(sata_mode_of(&[0x060000, 0x010400, 0x010802]), Some(SataMode::Raid));
        assert_eq!(sata_mode_of(&[0x010185]), Some(SataMode::Ide));
        // AHCI is the mode that works, and a RAID card beside it is not
        // the SATA disks' controller.
        assert_eq!(sata_mode_of(&[0x010601]), None);
        assert_eq!(sata_mode_of(&[0x010400, 0x010601]), None);
        // No storage controller of either kind: nothing to say.
        assert_eq!(sata_mode_of(&[0x060000, 0x010802, 0x020000]), None);
        assert_eq!(sata_mode_of(&[]), None);
        assert_eq!((SataMode::Raid.name(), SataMode::Ide.name()), ("RAID", "IDE"));
    }

    #[test]
    fn only_a_status_that_says_setup_mode_is_setup_mode() {
        assert!(setup_mode_is_on(r#"{"format":1,"secure_boot":false,"setup_mode":true}"#));
        assert!(!setup_mode_is_on(r#"{"format":1,"secure_boot":true,"setup_mode":false}"#));
        assert!(!setup_mode_is_on(r#"{"format":1}"#));
        assert!(!setup_mode_is_on(r#"{"setup_mode":"yes"}"#));
        assert!(!setup_mode_is_on("secureboot: not a UEFI system"));
        assert!(!setup_mode_is_on(""));
    }

    #[test]
    fn only_enabled_is_secure_boot_on() {
        assert!(secure_boot_is_on("SecureBoot: enabled\n"));
        assert!(!secure_boot_is_on("SecureBoot: disabled\n"));
        assert!(!secure_boot_is_on("SecureBoot: absent\n"));
        assert!(!secure_boot_is_on(""));
    }

    #[test]
    fn a_serial_port_is_known_by_its_terminal() {
        assert_eq!(serial_port_of("/devices/ttyS0"), Some("ttyS0"));
        assert_eq!(serial_port_of("/devices/ttyS4"), Some("ttyS4"));
        assert_eq!(serial_port_of("/devices/tty1"), None);
        assert_eq!(serial_port_of("/devices/ttyUSB0"), None);
        assert_eq!(serial_port_of("/devices/ttyS"), None);
        assert_eq!(serial_port_of("/devices/pts/0"), None);
    }

    #[test]
    fn the_edition_is_the_last_kernel_flag_that_names_one() {
        assert_eq!(edition_in("live install edition=desktop quiet"), Some(Profile::Desktop));
        assert_eq!(
            edition_in("live edition=desktop install edition=server"),
            Some(Profile::Server)
        );
        assert_eq!(edition_in("live install"), None);
        assert_eq!(edition_in("live install edition=cloud"), None);
        assert_eq!(edition_in("live install -- edition=desktop"), None);
    }

    #[test]
    fn speech_is_a_kernel_flag_of_its_own() {
        assert!(has_flag("live install speech console-sign-in=off", "speech"));
        assert!(!has_flag("live install speech-rate=2", "speech"));
        assert!(!has_flag("live -- speech", "speech"));
    }

    fn write(dir: &Path, file: &str, text: &str) {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("dukovo-install-machine-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn disks_are_read_with_their_partitions() {
        let dir = scratch("disks");
        write(&dir, "sda/size", "2097152\n");
        write(&dir, "sda/device/model", "SK hynix SC311\n");
        write(&dir, "sda/queue/rotational", "0\n");
        write(&dir, "sda/queue/logical_block_size", "4096\n");
        write(&dir, "sda1/partition", "1\n");
        write(&dir, "sda1/parttype", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b\n");
        write(&dir, "sda2/partition", "2\n");
        write(&dir, "sda2/parttype", "e3c9e316-0b5c-4db8-817d-f92df00215ae\n");
        write(&dir, "sdb/size", "1048576\n");
        write(&dir, "sdb1/partition", "1\n");
        write(&dir, "sdb1/parttype", "5894c662-af90-4b47-baaf-2e3396443b25\n");
        write(&dir, "vda/size", "8388608\n");
        write(&dir, "sr0/size", "0\n");
        // An optical drive with a disc in it, the install DVD or another.
        write(&dir, "cd0/size", "8388608\n");
        write(&dir, "cd0/disc", "dvd-rom data\n");
        let disks = read_disks(&dir, Some("sdb"));
        let names: Vec<&str> = disks.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["sda", "sdb", "vda"]);
        assert_eq!(disks[0].bytes, 1 << 30);
        assert_eq!(disks[0].model, "SK hynix SC311");
        assert_eq!(disks[0].rotational, Some(false));
        assert_eq!((disks[0].sector_size, disks[0].sectors()), (4096, 1 << 18));
        assert_eq!(disks[2].sector_size, 512);
        assert_eq!(disks[0].holds(), Holds::Windows);
        assert!(disks[1].stick && !disks[0].stick);
        assert_eq!(disks[1].holds(), Holds::Other);
        assert_eq!(disks[2].holds(), Holds::Nothing);
        assert_eq!(disks[2].rotational, None);
    }

    #[test]
    fn cards_leave_out_the_loopback_and_bridges() {
        let dir = scratch("cards");
        write(&dir, "lo/link", "loopback\n");
        write(&dir, "br0/type", "1\n");
        write(&dir, "br0/link", "bridge\n");
        write(&dir, "net0/link", "card\n");
        write(&dir, "net0/carrier", "1\n");
        write(&dir, "net0/speed", "1000\n");
        write(&dir, "net0/card", "driver radix-intel-net\nmodel Intel 82574L\n");
        write(&dir, "net0/ipv4", "10.0.2.15/24 dhcp\n");
        let cards = read_cards(&dir);
        assert_eq!(
            cards,
            [Card {
                name: "net0".into(),
                model: "Intel 82574L".into(),
                carrier: true,
                speed: Some(1000),
                addresses: vec!["10.0.2.15/24".into()],
            }]
        );
    }

    #[test]
    fn what_is_available_is_the_free_memory_and_the_page_cache() {
        let meminfo = "total 900\nfree 100\npage_cache 40\nkernel_heap 7\n";
        assert_eq!(available_in(meminfo), 140);
        assert_eq!(available_in(""), 0);
    }

    #[test]
    fn memory_and_zones_are_read() {
        let dir = scratch("misc");
        write(&dir, "meminfo", "total: 1048576 KiB\nfree: 4 KiB\n");
        assert_eq!(read_memory(&dir.join("meminfo")), 1 << 30);
        write(
            &dir,
            "zone1970.tab",
            "# comment\nUS\t+394421-1045903\tAmerica/Denver\tMountain\nAD\t+4230+00131\tEurope/Andorra\n",
        );
        assert_eq!(
            read_zones(&dir.join("zone1970.tab")),
            ["UTC", "America/Denver", "Europe/Andorra"]
        );
        assert!(layouts().iter().any(|(name, shown)| name == "us" && !shown.is_empty()));
    }
}
