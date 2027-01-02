// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! encrypt(8): makes a disk or partition an encrypted volume, LUKS2 as
//! Linux's cryptsetup makes it (ADRs 0975 and 0977), says what encrypted
//! volumes there are, and changes their passphrases and header backups.
//! The header is the `luks` crate's work; [`crate::unlock`] opens the
//! volumes.
//!
//! With `system` in place of a device they are about the disks the running
//! system is on: [`in_place`] encrypts them where they are, [`system`]
//! changes what opens them at the start, and [`keeper`] is the service that
//! keeps them.
//!
//! Everything here is root's. What would lose data, `format` and `header
//! restore`, is refused on a device in use and asks for its name to be
//! typed.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use luks::{Kdf, KdfChoice, Secret, Variant, Volume};
use serde::Serialize;

use crate::args::{Arg, Args};
use crate::blockdev::{self, Opened};
use crate::prompt::{self, Answer};
use crate::secureboot::passphrase::Passphrase;
use crate::sysupdate::place;
use crate::util::{self, Fail, fail, usage};
use crate::{json, probe, unlock};

mod disks;
mod in_place;
mod keeper;
mod key_servers;
mod security_keys;
mod system;

pub(crate) use disks::joining;
pub(crate) use keeper::follow;
pub(crate) use key_servers::open_by_server;
pub(crate) use security_keys::{has_key, open_by_key};
use system::SYSTEM;

const USAGE: &str = "usage: encrypt format DEVICE [--label LABEL] [--passphrase-file FILE] [--yes]\n       \
                     encrypt status [DEVICE] [--json]\n       \
                     encrypt passphrase add|change DEVICE [--passphrase-file FILE] \
                     [--new-passphrase-file FILE]\n       \
                     encrypt passphrase remove DEVICE [--slot N] [--passphrase-file FILE]\n       \
                     encrypt header save DEVICE FILE\n       \
                     encrypt header restore DEVICE FILE [--yes]\n       \
                     encrypt system [--tpm|--no-tpm] [--passphrase-file FILE] [--yes] \
                     [--json]\n       \
                     encrypt system --cancel\n       \
                     encrypt tpm on [--pin|--pin-file FILE]\n       \
                     encrypt tpm off\n       \
                     encrypt recovery-key [--passphrase-file FILE] [--yes] [--json]\n       \
                     encrypt key-server add [DEVICE] URL [--thumbprint T] [--yes] \
                     [--passphrase-file FILE]\n       \
                     encrypt key-server remove [DEVICE] URL [--passphrase-file FILE]\n       \
                     encrypt security-key add [DEVICE] [--finger] [--passphrase-file FILE]\n       \
                     encrypt security-key remove [DEVICE] [--number N] \
                     [--passphrase-file FILE]\n\
                     DEVICE is system for the disks the running system is on.";

/// How long a new passphrase's key derivation takes, as Linux's cryptsetup
/// has it.
const UNLOCKING_TAKES: Duration = Duration::from_secs(2);

/// The most a passphrase on the standard input is read for.
const LONGEST_LINE: u64 = 4096;

/// The most a header backup is read for.
const LONGEST_BACKUP: u64 = 256 << 20;

