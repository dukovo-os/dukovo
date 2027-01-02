// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! tpm(8): what the computer's TPM is, what its platform configuration
//! registers hold, what the start measured into them, and clearing it.
//!
//! The chip is described by `/kernel/tpm` (radix-sysfs(5)), which also holds
//! the event log the startup stub handed over. The registers' values and
//! the clearing go to the chip itself, through [`Chip`]. What is measured
//! where is `measured::parts`' (ADR 0973). `tpm log` is where to start when
//! something sealed to the TPM no longer opens: it names each measurement
//! and says which registers the log does not account for.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use measured::log::{Algorithm, EV_NO_ACTION, Event, Log, extend};
use measured::parts::{self, EV_IPL};
use serde_json::{Value, json};
use tpm2::Tpm;

use crate::args::{Arg, Args};
use crate::prompt::{self, Answer};
use crate::util::{Fail, fail, failed, usage};

/// What the command asks of the TPM itself.
pub trait Chip {
    /// The value of the register `index` in the SHA-256 bank.
    fn pcr(&mut self, index: u32) -> io::Result<[u8; 32]>;
    /// `TPM2_Clear`: a new owner's seed, so that nothing the TPM sealed
    /// before can be opened.
    fn clear(&mut self) -> io::Result<()>;
}

/// Where the kernel describes the TPM.
const SYSFS: &str = "/kernel/tpm";

/// The registers of a PC's TPM.
const REGISTERS: u32 = 24;

/// What a person types to clear the TPM.
const CONFIRMATION: &str = "clear the TPM";

/// What clearing loses, said before it is asked for.
const LOSES: &str = "Clearing the TPM destroys its keys. Everything sealed to them stops opening \
                     for good: an encrypted disk that the TPM opens at the start then needs its \
                     passphrase or recovery key, and keys that other systems on this computer \
                     keep in the TPM, such as Windows's BitLocker keys and PIN, are gone. Have \
                     those recovery keys at hand first.";

const NONE: &str = "this computer has no TPM 2.0 that Dukovo uses";

/// How the command reaches the chip.
type Open<'a> = &'a dyn Fn() -> io::Result<Box<dyn Chip>>;

/// tpm(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let mut out = io::stdout().lock();
    run(args, Path::new(SYSFS), &open, &typed, &mut out)
}

impl Chip for Tpm {
    fn pcr(&mut self, index: u32) -> io::Result<[u8; 32]> {
        self.register(index).map_err(io::Error::other)
    }

    fn clear(&mut self) -> io::Result<()> {
        Tpm::clear(self).map_err(io::Error::other)
    }
}

/// The chip behind `/devices/tpm0`.
fn open() -> io::Result<Box<dyn Chip>> {
    if sysapi::process::euid() != 0 {
        return Err(io::Error::other("only root may: run tpm with elevate"));
    }
    Ok(Box::new(Tpm::open().map_err(io::Error::other)?))
}

/// The line typed after the question, or nothing when the question was
/// given up.
fn typed(question: &str) -> io::Result<String> {
    Ok(match prompt::ask(question, true)? {
        Answer::Line(line) => String::from_utf8_lossy(&line).into_owned(),
        Answer::Stopped => String::new(),
    })
}

fn run(
    args: &mut Args,
    dir: &Path,
    open: Open<'_>,
    ask: &dyn Fn(&str) -> io::Result<String>,
    out: &mut dyn Write,
) -> Result<i32, Fail> {
    let command = args.subcommand().map(|name| name.to_string_lossy().into_owned());
    if command.as_deref() == Some("secrets") {
        return secrets::main(args, attribute(dir, "version")?.is_some(), out);
    }
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let version = attribute(dir, "version")?;
    match command.as_deref() {
        None => status(dir, version, json, out),
        Some(name @ ("pcrs" | "log" | "clear")) => {
            if version.is_none() {
                return Err(fail(NONE.into()));
            }
            match name {
                "pcrs" => registers(chip(open)?.as_mut(), json, out),
                "log" => log(dir, chip(open)?.as_mut(), json, out),
                _ => clear(open, ask, json, out),
            }
        }
        Some(other) => {
            Err(usage(format!("there is no command '{other}': pcrs, log, clear or secrets")))
        }
    }
}

fn chip(open: Open<'_>) -> Result<Box<dyn Chip>, Fail> {
    open().map_err(|error| failed(&"cannot use the TPM", error))
}

