// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What root asks of a MegaRAID controller and of its physical disks,
//! through `/kernel/raid/<n>`: a change (`control`, ADR 0670), a disk's
//! health record (`health/<id>`) and its self-tests (`test/<id>`, ADR
//! 0671).
//!
//! The commands and their checks are `radix_megaraid::change`'s; here they
//! go over the controller's management channel ([`Channel`]), which one
//! change holds from its first question to its last command, so that no
//! other comes between a check and what it allows. Afterwards the kernel's
//! disks follow what the controller has, and its report is gathered, so
//! that whoever asked for the change reads its outcome.

use core::fmt::{self, Write};

use radix_abi::block as request;
use radix_hw::Dma;
use radix_megaraid::change::{self, Change, Firmware, Kind, Made, Refusal, To};
use radix_megaraid::frame::status;
use radix_megaraid::{Answer, Target};
use radix_scsi::health::{self as queries, Failed, Query, RECORD};
use radix_scsi::selftest::{self, LOG, State};
use radix_scsi::{Cdb, Sense};
use radix_vfs::{Error as FileError, Text};

use super::{Adapter, Manage, Moves, Name, QUERY_TIMEOUT_MS, field, u16_of};

/// The longest line `control` takes.
pub const LINE: usize = change::LINE;
/// The bytes of a health record as GET_HEALTH writes it: its kind and
/// flags, then the record.
pub const HEALTH_SIZE: usize = 8 + RECORD;
const _: () = assert!(request::HEALTH_SIZE as usize == HEALTH_SIZE);
/// The bytes of a disk's self-tests as SELF_TEST writes them: how one
/// goes, then the disk's log.
pub const TEST_SIZE: usize = 16 + LOG;
const _: () = assert!(request::SELF_TEST_SIZE as usize == TEST_SIZE);

/// The reason the controller gave for a command that ended with `answer`.
pub(super) fn refused(answer: &Answer) -> Refusal {
    if answer.status == status::DEVICE_NOT_FOUND {
        return Refusal::new(Kind::NotFound, answer.why());
    }
    let sense = answer.check_condition().then(|| Sense::parse(answer.sense())).flatten();
    Refusal::new(Kind::Refused, sense.map_or(answer.why(), |sense| sense.key_name()))
}

/// The controller's management channel, as a change uses it.
pub(super) struct Channel<'a> {
    adapter: &'static Adapter,
    memory: &'a Dma,
}

impl Channel<'_> {
    /// The channel of `adapter`, whose memory is `memory`.
    pub(super) fn new<'a>(adapter: &'static Adapter, memory: &'a Dma) -> Channel<'a> {
        Channel { adapter, memory }
    }
}

impl Firmware for Channel<'_> {
    fn read(&mut self, opcode: u32, mailbox: &[u8; 12], out: &mut [u8]) -> Result<usize, Refusal> {
        self.adapter.ask(self.memory, opcode, mailbox, out)
    }

    fn send(&mut self, opcode: u32, mailbox: &[u8; 12], data: &[u8]) -> Result<(), Refusal> {
        self.adapter.tell(self.memory, opcode, mailbox, data)
    }

    fn command(&mut self, device: u16, cdb: &[u8]) -> Result<(), Refusal> {
        self.adapter.ask_disk(self.memory, device, cdb, &mut []).map(drop)
    }

    fn test(&mut self, device: u16, sata: bool, test: change::Test) -> Result<(), Refusal> {
        let test = match test {
            change::Test::Short => selftest::Test::Short,
            change::Test::Extended => selftest::Test::Extended,
            change::Test::Stop => selftest::Test::Abort,
        };
        let mut log = [0; LOG];
        match self.adapter.self_test(self.memory, (device, sata), test, &mut log) {
            Ok(_) => Ok(()),
            Err(Untold::Lost(refusal)) => Err(refusal),
            Err(Untold::Disk(why)) => Err(match why {
                selftest::Error::None => Refusal::new(Kind::Refused, "the disk runs no self-test"),
                selftest::Error::Busy => Refusal::new(Kind::Busy, "the disk runs a self-test now"),
                selftest::Error::Failed => Refusal::new(Kind::Refused, "the disk refused"),
            }),
        }
    }

    fn in_use(&self, target: Target) -> bool {
        self.adapter.name_of(target).is_some_and(|name| super::super::in_use(name.as_str()))
    }
}

/// Why a disk's self-tests are not known.
enum Untold {
    /// The controller did not answer.
    Lost(Refusal),
    /// The disk did not say.
    Disk(selftest::Error),
}

impl Adapter {
    /// Makes the change `line` says, a request of the `control` file's, and
    /// writes how it went to `answer`.
    pub fn change(&'static self, line: &[u8], answer: &mut Text) -> Result<(), FileError> {
        let done = Change::parse(line).and_then(|change| {
            let made = self.carry_out(&change)?;
            Ok((change, made))
        });
        let refusal = match done {
            Ok((change, made)) => {
                return self.say_done(&change, &made, answer).map_err(|_| FileError::NoMemory);
            }
            Err(refusal) => refusal,
        };
        // Without the memory for the words, the error says the most of it.
        let _ = writeln!(answer, "result=failed\twhy={refusal}");
        Err(match refusal.kind {
            Kind::Invalid => FileError::InvalidArgument,
            Kind::NotFound => FileError::NotFound,
            Kind::Busy => FileError::InUse,
            Kind::Refused => FileError::Io,
            Kind::Lost => FileError::TimedOut,
        })
    }

