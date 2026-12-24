// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Changes to what a controller has (ADR 0670): volumes made, deleted and
//! set, disks made spares, taken offline and brought back, patrol reads,
//! bay lights, and the setups of disks moved in from another controller.
//!
//! A change is asked for by name, one line of `/kernel/raid/<n>/control`
//! (radix-sysfs(5)): [`Change::parse`] reads it and [`run`] carries it out.
//! No command of the firmware's can be named from outside: each is built
//! here, from what the controller says of its disks and volumes at that
//! moment, since the firmware refuses a command whose sequence number is
//! old. What a change would harm is checked first: a volume the host uses
//! is not deleted, and a disk is not taken from a volume that would go
//! offline without it. A number may be another volume's or disk's by the
//! time a person has made up their mind, so a request can say what they
//! saw there, a volume's name and size or a disk's serial number, as the
//! report gives them ([`crate::report`]); it is refused if the controller
//! says otherwise.
//!
//! The firmware is reached through [`Firmware`], so the tests run every
//! change against a model of one. The numbers and layouts of the commands
//! are those of FreeBSD's `mfiutil` and OpenBSD's and NetBSD's `mfii`
//! drivers. The commands no open driver documents, such as starting a
//! consistency check, are not sent.

use core::fmt;

use crate::Target;
use crate::dcmd::{
    Array, CachePolicy, Config, CtrlInfo, LdConfig, LdInfo, LdList, LdState, PdInfo, PdInterface,
    PdList, PdState, RaidLevel, Spare, mbox, opcode,
};
use crate::ids::IdSet;
use crate::report;

/// The room [`run`] needs for the answers it holds at once.
pub const SCRATCH: usize = crate::report::SCRATCH;
/// The longest line a change takes.
pub const LINE: usize = 1024;
/// The most disks one change names.
pub const MAX_DISKS: usize = 64;
/// The longest name a volume has, one less than its field holds.
pub const NAME: usize = 15;

/// The size of a block the controller counts sizes in, in bytes.
const BLOCK: u64 = 512;
/// The mailbox of a command that takes none.
const NO_MBOX: mbox::Mailbox = [0; 12];
/// The mailbox byte that names every foreign setup.
const EVERY_FOREIGN: u8 = 0xff;
/// The SCSI device type of a disk.
const DISK: u8 = 0;
/// START STOP UNIT.
const START_STOP_UNIT: u8 = 0x1b;

/// What sort of failure ended a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The request is not one, or a value in it cannot be.
    Invalid,
    /// It names a disk or a volume that is not there.
    NotFound,
    /// What it would change is in use, or in a state that forbids it.
    Busy,
    /// The controller refused, or its answer could not be read.
    Refused,
    /// The controller did not answer.
    Lost,
}

/// Why a change was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// What sort of failure it was.
    pub kind: Kind,
    /// The reason, in words that follow "because".
    pub why: &'static str,
}

impl Refusal {
    /// A refusal of `kind`, for the reason `why`.
    pub const fn new(kind: Kind, why: &'static str) -> Refusal {
        Refusal { kind, why }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.why)
    }
}

fn invalid<T>(why: &'static str) -> Result<T, Refusal> {
    Err(Refusal::new(Kind::Invalid, why))
}

fn busy<T>(why: &'static str) -> Result<T, Refusal> {
    Err(Refusal::new(Kind::Busy, why))
}

/// An answer of the controller's that its parser does not take.
const UNREADABLE: Refusal = Refusal::new(Kind::Refused, "the controller's answer makes no sense");

/// The controller, as a change reaches it.
pub trait Firmware {
    /// Runs a management command that answers into `out`, whose length is
    /// the length asked; returns how many bytes it answered with.
    fn read(
        &mut self,
        opcode: u32,
        mailbox: &mbox::Mailbox,
        out: &mut [u8],
    ) -> Result<usize, Refusal>;

    /// Runs a management command that is sent `data`, which may be empty.
    fn send(&mut self, opcode: u32, mailbox: &mbox::Mailbox, data: &[u8]) -> Result<(), Refusal>;

    /// Sends the SCSI command `cdb`, which moves no data, to the physical
    /// disk `device`.
    fn command(&mut self, device: u16, cdb: &[u8]) -> Result<(), Refusal>;

    /// Starts or stops a self-test of the physical disk `device`, a SATA
    /// one (`sata`) or another.
    fn test(&mut self, device: u16, sata: bool, test: Test) -> Result<(), Refusal>;

    /// Whether the host uses the disk it made of `target`: it, or a
    /// partition of it, is mounted, swapped to or part of a mounted
    /// filesystem.
    fn in_use(&self, target: Target) -> bool;
}

/// The disks a change names, in the order it names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    ids: [u16; MAX_DISKS],
    len: usize,
}

impl Ids {
    /// Reads a comma-separated list. Each disk may be named once.
    fn parse(text: &[u8]) -> Result<Ids, Refusal> {
        let mut list = Ids { ids: [0; MAX_DISKS], len: 0 };
        for id in text.split(|&b| b == b',') {
            let Some(id) = number(id).and_then(|id| u16::try_from(id).ok()) else {
                return invalid("a disk is named by its number");
            };
            if list.as_slice().contains(&id) {
                return invalid("a disk is named twice");
            }
            let Some(slot) = list.ids.get_mut(list.len) else {
                return invalid("it names too many disks");
            };
            *slot = id;
            list.len += 1;
        }
        Ok(list)
    }

    /// The device IDs.
    pub fn as_slice(&self) -> &[u16] {
        &self.ids[..self.len]
    }
}

/// How a new volume starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Usable at once: its ends are cleared, and the controller fills the
    /// parity in the background.
    Fast,
    /// Every block is written first.
    Full,
}

/// A volume to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Create<'a> {
    /// Its RAID level.
    pub level: RaidLevel,
    /// Its disks, span after span.
    pub disks: Ids,
    /// How many spans it stripes over.
    pub spans: usize,
    /// Its size in bytes, or as large as its disks allow.
    pub size: Option<u64>,
    /// Its stripe, in bytes.
    pub stripe: u64,
    /// Whether writes are held in the cache.
    pub write_back: bool,
    /// Whether reads go ahead of what is asked.
    pub read_ahead: bool,
    /// How it starts.
    pub start: Start,
    /// Its name; may be empty.
    pub name: &'a [u8],
}

/// What to set of a volume: each only if it is given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings<'a> {
    /// Whether writes are held in the cache.
    pub write_back: Option<bool>,
    /// Whether reads go ahead of what is asked.
    pub read_ahead: Option<bool>,
    /// What the disks' own caches do: 0 left as they are, 1 on, 2 off.
    pub disk_cache: Option<u8>,
    /// Its name.
    pub name: Option<&'a [u8]>,
}

