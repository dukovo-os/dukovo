// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! boot-setup(8): Dukovo's boot manager put on an EFI system partition,
//! with the startup files and settings it starts from (design 1.2 step
//! 1a, 3.8.3), by one code path for the installer, Repair startup and
//! the move from GRUB ([`crate::sysupdate::keep_boot`]).
//!
//! `put` writes the boot manager at `EFI/Dukovo/boot.efi` and at the
//! firmware's fallback path `EFI/BOOT/BOOTX64.EFI`, with its voice
//! ([`speech_file`]) written first, and with `--entry` a firmware entry
//! for it. `slots` writes each slot's folder
//! ([`crate::sysupdate::esp_slot`]). `settings` writes `start.env`, the
//! machine's start settings (dukovo-start(5)) with whether the boot menu
//! speaks, and makes the block `reboot --into` writes its choice in.
//! `status` says what started this system, what each partition holds and
//! whether the boot menu speaks, as the web console reads it with
//! `--json`. The partitions are written unmounted, through the kernel's
//! FAT crate, as rgrub-setup(8) writes GRUB's.
//!
//! When a start does not go as the status says, `boot-setup status`
//! first, then the move's state in `/system/state/boot/move` and the log
//! of `sysupdate`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Serialize;
use slots::Slot;
use slots::envblock;

use crate::args::{Arg, Args};
use crate::blockdev;
use crate::efiboot::{self, Firmware, Variables};
use crate::probe;
use crate::secureboot::own;
use crate::sysupdate::esp_slot::{self, Disk, Listed, Partition};
use crate::sysupdate::keep_boot::{self, Move};
use crate::sysupdate::place;
use crate::sysupdate::speech_file::{self, Voice};
use crate::util::{self, Fail};

/// Where the system keeps the boot manager of its release.
const MANAGER_DIR: &str = "/system/boot/dukovo";

/// The boot manager's file name there and in the release.
const MANAGER_FILE: &str = "boot.efi";

/// Where the machine's start settings are on a partition.
pub const START_ENV: &str = "boot/grub/start.env";

/// What the firmware's menu calls the entry for the boot manager.
pub const ENTRY_LABEL: &str = "Dukovo";

/// The boot manager's path in the firmware's own spelling.
pub const ENTRY_LOADER: &str = r"\EFI\Dukovo\boot.efi";

const USAGE: &str = "usage: boot-setup put [-d DIR] [--entry first|try|none] PARTITION\n       \
                     boot-setup slots --root ROOT PARTITION\n       \
                     boot-setup settings --root UUID [--console FLAG] [--cmdline FLAGS] \
                     [--timeout SECONDS] [--speech on|off] PARTITION\n       \
                     boot-setup status [--json]";

/// What `boot-setup settings` writes: the machine's start settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The root's Btrfs UUID.
    pub root: String,
    /// The serial console's kernel flag with the space before it
    /// (` console=ttyS0`), or nothing.
    pub console: String,
    /// The machine's own kernel flags.
    pub cmdline: String,
    /// The menu's timeout in seconds.
    pub timeout: u32,
    /// Whether the boot menu speaks from the start (`start_speech`).
    pub speech: bool,
}

impl Settings {
    /// The block of `start.env` (design 3.5.2).
    ///
    /// # Errors
    ///
    /// If the settings do not fit a block.
    pub fn block(&self) -> Result<[u8; envblock::BLOCK], String> {
        let timeout = self.timeout.to_string();
        let mut variables = vec![
            ("start_kind", "installed"),
            ("start_root", &self.root),
            ("start_console", &self.console),
            ("start_cmdline", &self.cmdline),
            ("start_timeout", &timeout),
        ];
        // The boot manager reads an absent `start_speech` as off.
        if self.speech {
            variables.push(("start_speech", "on"));
        }
        envblock::write(
            &["# The machine's start settings, read by the boot manager (dukovo-start(5))"],
            &variables,
        )
        .ok_or_else(|| "the start settings do not fit a block of 1024 bytes".to_string())
    }
}

/// Writes `data` as the file `path` of `partition` and reads it back.
pub(crate) fn write_checked(
    partition: &mut dyn Partition,
    path: &str,
    data: &[u8],
) -> Result<(), String> {
    let name = partition.name().to_string();
    partition.write(path, data).map_err(|why| format!("{name}: {path}: {why}"))?;
    match partition.read(path, data.len() + 1) {
        Ok(Some(back)) if back == data => Ok(()),
        Ok(_) => Err(format!("{name}: {path} does not read back as written")),
        Err(why) => Err(format!("{name}: {path}: {why}")),
    }
}

