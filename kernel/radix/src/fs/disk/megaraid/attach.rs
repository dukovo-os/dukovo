// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The volumes and pass-through disks of a MegaRAID controller as disks of
//! the kernel's: [`RaidDisk`] is each one's part of the block queue, and
//! [`Adapter::sync`] makes the kernel's disks those the controller has now
//! (ADR 0670).
//!
//! It asks the controller for its volumes and for the disks it hands to
//! the host, at boot, after a change made through `/kernel/raid/<n>/control`
//! and after each burst of events that may have changed them. A new one is
//! asked what it is and how big (`radix_scsi::probe`), takes the first `sd`
//! letter free and has its partition table read. One the controller has no
//! more leaves `/devices` and gives its letter back, and what is mounted
//! from it is lost, as a USB disk's is that is pulled out. One whose serial
//! number is another now is another disk in its place: it goes, and the
//! other comes. When the controller does not say what it has, nothing
//! changes.
//!
//! A disk that is gone stays in its place in [`Adapter::disks`] until the
//! last program that opened it closes it: its requests may still be with
//! the controller, which ends them, and new ones fail at once
//! ([`Shared::gone`](super::Shared)).

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::sync::atomic::Ordering;

use radix_block::{DeviceRef, Error, Health, Info, Page, SECTOR, SelfTest, SelfTestState};
use radix_klog::{info, warn};
use radix_megaraid::change::{self, Refusal};
use radix_megaraid::frame::{self, status};
use radix_megaraid::{Answer, Direction, Target};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_scsi::{
    Absent, Cdb, Data, Found, Meaning, Reply, Sense, Transport, TransportError, probe,
};

use super::super::queue::{
    self, Controller, Disk, Op, Outcome, Part, Request, SLOTS, Submitted, Volume,
};
use super::super::scsi_health::{self, ATA_VENDOR};
use super::super::virtio_scsi::{ident, serial_number};
use super::super::{
    Entry, Name, SERIAL, Size, give_back_sd_letter, partitions, register, sector_note, selftest,
    take_sd_name, unregister,
};
use super::control::Channel;
use super::{Adapter, FAULTED, MAX_DISKS, Manage, Moves, Owner};

/// SCSI statuses the disks end commands with.
const BUSY: u8 = 0x08;
const TASK_SET_FULL: u8 = 0x28;
const CHECK_CONDITION: u8 = 0x02;

/// A serial number no disk gave.
const NO_SERIAL: [u8; SERIAL] = [b' '; SERIAL];

/// A volume or a pass-through disk of a controller, as the block queue
/// drives it.
pub struct RaidDisk {
    adapter: &'static Adapter,
    /// Which of the controller's disks it is.
    number: u8,
    target: Target,
    /// The 512-byte sectors in one of its blocks.
    unit: u64,
    /// Whether its reads and writes take 16-byte commands.
    sixteen: bool,
    /// Whether it is a SATA disk passed through (its INQUIRY vendor is
    /// "ATA"), whose health is SMART.
    ata: bool,
}