/// The state a disk is put in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// Out of use, in its volume.
    Offline,
    /// Back in its volume as it is, its data taken for good.
    Online,
    /// Back in its volume, its data written anew.
    Rebuild,
    /// In no volume, ready for one.
    Ready,
    /// Passed through to the host, without RAID.
    Jbod,
}

/// When the controller reads its disks for errors by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// By its own schedule.
    Auto,
    /// Only when asked.
    Manual,
    /// Never.
    Off,
}

/// What is done of a disk's self-test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Test {
    /// The short one starts.
    Short,
    /// The extended one starts, which reads the whole disk.
    Extended,
    /// The one that runs stops.
    Stop,
}

/// One change, as a line of `control` asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change<'a> {
    /// Blinks the lights of disks' bays, or stops them.
    Blink {
        /// The disks in the bays.
        disks: Ids,
        /// Whether they blink.
        on: bool,
    },
    /// Makes a volume.
    Create(Create<'a>),
    /// Deletes a volume, and what is on it.
    Delete {
        /// Its target ID.
        volume: u16,
        /// The name it is to have, if that is given.
        name: Option<&'a [u8]>,
        /// The size it is to have in bytes, if that is given.
        size: Option<u64>,
    },
    /// Sets a volume's cache policy or its name.
    Set {
        /// Its target ID.
        volume: u16,
        /// What is set.
        settings: Settings<'a>,
    },
    /// Makes a disk a hot spare.
    Spare {
        /// The disk.
        disk: u16,
        /// The serial number it is to have, if that is given.
        serial: Option<&'a [u8]>,
        /// The one volume it is for, or all of them.
        volume: Option<u16>,
    },
    /// Makes a hot spare an ordinary disk again.
    Unspare {
        /// The disk.
        disk: u16,
        /// The serial number it is to have, if that is given.
        serial: Option<&'a [u8]>,
    },
    /// Puts a disk in a state.
    Disk {
        /// The disk.
        disk: u16,
        /// The serial number it is to have, if that is given.
        serial: Option<&'a [u8]>,
        /// The state.
        to: To,
    },
    /// Spins a disk in no volume down for its removal, or up again.
    Power {
        /// The disk.
        disk: u16,
        /// The serial number it is to have, if that is given.
        serial: Option<&'a [u8]>,
        /// Whether it spins.
        on: bool,
    },
    /// Has a disk test itself, or stops it.
    Test {
        /// The disk.
        disk: u16,
        /// Which test, or none.
        test: Test,
    },
    /// Starts or stops a patrol read.
    Patrol {
        /// Whether it runs.
        on: bool,
    },
    /// Sets when patrol reads run.
    Schedule {
        /// By whose word they run.
        mode: Mode,
        /// How many seconds apart; as it is if not given.
        every: Option<u32>,
        /// How many seconds from now the next is; as it is if not given.
        next: Option<u32>,
    },
    /// Takes over the volumes of disks moved in from another controller.
    Import,
    /// Forgets them, and what is on them.
    ClearForeign,
    /// Changes nothing: the host asks the controller what it has again.
    Scan,
}

/// The number `text` is, in decimal.
fn number(text: &[u8]) -> Option<u64> {
    if text.is_empty() {
        return None;
    }
    text.iter().try_fold(0u64, |n, &b| {
        let digit = (b as char).to_digit(10)?;
        n.checked_mul(10)?.checked_add(u64::from(digit))
    })
}

/// The most fields a line has.
const MAX_FIELDS: usize = 12;

/// The `key=value` fields of a line, each taken once.
struct Fields<'a> {
    fields: [Option<(&'a [u8], &'a [u8])>; MAX_FIELDS],
}

impl<'a> Fields<'a> {
    fn parse(parts: impl Iterator<Item = &'a [u8]>) -> Result<Fields<'a>, Refusal> {
        let mut fields = [None; MAX_FIELDS];
        for (count, part) in parts.enumerate() {
            let Some(at) = part.iter().position(|&b| b == b'=') else {
                return invalid("a field is key=value");
            };
            let (key, value) = (&part[..at], &part[at + 1..]);
            if fields.iter().flatten().any(|&(k, _)| k == key) {
                return invalid("a field is given twice");
            }
            let Some(slot) = fields.get_mut(count) else {
                return invalid("it has too many fields");
            };
            *slot = Some((key, value));
        }
        Ok(Fields { fields })
    }

    /// The value of `key`, if it is given.
    fn take(&mut self, key: &str) -> Option<&'a [u8]> {
        self.fields
            .iter_mut()
            .find(|field| field.is_some_and(|(k, _)| k == key.as_bytes()))
            .and_then(Option::take)
            .map(|(_, value)| value)
    }

    /// The value of `key`, which the change needs.
    fn need(&mut self, key: &str, why: &'static str) -> Result<&'a [u8], Refusal> {
        self.take(key).ok_or(Refusal::new(Kind::Invalid, why))
    }

    /// The disk the change is about.
    fn disk(&mut self) -> Result<u16, Refusal> {
        let list = Ids::parse(self.need("disk", "it names no disk")?)?;
        match list.as_slice() {
            &[id] => Ok(id),
            _ => invalid("it takes one disk"),
        }
    }

    /// The volume `key` names, if it is given.
    fn volume(&mut self) -> Result<Option<u16>, Refusal> {
        let Some(text) = self.take("volume") else { return Ok(None) };
        match number(text).and_then(|id| u16::try_from(id).ok()) {
            Some(id) => Ok(Some(id)),
            None => invalid("a volume is named by its number"),
        }
    }

    /// The volume the change is about.
    fn one_volume(&mut self) -> Result<u16, Refusal> {
        self.volume()?.ok_or(Refusal::new(Kind::Invalid, "it names no volume"))
    }

    /// The seconds `key` gives, if it is given.
    fn seconds(&mut self, key: &str) -> Result<Option<u32>, Refusal> {
        let Some(text) = self.take(key) else { return Ok(None) };
        match number(text).and_then(|n| u32::try_from(n).ok()) {
            Some(seconds) => Ok(Some(seconds)),
            None => invalid("a time is a number of seconds"),
        }
    }

    /// Which of `words` the value of `key` is, if it is given.
    fn word<T: Copy>(
        &mut self,
        key: &str,
        words: &[(&str, T)],
        why: &'static str,
    ) -> Result<Option<T>, Refusal> {
        let Some(text) = self.take(key) else { return Ok(None) };
        match words.iter().find(|(word, _)| word.as_bytes() == text) {
            Some(&(_, value)) => Ok(Some(value)),
            None => invalid(why),
        }
    }

    /// The name the change gives, if it does.
    fn name(&mut self) -> Result<Option<&'a [u8]>, Refusal> {
        let Some(name) = self.take("name") else { return Ok(None) };
        if name.len() > NAME {
            return invalid("a volume's name has at most 15 characters");
        }
        // The firmware pads with spaces, so one at an end would be lost.
        let ends = name.first() == Some(&b' ') || name.last() == Some(&b' ');
        if ends || !name.iter().all(|b| (b' '..=b'~').contains(b)) {
            return invalid("a volume's name is printable ASCII, with no space at its ends");
        }
        Ok(Some(name))
    }