    /// Makes `change`, then has the kernel's disks and the report follow.
    fn carry_out(&'static self, change: &Change<'_>) -> Result<Made, Refusal> {
        let made = {
            let mut manage = self.manage.lock();
            let Manage { memory, scratch } = &mut *manage;
            change::run(change, &mut Channel::new(self, memory), scratch)?
        };
        self.mark(change);
        if made.look {
            self.sync();
        }
        // A self-test shows in the disk's own file alone.
        if !matches!(change, Change::Test { .. }) {
            self.gather();
        }
        Ok(made)
    }

    /// Notes what the controller does not tell of: the lights that blink
    /// and the disks spun down, once `change` is made.
    fn mark(&self, change: &Change<'_>) {
        let mut marks = self.marks.lock();
        match change {
            Change::Blink { disks, on } => {
                for &disk in disks.as_slice() {
                    if *on {
                        marks.blinking.insert(disk);
                    } else {
                        marks.blinking.remove(disk);
                    }
                }
            }
            Change::Power { disk, on: false, .. } => marks.spun_down.insert(*disk),
            // The firmware spins up a disk it is to use.
            Change::Power { disk, on: true, .. }
            | Change::Disk { disk, .. }
            | Change::Spare { disk, .. } => marks.spun_down.remove(*disk),
            Change::Create(create) => {
                for &disk in create.disks.as_slice() {
                    marks.spun_down.remove(disk);
                }
            }
            _ => {}
        }
    }

    /// Writes what `change` made: the volumes, and the names they and a
    /// disk passed through have as disks of the kernel's.
    fn say_done(&self, change: &Change<'_>, made: &Made, answer: &mut Text) -> fmt::Result {
        /// A disk's name, or `-` for one that has none.
        fn or_dash(name: Option<&Name>) -> &str {
            name.map_or("-", Name::as_str)
        }
        answer.write_str("result=done")?;
        match change {
            Change::Create(_) => match made.volumes.iter().next() {
                Some(volume) => {
                    let name = self.name_of(Target::Volume(volume));
                    write!(answer, "\tvolume={volume}\tos={}", or_dash(name.as_ref()))?;
                }
                None => answer.write_str("\tvolume=-\tos=-")?,
            },
            Change::Import => {
                write!(answer, "\tvolumes={}\tos=", made.volumes.iter().count())?;
                let mut names = 0;
                for name in made.volumes.iter().filter_map(|v| self.name_of(Target::Volume(v))) {
                    write!(answer, "{}{name}", if names > 0 { "," } else { "" })?;
                    names += 1;
                }
                if names == 0 {
                    answer.write_str("-")?;
                }
            }
            Change::Disk { disk, to: To::Jbod, .. } => {
                write!(answer, "\tos={}", or_dash(self.name_of(Target::Disk(*disk)).as_ref()))?;
            }
            _ => {}
        }
        writeln!(answer)
    }

    /// Calls `f` with the device ID of each physical disk the controller
    /// has, as its `disks` file lists them, until it returns false.
    pub fn disk_ids(&self, mut f: impl FnMut(u16) -> bool) {
        let report = self.report.lock();
        for line in report.disks.bytes().split(|&b| b == b'\n') {
            if let Some(id) = field(line, b"id").and_then(u16_of)
                && !f(id)
            {
                return;
            }
        }
    }

    /// Whether physical disk `device` is a SATA one, by the `disks` file.
    fn is_sata(&self, device: u16) -> Result<bool, FileError> {
        let report = self.report.lock();
        let mut lines = report.disks.bytes().split(|&b| b == b'\n');
        let line = lines
            .find(|line| field(line, b"id").and_then(u16_of) == Some(device))
            .ok_or(FileError::NotFound)?;
        Ok(field(line, b"interface") == Some(b"sata"))
    }