impl Controller for RaidDisk {
    fn submit(&mut self, slot: u8, request: &Request<'_>, _more: bool) -> Result<Submitted, Error> {
        let Request { op, sector, data, .. } = *request;
        let (cdb, direction) = match op {
            Op::Read | Op::Write | Op::WriteThrough => {
                let sectors = data.iter().map(|&(_, len)| u64::from(len)).sum::<u64>() / SECTOR;
                if !sector.is_multiple_of(self.unit) || !sectors.is_multiple_of(self.unit) {
                    return Err(Error::OutOfRange);
                }
                let (lba, blocks) = (sector / self.unit, sectors / self.unit);
                let blocks = u32::try_from(blocks).map_err(|_| Error::OutOfRange)?;
                // Never asked to write through: a volume's cache is kept.
                let (cdb, direction) = if op == Op::Read {
                    (Cdb::read(lba, blocks, self.sixteen), Direction::FromDevice)
                } else {
                    (Cdb::write(lba, blocks, self.sixteen), Direction::ToDevice)
                };
                (cdb.ok_or(Error::OutOfRange)?, direction)
            }
            Op::Flush => (Cdb::synchronize_cache(), Direction::None),
            // A volume's health and tests are its disks', in /kernel/raid.
            _ if matches!(self.target, Target::Volume(_)) => return Err(Error::Unsupported),
            Op::Query(_)
            | Op::Smart(..)
            | Op::Discard(_)
            | Op::PowerMode
            | Op::Standby
            | Op::LinkRest(_) => {
                let cdb = scsi_health::question(op, data).ok_or(Error::Unsupported)?;
                (cdb, if data.is_empty() { Direction::None } else { Direction::FromDevice })
            }
        };
        let mut shared = self.adapter.shared.lock_irq();
        // Its number at the controller may be another disk's by now.
        if shared.gone & (1 << self.number) != 0 {
            return Err(Error::Io);
        }
        // The other disks take commands under this lock alone.
        if shared.disk_room() == 0 {
            return Ok(Submitted::NoRoom);
        }
        let context =
            shared.raid.submit(self.target, 0, cdb.bytes(), data, direction).map_err(|err| {
                match err {
                    radix_megaraid::Error::BadRequest => Error::OutOfRange,
                    _ => Error::Io,
                }
            })?;
        let flush = op == Op::Flush;
        let query = scsi_health::may_refuse(op, data);
        if let Some(owner) = shared.owner.get_mut(usize::from(context)) {
            *owner = Owner::Disk { disk: self.number, slot, flush, query };
        }
        Ok(Submitted::Started)
    }

    fn complete(&mut self) -> Option<(u8, Outcome)> {
        self.adapter.shared.lock_irq().take(self.number)
    }

    fn why(&self, slot: u8) -> Option<&'static str> {
        let at = usize::from(self.number) * SLOTS + usize::from(slot);
        self.adapter.shared.lock_irq().outcome.get(at).and_then(|&(_, why)| why)
    }

    /// A controller cannot be reset, but one whose firmware faulted gives
    /// its commands back as failed.
    fn reset(lanes: &mut [Part<Self>]) -> bool {
        lanes.first().is_some_and(|lane| lane.adapter.faulted())
    }

    fn health(disk: &Disk<Self>, _target: u32, page: &mut Page) -> Result<Health, Error> {
        scsi_health::health(disk, page, passed_through(disk)?)
    }

    fn self_test(
        disk: &Disk<Self>,
        _target: u32,
        test: SelfTest,
        page: &mut Page,
    ) -> Result<SelfTestState, Error> {
        selftest::scsi(disk, passed_through(disk)?, test, page)
    }
}

/// Whether `disk`, a pass-through disk, is a SATA one. `Unsupported` for a
/// volume, which has no health and no self-test of its own.
fn passed_through(disk: &Disk<RaidDisk>) -> Result<bool, Error> {
    match disk.controller(|lane| (lane.target, lane.ata)).ok_or(Error::Io)? {
        (Target::Volume(_), _) => Err(Error::Unsupported),
        (Target::Disk(_), ata) => Ok(ata),
    }
}