    /// Fails if a field was not taken.
    fn end(self) -> Result<(), Refusal> {
        if self.fields.iter().any(Option::is_some) {
            return invalid("it has a field the request does not take");
        }
        Ok(())
    }
}

const ON_OFF: &[(&str, bool)] = &[("on", true), ("off", false)];
const WRITE: &[(&str, bool)] = &[("back", true), ("through", false)];
const READ: &[(&str, bool)] = &[("ahead", true), ("none", false)];
/// The levels a volume is made with, and their names.
pub(crate) const LEVELS: &[(&str, RaidLevel)] = &[
    ("raid0", RaidLevel::Raid0),
    ("raid1", RaidLevel::Raid1),
    ("raid5", RaidLevel::Raid5),
    ("raid6", RaidLevel::Raid6),
    ("raid10", RaidLevel::Raid10),
    ("raid50", RaidLevel::Raid50),
    ("raid60", RaidLevel::Raid60),
];

impl<'a> Change<'a> {
    /// Reads a line of `control`: a verb and its fields, apart by TABs,
    /// with or without a newline at its end.
    pub fn parse(line: &'a [u8]) -> Result<Change<'a>, Refusal> {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        if line.len() > LINE {
            return invalid("it is too long");
        }
        let mut parts = line.split(|&b| b == b'\t');
        let verb = parts.next().unwrap_or(&[]);
        let mut fields = Fields::parse(parts)?;
        let change = Self::of(verb, &mut fields)?;
        fields.end()?;
        Ok(change)
    }

    fn of(verb: &[u8], fields: &mut Fields<'a>) -> Result<Change<'a>, Refusal> {
        const NO_TO: Refusal = Refusal::new(Kind::Invalid, "it does not say to what");
        Ok(match verb {
            b"blink" => Change::Blink {
                disks: Ids::parse(fields.need("disk", "it names no disk")?)?,
                on: fields.word("to", ON_OFF, "a light goes on or off")?.ok_or(NO_TO)?,
            },
            b"create" => Change::Create(Create {
                level: fields
                    .word("level", LEVELS, "it is not a RAID level a volume is made with")?
                    .ok_or(Refusal::new(Kind::Invalid, "it names no RAID level"))?,
                disks: Ids::parse(fields.need("disks", "it names no disk")?)?,
                spans: match fields.take("spans") {
                    None => 1,
                    Some(text) => match number(text) {
                        Some(n @ 1..=8) => n as usize,
                        _ => return invalid("a volume has 1 to 8 spans"),
                    },
                },
                size: match fields.take("size") {
                    None | Some(b"max") => None,
                    Some(text) => match number(text) {
                        Some(size) if size > 0 => Some(size),
                        _ => return invalid("a size is a number of bytes, or max"),
                    },
                },
                stripe: match fields.take("stripe").map(number) {
                    None => 256 << 10,
                    Some(Some(n)) if n.is_power_of_two() && n >= BLOCK => n,
                    _ => return invalid("a stripe is a power of two of bytes"),
                },
                write_back: fields
                    .word("write", WRITE, "writes go back or through")?
                    .unwrap_or(true),
                read_ahead: fields
                    .word("read", READ, "reads go ahead or not (none)")?
                    .unwrap_or(true),
                start: fields
                    .word(
                        "start",
                        &[("fast", Start::Fast), ("full", Start::Full)],
                        "a volume starts fast or full",
                    )?
                    .unwrap_or(Start::Fast),
                name: fields.name()?.unwrap_or(&[]),
            }),
            b"delete" => Change::Delete {
                volume: fields.one_volume()?,
                name: fields.take("name"),
                size: match fields.take("size").map(number) {
                    None => None,
                    Some(None) => return invalid("a size is a number of bytes"),
                    Some(size) => size,
                },
            },
            b"set" => {
                let volume = fields.one_volume()?;
                let settings = Settings {
                    write_back: fields.word("write", WRITE, "writes go back or through")?,
                    read_ahead: fields.word("read", READ, "reads go ahead or not (none)")?,
                    disk_cache: fields.word(
                        "disk-cache",
                        &[("default", 0), ("on", 1), ("off", 2)],
                        "the disks' caches are on, off or default",
                    )?,
                    name: fields.name()?,
                };
                if settings == Settings::default() {
                    return invalid("it sets nothing");
                }
                Change::Set { volume, settings }
            }
            b"spare" => Change::Spare {
                disk: fields.disk()?,
                serial: fields.take("serial"),
                volume: fields.volume()?,
            },
            b"unspare" => Change::Unspare { disk: fields.disk()?, serial: fields.take("serial") },
            b"disk" => Change::Disk {
                disk: fields.disk()?,
                serial: fields.take("serial"),
                to: fields
                    .word(
                        "to",
                        &[
                            ("offline", To::Offline),
                            ("online", To::Online),
                            ("rebuild", To::Rebuild),
                            ("ready", To::Ready),
                            ("jbod", To::Jbod),
                        ],
                        "it is not a state a disk is put in",
                    )?
                    .ok_or(NO_TO)?,
            },
            b"power" => Change::Power {
                disk: fields.disk()?,
                serial: fields.take("serial"),
                on: fields.word("to", ON_OFF, "a disk goes on or off")?.ok_or(NO_TO)?,
            },
            b"test" => Change::Test {
                disk: fields.disk()?,
                test: fields
                    .word(
                        "kind",
                        &[
                            ("short", Test::Short),
                            ("extended", Test::Extended),
                            ("stop", Test::Stop),
                        ],
                        "a self-test is short or extended, or stops",
                    )?
                    .ok_or(Refusal::new(Kind::Invalid, "it names no self-test"))?,
            },
            b"patrol" => match fields.word(
                "to",
                &[("start", true), ("stop", false)],
                "a patrol read starts or stops",
            )? {
                Some(on) => Change::Patrol { on },
                None => {
                    let mode = fields
                        .word(
                            "mode",
                            &[("auto", Mode::Auto), ("manual", Mode::Manual), ("off", Mode::Off)],
                            "patrol reads are auto, manual or off",
                        )?
                        .ok_or(NO_TO)?;
                    let every = fields.seconds("every")?;
                    let next = fields.seconds("next")?;
                    if mode != Mode::Auto && (every.is_some() || next.is_some()) {
                        return invalid("only automatic patrol reads have a schedule");
                    }
                    if every == Some(0) {
                        return invalid("patrol reads are at least a second apart");
                    }
                    Change::Schedule { mode, every, next }
                }
            },
            b"import" => Change::Import,
            b"clear-foreign" => Change::ClearForeign,
            b"scan" => Change::Scan,
            _ => return invalid("it is not a change the driver makes"),
        })
    }
}

/// What a change made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Made {
    /// The volumes there now that were not before.
    pub volumes: IdSet,
    /// The set of volumes, or of disks passed through, may have changed:
    /// the host looks again.
    pub look: bool,
}

/// The mailbox of a command about a volume, whose sequence number the
/// firmware checks.
fn volume_ref(target: u8, sequence: u16) -> mbox::Mailbox {
    let mut m = NO_MBOX;
    m[0] = target;
    m[2..4].copy_from_slice(&sequence.to_le_bytes());
    m
}

/// The mailbox of a command about a physical disk, whose sequence number
/// the firmware checks.
fn disk_ref(info: &PdInfo<'_>) -> mbox::Mailbox {
    let mut m = NO_MBOX;
    m[..2].copy_from_slice(&info.device_id().to_le_bytes());
    m[2..4].copy_from_slice(&info.sequence().to_le_bytes());
    m
}

/// Runs a command into `buf` and returns the part of it that was written.
fn ask<'b>(
    firmware: &mut dyn Firmware,
    opcode: u32,
    mailbox: &mbox::Mailbox,
    buf: &'b mut [u8],
) -> Result<&'b [u8], Refusal> {
    let n = firmware.read(opcode, mailbox, buf)?.min(buf.len());
    Ok(&buf[..n])
}