    /// Asks physical disk `device` what it says of its health, through
    /// the firmware's pass-through, into `out` as GET_HEALTH writes it
    /// (radix-block(2)): its kind and flags, then the record. A SATA disk
    /// is read as AHCI reads one, SMART data and thresholds; any other is
    /// asked its log pages and grown defects, as
    /// [`scsi_health`](super::super::scsi_health) does.
    pub fn health(&self, device: u16, out: &mut [u8; HEALTH_SIZE]) -> Result<(), FileError> {
        let sata = self.is_sata(device)?;
        out.fill(0);
        let manage = self.manage.lock();
        let (head, record) = out.split_at_mut(8);
        let record: &mut [u8; RECORD] = record.try_into().map_err(|_| FileError::Io)?;
        // Whether the controller failed a query: a disk that refused one
        // is not an error of the controller's.
        let mut lost = false;
        let mut ask = |cdb: &Cdb, out: &mut [u8]| {
            self.ask_disk(&manage.memory, device, cdb.bytes(), out).map_err(|refusal| {
                lost |= refusal.kind == Kind::Lost;
                Failed
            })
        };
        let kind = if sata {
            for (feature, at) in
                [(queries::SMART_READ_DATA, 0), (queries::SMART_READ_THRESHOLDS, 512)]
            {
                if ask(&Cdb::smart(feature, 0), &mut record[at..at + 512]).is_err() {
                    break;
                }
            }
            if record[..512].iter().all(|&byte| byte == 0) {
                return Err(if lost { FileError::Io } else { FileError::NotSupported });
            }
            request::HEALTH_ATA
        } else {
            let mut fetch = |query: Query, out: &mut [u8]| ask(&cdb_of(query, out), out);
            if queries::gather(&mut fetch, record).is_err() {
                return Err(if lost { FileError::Io } else { FileError::NotSupported });
            }
            request::HEALTH_SCSI
        };
        head[..4].copy_from_slice(&kind.to_le_bytes());
        Ok(())
    }

    /// How the self-tests of physical disk `device` go, into `out` as
    /// SELF_TEST writes it (radix-block(2)): how one goes, then the disk's
    /// log of them.
    pub fn tests(&self, device: u16, out: &mut [u8; TEST_SIZE]) -> Result<(), FileError> {
        let sata = self.is_sata(device)?;
        let (head, log) = out.split_at_mut(TEST_SIZE - LOG);
        let log: &mut [u8; LOG] = log.try_into().map_err(|_| FileError::Io)?;
        let head: &mut [u8; 16] = head.try_into().map_err(|_| FileError::Io)?;
        let state = {
            let manage = self.manage.lock();
            self.self_test(&manage.memory, (device, sata), selftest::Test::Status, log)
        };
        let state = state.map_err(|untold| match untold {
            Untold::Disk(selftest::Error::None) => FileError::NotSupported,
            Untold::Disk(_) | Untold::Lost(_) => FileError::Io,
        })?;
        let kind = if sata { request::HEALTH_ATA } else { request::HEALTH_SCSI };
        *head =
            super::super::self_test_head(kind, state.running, state.percent_left, state.minutes);
        Ok(())
    }

    /// Does what `test` says to physical disk `device`, a SATA one
    /// (`sata`) or another, and reads how it goes, the disk's log into
    /// `log`.
    fn self_test(
        &self,
        memory: &Dma,
        (device, sata): (u16, bool),
        test: selftest::Test,
        log: &mut [u8; LOG],
    ) -> Result<State, Untold> {
        let mut lost = None;
        let mut ask = |cdb: &Cdb, out: &mut [u8]| {
            self.ask_disk(memory, device, cdb.bytes(), out).map_err(|refusal| {
                if refusal.kind == Kind::Lost {
                    lost = Some(refusal);
                }
                Failed
            })
        };
        let state = if sata {
            let mut smart = |feature: u8, low: u8, out: &mut [u8]| {
                ask(&Cdb::smart(feature, low), out).map(drop)
            };
            // Nobody read its IDENTIFY data.
            selftest::ata(&mut smart, false, test, log)
        } else {
            let mut fetch = |query: Query, out: &mut [u8]| ask(&cdb_of(query, out), out);
            selftest::scsi(&mut fetch, test, log)
        };
        state.map_err(|why| lost.map_or(Untold::Disk(why), Untold::Lost))
    }

    /// Sends the SCSI command `cdb` to physical disk `device`, whether it
    /// is in a volume or not, its answer into `out`, which is empty for a
    /// command that has none. Returns how many bytes it answered with.
    fn ask_disk(
        &self,
        memory: &Dma,
        device: u16,
        cdb: &[u8],
        out: &mut [u8],
    ) -> Result<usize, Refusal> {
        self.answered(memory, out, QUERY_TIMEOUT_MS, |raid, runs, direction| {
            raid.submit_member(device, cdb, runs, direction)
        })
    }

    /// Sends the management command `opcode` with `mailbox` and `data`,
    /// which may be empty.
    fn tell(
        &self,
        memory: &Dma,
        opcode: u32,
        mailbox: &[u8; 12],
        data: &[u8],
    ) -> Result<(), Refusal> {
        let moves = if data.is_empty() { Moves::Nothing } else { Moves::Out(data) };
        let answer = self
            .run(memory, moves, super::MANAGE_TIMEOUT_MS, |raid, runs, direction| {
                raid.submit_dcmd(opcode, mailbox, runs, direction)
            })
            .map_err(|why| Refusal::new(Kind::Lost, why))?;
        if answer.good() { Ok(()) } else { Err(refused(&answer)) }
    }
}

/// The command that asks `query`, for as many bytes as `out` has.
fn cdb_of(query: Query, out: &[u8]) -> Cdb {
    query.cdb(u16::try_from(out.len()).unwrap_or(u16::MAX))
}