/// How a command that ended with `answer` ends its request, and why for
/// the log: a `flush` the disk does not take did not need doing, and a
/// `query` it does not take or answers short is answered as it is.
pub(super) fn judge(answer: &Answer, flush: bool, query: bool) -> (Outcome, Option<&'static str>) {
    if answer.good() {
        if answer.moved >= answer.asked || query {
            return (Outcome::Done, None);
        }
        return (Outcome::Retry, Some("it moved less than asked"));
    }
    match answer.status {
        status::SCSI_DONE_WITH_ERROR => {}
        frame::PENDING => return (Outcome::Failed, Some(FAULTED)),
        status::DEVICE_NOT_FOUND => return (Outcome::Failed, Some("the disk is gone")),
        status::LD_OFFLINE => return (Outcome::Failed, Some("the volume is offline")),
        status::SCSI_IO_FAILED => {
            return (Outcome::Retry, Some("the controller failed the command"));
        }
        _ => return (Outcome::Failed, Some(answer.why())),
    }
    let sense = match answer.scsi_status {
        BUSY | TASK_SET_FULL => return (Outcome::Retry, Some("the disk is busy")),
        CHECK_CONDITION => Sense::parse(answer.sense()),
        _ => return (Outcome::Failed, Some("the disk ended the command with another status")),
    };
    let Some(sense) = sense else {
        return (Outcome::Retry, Some("it failed the command, and did not say why"));
    };
    match sense.meaning() {
        Meaning::Fine => (Outcome::Done, None),
        Meaning::Unsupported if flush || query => (Outcome::Done, None),
        Meaning::Attention | Meaning::Aborted => (Outcome::Retry, Some(sense.key_name())),
        Meaning::BecomingReady => (Outcome::Retry, Some("it is becoming ready")),
        Meaning::WriteProtected => (Outcome::Failed, Some("it is write-protected")),
        _ => (Outcome::Failed, Some(sense.key_name())),
    }
}

/// Carries a probe's commands to a volume or a disk of a controller,
/// before it is a disk of the kernel's, through the management channel.
struct Unit {
    adapter: &'static Adapter,
    target: Target,
}

impl Transport for Unit {
    fn command(
        &mut self,
        lun: u8,
        cdb: &Cdb,
        data: Data<'_>,
        timeout_ms: u32,
    ) -> Result<Reply, TransportError> {
        let moves = match &data {
            Data::None => Moves::Nothing,
            Data::In(bytes) => Moves::In(bytes.len()),
            Data::Out(bytes) => Moves::Out(bytes),
            Data::Frames { .. } => {
                return Err(TransportError::Failed("a probe moves no frames"));
            }
        };
        let manage = self.adapter.manage.lock();
        let answer = self
            .adapter
            .run(&manage.memory, moves, u64::from(timeout_ms), |raid, runs, direction| {
                raid.submit(self.target, lun, cdb.bytes(), runs, direction)
            })
            .map_err(TransportError::Failed)?;
        if let Data::In(bytes) = data {
            manage.memory.read(0, bytes);
        }
        let residue = u32::try_from(answer.asked.saturating_sub(answer.moved)).unwrap_or(u32::MAX);
        match (answer.status, answer.scsi_status) {
            (status::OK, _) => Ok(Reply::Good { residue }),
            (status::SCSI_DONE_WITH_ERROR, CHECK_CONDITION) => {
                Ok(Reply::Failed(Sense::parse(answer.sense())))
            }
            (status::SCSI_DONE_WITH_ERROR, BUSY | TASK_SET_FULL) => {
                Err(TransportError::Failed("the disk is busy"))
            }
            (status::SCSI_DONE_WITH_ERROR, _) => Ok(Reply::Failed(None)),
            // Nothing there: it is not there.
            (status::DEVICE_NOT_FOUND, _) => Err(TransportError::Gone),
            _ => Err(TransportError::Failed(answer.why())),
        }
    }
}

/// A volume or disk, for the log: `volume 0`, `pass-through disk 4`.
struct What(Target);

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Target::Volume(id) => write!(f, "volume {id}"),
            Target::Disk(id) => write!(f, "pass-through disk {id}"),
        }
    }
}

/// A volume or a pass-through disk that is a disk of the kernel's.
pub(super) struct Attached {
    pub(super) disk: Arc<Disk<RaidDisk>, Kmalloc>,
    target: Target,
    name: Name,
    /// Its `sd` letter, to give back.
    letter: u32,
    /// Its serial number, padded with spaces; [`NO_SERIAL`] if it gives
    /// none.
    serial: [u8; SERIAL],
    /// The controller has it no more: it is out of the kernel's list, and
    /// here until the last that opened it lets go.
    gone: bool,
}

