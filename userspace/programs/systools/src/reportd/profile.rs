// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A hardware profile (ADR 0750): what a machine is made of and whether
//! each part works, with nothing that names a person or the machine.
//!
//! This file is the form: `dukovo-hardware-profile 1`, whose fields are
//! the ones the record lists and no others. The reports server refuses a
//! body that is not exactly this, so a new field needs a new format
//! number, and the record changed first. [`read`] fills it from the
//! machine and [`private`] looks over every text of it once more.
//!
//! What is sent is [`Profile::text`], byte for byte: a line for each part
//! of the profile and for each device, which a person can read.

pub mod private;
pub mod read;

use std::io;

use serde::{Deserialize, Serialize};
use serde_json::ser::Formatter;

use crate::reports::profiles::Choice;

/// The name and version of the form.
pub const FORMAT: &str = "dukovo-hardware-profile 1";
/// The most a profile may be, in bytes, which the server refuses more of.
pub const PROFILE_MAX: usize = 64 * 1024;
/// The most devices, disks and monitors of a profile.
pub const DEVICES_MAX: usize = 256;
pub const DISKS_MAX: usize = 32;
pub const MONITORS_MAX: usize = 8;
/// The most characters of a text.
const TEXT_MAX: usize = 64;

/// A profile, its keys in the order they are sent in. Every key is there,
/// null where the machine does not say, but for a device's `marked`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub system: System,
    /// Whether no profile was sent from here before: what lets the server
    /// estimate how many machines there are without a machine's ID.
    pub first_share: bool,
    pub facts: Facts,
    pub devices: Vec<Device>,
    pub disks: Vec<Disk>,
    pub monitors: Vec<Monitor>,
}

/// The Dukovo release.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct System {
    pub version: String,
    /// `stable`, `beta` or `nightly`; null for a channel of another name.
    pub channel: Option<&'static str>,
    pub edition: Option<&'static str>,
}

/// What there is one of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub machine: Machine,
    pub board: Board,
    pub firmware: Firmware,
    pub processor: Processor,
    pub memory: Memory,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub maker: Option<String>,
    pub model: Option<String>,
    pub family: Option<String>,
    pub kind: Option<&'static str>,
    /// What a virtual machine runs on.
    #[serde(rename = "virtual")]
    pub host: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Board {
    pub maker: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Firmware {
    pub maker: Option<String>,
    pub version: Option<String>,
    pub year: Option<u16>,
    pub boot: Option<&'static str>,
    pub secure_boot: Option<bool>,
    pub tpm: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Processor {
    pub vendor: Option<String>,
    pub family: Option<u16>,
    pub model: Option<u16>,
    pub stepping: Option<u16>,
    pub microcode: Option<String>,
    pub name: Option<String>,
    pub sockets: u16,
    pub cores: u16,
    pub threads: u16,
    pub hybrid: bool,
}

impl Default for Processor {
    fn default() -> Processor {
        Processor {
            vendor: None,
            family: None,
            model: None,
            stepping: None,
            microcode: None,
            name: None,
            sockets: 1,
            cores: 1,
            threads: 1,
            hybrid: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Memory {
    pub gib: u32,
    pub kind: Option<&'static str>,
    /// In millions of transfers a second.
    pub speed: Option<u16>,
    pub modules: Option<u16>,
    pub ecc: Option<bool>,
}

/// How a device is, from the best to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Working,
    /// The system cannot say: a bridge without a driver, which needs none.
    NotTold,
    /// A display that shows through the firmware's framebuffer alone.
    Basic,
    NoDriver,
    Failed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Working => "working",
            State::NotTold => "not-told",
            State::Basic => "basic",
            State::NoDriver => "no-driver",
            State::Failed => "failed",
        }
    }
}

/// A PCI function or a USB device. The order of the fields is the order
/// devices are sorted in, so that a list says nothing of the slots and
/// ports they are in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "bus", rename_all = "lowercase")]
pub enum Device {
    Pci {
        id: String,
        subsystem: Option<String>,
        class: String,
        driver: Option<String>,
        state: State,
        #[serde(skip_serializing_if = "Option::is_none")]
        marked: Option<&'static str>,
    },
    Usb {
        id: String,
        class: String,
        /// `built-in` or `plugged-in`, where its port or hub says.
        place: Option<&'static str>,
        driver: Option<String>,
        state: State,
        #[serde(skip_serializing_if = "Option::is_none")]
        marked: Option<&'static str>,
    },
}

/// The place of a USB device that can be unplugged.
pub const PLUGGED_IN: &str = "plugged-in";
/// The place of one that is part of the machine.
pub const BUILT_IN: &str = "built-in";

impl Device {
    /// The word the text has for its bus.
    pub fn bus(&self) -> &'static str {
        match self {
            Device::Pci { .. } => "pci",
            Device::Usb { .. } => "usb",
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Device::Pci { id, .. } | Device::Usb { id, .. } => id,
        }
    }

    pub fn state(&self) -> State {
        match self {
            Device::Pci { state, .. } | Device::Usb { state, .. } => *state,
        }
    }

    pub fn driver(&self) -> Option<&str> {
        match self {
            Device::Pci { driver, .. } | Device::Usb { driver, .. } => driver.as_deref(),
        }
    }

    /// Whether it may be the person's and no part of the machine: a USB
    /// device that can be unplugged, or whose port does not say.
    pub fn may_be_plugged_in(&self) -> bool {
        matches!(self, Device::Usb { place, .. } if *place != Some(BUILT_IN))
    }

    /// The same device, marked as one that has problems.
    fn with_problems(&self) -> Device {
        let mut device = self.clone();
        match &mut device {
            Device::Pci { marked, .. } | Device::Usb { marked, .. } => *marked = Some("problems"),
        }
        device
    }
}

/// A disk that is part of the machine. A disk on USB is among the devices
/// alone, so that leaving the device out leaves all of it out.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Disk {
    pub bus: &'static str,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub gb: u32,
    pub solid_state: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Monitor {
    pub maker: Option<String>,
    pub product: Option<String>,
    pub name: Option<String>,
    pub width: u16,
    pub height: u16,
    pub hz: Option<u16>,
}

/// A device, a disk or a monitor: what a person may leave out, by its
/// number in the machine's list.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Device(Device),
    Disk(Disk),
    Monitor(Monitor),
}