/// Whether the `start.env` of `partition` says the boot menu speaks. A
/// block that is missing or does not read says it does not, as the boot
/// manager takes it.
pub(crate) fn speech_on(partition: &dyn Partition) -> bool {
    let block = partition.read(START_ENV, envblock::BLOCK).ok().flatten();
    let variables = block.as_deref().and_then(envblock::parse);
    variables.is_some_and(|variables| envblock::get(&variables, "start_speech") == Some("on"))
}

/// Writes `start.env` of `settings` on `partition`, and the block of
/// `reboot --into` empty where there is none, which a pending choice is
/// never written over.
///
/// # Errors
///
/// What failed to write or read back, with the partition and the file.
pub fn put_settings(partition: &mut dyn Partition, settings: &Settings) -> Result<(), String> {
    write_checked(partition, START_ENV, &settings.block()?)?;
    let name = partition.name().to_string();
    let held = partition
        .read(slots::once::FILE, envblock::BLOCK)
        .map_err(|why| format!("{name}: {}: {why}", slots::once::FILE))?;
    if held.as_deref().and_then(slots::once::decode).is_none() {
        write_checked(partition, slots::once::FILE, &slots::once::cleared(0))?;
    }
    Ok(())
}

/// Writes the boot manager `manager` at `EFI/Dukovo/boot.efi` of
/// `partition`, and read back, after its `voice` if the release has one.
/// The partition's old voice files stay: the caller removes them
/// ([`speech_file::forget_others`]) once every path of the boot manager is
/// written.
///
/// # Errors
///
/// As [`write_checked`]; the boot manager is not written when its voice
/// could not be.
pub(crate) fn put_manager_file(
    partition: &mut dyn Partition,
    manager: &[u8],
    voice: Option<&Voice>,
) -> Result<(), String> {
    if let Some((name, bytes)) = voice {
        speech_file::put(partition, name, bytes)?;
    }
    write_checked(partition, keep_boot::MANAGER, manager)
}

/// Writes the boot manager at both its paths: its voice, then
/// `EFI/Dukovo/boot.efi`, then the firmware's fallback path, and last
/// removes the voices of other boot managers. Nothing is removed when a
/// write failed, so that an older boot manager still on the partition finds
/// its own voice.
///
/// # Errors
///
/// As [`put_manager_file`].
pub(crate) fn put_manager(
    partition: &mut dyn Partition,
    manager: &[u8],
    voice: Option<&Voice>,
) -> Result<(), String> {
    put_manager_file(partition, manager, voice)?;
    write_checked(partition, keep_boot::FALLBACK, manager)?;
    if let Some((name, _)) = voice {
        speech_file::forget_others(partition, name);
    }
    Ok(())
}

/// boot-setup(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let Some(action) = args.subcommand() else {
        return Err(util::usage(format!("say put, slots, settings or status\n{USAGE}")));
    };
    match action.to_str().unwrap_or_default() {
        "put" => put(args),
        "slots" => slots(args),
        "settings" => settings(args),
        "status" => status(args),
        "--help" | "-h" => {
            println!("{USAGE}");
            Ok(0)
        }
        other => Err(util::usage(format!("no action {other}: say put, slots, settings or status"))),
    }
}

/// What `--entry` asks of the firmware's boot entries.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// An entry first in `BootOrder`.
    First,
    /// An entry for the next start alone.
    Try,
    /// None.
    None,
}

/// The partition operand's disk and number, for a firmware entry.
fn disk_and_number(operand: &OsString) -> Result<(String, u32), Fail> {
    let opened = blockdev::open(operand, false, None)?;
    let name = opened.name.as_deref().unwrap_or_default();
    let number = probe::block_text(name, "partition").and_then(|text| text.trim().parse().ok());
    match number {
        Some(number) => Ok((probe::disk_of(name).to_string(), number)),
        None => Err(util::fail(format!("{} is not a partition of a disk", opened.shown))),
    }
}

/// The partition `operand`, opened for writing and refused if in use.
fn writable(operand: &OsString, doing: &str) -> Result<Disk, Fail> {
    let opened = blockdev::open(operand, true, None)?;
    if !opened.writable {
        return Err(util::fail(format!("{} refuses writes", opened.shown)));
    }
    opened.refuse_in_use(doing)?;
    Ok(Disk::at(operand))
}