/// The first `len` bytes of `buf`, zeroed.
fn room(buf: &mut [u8], len: usize) -> Result<&mut [u8], Refusal> {
    let room = buf.get_mut(..len).ok_or(Refusal::new(Kind::Refused, "out of memory"))?;
    room.fill(0);
    Ok(room)
}

fn disk_info<'b>(
    firmware: &mut dyn Firmware,
    disk: u16,
    buf: &'b mut [u8],
) -> Result<PdInfo<'b>, Refusal> {
    let bytes = ask(firmware, opcode::PD_GET_INFO, &mbox::pd_info(disk), room(buf, PdInfo::LEN)?)
        .map_err(|refusal| match refusal.kind {
        Kind::Refused => Refusal::new(Kind::NotFound, "there is no such disk"),
        _ => refusal,
    })?;
    let info = PdInfo::parse(bytes).map_err(|_| UNREADABLE)?;
    if info.device_id() != disk {
        return Err(Refusal::new(Kind::NotFound, "there is no such disk"));
    }
    Ok(info)
}

/// What [`disk_info`] gives, if the disk's serial number is `serial` where
/// that is given.
fn the_disk<'b>(
    firmware: &mut dyn Firmware,
    disk: u16,
    serial: Option<&[u8]>,
    buf: &'b mut [u8],
) -> Result<PdInfo<'b>, Refusal> {
    let info = disk_info(firmware, disk, buf)?;
    if serial.is_some_and(|serial| !report::says(serial, info.serial())) {
        return Err(Refusal::new(Kind::NotFound, "another disk is in its place by now"));
    }
    Ok(info)
}

fn volume_info<'b>(
    firmware: &mut dyn Firmware,
    volume: u16,
    buf: &'b mut [u8],
) -> Result<LdInfo<'b>, Refusal> {
    let bytes = ask(firmware, opcode::LD_GET_INFO, &mbox::ld_info(volume), room(buf, LdInfo::LEN)?)
        .map_err(|refusal| match refusal.kind {
            Kind::Refused => Refusal::new(Kind::NotFound, "there is no such volume"),
            _ => refusal,
        })?;
    let info = LdInfo::parse(bytes).map_err(|_| UNREADABLE)?;
    if u16::from(info.config().target_id()) != volume {
        return Err(Refusal::new(Kind::NotFound, "there is no such volume"));
    }
    Ok(info)
}

/// The configuration: its header first, which says how long the whole is.
fn config<'b>(firmware: &mut dyn Firmware, buf: &'b mut [u8]) -> Result<Config<'b>, Refusal> {
    let head = ask(firmware, opcode::CFG_READ, &NO_MBOX, room(buf, Config::HEADER)?)?;
    let size = head.first_chunk::<4>().map(|&size| u32::from_le_bytes(size) as usize);
    let size = size.filter(|&size| size >= Config::HEADER).ok_or(UNREADABLE)?;
    let whole = ask(firmware, opcode::CFG_READ, &NO_MBOX, room(buf, size)?)?;
    Config::parse(whole).map_err(|_| UNREADABLE)
}

/// The volumes the controller has now.
fn volumes(firmware: &mut dyn Firmware, buf: &mut [u8]) -> Result<IdSet, Refusal> {
    // A controller whose facts do not parse is asked for the short list,
    // which every firmware answers.
    let (mailbox, len) = match controller(firmware, buf) {
        Ok(facts) => facts.list,
        Err(lost) if lost.kind == Kind::Lost => return Err(lost),
        Err(_) => (NO_MBOX, LdList::LEN),
    };
    let bytes = ask(firmware, opcode::LD_GET_LIST, &mailbox, room(buf, len)?)?;
    let mut targets = IdSet::new();
    for entry in LdList::parse(bytes).map_err(|_| UNREADABLE)?.iter() {
        targets.insert(u16::from(entry.target_id));
    }
    Ok(targets)
}