#[derive(Default)]
struct Options {
    label: Option<String>,
    passphrase_file: Option<PathBuf>,
    new_passphrase_file: Option<PathBuf>,
    slot: Option<u32>,
    yes: bool,
    json: bool,
    cancel: bool,
    /// Whether the TPM is to open the system's disk, if that is said.
    tpm: Option<bool>,
    pin: bool,
    pin_file: Option<PathBuf>,
    /// The thumbprint a key server's key is to have.
    thumbprint: Option<String>,
    /// Whether a security key's fingerprint reader checks the person.
    finger: bool,
    /// Which of several security keys.
    number: Option<usize>,
    /// Whether this is the service.
    serve: bool,
    operands: Vec<OsString>,
}

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let options = options(args)?;
    let words: Vec<&str> = options.operands.iter().filter_map(|word| word.to_str()).collect();
    if words.len() != options.operands.len() {
        return Err(usage("a name is not UTF-8".into()));
    }
    if sysapi::process::euid() != 0 {
        return Err(fail("only root encrypts disks: run it with elevate".into()));
    }
    match words.as_slice() {
        [] if options.serve => keeper::serve(),
        [SYSTEM] if options.cancel => in_place::cancel(),
        [SYSTEM] => in_place::begin(&options),
        ["tpm", "on"] => system::tpm(true, &options),
        ["tpm", "off"] => system::tpm(false, &options),
        ["key-server", what @ ("add" | "remove"), url] => {
            key_servers::run(what, SYSTEM, url, &options)
        }
        ["key-server", what @ ("add" | "remove"), device, url] => {
            key_servers::run(what, device, url, &options)
        }
        ["security-key", what @ ("add" | "remove")] => security_keys::run(what, SYSTEM, &options),
        ["security-key", what @ ("add" | "remove"), device] => {
            security_keys::run(what, device, &options)
        }
        ["recovery-key"] => system::recovery_key(&options),
        ["status", SYSTEM] => system::status(options.json),
        ["passphrase", what @ ("add" | "change" | "remove"), SYSTEM] => {
            system::change_passphrase(what, &options)
        }
        ["passphrase", _, device] if system::is_the_systems(device) => Err(fail(format!(
            "{device} is the system's disk: say `system` in its place, which changes all of its \
             disks"
        ))),
        ["format", device] => format(device, &options),
        ["status"] => status(None, options.json),
        ["status", device] => status(Some(device), options.json),
        ["passphrase", "add", device] => add_passphrase(device, &options),
        ["passphrase", "change", device] => change_passphrase(device, &options),
        ["passphrase", "remove", device] => remove_passphrase(device, &options),
        ["header", "save", device, file] => save_header(device, Path::new(file)),
        ["header", "restore", device, file] => restore_header(device, Path::new(file), options.yes),
        _ => Err(usage(USAGE.into())),
    }
}

fn options(args: &mut Args) -> Result<Options, Fail> {
    let mut found = Options::default();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) => found.operands.push(operand),
            Arg::Long(long) if long == "label" => found.label = Some(args.text()?),
            Arg::Long(long) if long == "passphrase-file" => {
                found.passphrase_file = Some(args.value()?.into());
            }
            Arg::Long(long) if long == "new-passphrase-file" => {
                found.new_passphrase_file = Some(args.value()?.into());
            }
            Arg::Long(long) if long == "slot" => found.slot = Some(args.number()?),
            Arg::Long(long) if long == "yes" => found.yes = true,
            Arg::Long(long) if long == "json" => found.json = true,
            Arg::Long(long) if long == "cancel" => found.cancel = true,
            Arg::Long(long) if long == "tpm" => found.tpm = Some(true),
            Arg::Long(long) if long == "no-tpm" => found.tpm = Some(false),
            Arg::Long(long) if long == "pin" => found.pin = true,
            Arg::Long(long) if long == "pin-file" => found.pin_file = Some(args.value()?.into()),
            Arg::Long(long) if long == "thumbprint" => found.thumbprint = Some(args.text()?),
            Arg::Long(long) if long == "finger" => found.finger = true,
            Arg::Long(long) if long == "number" => found.number = Some(args.number()?),
            Arg::Long(long) if long == "serve" => found.serve = true,
            other => return Err(args.unknown(&other)),
        }
    }
    Ok(found)
}

/// The device's name in `/devices`, or the file's path.
fn name_of(opened: &Opened) -> &str {
    opened.name.as_deref().unwrap_or(&opened.shown)
}

/// Opens `device`, a disk, a partition or an image file, to write if
/// `write`.
fn open(device: &str, write: bool) -> Result<Opened, Fail> {
    let opened = blockdev::open(device.as_ref(), write, None)?;
    if write && !opened.writable {
        return Err(fail(format!("{} cannot be written", name_of(&opened))));
    }
    Ok(opened)
}

/// The header of the LUKS volume on `opened`.
fn header(opened: &Opened) -> Result<Volume, Fail> {
    Volume::read(&opened.file).map_err(|err| fail(format!("{}: {err}", name_of(opened))))
}

fn problem(opened: &Opened, err: &luks::Error) -> Fail {
    fail(format!("{}: {err}", name_of(opened)))
}