/// `boot-setup put`.
fn put(args: &mut Args) -> Result<i32, Fail> {
    let mut dir = PathBuf::from(MANAGER_DIR);
    let mut entry = Entry::None;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('d') => dir = PathBuf::from(args.value()?),
            Arg::Long(l) if l == "directory" => dir = PathBuf::from(args.value()?),
            Arg::Long(l) if l == "entry" => {
                entry = match args.text()?.as_str() {
                    "first" => Entry::First,
                    "try" => Entry::Try,
                    "none" => Entry::None,
                    other => {
                        return Err(util::usage(format!(
                            "--entry takes first, try or none, not {other}"
                        )));
                    }
                };
            }
            Arg::Operand(operand) => operands.push(operand),
            other => return Err(args.unknown(&other)),
        }
    }
    let [target] = operands.as_slice() else {
        return Err(util::usage("say the EFI system partition to put the boot manager on".into()));
    };
    let path = dir.join(MANAGER_FILE);
    let manager = std::fs::read(&path).map_err(|err| util::failed(&path.display(), err))?;
    let voice = speech_file::release_file(&dir).map_err(util::fail)?;
    let mut partition = writable(target, "put the boot manager on")?;
    put_manager(&mut partition, &manager, voice.as_ref()).map_err(util::fail)?;
    println!("{}", put_line(partition.name(), manager.len(), voice.as_ref()));
    say_needs_signature();
    if entry != Entry::None {
        let (disk, number) = disk_and_number(target)?;
        let path = efiboot::partition_path(&OsString::from(disk), number, Some(ENTRY_LOADER))?;
        let mut variables = Firmware;
        let made = firmware_entry(&mut variables, path, entry).map_err(efiboot::refused)?;
        println!("Boot entry {made:04X} \"{ENTRY_LABEL}\" starts it");
    }
    Ok(0)
}

/// What `boot-setup put` says it wrote on `partition`: a boot manager of
/// `manager` bytes, and its `voice` or that the release has none.
fn put_line(partition: &str, manager: usize, voice: Option<&Voice>) -> String {
    let with = match voice {
        Some((_, bytes)) => {
            let tenths = (bytes.len() * 10).div_ceil(1 << 20);
            format!("with its voice ({}.{} MiB)", tenths / 10, tenths % 10)
        }
        None => "without a voice".to_string(),
    };
    format!(
        "Put the boot manager on {partition}: {} and {} ({} KiB), {with}",
        keep_boot::MANAGER,
        keep_boot::FALLBACK,
        manager.div_ceil(1024)
    )
}

/// Makes the firmware's entry for the boot manager at `path`, or finds
/// the one there, and puts it first in `BootOrder`, the only one named
/// "Dukovo", or sets it for the next start alone.
fn firmware_entry(
    variables: &mut dyn Variables,
    path: Vec<u8>,
    entry: Entry,
) -> Result<u16, radix_abi::Status> {
    let number = keep_boot::entry_for(variables, path)?;
    if entry == Entry::First {
        keep_boot::put_first_alone(variables, number)?;
    } else {
        efiboot::start_next(variables, number)?;
    }
    Ok(number)
}

/// `boot-setup slots`.
fn slots(args: &mut Args) -> Result<i32, Fail> {
    let (mut top, mut operands) = (None, Vec::new());
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "root" => top = Some(PathBuf::from(args.value()?)),
            Arg::Operand(operand) => operands.push(operand),
            other => return Err(args.unknown(&other)),
        }
    }
    let (Some(top), [target]) = (top, operands.as_slice()) else {
        return Err(util::usage("say --root and the EFI system partition".into()));
    };
    // The running system's own root is written under the lock a stage
    // holds; another, the installer's, has nobody else writing.
    let _lock = match place::root() {
        Ok(root) if root.path("") == top => Some(place::lock()?),
        _ => None,
    };
    let mut partition = writable(target, "write the startup files on")?;
    let mut wrote = Vec::new();
    for slot in [Slot::A, Slot::B] {
        let dir = top.join(slot.subvolume());
        if !dir.join("startup/dukovo.efi").is_file() {
            continue;
        }
        let files = esp_slot::prepare(&top, &dir, &Listed::Held)?;
        esp_slot::put_on(&mut partition, slot, &files)?;
        wrote.push(esp_slot::folder(slot));
    }
    if wrote.is_empty() {
        return Err(util::fail(format!(
            "{} holds no slot with a startup image (startup/dukovo.efi)",
            top.display()
        )));
    }
    println!("Put the startup files of {} on {}", wrote.join(" and "), partition.name());
    say_needs_signature();
    Ok(0)
}

/// What a hand-run command that writes boot programs says on a machine
/// whose firmware starts only what the owner signed.
const NEEDS_SIGNATURE: &str = "The owner's keys need `secureboot sign` before the next restart: what was written carries \
     no signature of the owner's, and the firmware refuses it";

/// The line [`NEEDS_SIGNATURE`] when the firmware awaits the owner's
/// signature, `holding` being [`own::holds_for_signature`].
fn signature_line(holding: bool) -> Option<&'static str> {
    holding.then_some(NEEDS_SIGNATURE)
}

/// Says that `secureboot sign` is needed, when it is.
fn say_needs_signature() {
    if let Some(line) = signature_line(own::holds_for_signature()) {
        println!("{line}");
    }
}