/// The text of the kernel's file `name`, or nothing when there is none.
fn attribute(dir: &Path, name: &str) -> Result<Option<String>, Fail> {
    let path = dir.join(name);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(clean(text.trim()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed(&path.display(), error)),
    }
}

/// `text` with no character that would move a terminal's cursor or change
/// its colors. The log holds words that anyone with the disk can write.
fn clean(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { '\u{FFFD}' } else { c }).collect()
}

/// The event log's bytes: empty when the start was not measured.
fn event_log(dir: &Path) -> io::Result<Vec<u8>> {
    match fs::read(dir.join("event-log")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        read => read,
    }
}

/// `tpm`: the chip and whether the start was measured into it.
fn status(
    dir: &Path,
    version: Option<String>,
    json: bool,
    out: &mut dyn Write,
) -> Result<i32, Fail> {
    let Some(version) = version else {
        if json {
            writeln!(out, "{}", json!({ "present": false }))?;
        } else {
            writeln!(out, "TPM: none that Dukovo uses")?;
        }
        return Ok(0);
    };
    let read = |name| attribute(dir, name).map(Option::unwrap_or_default);
    let (maker, firmware, interface) = (read("maker")?, read("firmware")?, read("interface")?);
    let held = read("held")? == "1";
    // The number of measurements, or why it is not known.
    let events: Result<usize, String> = match event_log(dir) {
        Ok(bytes) if bytes.is_empty() => Ok(0),
        Ok(bytes) => {
            Log::parse(&bytes).map(|log| log.events().count()).map_err(|error| error.to_string())
        }
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            Err("only root can read the event log".into())
        }
        Err(error) => return Err(failed(&"cannot read the event log", error)),
    };
    if json {
        let document = json!({
            "present": true,
            "version": version,
            "maker": maker,
            "firmware": firmware,
            "interface": interface,
            "held": held,
            "measured": events.as_ref().ok().map(|&count| count > 0),
            "events": events.as_ref().ok(),
        });
        writeln!(out, "{document}")?;
        return Ok(0);
    }
    let measured = match events {
        Ok(0) => "no".into(),
        Ok(count) => format!("yes, {count} events (tpm log)"),
        Err(why) => format!("unknown: {why}"),
    };
    writeln!(out, "Version:        {version}")?;
    writeln!(out, "Maker:          {maker}")?;
    writeln!(out, "Firmware:       {firmware}")?;
    writeln!(out, "Interface:      {interface}")?;
    writeln!(out, "In use:         {}", if held { "yes, by a program" } else { "no" })?;
    writeln!(out, "Measured start: {measured}")?;
    Ok(0)
}