/// The passphrase in `file`, or asked with `question`.
fn passphrase(file: Option<&Path>, question: &str) -> Result<Passphrase, Fail> {
    match file {
        Some(path) => from_file(path),
        None => Passphrase::new(asked(question)?),
    }
    .map_err(fail)
}

/// The new passphrase in `file`, or asked twice.
fn new_passphrase(file: Option<&Path>, name: &str) -> Result<Passphrase, Fail> {
    match file {
        Some(path) => from_file(path),
        None => {
            let first = asked(&format!("New passphrase for {name}: "))?;
            let second = asked("The same again: ")?;
            Passphrase::of_pair(first, second)
        }
    }
    .map_err(fail)
}

/// The first line of the file `path`, or with `-` the next line of the
/// standard input, which is how a program hands one over without writing
/// it anywhere.
fn from_file(path: &Path) -> Result<Passphrase, String> {
    if path == Path::new("-") {
        return line_of(&mut io::stdin().lock());
    }
    Passphrase::from_file(path, 0)
}

/// The next line of `input`, as a passphrase.
fn line_of(input: &mut impl BufRead) -> Result<Passphrase, String> {
    let mut line = Vec::new();
    let read = input.take(LONGEST_LINE).read_until(b'\n', &mut line);
    read.map_err(|err| format!("standard input: {err}"))?;
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    Passphrase::new(line).map_err(|why| format!("standard input: {why}"))
}

/// A line typed with the echo off.
fn asked(question: &str) -> Result<Vec<u8>, Fail> {
    match prompt::ask(question, false)? {
        Answer::Line(line) => Ok(line),
        Answer::Stopped => Err(fail("no passphrase was given".into())),
    }
}

/// How a new keyslot's key is derived on this machine: in half of the free
/// memory at most.
fn new_kdf() -> KdfChoice {
    KdfChoice::Timed { target: UNLOCKING_TAKES, memory_kib: unlock::memory_kib() / 2 }
}

/// Refuses a device that is mounted, swapped to or part of a mounted
/// filesystem, and a disk with such a partition. Whether it may be
/// unlocked is `allow_unlocked`: a change of passphrases leaves the data
/// alone.
fn refuse_in_use(opened: &Opened, allow_unlocked: bool) -> Result<(), Fail> {
    let Some(name) = &opened.name else { return Ok(()) };
    let spared = if allow_unlocked { radix_abi::block::IN_USE_UNLOCKED } else { 0 };
    let mut uses = vec![(name.clone(), opened.uses())];
    for (_, part) in blockdev::partitions_of(name) {
        let flags = open(&format!("/devices/{part}"), false)?.uses();
        uses.push((part, flags));
    }
    match uses.into_iter().find(|(_, flags)| flags & !spared != 0) {
        Some((used, flags)) => Err(fail(blockdev::in_use(&used, flags))),
        None => Ok(()),
    }
}

/// Reads `file` as probing does.
fn reader(file: &File) -> impl FnMut(u64, usize) -> Option<Vec<u8>> + '_ {
    move |at, len| {
        let mut bytes = vec![0u8; len];
        file.read_exact_at(&mut bytes, at).ok().map(|()| bytes)
    }
}

/// A filesystem in a few words: `ntfs "Windows"`.
fn described(found: &probe::Filesystem) -> String {
    match &found.label {
        Some(label) => format!("{} \"{}\"", found.kind, label.escape_debug()),
        None => found.kind.to_string(),
    }
}

/// What `opened` holds now, a line for each thing.
fn holds(opened: &Opened) -> Vec<String> {
    let size = util::human(opened.size, false);
    if let Some(found) = probe::filesystem(&mut reader(&opened.file)) {
        return vec![format!("{size}, {}", described(&found))];
    }
    let Some(table) = probe::table(&mut reader(&opened.file), u64::from(opened.sector)) else {
        return vec![format!("{size}, nothing that is known")];
    };
    let mut lines = vec![format!("{size}, a {} partition table", table.kind)];
    if let Some(name) = &opened.name {
        for (_, part) in blockdev::partitions_of(name) {
            let found = probe::reader(&part).and_then(|mut read| probe::filesystem(&mut read));
            let what = found.as_ref().map_or_else(|| "nothing known".into(), described);
            lines.push(format!("  {part}: {what}"));
        }
    }
    lines
}