/// `boot-setup settings`.
fn settings(args: &mut Args) -> Result<i32, Fail> {
    let (mut root, mut console, mut cmdline, mut timeout) = (None, String::new(), String::new(), 1);
    let mut speech = None;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "root" => root = Some(args.text()?),
            Arg::Long(l) if l == "console" => {
                let flag = args.text()?;
                console = if flag.trim().is_empty() {
                    String::new()
                } else {
                    format!(" {}", flag.trim())
                };
            }
            Arg::Long(l) if l == "cmdline" => cmdline = args.text()?.trim().to_string(),
            Arg::Long(l) if l == "timeout" => timeout = args.number()?,
            Arg::Long(l) if l == "speech" => {
                speech = Some(match args.text()?.as_str() {
                    "on" => true,
                    "off" => false,
                    other => {
                        return Err(util::usage(format!("--speech takes on or off, not {other}")));
                    }
                });
            }
            Arg::Operand(operand) => operands.push(operand),
            other => return Err(args.unknown(&other)),
        }
    }
    let (Some(root), [target]) = (root, operands.as_slice()) else {
        return Err(util::usage("say --root UUID and the EFI system partition".into()));
    };
    let mut partition = writable(target, "write the start settings on")?;
    let settings = Settings { root, console, cmdline, timeout, speech: false };
    let line = write_settings(&mut partition, settings, speech).map_err(util::fail)?;
    println!("{line}");
    Ok(0)
}

/// Writes `settings` on `partition` with the speech `speech` says, or the
/// one its `start.env` has now, so that a run that changes the root or the
/// timeout never turns speech off. Gives the line `boot-setup settings`
/// prints.
fn write_settings(
    partition: &mut dyn Partition,
    settings: Settings,
    speech: Option<bool>,
) -> Result<String, String> {
    let speech = speech.unwrap_or_else(|| speech_on(partition));
    let settings = Settings { speech, ..settings };
    put_settings(partition, &settings)?;
    let said = if speech { ", speech on" } else { "" };
    Ok(format!("Wrote {START_ENV} on {}: the root {}{said}", partition.name(), settings.root))
}

/// What a partition's copy of a file is, against the running release's.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Held {
    /// The same file as the running release's.
    Current,
    /// Another boot manager: an older release's, or one changed.
    Other,
    /// Not Dukovo's: the fallback path holds GRUB or another loader.
    Another,
    /// Nothing there.
    Missing,
}

/// One partition's part of the status.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct PartitionStatus {
    /// Its name in `/devices`.
    pub name: String,
    /// `EFI/Dukovo/boot.efi`.
    pub manager: Option<Held>,
    /// `EFI/BOOT/BOOTX64.EFI`.
    pub fallback: Option<Held>,
    /// The version each slot's folder holds, `a` then `b`; none where the
    /// folder is not there or its image does not read.
    pub slots: [Option<String>; 2],
    /// Why the partition could not be read.
    pub unread: Option<String>,
}

/// A firmware entry of the status.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct EntryStatus {
    pub number: String,
    pub description: String,
    pub path: String,
}

/// What `boot-setup status` says.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Status {
    /// The format of this document.
    pub format: u32,
    /// `dukovo` or `grub`: the boot loader that started this system.
    pub started_by: &'static str,
    /// The move from GRUB: `none`, `tried`, `done` or `gave-up`.
    pub moved: &'static str,
    /// The version of the boot manager the move names.
    pub moved_version: Option<String>,
    /// The firmware's boot entries that start Dukovo's boot manager, or
    /// why they are not read.
    pub entries: Vec<EntryStatus>,
    pub entries_unread: Option<String>,
    /// Whether the boot menu speaks from the start: the `start.env` of the
    /// first partition says so, the one the move and the firmware's entry
    /// read their settings from.
    pub speech: bool,
    /// The partitions, where the system has slots.
    pub partitions: Vec<PartitionStatus>,
    /// Why the partitions are not listed, if they are not.
    pub partitions_unlisted: Option<String>,
}