/// What the register `pcr` is used for (PC Client Platform Firmware Profile,
/// 2.2.4, and dukovo-start(5)).
fn holds(pcr: u32) -> &'static str {
    match pcr {
        0 => "the firmware's code",
        1 => "the firmware's settings and the hardware",
        2 => "the code of add-in cards' firmware",
        3 => "the settings of add-in cards' firmware",
        4 => "the programs the firmware started",
        5 => "the partition table and the end of the boot services",
        6 => "the computer maker's own events",
        7 => "Secure Boot's settings and certificates",
        parts::PCR_COMMAND_LINE => "the kernel's command line",
        parts::PCR_FILES => "the startup files",
        parts::PCR_IMAGE => "the startup image and what was asked of it",
        _ => "",
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a String cannot fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn pcr(chip: &mut dyn Chip, index: u32) -> Result<[u8; 32], Fail> {
    chip.pcr(index).map_err(|error| failed(&format!("cannot read PCR {index}"), error))
}

/// `tpm pcrs`.
fn registers(chip: &mut dyn Chip, json: bool, out: &mut dyn Write) -> Result<i32, Fail> {
    let mut list = Vec::new();
    for index in 0..REGISTERS {
        list.push((index, hex(&pcr(chip, index)?)));
    }
    if json {
        let list: Vec<Value> = list
            .iter()
            .map(|(index, value)| json!({ "pcr": index, "sha256": value, "holds": holds(*index) }))
            .collect();
        writeln!(out, "{}", Value::from(list))?;
        return Ok(0);
    }
    for (index, value) in list {
        writeln!(out, "{index:>2}  {value}  {}", holds(index))?;
    }
    Ok(0)
}

/// How a register of the chip compares with the log.
struct Compared {
    pcr: u32,
    chip: [u8; 32],
    replayed: [u8; 32],
    /// The phases that were extended after the log's last event, when that
    /// makes the two agree; none when they differ whatever phases are added.
    phases: Option<Vec<&'static str>>,
}

/// Replays `index` and compares it with the chip. Spark's phases extend PCR
/// 11 after the start and are not in the firmware's log.
fn compare(log: &Log<'_>, index: u32, chip: [u8; 32]) -> Compared {
    let replayed = log.replay(index, Algorithm::Sha256, &|_| None);
    let mut value = replayed;
    let mut phases = Vec::new();
    let mut agrees = value == chip;
    if index == parts::PCR_IMAGE {
        for phase in parts::PHASES {
            if agrees {
                break;
            }
            value = extend(&value, &parts::sha256(phase.as_bytes()));
            phases.push(phase);
            agrees = value == chip;
        }
    }
    Compared { pcr: index, chip, replayed, phases: agrees.then_some(phases) }
}

/// `tpm log`. Its status is 1 when a register disagrees with the log.
fn log(dir: &Path, chip: &mut dyn Chip, json: bool, out: &mut dyn Write) -> Result<i32, Fail> {
    let bytes = event_log(dir).map_err(|error| failed(&"cannot read the event log", error))?;
    if bytes.is_empty() {
        return Err(fail("the start was not measured: there is no event log".into()));
    }
    let log = Log::parse(&bytes).map_err(|error| fail(error.to_string()))?;
    let mut extended: Vec<u32> =
        log.events().filter(|event| event.kind != EV_NO_ACTION).map(|event| event.pcr).collect();
    extended.sort_unstable();
    extended.dedup();
    let mut compared = Vec::new();
    for index in extended {
        compared.push(compare(&log, index, pcr(chip, index)?));
    }
    let status = i32::from(compared.iter().any(|register| register.phases.is_none()));
    if json {
        let events: Vec<Value> = log
            .events()
            .map(|event| {
                json!({
                    "pcr": event.pcr,
                    "type": event.kind,
                    "sha256": event.digest(Algorithm::Sha256).map(|digest| hex(digest)),
                    "what": describe(event),
                })
            })
            .collect();
        let registers: Vec<Value> = compared
            .iter()
            .map(|register| {
                json!({
                    "pcr": register.pcr,
                    "tpm": hex(&register.chip),
                    "log": hex(&register.replayed),
                    "agrees": register.phases.is_some(),
                    "phases": register.phases,
                })
            })
            .collect();
        writeln!(out, "{}", json!({ "events": events, "registers": registers }))?;
        return Ok(status);
    }
    writeln!(out, "PCR  What was measured")?;
    for event in log.events() {
        writeln!(out, "{:>3}  {}", event.pcr, describe(event))?;
    }
    writeln!(out, "\nPCR  The TPM and the log")?;
    for register in compared {
        let index = register.pcr;
        match register.phases {
            Some(phases) if phases.is_empty() => writeln!(out, "{index:>3}  agree")?,
            Some(phases) => writeln!(out, "{index:>3}  agree, after {}", phases.join(" and "))?,
            None => writeln!(
                out,
                "{index:>3}  DISAGREE: the TPM has {}, the log gives {}",
                hex(&register.chip),
                hex(&register.replayed)
            )?,
        }
    }
    Ok(status)
}

/// An event's data that is a text, without the zero bytes that end it.
fn text(data: &[u8]) -> String {
    let end = data.iter().rposition(|&byte| byte != 0).map_or(0, |last| last + 1);
    clean(&String::from_utf8_lossy(&data[..end]))
}

/// UTF-16LE text up to its first zero.
fn utf16(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair));
    let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    clean(&String::from_utf16_lossy(&units))
}

/// The name in a `UEFI_VARIABLE_DATA`: a GUID, the name's length in
/// characters, the data's length, the name.
fn variable_name(data: &[u8]) -> Option<String> {
    let length = u64::from_le_bytes(data.get(16..24)?.try_into().ok()?);
    let length = usize::try_from(length).ok()?.checked_mul(2)?;
    Some(utf16(data.get(32..32usize.checked_add(length)?)?))
}