/// A part with what the person who reads the profile is told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub part: Part,
    /// What it is called, and what kind of thing it is.
    pub name: String,
    pub class: Option<String>,
    /// Why its driver could not set it up.
    pub error: Option<String>,
    /// How many of it the machine has: it is sent once.
    pub count: u32,
}

/// Everything a profile of this machine can hold, looked over: what a
/// draft is made from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub system: System,
    pub first_share: bool,
    pub facts: Facts,
    /// The devices, then the disks, then the monitors, each sorted.
    pub parts: Vec<Listed>,
    /// What was left out as it held a serial number or a name, in words.
    pub matched: Vec<&'static str>,
    /// How many devices for personal health were left out.
    pub health: u32,
    /// How many parts there are past the most a profile holds.
    pub past_limits: u32,
}

impl Found {
    /// The profile of what the person chose to send.
    ///
    /// # Errors
    ///
    /// A number that is no part's, or no device's to mark.
    pub fn profile(&self, choice: &Choice) -> Result<Profile, String> {
        let part = |number: u32| {
            let at = usize::try_from(number).ok().and_then(|number| number.checked_sub(1));
            at.and_then(|at| self.parts.get(at))
                .ok_or_else(|| format!("there is no part {number} in this profile"))
        };
        for &number in &choice.leave_out {
            part(number)?;
        }
        for &number in &choice.problems {
            if !matches!(part(number)?.part, Part::Device(_)) {
                return Err(format!("part {number} is not a device, so it takes no mark"));
            }
        }
        let mut profile = Profile {
            system: self.system.clone(),
            first_share: self.first_share,
            facts: self.facts.clone(),
            devices: Vec::new(),
            disks: Vec::new(),
            monitors: Vec::new(),
        };
        for (number, listed) in (1u32..).zip(&self.parts) {
            if choice.leave_out.contains(&number) {
                continue;
            }
            match &listed.part {
                Part::Device(device) if choice.problems.contains(&number) => {
                    profile.devices.push(device.with_problems());
                }
                Part::Device(device) => profile.devices.push(device.clone()),
                Part::Disk(disk) => profile.disks.push(disk.clone()),
                Part::Monitor(monitor) => profile.monitors.push(monitor.clone()),
            }
        }
        Ok(profile)
    }
}