impl Status {
    /// The status as people read it.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        let by = if self.started_by == "dukovo" { "Dukovo's boot manager" } else { "GRUB" };
        text.push_str(&format!("Started by: {by}\n"));
        let version = self.moved_version.as_deref().unwrap_or_default();
        text.push_str(&match self.moved {
            "tried" => format!(
                "Move from GRUB: the boot manager of Dukovo {version} is tried once through \
                 BootNext; the next start decides\n"
            ),
            "done" => format!("Move from GRUB: done, with the boot manager of Dukovo {version}\n"),
            "gave-up" => format!(
                "Move from GRUB: given up; the boot manager of Dukovo {version} did not start on \
                 this computer, and GRUB stays until a newer one comes\n"
            ),
            _ => "Move from GRUB: not made\n".to_string(),
        });
        match (&self.entries_unread, self.entries.is_empty()) {
            (Some(why), _) => text.push_str(&format!("Firmware entries: not read ({why})\n")),
            (None, true) => text.push_str("Firmware entries: none start the boot manager\n"),
            (None, false) => {
                for entry in &self.entries {
                    text.push_str(&format!(
                        "Firmware entry: Boot{} {}: {}\n",
                        entry.number, entry.description, entry.path
                    ));
                }
            }
        }
        text.push_str(&format!(
            "Speech in the boot menu: {}\n",
            if self.speech { "on" } else { "off" }
        ));
        if let Some(why) = &self.partitions_unlisted {
            text.push_str(&format!("EFI system partitions: {why}\n"));
        }
        for partition in &self.partitions {
            text.push_str(&format!("EFI system partition {}:\n", partition.name));
            if let Some(why) = &partition.unread {
                text.push_str(&format!("  not read: {why}\n"));
                continue;
            }
            let held = |held: Option<Held>| match held {
                Some(Held::Current) => "the running release's boot manager",
                Some(Held::Other) => "a boot manager that is not the running release's",
                Some(Held::Another) => "another loader",
                _ => "nothing",
            };
            text.push_str(&format!("  {}: {}\n", keep_boot::MANAGER, held(partition.manager)));
            text.push_str(&format!("  {}: {}\n", keep_boot::FALLBACK, held(partition.fallback)));
            for (slot, version) in [Slot::A, Slot::B].into_iter().zip(&partition.slots) {
                let says = version
                    .as_ref()
                    .map_or("no startup files".to_string(), |v| format!("Dukovo {v}"));
                text.push_str(&format!("  {}: {says}\n", esp_slot::folder(slot)));
            }
        }
        text
    }
}

/// What the file at `path` of `partition` is, against `manager`, the
/// running release's boot manager. `fallback` is the firmware's fallback
/// path, where GRUB may be.
fn held(
    partition: &dyn Partition,
    path: &str,
    manager: &[u8],
    fallback: bool,
) -> Result<Held, String> {
    // The owner's signature, added by `secureboot sign`, makes the file
    // longer and no other; it is still the release's boot manager.
    match partition.read(path, own::PROGRAM_MOST)? {
        None => Ok(Held::Missing),
        Some(bytes) if own::signed_alike(&bytes, manager) => Ok(Held::Current),
        Some(_) if fallback => Ok(Held::Another),
        Some(_) => Ok(Held::Other),
    }
}

/// One partition's status, with `manager` the running release's boot
/// manager if there is one.
fn partition_status(partition: &dyn Partition, manager: &[u8]) -> PartitionStatus {
    let name = partition.name().to_string();
    let read = || -> Result<PartitionStatus, String> {
        let mut slots = [None, None];
        for (found, slot) in slots.iter_mut().zip([Slot::A, Slot::B]) {
            let path = format!("{}/startup.efi", esp_slot::folder(slot));
            let image = partition.read(&path, 4 << 20)?;
            *found = image
                .and_then(|bytes| system_release::image::read(&bytes).ok())
                .map(|image| image.about.version.unwrap_or_else(|| "(no version)".to_string()));
        }
        Ok(PartitionStatus {
            name: name.clone(),
            manager: Some(held(partition, keep_boot::MANAGER, manager, false)?),
            fallback: Some(held(partition, keep_boot::FALLBACK, manager, true)?),
            slots,
            unread: None,
        })
    };
    read().unwrap_or_else(|why| PartitionStatus {
        name,
        manager: None,
        fallback: None,
        slots: [None, None],
        unread: Some(why),
    })
}

/// The firmware's entries that start the boot manager, as the status
/// lists them.
fn manager_entries(variables: &dyn Variables) -> Result<Vec<EntryStatus>, radix_abi::Status> {
    Ok(efiboot::entries(variables)?
        .into_iter()
        .filter(|entry| entry.path.to_ascii_lowercase().contains("dukovo\\boot.efi"))
        .map(|entry| EntryStatus {
            number: format!("{:04X}", entry.number),
            description: entry.description,
            path: entry.path,
        })
        .collect())
}

/// Gathers the status of this system.
fn gather() -> Status {
    let started_by =
        if util::kernel_word("loader=").as_deref() == Some("dukovo") { "dukovo" } else { "grub" };
    let (moved, moved_version) = match Move::read() {
        Move::None => ("none", None),
        Move::Tried { version, .. } => ("tried", Some(version)),
        Move::Done { version } => ("done", Some(version)),
        Move::GaveUp { version } => ("gave-up", Some(version)),
    };
    let (entries, entries_unread) = match manager_entries(&Firmware) {
        Ok(entries) => (entries, None),
        Err(status) => (Vec::new(), Some(efiboot::refused(status).message)),
    };
    let mut status = Status {
        format: 1,
        started_by,
        moved,
        moved_version,
        entries,
        entries_unread,
        speech: false,
        partitions: Vec::new(),
        partitions_unlisted: None,
    };
    match place::root().and_then(|root| place::partitions(&root)) {
        Ok(names) => {
            let manager =
                std::fs::read(Path::new(MANAGER_DIR).join(MANAGER_FILE)).unwrap_or_default();
            status.speech = names.first().is_some_and(|name| speech_on(&Disk::of(name)));
            for name in names {
                status.partitions.push(partition_status(&Disk::of(&name), &manager));
            }
        }
        Err(why) => status.partitions_unlisted = Some(why.message),
    }
    status
}