/// Calls `found` with each volume the controller has, whatever its state,
/// then with each disk it passes through to the host. `scratch` is
/// [`SCRATCH`] bytes for its answers. Returns why it does not say which
/// disks it passes through, if it refused to: older firmware does not know
/// the command, and its volumes are there all the same.
///
/// The disks passed through are the ones the firmware lists as handed to
/// the host, as Linux's driver takes them, whatever `PD_GET_INFO` says of
/// their state (QEMU's models say there that every disk is offline). A
/// firmware with none to hand over may answer with no bytes at all.
pub fn exposed(
    firmware: &mut dyn Firmware,
    scratch: &mut [u8],
    found: &mut dyn FnMut(Target),
) -> Result<Option<Refusal>, Refusal> {
    for volume in volumes(firmware, scratch)?.iter() {
        found(Target::Volume(volume));
    }
    let answer = room(scratch, PdList::LEN)?;
    match firmware.read(opcode::PD_LIST_QUERY, &mbox::pd_list_query_exposed(), answer) {
        Ok(_) => {}
        Err(refusal) if refusal.kind == Kind::Refused => return Ok(Some(refusal)),
        Err(refusal) => return Err(refusal),
    }
    for disk in PdList::parse(answer).map_err(|_| UNREADABLE)?.iter() {
        if disk.scsi_device_type == DISK {
            found(Target::Disk(disk.device_id));
        }
    }
    Ok(None)
}

/// What a change needs to know of the controller.
struct Facts {
    /// The request that lists its volumes: its mailbox and length.
    list: (mbox::Mailbox, usize),
    /// Whether it makes volumes of each level, in the order of [`LEVELS`].
    levels: [bool; LEVELS.len()],
    /// The most disks in a span, and the most spans.
    arms: usize,
    spans: usize,
    /// The smallest and largest stripe, as log2 of its blocks.
    stripes: (u8, u8),
    /// Whether it passes disks through beside its volumes.
    jbod: bool,
}

fn controller(firmware: &mut dyn Firmware, buf: &mut [u8]) -> Result<Facts, Refusal> {
    let bytes = ask(firmware, opcode::CTRL_GET_INFO, &NO_MBOX, room(buf, CtrlInfo::LEN)?)?;
    let info = CtrlInfo::parse(bytes).map_err(|_| UNREADABLE)?;
    Ok(Facts {
        list: LdList::request(&info),
        levels: levels_of(&info),
        arms: usize::from(info.max_arms()),
        spans: usize::from(info.max_spans()),
        stripes: info.stripe_size_range(),
        jbod: info.jbod_enabled(),
    })
}

/// Carries `change` out on `firmware`, with `scratch`, [`SCRATCH`] bytes,
/// for the answers it needs at once.
pub fn run(
    change: &Change<'_>,
    firmware: &mut dyn Firmware,
    scratch: &mut [u8],
) -> Result<Made, Refusal> {
    let still = Made::default();
    let look = Made { look: true, ..still };
    match change {
        Change::Blink { disks, on } => {
            let opcode = if *on { opcode::PD_LOCATE_START } else { opcode::PD_LOCATE_STOP };
            for &disk in disks.as_slice() {
                firmware.send(opcode, &mbox::pd_info(disk), &[])?;
            }
            Ok(still)
        }
        Change::Create(create) => {
            let before = volumes(firmware, scratch)?;
            make(create, before, firmware, scratch)?;
            let after = volumes(firmware, scratch)?;
            Ok(Made { volumes: after.without(before), look: true })
        }
        Change::Delete { volume, name, size } => {
            let info = volume_info(firmware, *volume, scratch)?;
            let config = info.config();
            if name.is_some_and(|name| !report::says(name, Some(config.name())))
                || size.is_some_and(|size| size != info.size_blocks().saturating_mul(BLOCK))
            {
                return Err(Refusal::new(Kind::NotFound, "another volume has its number by now"));
            }
            if firmware.in_use(Target::Volume(*volume)) {
                return busy("the volume is in use");
            }
            let mailbox = volume_ref(config.target_id(), config.sequence());
            firmware.send(opcode::LD_DELETE, &mailbox, &[])?;
            Ok(look)
        }
        Change::Set { volume, settings } => {
            set(*volume, settings, firmware, scratch)?;
            Ok(still)
        }
        Change::Spare { disk, serial, volume } => {
            spare((*disk, *serial), *volume, firmware, scratch)?;
            Ok(still)
        }
        Change::Unspare { disk, serial } => {
            let info = the_disk(firmware, *disk, *serial, scratch)?;
            if info.state() != PdState::HotSpare {
                return busy("the disk is not a hot spare");
            }
            firmware.send(opcode::CFG_REMOVE_SPARE, &disk_ref(&info), &[])?;
            Ok(still)
        }
        Change::Disk { disk, serial, to } => {
            put((*disk, *serial), *to, firmware, scratch)?;
            Ok(look)
        }
        Change::Power { disk, serial, on } => {
            let info = the_disk(firmware, *disk, *serial, scratch)?;
            if !on {
                match info.state() {
                    PdState::UnconfiguredGood
                    | PdState::UnconfiguredBad
                    | PdState::Failed
                    | PdState::Offline => {}
                    PdState::System if !firmware.in_use(Target::Disk(*disk)) => {}
                    PdState::System => return busy("the disk is in use"),
                    PdState::HotSpare => return busy("the disk is a hot spare"),
                    _ => return busy("the disk is in a volume"),
                }
            }
            let immediate = 1;
            let cdb = [START_STOP_UNIT, immediate, 0, 0, u8::from(*on), 0];
            firmware.command(*disk, &cdb)?;
            Ok(still)
        }
        Change::Test { disk, test } => {
            let info = disk_info(firmware, *disk, scratch)?;
            let sata = interface_of(&info) == PdInterface::Sata;
            firmware.test(*disk, sata, *test)?;
            Ok(still)
        }
        Change::Patrol { on } => {
            let opcode = if *on { opcode::PATROL_START } else { opcode::PATROL_STOP };
            firmware.send(opcode, &NO_MBOX, &[])?;
            Ok(still)
        }
        Change::Schedule { mode, every, next } => {
            schedule(*mode, *every, *next, firmware, scratch)?;
            Ok(still)
        }
        Change::Import => {
            if foreign_count(firmware, scratch)? == 0 {
                return Err(Refusal::new(Kind::NotFound, "no disk holds a foreign setup"));
            }
            let before = volumes(firmware, scratch)?;
            let mut mailbox = NO_MBOX;
            mailbox[0] = EVERY_FOREIGN;
            firmware.send(opcode::CFG_FOREIGN_IMPORT, &mailbox, &[])?;
            let after = volumes(firmware, scratch)?;
            Ok(Made { volumes: after.without(before), look: true })
        }
        Change::ClearForeign => {
            if foreign_count(firmware, scratch)? == 0 {
                return Err(Refusal::new(Kind::NotFound, "no disk holds a foreign setup"));
            }
            firmware.send(opcode::CFG_FOREIGN_CLEAR, &NO_MBOX, &[])?;
            Ok(look)
        }
        Change::Scan => Ok(look),
    }
}