/// Shows what `opened` holds and has its name typed, unless `yes`.
fn confirm_loss(opened: &Opened, doing: &str, yes: bool) -> Result<(), Fail> {
    let name = name_of(opened);
    let mut out = io::stdout().lock();
    writeln!(out, "{name} holds now:")?;
    for line in holds(opened) {
        writeln!(out, "  {line}")?;
    }
    drop(out);
    if yes {
        return Ok(());
    }
    let question = format!("Type {name} to {doing}; what it holds is lost: ");
    match prompt::ask(&question, true)? {
        Answer::Line(line) if line.trim_ascii() == name.as_bytes() => Ok(()),
        _ => Err(fail(format!("{name} is left as it was"))),
    }
}

fn format(device: &str, options: &Options) -> Result<i32, Fail> {
    let opened = open(device, true)?;
    let name = name_of(&opened).to_string();
    if probe::under(&name).is_some() {
        return Err(fail(format!("{name} is an unlocked volume: it is encrypted already")));
    }
    if place::holds_the_root(&name) {
        return Err(fail(format!(
            "{name} holds the system that runs: it is not formatted; `encrypt system` encrypts \
             the system's disk"
        )));
    }
    refuse_in_use(&opened, false)?;
    confirm_loss(&opened, "encrypt it", options.yes)?;
    let chosen = new_passphrase(options.passphrase_file.as_deref(), &name)?;
    // Another program may have taken it while the questions waited.
    refuse_in_use(&opened, false)?;
    let label = options.label.clone().unwrap_or_default();
    let luks_options = luks::Options { label, ..luks::Options::default() };
    let (mut volume, key) =
        Volume::create(&opened.file, &luks_options).map_err(|err| problem(&opened, &err))?;
    volume
        .add_slot(&opened.file, &key, Secret::Passphrase(chosen.bytes()), &new_kdf())
        .map_err(|err| problem(&opened, &err))?;
    let is_disk = opened.name.is_some() && probe::block_text(&name, "partition").is_none();
    if is_disk && opened.reread().is_err() {
        eprintln!("encrypt: the kernel still lists {name}'s old partitions until it restarts");
    }
    writeln!(
        io::stdout(),
        "{name} is encrypted. `unlock {name}` opens it, and mkfs-btrfs or another mkfs makes a \
         filesystem on /devices/{name}-unlocked."
    )?;
    Ok(0)
}

/// Opens `volume` with the passphrase asked for or in the file: the key,
/// and the keyslot it opened.
fn opened_by(
    opened: &Opened,
    volume: &Volume,
    file: Option<&Path>,
    question: &str,
) -> Result<(luks::VolumeKey, u32), Fail> {
    let typed = passphrase(file, question)?;
    volume
        .open(&opened.file, Secret::Passphrase(typed.bytes()), unlock::memory_kib())
        .map_err(|err| problem(opened, &err))
}

/// A LUKS volume whose passphrases are about to change.
fn to_change(device: &str) -> Result<(Opened, Volume), Fail> {
    let opened = open(device, true)?;
    refuse_in_use(&opened, true)?;
    let volume = header(&opened)?;
    Ok((opened, volume))
}

/// Adds a keyslot for a new passphrase, and gives the slot that the old one
/// opened.
fn added(opened: &Opened, volume: &mut Volume, options: &Options) -> Result<(u32, u32), Fail> {
    let name = name_of(opened);
    let (key, old) = opened_by(
        opened,
        volume,
        options.passphrase_file.as_deref(),
        &format!("Passphrase that opens {name}: "),
    )?;
    let new = new_passphrase(options.new_passphrase_file.as_deref(), name)?;
    let slot = volume
        .add_slot(&opened.file, &key, Secret::Passphrase(new.bytes()), &new_kdf())
        .map_err(|err| problem(opened, &err))?;
    Ok((old, slot))
}