/// `boot-setup status`.
fn status(args: &mut Args) -> Result<i32, Fail> {
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let status = gather();
    if json {
        let line = serde_json::to_string(&status).map_err(|err| util::fail(err.to_string()))?;
        println!("{line}");
    } else {
        print!("{}", status.text());
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysupdate::esp_slot::fake::Fake;

    fn settings() -> Settings {
        Settings {
            root: "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0".into(),
            console: " console=ttyS0".into(),
            cmdline: "quiet".into(),
            timeout: 3,
            speech: false,
        }
    }

    const VOICE: &str = "speech-0123456789abcdef.dat";
    const OLD_VOICE: &str = "EFI/Dukovo/speech-00112233445566ff.dat";

    fn voice(bytes: &[u8]) -> Voice {
        (VOICE.to_string(), bytes.to_vec())
    }

    /// The start settings block of `speech`, as a partition holds it.
    fn start_env(speech: bool) -> Vec<u8> {
        Settings { speech, ..settings() }.block().unwrap().to_vec()
    }

    #[test]
    fn the_start_settings_block_reads_back_as_the_boot_manager_reads_it() {
        let block = settings().block().unwrap();
        let read = envblock::parse(&block).unwrap();
        let get = |name| envblock::get(&read, name);
        assert_eq!(get("start_kind"), Some("installed"));
        assert_eq!(get("start_root"), Some("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"));
        assert_eq!(get("start_console"), Some(" console=ttyS0"));
        assert_eq!(get("start_cmdline"), Some("quiet"));
        assert_eq!(get("start_timeout"), Some("3"));
        let long = Settings { cmdline: "x".repeat(2000), ..settings() };
        assert!(long.block().unwrap_err().contains("do not fit"));
    }

    #[test]
    fn speech_is_in_the_block_when_on_and_absent_when_off() {
        let on = settings_with_speech(true);
        let read = envblock::parse(&on).unwrap();
        assert_eq!(envblock::get(&read, "start_speech"), Some("on"));
        let names: Vec<&str> = read.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names.last(), Some(&"start_speech"));
        assert_eq!(names[names.len() - 2], "start_timeout");
        let off = settings_with_speech(false);
        let read = envblock::parse(&off).unwrap();
        assert_eq!(envblock::get(&read, "start_speech"), None);
        assert_eq!(envblock::get(&read, "start_timeout"), Some("3"));
    }

    fn settings_with_speech(speech: bool) -> [u8; envblock::BLOCK] {
        Settings { speech, ..settings() }.block().unwrap()
    }

    #[test]
    fn a_partitions_speech_is_what_its_start_settings_say() {
        let mut partition = Fake::new("vda1");
        assert!(!speech_on(&partition), "no block is off");
        partition.files.insert(START_ENV.into(), start_env(true));
        assert!(speech_on(&partition));
        partition.files.insert(START_ENV.into(), start_env(false));
        assert!(!speech_on(&partition));
        partition.files.insert(START_ENV.into(), vec![7; 1024]);
        assert!(!speech_on(&partition), "a block that does not read is off");
    }

    #[test]
    fn settings_run_without_speech_keep_what_the_partition_has() {
        let mut partition = Fake::new("vda1");
        partition.files.insert(START_ENV.into(), start_env(true));
        let moved = Settings { root: "other-root".into(), timeout: 9, ..settings() };
        let line = write_settings(&mut partition, moved.clone(), None).unwrap();
        assert_eq!(line, "Wrote boot/grub/start.env on vda1: the root other-root, speech on");
        assert!(speech_on(&partition));
        let read = envblock::parse(&partition.files[START_ENV]).unwrap();
        assert_eq!(envblock::get(&read, "start_timeout"), Some("9"));
        let line = write_settings(&mut partition, moved.clone(), Some(false)).unwrap();
        assert_eq!(line, "Wrote boot/grub/start.env on vda1: the root other-root");
        assert!(!speech_on(&partition));
        // Off stays off without the option, and a new install has no block.
        write_settings(&mut partition, moved.clone(), None).unwrap();
        assert!(!speech_on(&partition));
        let mut fresh = Fake::new("vdb1");
        write_settings(&mut fresh, moved.clone(), None).unwrap();
        assert!(!speech_on(&fresh));
        let line = write_settings(&mut fresh, moved, Some(true)).unwrap();
        assert!(line.ends_with(", speech on"), "{line}");
        assert!(speech_on(&fresh));
    }

    #[test]
    fn settings_make_the_once_block_empty_and_never_write_over_a_choice() {
        let mut partition = Fake::new("vda1");
        put_settings(&mut partition, &settings()).unwrap();
        assert_eq!(partition.files[START_ENV], settings().block().unwrap());
        assert_eq!(partition.files[slots::once::FILE], slots::once::cleared(0));
        let pending = slots::once::encode(slots::once::Once {
            choice: Some(slots::once::Choice::Rescue),
            serial: 4,
        });
        partition.files.insert(slots::once::FILE.into(), pending.to_vec());
        put_settings(&mut partition, &settings()).unwrap();
        assert_eq!(partition.files[slots::once::FILE], pending);
        // A block that is not GRUB's is made again.
        partition.files.insert(slots::once::FILE.into(), vec![0; 1024]);
        put_settings(&mut partition, &settings()).unwrap();
        assert_eq!(partition.files[slots::once::FILE], slots::once::cleared(0));
    }

    #[test]
    fn the_boot_manager_goes_to_both_paths_and_is_read_back() {
        let mut partition = Fake::new("vda1");
        put_manager(&mut partition, b"manager", None).unwrap();
        assert_eq!(partition.files["EFI/Dukovo/boot.efi"], b"manager");
        assert_eq!(partition.files["EFI/BOOT/BOOTX64.EFI"], b"manager");
        partition.corrupts = Some("EFI/BOOT/BOOTX64.EFI".into());
        let why = put_manager(&mut partition, b"manager", None).unwrap_err();
        assert!(why.contains("EFI/BOOT/BOOTX64.EFI does not read back"), "{why}");
    }

    #[test]
    fn the_voice_is_written_before_the_boot_manager_and_the_old_one_goes_last() {
        let mut partition = Fake::new("vda1");
        partition.files.insert(OLD_VOICE.into(), b"old voice".to_vec());
        put_manager(&mut partition, b"manager", Some(&voice(b"voice"))).unwrap();
        assert_eq!(
            partition.changes,
            [
                format!("write EFI/Dukovo/{VOICE}"),
                "write EFI/Dukovo/boot.efi".to_string(),
                "write EFI/BOOT/BOOTX64.EFI".to_string(),
                format!("remove {OLD_VOICE}"),
            ]
        );
        assert_eq!(partition.files[&format!("EFI/Dukovo/{VOICE}")], b"voice");
        assert!(!partition.files.contains_key(OLD_VOICE));
    }

    #[test]
    fn a_second_identical_put_writes_the_voice_no_more() {
        let mut partition = Fake::new("vda1");
        put_manager(&mut partition, b"manager", Some(&voice(b"voice"))).unwrap();
        partition.changes.clear();
        put_manager(&mut partition, b"manager", Some(&voice(b"voice"))).unwrap();
        assert_eq!(partition.changes, ["write EFI/Dukovo/boot.efi", "write EFI/BOOT/BOOTX64.EFI"]);
    }

    #[test]
    fn a_failed_write_of_the_boot_manager_leaves_the_old_voice_for_the_old_boot_manager() {
        let mut partition = Fake::new("vda1");
        partition.files.insert(OLD_VOICE.into(), b"old voice".to_vec());
        partition.corrupts = Some("EFI/BOOT/BOOTX64.EFI".into());
        let why = put_manager(&mut partition, b"manager", Some(&voice(b"voice"))).unwrap_err();
        assert!(why.contains("does not read back"), "{why}");
        assert_eq!(partition.files[OLD_VOICE], b"old voice");
        assert!(!partition.changes.iter().any(|change| change.starts_with("remove")));
        // A voice that cannot be written stops the boot manager's write.
        let mut partition = Fake::new("vdb1");
        partition.corrupts = Some(format!("EFI/Dukovo/{VOICE}"));
        assert!(put_manager(&mut partition, b"manager", Some(&voice(b"voice"))).is_err());
        assert!(!partition.files.contains_key("EFI/Dukovo/boot.efi"));
    }

    #[test]
    fn a_release_with_no_voice_writes_none_and_removes_none() {
        let mut partition = Fake::new("vda1");
        partition.files.insert(OLD_VOICE.into(), b"old voice".to_vec());
        put_manager(&mut partition, b"manager", None).unwrap();
        assert_eq!(partition.changes, ["write EFI/Dukovo/boot.efi", "write EFI/BOOT/BOOTX64.EFI"]);
        assert_eq!(partition.files[OLD_VOICE], b"old voice");
    }

    #[test]
    fn put_says_what_it_wrote_with_its_voice_or_without_one() {
        let line = put_line("vda1", 812 * 1024, Some(&voice(&vec![0; 1_468_006])));
        assert_eq!(
            line,
            "Put the boot manager on vda1: EFI/Dukovo/boot.efi and EFI/BOOT/BOOTX64.EFI \
             (812 KiB), with its voice (1.4 MiB)"
        );
        let line = put_line("vda1", 812 * 1024, None);
        assert!(line.ends_with("(812 KiB), without a voice"), "{line}");
    }

    #[test]
    fn the_status_calls_a_boot_manager_the_owner_signed_the_running_releases() {
        let current =
            crate::secureboot::own::testing::signed(&crate::secureboot::own::testing::program(2));
        let owned = own::testing::signed_again(&current);
        let mut partition = Fake::new("vda1");
        partition.files.insert("EFI/Dukovo/boot.efi".into(), owned.clone());
        partition.files.insert("EFI/BOOT/BOOTX64.EFI".into(), owned);
        let status = partition_status(&partition, &current);
        assert_eq!((status.manager, status.fallback), (Some(Held::Current), Some(Held::Current)));
        let other =
            crate::secureboot::own::testing::signed(&crate::secureboot::own::testing::program(3));
        let status = partition_status(&partition, &other);
        assert_eq!((status.manager, status.fallback), (Some(Held::Other), Some(Held::Another)));
    }

    #[test]
    fn a_hand_run_write_says_the_owner_s_keys_need_a_signature_only_when_they_do() {
        assert_eq!(signature_line(false), None);
        let line = signature_line(true).unwrap();
        assert!(line.contains("secureboot sign") && line.contains("before the next restart"));
    }

    #[test]
    fn the_status_tells_each_file_apart_by_its_bytes() {
        let mut partition = Fake::new("vda1");
        let current = b"the running release's boot manager".to_vec();
        partition.files.insert("EFI/Dukovo/boot.efi".into(), b"an older one".to_vec());
        partition.files.insert("EFI/BOOT/BOOTX64.EFI".into(), b"grub".to_vec());
        let status = partition_status(&partition, &current);
        assert_eq!((status.manager, status.fallback), (Some(Held::Other), Some(Held::Another)));
        partition.files.insert("EFI/Dukovo/boot.efi".into(), current.clone());
        partition.files.insert("EFI/BOOT/BOOTX64.EFI".into(), current.clone());
        let status = partition_status(&partition, &current);
        assert_eq!((status.manager, status.fallback), (Some(Held::Current), Some(Held::Current)));
        assert_eq!(status.slots, [None, None]);
        partition.files.clear();
        let status = partition_status(&partition, &current);
        assert_eq!((status.manager, status.fallback), (Some(Held::Missing), Some(Held::Missing)));
    }

    #[test]
    fn the_status_reads_in_words_and_in_json() {
        let status = Status {
            format: 1,
            started_by: "grub",
            moved: "tried",
            moved_version: Some("1.2.0".into()),
            entries: vec![EntryStatus {
                number: "0005".into(),
                description: "Dukovo".into(),
                path: r"HD(1,GPT,x)/File(\EFI\Dukovo\boot.efi)".into(),
            }],
            entries_unread: None,
            speech: true,
            partitions: vec![PartitionStatus {
                name: "vda1".into(),
                manager: Some(Held::Current),
                fallback: Some(Held::Another),
                slots: [Some("1.2.0".into()), None],
                unread: None,
            }],
            partitions_unlisted: None,
        };
        let text = status.text();
        for line in [
            "Started by: GRUB\n",
            "Move from GRUB: the boot manager of Dukovo 1.2.0 is tried once through BootNext",
            "Firmware entry: Boot0005 Dukovo: HD(1,GPT,x)/File(\\EFI\\Dukovo\\boot.efi)\n",
            "  EFI/Dukovo/boot.efi: the running release's boot manager\n",
            "  EFI/BOOT/BOOTX64.EFI: another loader\n",
            "  EFI/Dukovo/a: Dukovo 1.2.0\n",
            "  EFI/Dukovo/b: no startup files\n",
            "Speech in the boot menu: on\n",
        ] {
            assert!(text.contains(line), "{line:?} is not in\n{text}");
        }
        let json = serde_json::to_string(&status).unwrap();
        assert!(json.starts_with(r#"{"format":1,"started_by":"grub","moved":"tried""#), "{json}");
        assert!(json.contains(r#""fallback":"another""#), "{json}");
        assert!(json.contains(r#""speech":true"#), "{json}");
        let off = Status { speech: false, ..status };
        assert!(off.text().contains("Speech in the boot menu: off\n"));
        assert!(serde_json::to_string(&off).unwrap().contains(r#""speech":false"#));
    }
}