/// The file in a `UEFI_IMAGE_LOAD_EVENT`'s device path: four 64-bit words,
/// then nodes of a type, a subtype and a length, among which a file path is
/// type 4, subtype 4.
fn image_file(data: &[u8]) -> Option<String> {
    let mut path = data.get(32..)?;
    let mut file = String::new();
    while let [kind, subtype, low, high, ..] = *path {
        let length = usize::from(u16::from_le_bytes([low, high]));
        let node = path.get(4..length)?;
        if (kind, subtype) == (4, 4) {
            file.push_str(&utf16(node));
        }
        path = &path[length..];
    }
    (!file.is_empty()).then_some(file)
}

/// Names the program a `UEFI_IMAGE_LOAD_EVENT` is about, by its file.
fn program(data: &[u8]) -> String {
    let Some(file) = image_file(data) else {
        return "a program the firmware started".into();
    };
    let lower = file.to_ascii_lowercase();
    let name = if lower.ends_with(r"\dukovo\boot.efi") {
        "Dukovo's boot manager"
    } else if lower.ends_with(r"\startup.efi")
        || lower.ends_with(r"\live.efi")
        || lower.ends_with(r"\tests.efi")
    {
        "Dukovo's startup image"
    } else if lower.ends_with(r"\bootmgfw.efi") {
        "the Windows boot manager"
    } else {
        "a startup program"
    };
    format!("{name}, {file}")
}

/// An event in plain words. The types are those of the PC Client Platform
/// Firmware Profile, 10.4.1.
fn describe(event: &Event<'_>) -> String {
    if let Some(locality) = event.startup_locality() {
        return format!("the TPM was started from locality {locality}");
    }
    if event.kind == EV_IPL {
        return dukovo(event);
    }
    let data = event.data;
    let variable = || variable_name(data).unwrap_or_else(|| "with no name".into());
    match event.kind {
        EV_NO_ACTION => "a note, which extends nothing".into(),
        0x1 | 0x8000_0008 | 0x8000_000A => "a part of the firmware".into(),
        0x4 => "the end of the firmware's own part".into(),
        0x5 | 0x8000_0007 => format!("the firmware says: {}", text(data)),
        0x8 => "the firmware's version".into(),
        0x8000_0001 => format!("Secure Boot's variable {}", variable()),
        0x8000_0002 | 0x8000_000C => format!("the firmware's start setting {}", variable()),
        0x8000_0003 => program(data),
        0x8000_0004 | 0x8000_0005 => "a driver the firmware loaded".into(),
        0x8000_0006 => "the disk's partition table".into(),
        0x8000_00E0 => format!("the certificate in {} that let a program start", variable()),
        kind => format!("an event of type {kind:#x}"),
    }
}

/// An `EV_IPL` event: Dukovo's own, by its register, or a boot loader's.
fn dukovo(event: &Event<'_>) -> String {
    let text = text(event.data);
    match (event.pcr, text.as_str()) {
        (parts::PCR_COMMAND_LINE, _) => format!("the kernel's command line: {text}"),
        (parts::PCR_FILES, _) => format!("the startup file {text}"),
        (parts::PCR_IMAGE, ".about") => "the startup image: what it is".into(),
        (parts::PCR_IMAGE, ".flags") => "the startup image: its kernel flags".into(),
        (parts::PCR_IMAGE, ".modules") => "the startup image: the files it names".into(),
        (parts::PCR_IMAGE, ".sbat") => "the startup image: its revocation level".into(),
        (parts::PCR_IMAGE, parts::WORDS) => {
            "what was asked of the startup image beyond a usual start".into()
        }
        _ => format!("measured by the boot loader: {text}"),
    }
}

/// `tpm clear`.
fn clear(
    open: Open<'_>,
    ask: &dyn Fn(&str) -> io::Result<String>,
    json: bool,
    out: &mut dyn Write,
) -> Result<i32, Fail> {
    // The warning and the question go to the standard error, so that the
    // standard output stays the result's.
    eprintln!("{LOSES}");
    let answer = ask(&format!("Type '{CONFIRMATION}' to go on: "))?;
    if answer != CONFIRMATION {
        return Err(fail("nothing was cleared".into()));
    }
    chip(open)?.clear().map_err(|error| failed(&"cannot clear the TPM", error))?;
    if json {
        writeln!(out, "{}", json!({ "cleared": true }))?;
    } else {
        writeln!(out, "The TPM is cleared.")?;
    }
    Ok(0)
}

pub(crate) mod secrets;

#[cfg(test)]
mod tests;