fn add_passphrase(device: &str, options: &Options) -> Result<i32, Fail> {
    let (opened, mut volume) = to_change(device)?;
    let (_, slot) = added(&opened, &mut volume, options)?;
    writeln!(io::stdout(), "{} has the passphrase in keyslot {slot}", name_of(&opened))?;
    Ok(0)
}

fn change_passphrase(device: &str, options: &Options) -> Result<i32, Fail> {
    let (opened, mut volume) = to_change(device)?;
    // The new one is there before the old one goes, so that a power cut
    // leaves one of them.
    let (old, _) = added(&opened, &mut volume, options)?;
    volume.remove_slot(&opened.file, old).map_err(|err| problem(&opened, &err))?;
    writeln!(io::stdout(), "{}'s passphrase is changed", name_of(&opened))?;
    Ok(0)
}

fn remove_passphrase(device: &str, options: &Options) -> Result<i32, Fail> {
    let (opened, mut volume) = to_change(device)?;
    let name = name_of(&opened);
    let question = match options.slot {
        Some(_) => format!("A passphrase that opens {name}: "),
        None => format!("Passphrase of {name} to remove: "),
    };
    // A named keyslot goes only for somebody who can open the volume.
    let file = options.passphrase_file.as_deref();
    let (_, by) = opened_by(&opened, &volume, file, &question)?;
    let slot = options.slot.unwrap_or(by);
    volume.remove_slot(&opened.file, slot).map_err(|err| problem(&opened, &err))?;
    writeln!(io::stdout(), "keyslot {slot} of {name} is removed")?;
    Ok(0)
}

fn save_header(device: &str, to: &Path) -> Result<i32, Fail> {
    let opened = open(device, false)?;
    let bytes = header(&opened)?.backup(&opened.file).map_err(|err| problem(&opened, &err))?;
    // It opens with every passphrase the volume has now, so it is root's
    // alone, and never written over another file.
    let shown = to.display();
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)
        .and_then(|mut file| {
            file.write_all(&bytes)?;
            file.sync_all()
        })
        .map_err(|err| util::failed(&shown, err))?;
    writeln!(
        io::stdout(),
        "{}'s header is in {shown}. It opens the volume with the passphrases it has now, also \
         after they are changed: keep it as safe as they are.",
        name_of(&opened)
    )?;
    Ok(0)
}

fn restore_header(device: &str, from: &Path, yes: bool) -> Result<i32, Fail> {
    let shown = from.display();
    let mut backup = Vec::new();
    File::open(from)
        .and_then(|file| file.take(LONGEST_BACKUP + 1).read_to_end(&mut backup))
        .map_err(|err| util::failed(&shown, err))?;
    let copy = luks::Memory::from(backup);
    let saved = Volume::read(&copy).map_err(|err| fail(format!("{shown}: {err}")))?;
    let opened = open(device, true)?;
    let name = name_of(&opened);
    refuse_in_use(&opened, false)?;
    let mut out = io::stdout().lock();
    writeln!(out, "{shown} is the header of the volume {}", saved.uuid())?;
    if let Ok(now) = Volume::read(&opened.file)
        && now.uuid() != saved.uuid()
    {
        writeln!(out, "{name} holds another volume, {}", now.uuid())?;
    }
    drop(out);
    confirm_loss(&opened, "write the header over it", yes)?;
    Volume::restore(&opened.file, &copy.bytes()).map_err(|err| problem(&opened, &err))?;
    writeln!(io::stdout(), "{name} has the header of {shown}")?;
    Ok(0)
}

/// What `encrypt status --json` prints.
#[derive(Serialize)]
struct Report {
    volumes: Vec<Entry>,
}

#[derive(Default, Serialize)]
struct Entry {
    device: String,
    /// `LUKS` or `BitLocker`. What follows `unlocked` is a LUKS volume's.
    #[serde(rename = "type")]
    kind: &'static str,
    unlocked: bool,
    version: Option<u8>,
    uuid: Option<String>,
    label: Option<String>,
    sector_size: Option<u32>,
    data_offset: Option<u64>,
    header_damaged: Option<bool>,
    keyslots: Option<Vec<Keyslot>>,
    flags: Option<Vec<String>>,
    tokens: Option<Vec<String>>,
    /// The security keys that open it.
    security_keys: Option<Vec<security_keys::Listed>>,
}