/// What [`Adapter::sync`] keeps from one time to the next. Held while it
/// runs, so that one runs at a time.
pub(super) struct Known {
    /// The volumes and disks that cannot be used, whose reason the log has.
    unusable: Vec<Target, Kmalloc>,
}

impl Known {
    pub(super) const fn new() -> Known {
        Known { unusable: Vec::new_in(HEAP.with(Flags::MAY_SLEEP)) }
    }

    /// Whether `target` cannot be used for the first time: its reason is
    /// for the log.
    fn is_new(&mut self, target: Target) -> bool {
        if self.unusable.contains(&target) {
            return false;
        }
        if self.unusable.try_reserve(1).is_ok() {
            let _ = self.unusable.push_within_capacity(target);
        }
        true
    }
}

/// The volumes and disks the controller said it has.
pub(super) struct Exposed {
    /// The volumes by target ID, then the disks by device ID, whatever
    /// order the firmware lists them in (QEMU's models list the newest
    /// first), so that at boot the names follow the numbers.
    pub(super) targets: Vec<Target, Kmalloc>,
    /// Why it did not say which disks it passes through, if it did not.
    untold: Option<Refusal>,
}

impl Exposed {
    /// Whether `target` is there, or may be.
    fn may_have(&self, target: Target) -> bool {
        let untold = matches!(target, Target::Disk(_)) && self.untold.is_some();
        untold || self.targets.contains(&target)
    }
}

impl Adapter {
    /// The volumes the controller has and the disks it passes through.
    pub(super) fn exposed(&'static self) -> Result<Exposed, Refusal> {
        /// As many volumes and as many disks as a firmware lists.
        const MOST: usize = 512;
        let mut targets = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        targets
            .try_reserve_exact(MOST)
            .map_err(|_| Refusal::new(change::Kind::Refused, "out of memory"))?;
        let mut manage = self.manage.lock();
        let Manage { memory, scratch } = &mut *manage;
        let mut found = |target| {
            let _ = targets.push_within_capacity(target);
        };
        let untold = change::exposed(&mut Channel::new(self, memory), scratch, &mut found)?;
        targets.sort_unstable();
        Ok(Exposed { targets, untold })
    }

    /// Makes the kernel's disks those the controller has now.
    pub(super) fn sync(&'static self) {
        let mut known = self.known.lock();
        match self.exposed() {
            Ok(exposed) => {
                self.follow(&mut known, &exposed);
            }
            Err(refusal) => self.look_failed("volumes and disks it has", refusal),
        }
    }

    /// Notes that a look for the volumes and disks failed, and `what` the
    /// controller did not say. The log has the first failure alone: the
    /// controller's thread asks again soon ([`follow`](super::follow)).
    fn look_failed(&self, what: &str, refusal: Refusal) {
        if self.failed_looks.fetch_add(1, Ordering::Relaxed) == 0 {
            warn!(
                "Disk: MegaRAID controller at {}: it did not say which {what}: {refusal}",
                self.place
            );
        }
    }

    /// Makes the kernel's disks those of `exposed`, which the controller
    /// just said it has. Returns how many it added.
    pub(super) fn follow(&'static self, known: &mut Known, exposed: &Exposed) -> usize {
        match exposed.untold {
            None => self.failed_looks.store(0, Ordering::Relaxed),
            Some(refusal) => self.look_failed("disks it passes through", refusal),
        }
        for number in 0..MAX_DISKS {
            let Some((target, serial)) = self.attached(number) else { continue };
            if !exposed.may_have(target) || self.replaced(target, &serial) {
                self.detach(number, target);
            }
        }
        self.reap();
        known.unusable.retain(|&target| exposed.may_have(target));
        let mut added = 0;
        for &target in &exposed.targets {
            if self.number_of(target).is_none() && self.attach(known, target) {
                added += 1;
            }
        }
        added
    }