/// The size of the answer to `CFG_FOREIGN_SCAN`: a count, and eight
/// setups' identifiers.
pub(crate) const FOREIGN_SCAN: usize = 4 + FOREIGN_SETUPS as usize * 24;
/// The most foreign setups the firmware tells apart.
pub(crate) const FOREIGN_SETUPS: u32 = 8;

/// How many foreign setups the disks hold.
fn foreign_count(firmware: &mut dyn Firmware, buf: &mut [u8]) -> Result<u32, Refusal> {
    let bytes = ask(firmware, opcode::CFG_FOREIGN_SCAN, &NO_MBOX, room(buf, FOREIGN_SCAN)?)?;
    bytes.first_chunk::<4>().map(|&count| u32::from_le_bytes(count)).ok_or(UNREADABLE)
}

/// A disk's interface: the later field's, where the firmware fills it.
pub(crate) fn interface_of(info: &PdInfo<'_>) -> PdInterface {
    let later = info.interface_ext().filter(|&interface| interface != PdInterface::Unknown);
    later.unwrap_or(info.interface())
}

/// Which of [`LEVELS`] the controller of `info` makes, in their order.
pub(crate) fn levels_of(info: &CtrlInfo<'_>) -> [bool; LEVELS.len()] {
    let made = info.raid_levels();
    let spanned = info.adapter_ops().spanning_allowed() && info.max_spans() > 1;
    [
        made.raid0(),
        made.raid1(),
        made.raid5(),
        made.raid6(),
        made.raid1() && spanned,
        made.raid5() && spanned,
        made.raid6() && spanned,
    ]
}

/// The blocks a volume holds: of each span, as many disks' worth as its
/// level keeps for data. `None` for a level the driver does not make.
pub(crate) fn blocks_of(volume: &LdConfig<'_>) -> Option<u64> {
    let layout = layout(volume.raid_level())?;
    let arms = usize::from(volume.num_drives());
    if arms < layout.least {
        return None;
    }
    let of_each: u64 = volume.spans().fold(0, |sum, span| sum.saturating_add(span.num_blocks));
    Some(of_each.saturating_mul((layout.data)(arms as u64)))
}

/// The layout of a level: how a span of `disks` disks keeps its data.
struct Layout {
    /// The DDF primary level and its qualifier.
    primary: u8,
    qualifier: u8,
    /// The disks' worth of data in a span of `n` disks.
    data: fn(u64) -> u64,
    /// The fewest disks in a span, and the most.
    least: usize,
    most: usize,
    spanned: bool,
}

fn layout(level: RaidLevel) -> Option<Layout> {
    // RAID 5 and 6 rotate their parity left with the data after it (DDF's
    // qualifier 3), as the controllers' own tools make them.
    let (primary, qualifier, data, least, most): (_, _, fn(u64) -> u64, _, _) = match level {
        RaidLevel::Raid0 => (0, 0, |n| n, 1, usize::MAX),
        RaidLevel::Raid1 | RaidLevel::Raid10 => (1, 0, |n| n / 2, 2, 2),
        RaidLevel::Raid5 | RaidLevel::Raid50 => (5, 3, |n| n - 1, 3, usize::MAX),
        RaidLevel::Raid6 | RaidLevel::Raid60 => (6, 3, |n| n - 2, 4, usize::MAX),
        _ => return None,
    };
    let spanned = matches!(level, RaidLevel::Raid10 | RaidLevel::Raid50 | RaidLevel::Raid60);
    Some(Layout { primary, qualifier, data, least, most, spanned })
}

/// The secondary level of a volume of several spans: spanned, as the
/// controllers' own tools write it.
const SPANNED: u8 = 3;

/// Writes `value` at `at` of `out`.
fn put_at<const N: usize>(out: &mut [u8], at: usize, value: [u8; N]) {
    out[at..at + N].copy_from_slice(&value);
}

/// The cache policy of a volume that holds writes back or not, and reads
/// ahead or not. The controller writes through by itself while its battery
/// cannot keep the cache.
fn policy(write_back: bool, read_ahead: bool) -> u8 {
    let write =
        if write_back { CachePolicy::WRITE_BACK | CachePolicy::ALLOW_WRITE_CACHE } else { 0 };
    write | if read_ahead { CachePolicy::READ_AHEAD } else { 0 }
}