#[derive(Serialize)]
struct Keyslot {
    id: u32,
    priority: u8,
    /// `argon2id`, `argon2i` or `pbkdf2`.
    kdf: Option<&'static str>,
    /// Argon2's passes.
    time: Option<u32>,
    memory_kib: Option<u32>,
    lanes: Option<u32>,
    /// PBKDF2's hash and iterations.
    hash: Option<&'static str>,
    iterations: Option<u32>,
}

fn keyslot(slot: &luks::Slot) -> Keyslot {
    let mut out = Keyslot {
        id: slot.id,
        priority: slot.priority,
        kdf: None,
        time: None,
        memory_kib: None,
        lanes: None,
        hash: None,
        iterations: None,
    };
    match slot.kdf {
        Some(Kdf::Argon2 { variant, time, memory_kib, lanes }) => {
            out.kdf = Some(if variant == Variant::Id { "argon2id" } else { "argon2i" });
            (out.time, out.memory_kib, out.lanes) = (Some(time), Some(memory_kib), Some(lanes));
        }
        Some(Kdf::Pbkdf2 { hash, iterations }) => {
            out.kdf = Some("pbkdf2");
            (out.hash, out.iterations) = (Some(hash.name()), Some(iterations));
        }
        None => {}
    }
    out
}

/// What is said of the LUKS volume with the header `volume`.
fn luks_entry(entry: &mut Entry, volume: &Volume) {
    entry.version = Some(volume.version());
    entry.uuid = Some(volume.uuid().to_string());
    entry.label = volume.label();
    entry.sector_size = Some(volume.segment().unit);
    entry.data_offset = Some(volume.segment().start);
    entry.header_damaged = Some(volume.damaged());
    entry.keyslots = Some(volume.slots().iter().map(keyslot).collect());
    entry.flags = Some(volume.flags());
    let tokens = volume.tokens();
    let kinds = tokens.iter().filter_map(|(_, token)| token.get("type")?.as_str());
    entry.tokens = Some(kinds.map(str::to_owned).collect());
    entry.security_keys = Some(security_keys::listed([volume]));
}

/// The encrypted volume on the device or file `device`.
fn entry(device: &str) -> Result<Entry, Fail> {
    let opened = open(device, false)?;
    let name = name_of(&opened);
    let found = probe::filesystem(&mut reader(&opened.file));
    let mut entry = Entry {
        device: opened.shown.clone(),
        unlocked: opened
            .name
            .as_ref()
            .is_some_and(|name| probe::block_text(&format!("{name}-unlocked"), "size").is_some()),
        ..Entry::default()
    };
    match found.as_ref().and_then(probe::Filesystem::lock) {
        Some("BitLocker") => entry.kind = "BitLocker",
        _ => {
            let volume =
                Volume::read(&opened.file).map_err(|err| fail(format!("{name}: {err}")))?;
            entry.kind = "LUKS";
            luks_entry(&mut entry, &volume);
        }
    }
    Ok(entry)
}

/// `entry` as `encrypt status` prints it for a person.
fn text(entry: &Entry) -> String {
    let version = entry.version.map_or_else(String::new, |version| version.to_string());
    let open = if entry.unlocked { "unlocked" } else { "locked" };
    let mut out = format!("{}: {}{version}, {open}\n", entry.device, entry.kind);
    // Writing to a String does not fail.
    if let Some(uuid) = &entry.uuid {
        let _ = writeln!(out, "  UUID:      {uuid}");
    }
    if let Some(label) = &entry.label {
        let _ = writeln!(out, "  Label:     {}", label.escape_debug());
    }
    if let (Some(unit), Some(offset)) = (entry.sector_size, entry.data_offset) {
        let from = util::human(offset, false);
        let _ = writeln!(out, "  Sectors:   {unit} bytes, data from {from}");
    }
    for slot in entry.keyslots.iter().flatten() {
        let cost = match (slot.time, slot.memory_kib, slot.iterations) {
            (Some(time), Some(memory), _) => {
                let memory = util::human(u64::from(memory) << 10, false);
                format!(", {time} passes over {memory}")
            }
            (_, _, Some(iterations)) => format!(", {iterations} iterations"),
            _ => String::new(),
        };
        let kdf = slot.kdf.unwrap_or("of a kind not known");
        let first = match slot.priority {
            0 => ", only by name",
            2 => ", tried first",
            _ => "",
        };
        let _ = writeln!(out, "  Keyslot {}: {kdf}{cost}{first}", slot.id);
    }
    for token in entry.tokens.iter().flatten() {
        let _ = writeln!(out, "  Token:     {}", token.escape_debug());
    }
    for key in entry.security_keys.iter().flatten() {
        let _ = writeln!(out, "  Security key: {}", security_keys::line(key));
    }
    if entry.header_damaged == Some(true) {
        out.push_str("  A copy of the header is damaged or old; the next change mends it.\n");
    }
    out
}