impl Profile {
    /// The bytes that are sent: JSON, a line for each key, and in a list a
    /// line for each thing in it.
    pub fn text(&self) -> String {
        let facts = &self.facts;
        let lines = [
            ("format", line(&FORMAT)),
            ("system", line(&self.system)),
            ("first_share", line(&self.first_share)),
            ("machine", line(&facts.machine)),
            ("board", line(&facts.board)),
            ("firmware", line(&facts.firmware)),
            ("processor", line(&facts.processor)),
            ("memory", line(&facts.memory)),
            ("devices", list(&self.devices)),
            ("disks", list(&self.disks)),
            ("monitors", list(&self.monitors)),
        ];
        let lines: Vec<String> =
            lines.iter().map(|(key, value)| format!("  \"{key}\": {value}")).collect();
        format!("{{\n{}\n}}\n", lines.join(",\n"))
    }
}

/// JSON on one line, with a space after each comma and colon, as a person
/// writes it.
struct Spaced;

impl Formatter for Spaced {
    fn begin_array_value<W: io::Write + ?Sized>(
        &mut self,
        out: &mut W,
        first: bool,
    ) -> io::Result<()> {
        if first { Ok(()) } else { out.write_all(b", ") }
    }

    fn begin_object_key<W: io::Write + ?Sized>(
        &mut self,
        out: &mut W,
        first: bool,
    ) -> io::Result<()> {
        if first { Ok(()) } else { out.write_all(b", ") }
    }

    fn begin_object_value<W: io::Write + ?Sized>(&mut self, out: &mut W) -> io::Result<()> {
        out.write_all(b": ")
    }
}

/// `value` as JSON on one line.
fn line(value: &impl Serialize) -> String {
    let mut out = Vec::new();
    let mut writer = serde_json::Serializer::with_formatter(&mut out, Spaced);
    // Writing these types to memory cannot fail: their keys are texts.
    let written = value.serialize(&mut writer);
    debug_assert!(written.is_ok(), "{written:?}");
    String::from_utf8(out).unwrap_or_default()
}

/// `items` as a JSON list with a line for each.
fn list(items: &[impl Serialize]) -> String {
    if items.is_empty() {
        return "[]".into();
    }
    let lines: Vec<String> = items.iter().map(|item| format!("    {}", line(item))).collect();
    format!("[\n{}\n  ]", lines.join(",\n"))
}

/// `text` as the server takes one: its white space folded to single
/// spaces, cut at [`TEXT_MAX`] characters; none when nothing is left, when
/// a character of it does not show, or when it is what firmware writes
/// where the maker left a field alone.
pub fn text(text: &str) -> Option<String> {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = folded.chars().take(TEXT_MAX).collect();
    let cut = cut.trim_end();
    (!cut.is_empty() && cut.chars().all(shows) && !is_filler(cut)).then(|| cut.to_string())
}

/// What firmware's makers leave in a field they were to fill.
const FILLERS: [&str; 25] = [
    "to be filled by o.e.m.",
    "to be filled by oem",
    "default string",
    "o.e.m.",
    "oem",
    "system manufacturer",
    "system product name",
    "system version",
    "system name",
    "product name",
    "base board",
    "base board manufacturer",
    "base board product name",
    "not specified",
    "not available",
    "not applicable",
    "not defined",
    "undefined",
    "unknown",
    "none",
    "null",
    "n/a",
    "empty",
    "invalid",
    "sku",
];

/// Whether `text` says nothing: a filler, no letter or digit at all, or
/// one character over and over.
fn is_filler(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mut said = lower.chars().filter(|c| c.is_alphanumeric());
    let Some(first) = said.next() else { return true };
    let rest: Vec<char> = said.collect();
    FILLERS.contains(&lower.as_str()) || (rest.len() >= 3 && rest.iter().all(|&c| c == first))
}

/// Whether a character shows, or is a plain space: no control character,
/// no other white space, and none that changes or hides what is around it.
/// The reports server has the same list (infra, reports/src/profiles).
fn shows(c: char) -> bool {
    if c.is_control() || (c.is_whitespace() && c != ' ') {
        return false;
    }
    !matches!(c,
        '\u{00ad}' // soft hyphen
        | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' // zero width, and direction marks
        | '\u{202a}'..='\u{202e}' // direction overrides
        | '\u{2060}'..='\u{206f}'
        | '\u{2800}' // an empty braille cell
        | '\u{3164}' | '\u{ffa0}'
        | '\u{fe00}'..='\u{fe0f}' // variation selectors
        | '\u{feff}'
        | '\u{fff0}'..='\u{ffff}'
        | '\u{e000}'..='\u{f8ff}' // private use
        | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{10ffff}') // tags, and private use
}

#[cfg(test)]
pub(super) mod tests;