    /// The volume or disk that is disk `number`, and its serial number.
    fn attached(&self, number: usize) -> Option<(Target, [u8; SERIAL])> {
        let disks = self.disks.lock_irq();
        let attached = disks.get(number)?.as_ref().filter(|attached| !attached.gone)?;
        Some((attached.target, attached.serial))
    }

    /// Which disk `target` is, if it is one.
    fn number_of(&self, target: Target) -> Option<usize> {
        self.disks.lock_irq().iter().position(|attached| {
            attached.as_ref().is_some_and(|attached| !attached.gone && attached.target == target)
        })
    }

    /// The name `target` has as a disk of the kernel's, if it is one.
    pub(super) fn name_of(&self, target: Target) -> Option<Name> {
        let disks = self.disks.lock_irq();
        let mut attached = disks.iter().flatten();
        attached.find(|a| !a.gone && a.target == target).map(|a| a.name.clone())
    }

    /// Whether another volume or disk than the one with serial number
    /// `serial` is at `target` now. One that does not say is the same.
    fn replaced(&'static self, target: Target, serial: &[u8; SERIAL]) -> bool {
        if *serial == NO_SERIAL {
            return false;
        }
        let now = serial_number(&mut Unit { adapter: self, target }, 0);
        now != NO_SERIAL && now != *serial
    }

    /// Takes disk `number`, which was `target`, out of the kernel's list.
    fn detach(&self, number: usize, target: Target) {
        self.shared.lock_irq().gone |= 1 << number;
        let taken = {
            let mut disks = self.disks.lock_irq();
            disks.get_mut(number).and_then(Option::as_mut).map(|attached| {
                attached.gone = true;
                (attached.name.clone(), attached.letter)
            })
        };
        let Some((name, letter)) = taken else { return };
        unregister(name.as_str());
        give_back_sd_letter(letter);
        info!(
            "Disk: {name} is gone: the MegaRAID controller at {} has {} no more",
            self.place,
            What(target)
        );
    }

    /// Lets go of the disks that are gone and that nobody has open.
    fn reap(&self) {
        for number in 0..MAX_DISKS {
            let unused = {
                let mut disks = self.disks.lock_irq();
                let Some(place) = disks.get_mut(number) else { return };
                place.take_if(|a| a.gone && Arc::get_mut(&mut a.disk).is_some())
            };
            // Not with the lock held, which the interrupt takes.
            drop(unused);
        }
    }

    /// Makes `target` a disk of the kernel's, with its partitions. Whether
    /// it did: one that cannot be used is logged, once.
    fn attach(&'static self, known: &mut Known, target: Target) -> bool {
        let place = self.place;
        let mut unit = Unit { adapter: self, target };
        let mut wait = |ms: u32| queue::delay(ms.saturating_mul(1000));
        let found = match probe(&mut unit, 0, &mut wait) {
            Ok(found) => found,
            Err(why) => {
                if known.is_new(target) {
                    match why {
                        Absent::NotDisk(kind) => info!(
                            "Disk: MegaRAID controller at {place}: {} is a device of type \
                             {kind:#x}, which is not used",
                            What(target)
                        ),
                        why => {
                            warn!("Disk: MegaRAID controller at {place}: {}: {why}", What(target));
                        }
                    }
                }
                return false;
            }
        };
        let serial = serial_number(&mut unit, 0);
        let Some(number) = self.disks.lock_irq().iter().position(Option::is_none) else {
            if known.is_new(target) {
                warn!(
                    "Disk: MegaRAID controller at {place}: more than {MAX_DISKS} volumes and \
                     disks; {} is not used",
                    What(target)
                );
            }
            return false;
        };
        let Some((letter, name)) = take_sd_name() else {
            if known.is_new(target) {
                warn!(
                    "Disk: MegaRAID controller at {place}: too many SATA and SCSI disks; {} is \
                     not used",
                    What(target)
                );
            }
            return false;
        };
        let made = self.make(number, target, &found, &name);
        let device = made.and_then(|(disk, info)| Some((disk.clone(), device_of(disk, info)?)));
        let Some((disk, device)) = device else {
            give_back_sd_letter(letter);
            warn!("Disk: {name}: out of memory");
            return false;
        };
        {
            // Nothing of the disk that had the number before.
            let mut shared = self.shared.lock_irq();
            shared.gone &= !(1 << number);
            shared.ended[number] = 0;
        }
        // Its commands' ends reach it from here.
        let attached = Attached { disk, target, name: name.clone(), letter, serial, gone: false };
        self.disks.lock_irq()[number] = Some(attached);
        let ident = Some(ident(&found.inquiry, serial));
        register(Entry {
            name: name.clone(),
            device: device.clone(),
            place: None,
            transport: Some("raid"),
            ident,
        });
        partitions(&name, &device);
        known.unusable.retain(|&unusable| unusable != target);
        true
    }