fn status(device: Option<&str>, as_json: bool) -> Result<i32, Fail> {
    let volumes = match device {
        Some(device) => vec![entry(device)?],
        None => probe::devices()
            .map_err(|err| util::failed(&probe::BLOCKS, err))?
            .into_iter()
            .filter(|(name, _)| {
                let found = probe::reader(name).and_then(|mut read| probe::filesystem(&mut read));
                found.as_ref().and_then(probe::Filesystem::lock).is_some()
            })
            .filter_map(|(name, _)| match entry(&format!("/devices/{name}")) {
                Ok(entry) => Some(entry),
                Err(why) => {
                    eprintln!("encrypt: {}", why.message);
                    None
                }
            })
            .collect(),
    };
    let mut out = io::stdout().lock();
    if as_json {
        writeln!(out, "{}", json::line(&Report { volumes })?)?;
    } else if volumes.is_empty() {
        writeln!(out, "There are no encrypted volumes.")?;
    } else {
        for volume in &volumes {
            write!(out, "{}", text(volume))?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A volume with a keyslot of each kind.
    fn volume() -> Volume {
        let store = luks::Memory::from(vec![0u8; (16 << 20) + 4096]);
        let options = luks::Options { label: "backup".into(), ..luks::Options::default() };
        let (mut volume, key) = Volume::create(&store, &options).unwrap();
        let argon2 = Kdf::Argon2 { variant: Variant::Id, time: 4, memory_kib: 64, lanes: 4 };
        volume
            .add_slot(&store, &key, Secret::Passphrase(b"one"), &KdfChoice::Fixed(argon2))
            .unwrap();
        volume.add_slot(&store, &key, Secret::Random(&[3; 32]), &KdfChoice::Fixed(argon2)).unwrap();
        volume
    }

    fn sample() -> Entry {
        let mut entry = Entry { device: "/devices/sdb1".into(), kind: "LUKS", ..Entry::default() };
        luks_entry(&mut entry, &volume());
        entry.uuid = Some("00112233-4455-4677-8899-aabbccddeeff".into());
        entry
    }

    #[test]
    fn a_passphrase_for_each_line_of_the_input_without_its_end() {
        let mut input = &b"the old one\nthe new one\n\nlast"[..];
        assert_eq!(line_of(&mut input).unwrap().bytes(), b"the old one");
        assert_eq!(line_of(&mut input).unwrap().bytes(), b"the new one");
        assert!(line_of(&mut input).is_err(), "an empty line protects nothing");
        assert_eq!(line_of(&mut input).unwrap().bytes(), b"last");
        assert!(line_of(&mut input).is_err(), "the input has ended");
    }

    #[test]
    fn status_is_printed_for_people_and_for_programs() {
        let said = text(&sample());
        assert!(said.starts_with("/devices/sdb1: LUKS2, locked\n"), "{said}");
        assert!(said.contains("  Keyslot 0: argon2id, 4 passes over 64K\n"), "{said}");
        assert!(said.contains("  Keyslot 1: pbkdf2, 1000 iterations\n"), "{said}");
        let bitlocker =
            Entry { device: "/devices/sda3".into(), kind: "BitLocker", ..Entry::default() };
        let report = Report { volumes: vec![sample(), bitlocker] };
        json::assert_golden(
            &json::line(&report).unwrap(),
            include_str!("../tests/json/encrypt-status.json"),
        );
    }
}