/// Makes the volume `create` describes, beside those in `before`.
fn make(
    create: &Create<'_>,
    before: IdSet,
    firmware: &mut dyn Firmware,
    scratch: &mut [u8],
) -> Result<(), Refusal> {
    let facts = controller(firmware, scratch)?;
    let layout = layout(create.level)
        .ok_or(Refusal::new(Kind::Invalid, "the driver does not make that level"))?;
    let made = LEVELS.iter().zip(facts.levels).any(|(&(_, l), can)| l == create.level && can);
    if !made {
        return busy("the controller does not make that level");
    }
    let disks = create.disks.as_slice();
    if layout.spanned != (create.spans > 1) {
        return invalid("RAID 10, 50 and 60 have two spans or more, and no other level does");
    }
    if create.spans > facts.spans.max(1) {
        return invalid("the controller does not make that many spans");
    }
    if !disks.len().is_multiple_of(create.spans) {
        return invalid("each span takes as many disks as the others");
    }
    let arms = disks.len() / create.spans;
    if arms < layout.least {
        return invalid("the level needs more disks");
    }
    if arms > layout.most || (facts.arms != 0 && arms > facts.arms) || arms > Array::MAX_MEMBERS {
        return invalid("the level takes fewer disks");
    }
    let stripe_blocks = create.stripe / BLOCK;
    let shift = stripe_blocks.trailing_zeros() as u8;
    let (least, most) = facts.stripes;
    if most != 0 && !(least..=most).contains(&shift) {
        return invalid("the controller does not make stripes of that size");
    }

    // The configuration to add is built where the answers do not go.
    let len = Config::HEADER + create.spans * Array::LEN + LdConfig::LEN;
    let (built, answers) =
        scratch.split_at_mut_checked(len).ok_or(Refusal::new(Kind::Refused, "out of memory"))?;
    built.fill(0);

    let mut kind = None;
    let mut smallest = u64::MAX;
    for (n, &disk) in disks.iter().enumerate() {
        let info = disk_info(firmware, disk, answers)?;
        if info.is_foreign() {
            return busy("a disk holds another controller's setup");
        }
        if info.state() != PdState::UnconfiguredGood {
            return busy("a disk is not ready for a volume");
        }
        let this = (interface_of(&info), info.media_type());
        if *kind.get_or_insert(this) != this {
            return invalid(
                "a volume's disks are of one kind: all SAS or all SATA, and all \
                            hard disks or all solid state",
            );
        }
        smallest = smallest.min(info.coerced_size());
        let at = Config::HEADER + n / arms * Array::LEN + Array::HEADER + n % arms * 8;
        put_at(built, at, info.device_id().to_le_bytes());
        put_at(built, at + 2, info.sequence().to_le_bytes());
        put_at(built, at + 4, PdState::Online.raw().to_le_bytes());
    }

    // The blocks of each disk that the volume takes: whole stripes.
    let largest = smallest - smallest % stripe_blocks;
    let data = (layout.data)(arms as u64) * create.spans as u64;
    let blocks = match create.size {
        None => largest,
        Some(size) => size.div_ceil(BLOCK).div_ceil(data).next_multiple_of(stripe_blocks),
    };
    if blocks == 0 || blocks > largest {
        return invalid("the disks do not hold a volume of that size");
    }

    let config = config(firmware, answers)?;
    let mut array_ref = 0u16;
    let volume_at = Config::HEADER + create.spans * Array::LEN;
    for span in 0..create.spans {
        while config.arrays().any(|array| array.array_ref() == array_ref) {
            array_ref += 1;
        }
        let at = Config::HEADER + span * Array::LEN;
        put_at(built, at, smallest.to_le_bytes());
        built[at + 8] = arms as u8;
        put_at(built, at + 10, array_ref.to_le_bytes());
        let at = volume_at + LdConfig::MIN_LEN + span * 24;
        put_at(built, at + 8, blocks.to_le_bytes());
        put_at(built, at + 16, array_ref.to_le_bytes());
        array_ref += 1;
    }

    let taken = |target: u8| {
        before.contains(u16::from(target)) || config.lds().any(|ld| ld.target_id() == target)
    };
    let target = (0..u8::MAX)
        .find(|&target| !taken(target))
        .ok_or(Refusal::new(Kind::Busy, "the controller has as many volumes as it keeps"))?;

    put_at(built, 0, (len as u32).to_le_bytes());
    put_at(built, 4, (create.spans as u16).to_le_bytes());
    put_at(built, 6, (Array::LEN as u16).to_le_bytes());
    put_at(built, 8, 1u16.to_le_bytes());
    put_at(built, 10, (LdConfig::LEN as u16).to_le_bytes());
    put_at(built, 14, (Spare::LEN as u16).to_le_bytes());
    let volume = &mut built[volume_at..];
    let policy = policy(create.write_back, create.read_ahead);
    volume[0] = target;
    volume[4..4 + create.name.len()].copy_from_slice(create.name);
    volume[20] = policy;
    volume[23] = policy;
    volume[32] = layout.primary;
    volume[33] = layout.qualifier;
    volume[34] = if layout.spanned { SPANNED } else { 0 };
    volume[35] = shift;
    volume[36] = arms as u8;
    volume[37] = create.spans as u8;
    volume[38] = 3; // Optimal.
    volume[39] = match create.start {
        Start::Fast => 1,
        Start::Full => 2,
    };
    firmware.send(opcode::CFG_ADD, &NO_MBOX, built)
}

/// Sets what `settings` gives of volume `volume`.
fn set(
    volume: u16,
    settings: &Settings<'_>,
    firmware: &mut dyn Firmware,
    scratch: &mut [u8],
) -> Result<(), Refusal> {
    /// The part of a volume's configuration that is set.
    const PROPERTIES: usize = 32;
    // Asked first, as the firmware may answer for a volume it lacks.
    volume_info(firmware, volume, scratch)?;
    let mut properties = [0u8; PROPERTIES];
    let n = firmware.read(opcode::LD_GET_PROPERTIES, &mbox::ld_info(volume), &mut properties)?;
    if n < PROPERTIES || u16::from(properties[0]) != volume {
        return Err(UNREADABLE);
    }
    let cache = &mut properties[20];
    if let Some(back) = settings.write_back {
        *cache &= !(CachePolicy::WRITE_BACK | CachePolicy::WRITE_ADAPTIVE);
        *cache |= if back { policy(true, false) } else { 0 };
    }
    if let Some(ahead) = settings.read_ahead {
        *cache &= !(CachePolicy::READ_AHEAD | CachePolicy::READ_ADAPTIVE);
        *cache |= policy(false, ahead);
    }
    if let Some(disk_cache) = settings.disk_cache {
        properties[22] = disk_cache;
    }
    if let Some(name) = settings.name {
        properties[4..20].fill(0);
        properties[4..4 + name.len()].copy_from_slice(name);
    }
    let sequence = u16::from_le_bytes([properties[2], properties[3]]);
    let mailbox = volume_ref(properties[0], sequence);
    firmware.send(opcode::LD_SET_PROPERTIES, &mailbox, &properties)
}

/// Makes `disk`, with the serial number `serial` where that is given, a hot
/// spare: of the volume `volume`, or of all.
fn spare(
    (disk, serial): (u16, Option<&[u8]>),
    volume: Option<u16>,
    firmware: &mut dyn Firmware,
    scratch: &mut [u8],
) -> Result<(), Refusal> {
    let info = the_disk(firmware, disk, serial, scratch)?;
    if info.is_foreign() {
        return busy("the disk holds another controller's setup");
    }
    if info.state() != PdState::UnconfiguredGood {
        return busy("the disk is not ready to be a hot spare");
    }
    let size = info.coerced_size();
    let mut built = [0u8; Spare::LEN];
    put_at(&mut built, 0, info.device_id().to_le_bytes());
    put_at(&mut built, 2, info.sequence().to_le_bytes());

    let config = config(firmware, scratch)?;
    let small = |array: &Array<'_>| array.size_blocks() > size;
    // Revertible: once the failed disk's bay has a new disk, the
    // controller moves the data there and the spare is a spare again.
    built[4] = Spare::REVERTIBLE;
    match volume {
        None => {
            if config.arrays().any(|array| small(&array)) {
                return busy("the disk is smaller than one a volume uses");
            }
        }
        Some(volume) => {
            let ld = config
                .lds()
                .find(|ld| u16::from(ld.target_id()) == volume)
                .ok_or(Refusal::new(Kind::NotFound, "there is no such volume"))?;
            if ld.raid_level() == RaidLevel::Raid0 {
                return busy("a RAID 0 volume cannot be rebuilt onto a spare");
            }
            built[4] |= Spare::DEDICATED;
            for (n, span) in ld.spans().enumerate() {
                let array = config
                    .arrays()
                    .find(|array| array.array_ref() == span.array_ref)
                    .ok_or(UNREADABLE)?;
                if small(&array) {
                    return busy("the disk is smaller than one the volume uses");
                }
                put_at(&mut built, Spare::HEADER + n * 2, span.array_ref.to_le_bytes());
                built[7] = n as u8 + 1;
            }
        }
    }
    firmware.send(opcode::CFG_MAKE_SPARE, &NO_MBOX, &built)
}