    /// The disk number `number`, named `name`: `target`, which said it is
    /// `found`. Kept out of [`Adapter::attach`]'s frame: the disk is built
    /// on the stack before it moves.
    #[inline(never)]
    fn make(
        &'static self,
        number: usize,
        target: Target,
        found: &Found,
        name: &Name,
    ) -> Option<(Arc<Disk<RaidDisk>, Kmalloc>, Info)> {
        let capacity = found.capacity;
        let unit = u64::from(capacity.block_length) / SECTOR;
        let (max_segments, flushes) = {
            let shared = self.shared.lock_irq();
            (shared.raid.max_segments(), shared.raid.volume_sync_cache())
        };
        let info = Info {
            sectors: capacity.blocks.saturating_mul(unit),
            logical_block: capacity.block_length,
            block_size: capacity.physical_block(),
            read_only: found.read_only,
            max_segments,
            discard_sectors: 0,
            // A volume or disk that does not say spins, as Linux takes it.
            rotational: true,
        };
        // A volume's cache is the controller's: where the firmware does not
        // take SYNCHRONIZE CACHE for one, its battery or flash keeps it.
        let write_cache = match target {
            Target::Volume(_) => found.write_cache && flushes,
            Target::Disk(_) => found.write_cache,
        };
        let part = queue::part(RaidDisk {
            adapter: self,
            number: number as u8,
            target,
            unit,
            sixteen: found.sixteen,
            ata: found.inquiry.vendor() == ATA_VENDOR,
        })?;
        let lanes = core::iter::once(part);
        let disk = Disk::new(lanes, info, write_cache, false, true, name.clone(), self.place)?;
        let disk = Arc::try_new_in(disk, HEAP.with(Flags::MAY_SLEEP)).ok()?;
        let (kind, vector) = self.interrupt;
        info!(
            "Disk: {name} is {} of {} on the MegaRAID controller at {}: {} {}, {} bytes a \
             block{}{}{}, {kind} vector {vector:#x}",
            What(target),
            Size(info.sectors * SECTOR),
            self.place,
            found.inquiry.vendor(),
            found.inquiry.product(),
            info.block_size,
            sector_note(&info),
            if info.read_only { ", read-only" } else { "" },
            if write_cache { ", write cache" } else { "" },
        );
        Some((disk, info))
    }
}

/// The block device of `disk`, which is `info`.
fn device_of(disk: Arc<Disk<RaidDisk>, Kmalloc>, info: Info) -> Option<DeviceRef> {
    let volume = Volume::new(disk, 0, info)?;
    let device = Arc::try_new_in(volume, HEAP.with(Flags::MAY_SLEEP)).ok()?;
    Some(device)
}