/// Whether `is` holds for every volume with `disk` in it, given its level
/// and its state. The configuration says which disks a volume is on; the
/// state it has there may be an old one, so each volume is asked for it.
fn each_volume_of(
    disk: u16,
    firmware: &mut dyn Firmware,
    scratch: &mut [u8],
    is: impl Fn(RaidLevel, LdState) -> bool,
) -> Result<bool, Refusal> {
    let (answer, rest) = scratch
        .split_at_mut_checked(LdInfo::LEN)
        .ok_or(Refusal::new(Kind::Refused, "out of memory"))?;
    let config = config(firmware, rest)?;
    let has = |array_ref: u16| {
        config
            .arrays()
            .filter(|array| array.array_ref() == array_ref)
            .any(|array| array.members().any(|member| member.device_id == disk))
    };
    for ld in config.lds().filter(|ld| ld.spans().any(|span| has(span.array_ref))) {
        let volume = volume_info(firmware, u16::from(ld.target_id()), answer)?;
        if !is(ld.raid_level(), volume.config().state()) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether a volume of `level` in `state` keeps its data with a disk less.
fn can_lose(level: RaidLevel, state: LdState) -> bool {
    match (level, state) {
        (RaidLevel::Raid0 | RaidLevel::Raid00 | RaidLevel::Unknown, _) => false,
        (_, LdState::Optimal) => true,
        (RaidLevel::Raid6 | RaidLevel::Raid60, LdState::PartiallyDegraded) => true,
        _ => false,
    }
}

/// Puts `disk`, with the serial number `serial` where that is given, in the
/// state `to`.
fn put(
    (disk, serial): (u16, Option<&[u8]>),
    to: To,
    firmware: &mut dyn Firmware,
    scratch: &mut [u8],
) -> Result<(), Refusal> {
    let (mut mailbox, state, foreign) = {
        let info = the_disk(firmware, disk, serial, scratch)?;
        (disk_ref(&info), info.state(), info.is_foreign())
    };
    let new = match (to, state) {
        (To::Offline, PdState::Online) => {
            if !each_volume_of(disk, firmware, scratch, can_lose)? {
                return busy("a volume would lose its data without the disk");
            }
            PdState::Offline
        }
        (To::Offline, _) => return busy("the disk is not at work in a volume"),
        (To::Online, PdState::Offline | PdState::Failed) => {
            // Its data are older than the others' if they went on without
            // it, so only a volume that stopped takes it back as it is.
            let goes_on = |_, state| state != LdState::Offline;
            if each_volume_of(disk, firmware, scratch, goes_on)? {
                return busy("its volume went on without it: the disk is rebuilt instead");
            }
            PdState::Online
        }
        (To::Online, _) => return busy("the disk is not offline or failed"),
        (To::Rebuild, PdState::Offline | PdState::Failed) => PdState::Rebuild,
        (To::Rebuild, _) => return busy("the disk is not offline or failed"),
        (To::Ready, PdState::System) if firmware.in_use(Target::Disk(disk)) => {
            return busy("the disk is in use");
        }
        (To::Ready, PdState::System | PdState::UnconfiguredBad) => PdState::UnconfiguredGood,
        (To::Ready, _) => return busy("the disk is in a volume, or ready already"),
        (To::Jbod, PdState::UnconfiguredGood) => {
            if foreign {
                return busy("the disk holds another controller's setup");
            }
            if !controller(firmware, scratch)?.jbod {
                return busy("the controller does not pass disks through as it is set up");
            }
            PdState::System
        }
        (To::Jbod, _) => return busy("the disk is not ready"),
    };
    mailbox[4..6].copy_from_slice(&new.raw().to_le_bytes());
    firmware.send(opcode::PD_SET_STATE, &mailbox, &[])
}

/// The controller's patrol read settings, the answer to
/// `PATROL_GET_PROPERTIES`.
#[derive(Clone, Copy, Debug)]
pub struct PatrolProperties([u8; PatrolProperties::LEN]);

impl PatrolProperties {
    /// The size of the structure.
    pub const LEN: usize = 208;
    const NEXT: usize = 196;
    const EVERY: usize = 200;
    /// The interval that says they run one after another.
    pub const CONTINUOUS: u32 = u32::MAX;

    /// A copy of `bytes`, if they are all there.
    pub fn parse(bytes: &[u8]) -> Option<PatrolProperties> {
        bytes.first_chunk().map(|&bytes| PatrolProperties(bytes))
    }

    /// When they run, if the firmware says it in a way known.
    pub fn mode(&self) -> Option<Mode> {
        match self.0[0] {
            0 => Some(Mode::Auto),
            1 => Some(Mode::Manual),
            2 => Some(Mode::Off),
            _ => None,
        }
    }

    fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }

    /// When the next is, in seconds by the controller's clock; 0 if none
    /// is set.
    pub fn next(&self) -> u32 {
        self.word(Self::NEXT)
    }

    /// How many seconds apart they are.
    pub fn every(&self) -> u32 {
        self.word(Self::EVERY)
    }
}

/// Sets when patrol reads run.
fn schedule(
    mode: Mode,
    every: Option<u32>,
    next: Option<u32>,
    firmware: &mut dyn Firmware,
    scratch: &mut [u8],
) -> Result<(), Refusal> {
    let bytes = ask(
        firmware,
        opcode::PATROL_GET_PROPERTIES,
        &NO_MBOX,
        room(scratch, PatrolProperties::LEN)?,
    )?;
    let PatrolProperties(mut properties) = PatrolProperties::parse(bytes).ok_or(UNREADABLE)?;
    properties[0] = match mode {
        Mode::Auto => 0,
        Mode::Manual => 1,
        Mode::Off => 2,
    };
    if let Some(every) = every {
        put_at(&mut properties, PatrolProperties::EVERY, every.to_le_bytes());
    }
    if let Some(next) = next {
        let mut clock = [0; 4];
        if firmware.read(opcode::CTRL_GET_SECONDS, &NO_MBOX, &mut clock)? < clock.len() {
            return Err(UNREADABLE);
        }
        let at = u32::from_le_bytes(clock).saturating_add(next);
        put_at(&mut properties, PatrolProperties::NEXT, at.to_le_bytes());
    }
    firmware.send(opcode::PATROL_SET_PROPERTIES, &NO_MBOX, &properties)
}
