// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Broadcom MegaRAID RAID controllers (`radix_megaraid`, ADR 0664): Dell's
//! PERC H330 to H755 and PERC 6 to H800, Lenovo's and Broadcom's own, and
//! QEMU's `megasas` and `megasas-gen2`. Each volume the controller's
//! firmware builds, and each disk it passes through to the host (JBOD),
//! takes the first `sd` letter free, as a SATA disk does: the volumes in
//! the order of their target IDs, then the disks in the order of their
//! device IDs.
//!
//! [`bind`] maps the controller's registers, gives it one interrupt
//! (MSI-X entry 0, or MSI), brings its firmware up and asks it what it is.
//! Then it has the volumes and disks the controller has become disks of
//! the kernel's ([`attach`]). They come and go while the machine runs
//! (ADR 0670). A controller with no volume and no pass-through disk is
//! kept: its disks are shown in `/kernel/raid` all the same.
//!
//! The disks share the controller's commands, as the PVSCSI adapter's do
//! ([`super::pvscsi`]): each disk's part of the block queue
//! ([`attach::RaidDisk`]) is a handle on the controller ([`Adapter`]),
//! which notes whose each command is. Two commands are kept from the
//! disks: one for a management command and one for the wait on the
//! controller's next event. Management commands go one at a time
//! ([`Adapter::run`]), what they move in the controller's own 64 KiB of
//! DMA memory, waited for in 10 ms steps that each take the replies the
//! interrupt has not, so that they work without it, as at shutdown.
//!
//! The controller's thread (`megaraid<n>`) reads the controller's log of
//! events, the last 256, then waits on each next one: a volume or disk
//! that changes state, a rebuild that moves, a battery that charges. Once
//! the events stop for half a second, and every 30 seconds while a task
//! (a rebuild, a check) runs, it asks the controller again what it has
//! ([`radix_megaraid::report`]), for `/kernel/raid/<n>` (radix-sysfs(5)).
//! What root asks of the controller there, and of its physical disks, is
//! in [`control`].
//!
//! A firmware that faults answers nothing more. The thread looks for that
//! every 5 seconds, and so does whoever waits for a command too long
//! ([`Adapter::faulted`]): the controller's DMA is turned off, and every
//! command in flight fails, as does each new one, until the machine starts
//! again.
//!
//! A volume's write cache is the controller's: a firmware that does not
//! take SYNCHRONIZE CACHE for a volume keeps its cache with a battery or
//! flash, and the volume is said to have none, as Linux answers the
//! command itself. Before the machine is powered off, [`shutdown`] has
//! the controller write its cache and the disks' out, and shut down.
//!
//! A command that ends busy, short or for a reason the firmware may get
//! over goes again (the queue's tries).

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::fmt::{self, Write};
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use radix_hal::Devices;
use radix_hw::Dma;
use radix_hw::pci::{Bar, Function, Msi, MsiX};
use radix_klog::{Limit, TextBuf, error, info, warn};
use radix_megaraid::change::{Kind, Refusal};
use radix_megaraid::dcmd::{
    Class, CtrlInfo, EventDetail, EventLogState, event, locale, mbox, opcode,
};
use radix_megaraid::follow::{self, Follow};
use radix_megaraid::frame;
use radix_megaraid::ids::IdSet;
use radix_megaraid::regs::{REGISTERS, State};
use radix_megaraid::report::{self, Files, Place, Summary};
use radix_megaraid::{Answer, CONTEXTS, Direction, Family, MegaRaid, PAGE, Target};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::{Mutex, Once, SpinLock};
use radix_vfs::Text;

use super::Name;
use super::queue::{self, Outcome, SLOTS};
use crate::Arch;
use crate::sched::{self, Options, Policy};

mod attach;
mod control;

use attach::{Attached, Known};
pub use control::{HEALTH_SIZE, LINE, TEST_SIZE};

/// The most controllers.
const MAX_CONTROLLERS: usize = 4;
/// The most volumes and pass-through disks of one controller.
const MAX_DISKS: usize = 32;
/// How long a management command may take.
const MANAGE_TIMEOUT_MS: u64 = 60_000;
/// How long a controller may take to write its cache out before the machine
/// ends, as long as Linux's `megaraid_sas` gives it: several GiB go to disks
/// with platters.
const FLUSH_TIMEOUT_MS: u64 = 180_000;
/// How long a health query of a disk may take.
const QUERY_TIMEOUT_MS: u64 = 10_000;
/// How often a waiter for a management command takes the replies itself.
const STEP_NS: u64 = 10_000_000;
/// The bytes of the management commands' memory, as much as the report's
/// answers take at once.
const MANAGE_BYTES: usize = report::SCRATCH;
/// The events the `events` file keeps.
const EVENTS: usize = 256;
/// How often the thread looks whether the firmware faulted, which no
/// interrupt tells of.
const WATCH_NS: u64 = 5_000_000_000;
/// How long the thread waits before it asks for events again after the
/// controller refused the wait.
const EVENT_RETRY_NS: u64 = 10_000_000_000;
/// The event waits refused in a row before the thread stops asking.
const EVENT_TRIES: u32 = 5;
/// Why a command to a controller whose firmware faulted fails.
const FAULTED: &str = "the controller's firmware faulted";

/// Whose a command in flight is.
#[derive(Clone, Copy)]
enum Owner {
    /// Nobody's.
    None,
    /// A disk's request.
    Disk {
        disk: u8,
        slot: u8,
        /// It is a flush, which a disk with no cache to flush may refuse.
        flush: bool,
        /// It asks a health question, which a disk may refuse or answer
        /// in fewer bytes than the buffer holds.
        query: bool,
    },
    /// The management command.
    Manage,
    /// The wait on the next event.
    Event,
}

/// A controller's firmware and queues. The memory the controller may reach
/// goes back to the kernel only with its DMA off: when this is dropped, its
/// DMA stops before its queues' memory goes.
struct Firmware {
    raid: MegaRaid,
    function: Function,
}

impl Firmware {
    /// Gives up a firmware that faulted: every command in flight ends, and
    /// their memory is their owners' again.
    fn give_up(&mut self) {
        self.function.stop_dma();
        self.raid.give_up();
    }
}

impl Deref for Firmware {
    type Target = MegaRaid;

    fn deref(&self) -> &MegaRaid {
        &self.raid
    }
}

impl DerefMut for Firmware {
    fn deref_mut(&mut self) -> &mut MegaRaid {
        &mut self.raid
    }
}

impl Drop for Firmware {
    fn drop(&mut self) {
        self.raid.reset();
        self.function.stop_dma();
    }
}

/// A controller's commands and what its disks have to collect.
struct Shared {
    raid: Firmware,
    /// The disks whose volume or disk the controller has no more, a bit
    /// each: they start no command.
    gone: u32,
    /// Whose each context in flight is.
    owner: Vec<Owner, Kmalloc>,
    /// The slots of each disk whose commands ended, not yet collected.
    ended: Vec<u64, Kmalloc>,
    /// How the command in each disk's slot ended, and why, for the log: at
    /// `disk * SLOTS + slot`.
    outcome: Vec<(Outcome, Option<&'static str>), Kmalloc>,
    /// The management command in flight, if one is, and how the last one
    /// ended, until its waiter takes it.
    manage: Option<u16>,
    managed: Option<Answer>,
    /// The event wait in flight, if one is, and how the last one ended.
    event: Option<u16>,
    evented: Option<Answer>,
}

impl Shared {
    /// How many commands the disks may start: those free, less the ones
    /// kept for a management command and an event wait not in flight.
    fn disk_room(&self) -> usize {
        let kept = usize::from(self.manage.is_none()) + usize::from(self.event.is_none());
        self.raid.room().saturating_sub(kept)
    }

    /// Takes every reply: a disk's into its mailbox, the management
    /// command's and the event wait's into theirs. Returns the disks that
    /// got one, a bit each, and whether those two ended.
    fn drain(&mut self) -> (u32, bool, bool) {
        let (mut mail, mut managed, mut evented) = (0, false, false);
        while let Some((context, answer)) = self.raid.complete() {
            let Some(owner) = self.owner.get_mut(usize::from(context)) else { continue };
            match core::mem::replace(owner, Owner::None) {
                Owner::None => {}
                Owner::Disk { disk, slot, flush, query } => {
                    let at = usize::from(disk) * SLOTS + usize::from(slot);
                    if let Some(outcome) = self.outcome.get_mut(at) {
                        *outcome = attach::judge(&answer, flush, query);
                        self.ended[usize::from(disk)] |= 1 << slot;
                        mail |= 1 << disk;
                    }
                }
                Owner::Manage if self.manage == Some(context) => {
                    self.manage = None;
                    self.managed = Some(answer);
                    managed = true;
                }
                Owner::Event if self.event == Some(context) => {
                    self.event = None;
                    self.evented = Some(answer);
                    evented = true;
                }
                Owner::Manage | Owner::Event => {}
            }
        }
        (mail, managed, evented)
    }

    /// The next of disk `disk`'s commands that ended: its slot, and how.
    fn take(&mut self, disk: u8) -> Option<(u8, Outcome)> {
        let ended = self.ended.get_mut(usize::from(disk))?;
        if *ended == 0 {
            return None;
        }
        let slot = ended.trailing_zeros() as u8;
        *ended &= *ended - 1;
        let (outcome, _) = self.outcome[usize::from(disk) * SLOTS + usize::from(slot)];
        Some((slot, outcome))
    }
}

/// A command put on the controller: its context there.
type Sent = Result<u16, radix_megaraid::Error>;

/// What a command of the management channel moves, through its memory.
#[derive(Clone, Copy)]
enum Moves<'a> {
    Nothing,
    /// An answer, of so many bytes at most.
    In(usize),
    /// These bytes, to the controller or a disk.
    Out(&'a [u8]),
}

/// The management channel: its commands' memory, and the room the report
/// holds the answers in.
struct Manage {
    /// [`MANAGE_BYTES`] of DMA memory below 4 GiB.
    memory: Dma,
    /// [`report::SCRATCH`] bytes on the heap.
    scratch: Vec<u8, Kmalloc>,
}

/// What the controller said it has, the last time it was asked: the text
/// of `/kernel/raid/<n>`'s files.
struct Report {
    controller: Text,
    volumes: Text,
    disks: Text,
    battery: Text,
    patrol: Text,
    foreign: Text,
    summary: Summary,
    /// It has been gathered once.
    gathered: bool,
}

impl Report {
    /// The report before the controller was asked.
    fn new() -> Report {
        Report {
            controller: Text::new(),
            volumes: Text::new(),
            disks: Text::new(),
            battery: Text::new(),
            patrol: Text::new(),
            foreign: Text::new(),
            summary: Summary::default(),
            gathered: false,
        }
    }

    /// Whether memory ran out for one of the texts.
    fn failed(&self) -> bool {
        let texts = [
            &self.controller,
            &self.volumes,
            &self.disks,
            &self.battery,
            &self.patrol,
            &self.foreign,
        ];
        texts.iter().any(|text| text.failed())
    }
}

/// What the kernel had the controller do that it does not tell of, for the
/// report, by the physical disks' device IDs.
#[derive(Clone, Copy)]
struct Marks {
    /// The disks whose bays' lights blink.
    blinking: IdSet,
    /// The disks spun down for their removal.
    spun_down: IdSet,
}

/// The events the controller sent, the last [`EVENTS`], as it wrote them.
struct Events {
    details: Vec<[u8; EventDetail::LEN], Kmalloc>,
    /// Where the next goes, once the ring is full.
    next: usize,
}

impl Events {
    /// Keeps `detail`, dropping the oldest if the ring is full.
    fn keep(&mut self, detail: &[u8; EventDetail::LEN]) {
        if self.details.len() < EVENTS {
            let _ = self.details.push_within_capacity(*detail);
        } else if let Some(slot) = self.details.get_mut(self.next) {
            *slot = *detail;
            self.next = (self.next + 1) % EVENTS;
        }
    }

    /// The events, oldest first.
    fn oldest_first(&self) -> impl Iterator<Item = &[u8; EventDetail::LEN]> {
        let (newer, older) = self.details.split_at(self.next.min(self.details.len()));
        older.iter().chain(newer.iter())
    }
}

/// A MegaRAID controller that its disks share.
pub struct Adapter {
    /// First, as it is dropped first: its DMA is off before the memory
    /// below goes ([`Firmware`]).
    shared: SpinLock<Shared>,
    /// Where it is, for the log and the report.
    place: radix_hw::pci::Address,
    family: Family,
    /// How many commands it keeps in flight.
    commands: usize,
    /// Its interrupt, for the log: which kind, and its vector.
    interrupt: (&'static str, u32),
    /// Set when the management command ended, and when the event wait did.
    managed: AtomicBool,
    evented: AtomicBool,
    manage: Mutex<Manage>,
    /// The event wait's answer: a page of DMA memory below 4 GiB.
    event_page: Dma,
    report: Mutex<Report>,
    events: Mutex<Events>,
    /// When the report was last gathered, by the scheduler's clock.
    gathered_at: AtomicU64,
    /// Whether that failed, for the log.
    untold: AtomicBool,
    /// How many looks for its volumes and disks failed since one did not.
    failed_looks: AtomicU32,
    /// The limit on the warnings of its own that the log tells of.
    warnings: Limit,
    marks: Mutex<Marks>,
    /// Its volumes and pass-through disks as disks of the kernel's, each at
    /// its number: [`MAX_DISKS`] places. The interrupt takes the lock.
    disks: SpinLock<Vec<Option<Attached>, Kmalloc>>,
    /// Held while the kernel's disks are made those the controller has.
    known: Mutex<Known>,
}

impl Adapter {
    /// The key a waiter for the management command sleeps on.
    fn manage_key(&self) -> usize {
        core::ptr::from_ref(&self.managed) as usize
    }

    /// The key the thread sleeps on for the next event.
    fn event_key(&self) -> usize {
        core::ptr::from_ref(&self.evented) as usize
    }

    /// Takes the replies the controller has and gives them out.
    fn service(&self) {
        let (mail, managed, evented) = self.shared.lock_irq().drain();
        self.deliver(mail, managed, evented);
    }

    /// Whether the firmware faulted. The first to find it so gives the
    /// controller up: each command in flight ends as failed, and no other
    /// is taken.
    fn faulted(&self) -> bool {
        let (code, (mail, managed, evented)) = {
            let mut shared = self.shared.lock_irq();
            if shared.raid.given_up() {
                return true;
            }
            let status = shared.raid.status();
            if status.state() != State::Fault {
                return false;
            }
            shared.raid.give_up();
            (status.fault_code(), shared.drain())
        };
        error!(
            "Disk: MegaRAID controller at {}: its firmware faulted (code {code:#x}); its volumes \
             and disks fail until the machine starts again",
            self.place
        );
        self.deliver(mail, managed, evented);
        true
    }

    /// Wakes whoever the replies just taken were for: the disks with mail
    /// (`mail`, a bit each), and the management command's and the event
    /// wait's waiters.
    fn deliver(&self, mail: u32, managed: bool, evented: bool) {
        if managed {
            self.managed.store(true, Ordering::Release);
            sched::wait::wake_all(self.manage_key());
        }
        if evented {
            self.evented.store(true, Ordering::Release);
            sched::wait::wake_all(self.event_key());
        }
        if mail == 0 {
            return;
        }
        for (number, attached) in self.disks.lock_irq().iter().enumerate() {
            let Some(attached) = attached else { continue };
            if mail & (1 << number) != 0 {
                attached.disk.collect(0);
            } else {
                // Room on the commands the others shared.
                attached.disk.wake_room();
            }
        }
    }

    /// Sends a command through the management channel and waits for it,
    /// at most `timeout_ms`: `send` puts it on the controller, given the
    /// runs of `memory`, the channel's, that hold what it `moves`, and
    /// which way. Fails if the controller does not take it or does not
    /// answer; a command that did not end keeps the channel until it does,
    /// as the controller may still read or write the memory.
    fn run(
        &self,
        memory: &Dma,
        moves: Moves<'_>,
        timeout_ms: u64,
        send: impl FnOnce(&mut MegaRaid, &[(u64, u32)], Direction) -> Sent,
    ) -> Result<Answer, &'static str> {
        // Whoever holds the channel's memory is alone to start one.
        if self.shared.lock_irq().manage.is_some() {
            return Err("the controller has not ended an earlier command");
        }
        let (len, direction) = match moves {
            Moves::Nothing | Moves::In(0) | Moves::Out(&[]) => (0, Direction::None),
            Moves::In(len) => {
                let len = len.min(memory.len());
                // An answer shorter than the room leaves nothing of the
                // last one.
                zero(memory, len);
                (len, Direction::FromDevice)
            }
            Moves::Out(bytes) if bytes.len() > memory.len() => {
                return Err("the command is too long");
            }
            Moves::Out(bytes) => {
                memory.write(0, bytes);
                (bytes.len(), Direction::ToDevice)
            }
        };
        let whole = [(memory.phys(), len as u32)];
        let runs: &[(u64, u32)] = if len == 0 { &[] } else { &whole };
        {
            let mut shared = self.shared.lock_irq();
            shared.managed = None;
            self.managed.store(false, Ordering::Release);
            let context = send(&mut shared.raid, runs, direction).map_err(|error| match error {
                radix_megaraid::Error::GivenUp => FAULTED,
                _ => "the command could not be sent",
            })?;
            if let Some(owner) = shared.owner.get_mut(usize::from(context)) {
                *owner = Owner::Manage;
            }
            shared.manage = Some(context);
        }
        // For the end of the machine, which waits while a command is out.
        let _in_hand = queue::InHand::new();
        let deadline = sched::now_ns().saturating_add(timeout_ms.saturating_mul(1_000_000));
        loop {
            let step = sched::now_ns().saturating_add(STEP_NS).min(deadline);
            sched::wait::wait_until_or_timeout(self.manage_key(), "megaraid", step, || {
                self.managed.load(Ordering::Acquire)
            });
            self.service();
            let answer = self.shared.lock_irq().managed.take();
            // One given back unanswered is the fault's.
            if let Some(answer) = answer.filter(|answer| answer.status != frame::PENDING) {
                return Ok(answer);
            }
            if self.faulted() {
                return Err(FAULTED);
            }
            if sched::now_ns() >= deadline {
                return Err("the controller did not answer");
            }
        }
    }

    /// Runs a command that answers into `out`, at most `timeout_ms`, as
    /// [`Adapter::run`] does. Returns how many bytes it answered with.
    fn answered(
        &self,
        memory: &Dma,
        out: &mut [u8],
        timeout_ms: u64,
        send: impl FnOnce(&mut MegaRaid, &[(u64, u32)], Direction) -> Sent,
    ) -> Result<usize, Refusal> {
        let len = out.len().min(memory.len());
        let answer = self
            .run(memory, Moves::In(len), timeout_ms, send)
            .map_err(|why| Refusal::new(Kind::Lost, why))?;
        if !answer.good() {
            return Err(control::refused(&answer));
        }
        memory.read(0, &mut out[..len]);
        Ok((answer.moved as usize).min(len))
    }

    /// Runs the management command `opcode` with `mailbox`, its answer into
    /// `out`. Returns how many bytes it answered with.
    fn ask(
        &self,
        memory: &Dma,
        opcode: u32,
        mailbox: &[u8; 12],
        out: &mut [u8],
    ) -> Result<usize, Refusal> {
        self.answered(memory, out, MANAGE_TIMEOUT_MS, |raid, runs, direction| {
            raid.submit_dcmd(opcode, mailbox, runs, direction)
        })
    }

    /// Asks the controller what it is.
    fn facts(&self) -> Result<Facts, Refusal> {
        let mut manage = self.manage.lock();
        let Manage { memory, scratch } = &mut *manage;
        let answer =
            scratch.get_mut(..CtrlInfo::LEN).ok_or(Refusal::new(Kind::Refused, "out of memory"))?;
        let len = self.ask(memory, opcode::CTRL_GET_INFO, &[0; 12], answer)?;
        let mut facts = Facts { model: TextBuf::new(), package: TextBuf::new() };
        if let Ok(info) = CtrlInfo::parse(&answer[..len]) {
            let _ = write!(facts.model, "{}", info.product_name());
            let _ = write!(facts.package, "{}", info.package_version());
        }
        Ok(facts)
    }

    /// Asks the controller what it has, and keeps its answers as the
    /// text of the files. Keeps the last text if it fails.
    fn gather(&self) {
        let mut manage = self.manage.lock();
        let Manage { memory, scratch } = &mut *manage;
        let mut pci = TextBuf::<16>::new();
        let _ = write!(pci, "{}", self.place);
        let marks = *self.marks.lock();
        let place = Place {
            interface: if self.family.fusion() { "fusion" } else { "mfi" },
            chip: self.family.name(),
            pci: pci.as_str(),
            numa: numa_of(self.place).map(u32::from),
            commands: self.commands,
            blinking: marks.blinking,
            spun_down: marks.spun_down,
        };
        let os = |target: Target, out: &mut dyn Write| -> Result<bool, fmt::Error> {
            match self.name_of(target) {
                Some(name) => out.write_str(name.as_str()).map(|()| true),
                None => Ok(false),
            }
        };
        let memory: &Dma = memory;
        let mut fetch = |opcode: u32, mailbox: &[u8; 12], out: &mut [u8]| {
            self.ask(memory, opcode, mailbox, out).map_err(|_| report::Failed)
        };
        let mut report = Report::new();
        let mut files = Files {
            controller: &mut report.controller,
            volumes: &mut report.volumes,
            disks: &mut report.disks,
            battery: &mut report.battery,
            patrol: &mut report.patrol,
            foreign: &mut report.foreign,
        };
        let gathered = report::gather(&mut fetch, scratch, &place, &os, &mut files);
        drop(manage);
        self.gathered_at.store(sched::now_ns(), Ordering::Relaxed);
        // Told of once, however often it is asked again.
        let told = self.untold.swap(gathered.is_err(), Ordering::Relaxed);
        match gathered {
            Ok(summary) if !report.failed() => {
                report.summary = summary;
                report.gathered = true;
                // The old one goes once the lock is let go.
                core::mem::swap(&mut *self.report.lock(), &mut report);
            }
            Ok(_) => {
                warn!("Disk: MegaRAID controller at {}: out of memory for its report", self.place);
            }
            Err(report::Failed) if told => {}
            Err(report::Failed) => {
                warn!("Disk: MegaRAID controller at {}: it did not say what it has", self.place);
            }
        }
    }

    /// Whether a volume or disk had a task running when it was last asked.
    fn task(&self) -> bool {
        self.report.lock().summary.task
    }

    /// Reads the controller's log, its last [`EVENTS`] events of
    /// information or worse, into the `events` file. Returns the sequence
    /// number of the next event, or `None` if it keeps no log.
    fn read_history(&self) -> Option<u32> {
        let manage = self.manage.lock();
        let mut bytes = [0u8; EventLogState::LEN];
        self.ask(&manage.memory, opcode::CTRL_EVENT_GET_INFO, &[0; 12], &mut bytes).ok()?;
        let state = EventLogState::parse(&bytes).ok()?;
        let mut seq = state.newest.saturating_sub(EVENTS as u32 - 1).max(state.oldest);
        let class = Class::Info.as_i8();
        for _ in 0..EVENTS {
            if state.newest == 0 || seq > state.newest {
                break;
            }
            let mailbox = mbox::event(seq, locale::ALL, class);
            let mut detail = [0u8; EventDetail::LEN];
            let asked = self.ask(&manage.memory, opcode::CTRL_EVENT_GET, &mailbox, &mut detail);
            if asked.is_err() {
                break;
            }
            let Ok(parsed) = EventDetail::parse(&detail) else { break };
            // QEMU's model answers with no event; a firmware that went
            // back is not followed.
            if parsed.sequence() < seq || parsed.sequence() == 0 {
                break;
            }
            seq = parsed.sequence().wrapping_add(1);
            self.events.lock().keep(&detail);
        }
        Some(state.newest.wrapping_add(1))
    }

    /// Asks the controller to answer when event `seq` or a later one of
    /// information or worse comes. Whether it took the wait.
    fn wait_event(&self, seq: u32) -> bool {
        let mailbox = mbox::event(seq, locale::ALL, Class::Info.as_i8());
        let runs = [(self.event_page.phys(), EventDetail::LEN as u32)];
        zero(&self.event_page, EventDetail::LEN);
        let mut shared = self.shared.lock_irq();
        if shared.event.is_some() {
            return true;
        }
        shared.evented = None;
        self.evented.store(false, Ordering::Release);
        let sent = shared.raid.submit_dcmd(
            opcode::CTRL_EVENT_WAIT,
            &mailbox,
            &runs,
            Direction::FromDevice,
        );
        let Ok(context) = sent else { return false };
        if let Some(owner) = shared.owner.get_mut(usize::from(context)) {
            *owner = Owner::Event;
        }
        shared.event = Some(context);
        true
    }

    /// How the event wait ended, if it has.
    fn take_event(&self) -> Option<Answer> {
        self.evented.store(false, Ordering::Release);
        self.shared.lock_irq().evented.take()
    }

    /// Keeps the event in the wait's memory, and logs it if it is a
    /// warning or worse, or changes what the host sees. Returns its
    /// sequence number, and whether it may have changed which volumes and
    /// disks the controller has.
    fn note_event(&self) -> Option<(u32, bool)> {
        let mut detail = [0u8; EventDetail::LEN];
        self.event_page.read(0, &mut detail);
        radix_hw::device_wrote(&mut detail);
        let parsed = EventDetail::parse(&detail).ok()?;
        let place = self.place;
        let text = parsed.description();
        let code = parsed.code();
        match code {
            event::LD_CREATED
            | event::LD_DELETED
            | event::PD_INSERTED
            | event::PD_REMOVED
            | event::FOREIGN_CFG_IMPORTED
            | event::CFG_CLEARED => info!("Disk: MegaRAID controller at {place}: {text}"),
            _ => match parsed.class() {
                Class::Warning | Class::Critical | Class::Fatal | Class::Dead
                    if self.warnings.take(sched::now_ns()) =>
                {
                    warn!("Disk: MegaRAID controller at {place}: {text}");
                }
                _ => {}
            },
        }
        // Its light and its motor are a new disk's.
        if matches!(code, event::PD_INSERTED | event::PD_REMOVED)
            && let Some(disk) = report::disk_of(&parsed)
        {
            let mut marks = self.marks.lock();
            marks.blinking.remove(disk);
            marks.spun_down.remove(disk);
        }
        self.events.lock().keep(&detail);
        Some((parsed.sequence(), event::changes_disks(code)))
    }

    /// Writes the `controller` file: what the controller said, then
    /// whether its firmware runs now.
    pub fn write_controller(&self, text: &mut Text) -> fmt::Result {
        {
            let report = self.report.lock();
            if report.gathered {
                text.write_bytes(report.controller.bytes())?;
            } else {
                let interface = if self.family.fusion() { "fusion" } else { "mfi" };
                writeln!(text, "interface {interface}")?;
                writeln!(text, "chip {}", self.family.name())?;
                writeln!(text, "pci {}", self.place)?;
            }
        }
        let (status, given_up) = {
            let shared = self.shared.lock_irq();
            (shared.raid.status(), shared.raid.given_up())
        };
        if given_up || status.state() == State::Fault {
            writeln!(text, "state fault")?;
            writeln!(text, "fault {:#x}", status.fault_code())
        } else {
            writeln!(text, "state operational")?;
            writeln!(text, "fault -")
        }
    }

    /// Writes the `volumes` file.
    pub fn write_volumes(&self, text: &mut Text) -> fmt::Result {
        text.write_bytes(self.report.lock().volumes.bytes())
    }

    /// Writes the `disks` file.
    pub fn write_disks(&self, text: &mut Text) -> fmt::Result {
        text.write_bytes(self.report.lock().disks.bytes())
    }

    /// Whether the controller has a battery or flash to keep its cache,
    /// which the `battery` file tells of.
    pub fn has_battery(&self) -> bool {
        self.report.lock().summary.battery
    }

    /// Writes the `battery` file.
    pub fn write_battery(&self, text: &mut Text) -> fmt::Result {
        text.write_bytes(self.report.lock().battery.bytes())
    }

    /// Whether the controller tells of its patrol reads, which the
    /// `patrol` file does.
    pub fn has_patrol(&self) -> bool {
        self.report.lock().summary.patrol
    }

    /// Writes the `patrol` file.
    pub fn write_patrol(&self, text: &mut Text) -> fmt::Result {
        text.write_bytes(self.report.lock().patrol.bytes())
    }

    /// Writes the `foreign` file.
    pub fn write_foreign(&self, text: &mut Text) -> fmt::Result {
        text.write_bytes(self.report.lock().foreign.bytes())
    }

    /// Writes the `events` file, oldest first.
    pub fn write_events(&self, text: &mut Text) -> fmt::Result {
        let events = self.events.lock();
        for detail in events.oldest_first() {
            report::write_event(detail, text)?;
        }
        Ok(())
    }
}

/// The value of field `key` of a record line (`key=value`, TAB between).
fn field<'a>(line: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    line.split(|&b| b == b'\t').find_map(|field| {
        let rest = field.strip_prefix(key)?;
        rest.strip_prefix(b"=")
    })
}

/// A decimal number of 16 bits.
fn u16_of(text: &[u8]) -> Option<u16> {
    core::str::from_utf8(text).ok()?.parse().ok()
}

/// Zeroes the first `len` bytes of `memory`.
fn zero(memory: &Dma, len: usize) {
    const ZEROS: [u8; 512] = [0; 512];
    let mut at = 0;
    while at < len.min(memory.len()) {
        let n = (len - at).min(ZEROS.len());
        memory.write(at, &ZEROS[..n]);
        at += n;
    }
}

/// The NUMA node of the function at `place`, as its root bus's host
/// bridge gave it.
fn numa_of(place: radix_hw::pci::Address) -> Option<u8> {
    let mut node = None;
    super::pci_functions(|function| {
        if function.address == place {
            node = super::numa_node(function);
        }
    });
    node
}

/// The controllers, for their interrupt handlers and `/kernel/raid`: set
/// once each, before their disks.
static ADAPTERS: [Once<Box<Adapter, Kmalloc>>; MAX_CONTROLLERS] =
    [const { Once::new() }; MAX_CONTROLLERS];
/// How many controllers [`bind`] was given, set up or not.
static BOUND: AtomicUsize = AtomicUsize::new(0);

/// The controller numbered `index`, if it is set up.
pub fn adapter(index: usize) -> Option<&'static Adapter> {
    ADAPTERS.get(index).and_then(Once::get).map(|adapter| &**adapter)
}

/// How many controller numbers there are: one past the last set up.
pub fn count() -> usize {
    BOUND.load(Ordering::Acquire).min(MAX_CONTROLLERS)
}

fn on_interrupt(index: usize) {
    let Some(adapter) = adapter(index) else { return };
    let (mail, managed, evented) = {
        let mut shared = adapter.shared.lock_irq();
        shared.raid.acknowledge();
        shared.drain()
    };
    adapter.deliver(mail, managed, evented);
}

/// The interrupt `function` raises for controller `index`: MSI-X entry
/// 0, or else MSI. Returns its vector, which kind, and whether it is
/// MSI-X.
fn interrupt(function: &Function, index: usize) -> Result<(u32, &'static str, bool), &'static str> {
    if let Some(msix) = MsiX::find(function) {
        let (bar, offset) = msix.table_location();
        let Some(Bar::Memory { address, .. }) = function.bar(bar) else {
            return Err("its MSI-X table is not in memory");
        };
        let table = <Arch as Devices>::map_device(address + offset, msix.table_len())
            .ok_or("its MSI-X table could not be mapped")?;
        let (vector, message) =
            <Arch as Devices>::allocate_interrupt(function.address(), on_interrupt, index)
                .ok_or("no interrupt vector is free")?;
        msix.enable_masked(function);
        msix.set_entry(&table, 0, message);
        msix.unmask_all(function);
        return Ok((vector, "MSI-X", true));
    }
    let msi = Msi::find(function).ok_or("it has neither MSI-X nor MSI")?;
    let (vector, message) =
        <Arch as Devices>::allocate_interrupt(function.address(), on_interrupt, index)
            .ok_or("no interrupt vector is free")?;
    msi.enable(function, message);
    Ok((vector, "MSI", false))
}

/// What the controller says of itself, for the log.
struct Facts {
    model: TextBuf<40>,
    package: TextBuf<32>,
}

/// Sets up the MegaRAID controller `function` as controller number
/// `index`, and its volumes and pass-through disks, counted in `disks`.
/// Kept out of `init`'s frame.
#[inline(never)]
pub fn bind(function: &Function, index: usize, disks: &mut usize) -> Result<(), &'static str> {
    BOUND.fetch_max(index + 1, Ordering::AcqRel);
    if index >= MAX_CONTROLLERS {
        return Err("more RAID controllers than the kernel drives");
    }
    let device = function.device_id();
    let family = Family::of(device).ok_or("not a MegaRAID controller")?;
    // Its registers are in its first memory BAR.
    let bar = (0..6).find_map(|n| match function.bar(n) {
        Some(Bar::Memory { address, size, .. }) if size >= REGISTERS as u64 => Some(address),
        _ => None,
    });
    let address = bar.ok_or("its registers are not in memory")?;
    let regs = <Arch as Devices>::map_device(address, REGISTERS)
        .ok_or("its registers could not be mapped")?;
    function.enable_memory_and_dma();
    // Its interrupt first: the firmware is told whether it has MSI-X.
    let (vector, kind, msix) = interrupt(function, index)?;
    let place = function.address();
    let mut alloc = |pages: usize| <Arch as Devices>::alloc_dma(place, pages, true);
    let mut wait = |ms: u32| queue::delay(ms.saturating_mul(1000));
    let mut stop_dma = || function.stop_dma();
    let raid = MegaRaid::new(regs, device, msix, &mut alloc, &mut wait, &mut stop_dma);
    let raid = raid.map_err(|err| {
        warn!("Disk: MegaRAID controller at {place}: {err}");
        "its firmware did not come up"
    })?;
    let raid = Firmware { raid, function: function.clone() };
    // QEMU's models move their reply queue only with their interrupts on.
    raid.enable_interrupts();
    let memory =
        <Arch as Devices>::alloc_dma(place, MANAGE_BYTES / PAGE, true).ok_or("out of memory")?;
    let event_page = <Arch as Devices>::alloc_dma(place, 1, true).ok_or("out of memory")?;
    let made = new_adapter(raid, (memory, event_page), place, (kind, vector))?;
    let facts = made.facts().map_err(|refusal| refusal.why)?;
    let _ = ADAPTERS[index].set(made);
    let adapter = adapter(index).ok_or("a controller has its number")?;
    // Its interrupts are handled from here; what came before is taken now.
    on_interrupt(index);
    let mut known = adapter.known.lock();
    match adapter.exposed() {
        Ok(exposed) => {
            let targets = &exposed.targets;
            let volumes = targets.iter().filter(|t| matches!(t, Target::Volume(_))).count();
            let passed = targets.len() - volumes;
            info!(
                "Disk: MegaRAID {} controller at {place}: {}, firmware package {}, {volumes} {}, \
                 {passed} pass-through {}, {kind} vector {vector:#x}",
                family.name(),
                facts.model,
                facts.package,
                if volumes == 1 { "volume" } else { "volumes" },
                if passed == 1 { "disk" } else { "disks" },
            );
            *disks += adapter.follow(&mut known, &exposed);
        }
        Err(refusal) => {
            adapter.failed_looks.store(1, Ordering::Relaxed);
            warn!(
                "Disk: MegaRAID {} controller at {place}: {}, firmware package {}; it did not \
                 say which volumes and disks it has: {refusal}",
                family.name(),
                facts.model,
                facts.package,
            );
        }
    }
    drop(known);
    adapter.gather();
    // Adding a disk takes the stack a system call has, which does so too.
    let options =
        Options::new().held().policy(Policy::Fair { nice: 0 }).stack_pages(sched::USER_STACK_PAGES);
    let mut name = TextBuf::<16>::new();
    let _ = write!(name, "megaraid{index}");
    match sched::spawn(name.as_str(), events_main, index, options) {
        Ok(thread) => sched::release(&thread),
        Err(_) => warn!(
            "Disk: MegaRAID controller at {place}: its thread could not be started; its events \
             are not followed"
        ),
    }
    Ok(())
}

/// The controller that drives `raid`, on the heap, with room for every
/// context's owner, the disks and the events; `memory` is the management
/// channel's and the event wait's. Kept out of [`bind`]'s frame.
#[inline(never)]
fn new_adapter(
    raid: Firmware,
    (memory, event_page): (Dma, Dma),
    place: radix_hw::pci::Address,
    interrupt: (&'static str, u32),
) -> Result<Box<Adapter, Kmalloc>, &'static str> {
    // All that can fail comes first: a controller half made, to be dropped
    // on the way out, would be on the stack more than once.
    let owner = list(CONTEXTS, || Owner::None)?;
    let ended = list(MAX_DISKS, || 0)?;
    let outcome = list(MAX_DISKS * SLOTS, || (Outcome::Failed, None))?;
    let scratch = list(MANAGE_BYTES, || 0)?;
    let disks = list(MAX_DISKS, || None)?;
    let heap = HEAP.with(Flags::MAY_SLEEP);
    let mut details = Vec::new_in(heap);
    details.try_reserve_exact(EVENTS).map_err(|_| "out of memory")?;
    let home = Box::try_new_uninit_in(heap).map_err(|_| "out of memory")?;
    let (family, commands) = (raid.family(), raid.commands());
    // Made where it stays, and not on the stack first.
    let adapter = Adapter {
        place,
        family,
        commands,
        interrupt,
        shared: SpinLock::new(Shared {
            raid,
            gone: 0,
            owner,
            ended,
            outcome,
            manage: None,
            managed: None,
            event: None,
            evented: None,
        }),
        managed: AtomicBool::new(false),
        evented: AtomicBool::new(false),
        manage: Mutex::new(Manage { memory, scratch }),
        event_page,
        report: Mutex::new(Report::new()),
        events: Mutex::new(Events { details, next: 0 }),
        gathered_at: AtomicU64::new(0),
        untold: AtomicBool::new(false),
        failed_looks: AtomicU32::new(0),
        warnings: Limit::new(),
        marks: Mutex::new(Marks { blinking: IdSet::new(), spun_down: IdSet::new() }),
        disks: SpinLock::new(disks),
        known: Mutex::new(Known::new()),
    };
    Ok(Box::write(home, adapter))
}

/// `len` of what `value` gives, on the heap.
fn list<T>(len: usize, value: impl Fn() -> T) -> Result<Vec<T, Kmalloc>, &'static str> {
    let mut list = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    list.try_reserve_exact(len).map_err(|_| "out of memory")?;
    while list.len() < len {
        if list.push_within_capacity(value()).is_err() {
            break;
        }
    }
    Ok(list)
}

/// The controller's thread: reads its log of events, then follows them.
/// After each burst, and every while, the kernel's disks follow what the
/// controller has, and its report is gathered ([`Follow`]). It ends with
/// the firmware.
fn events_main(index: usize) {
    let Some(adapter) = adapter(index) else { return };
    let mut next = adapter.read_history();
    // Again, now that the firmware's tables have told the NUMA nodes.
    adapter.gather();
    let (mut refused, mut retry_at) = (0, 0);
    let mut waiting = false;
    let mut follow = Follow::default();
    while !adapter.faulted() {
        let now = sched::now_ns();
        if !waiting
            && refused < EVENT_TRIES
            && now >= retry_at
            && let Some(seq) = next
        {
            waiting = adapter.wait_event(seq);
            retry_at = now.saturating_add(EVENT_RETRY_NS);
        }
        follow.task = adapter.task();
        follow.failed = adapter.failed_looks.load(Ordering::Relaxed);
        let due = |follow: &Follow| follow.next(adapter.gathered_at.load(Ordering::Relaxed));
        // Often enough to ask for the events again too.
        let deadline = due(&follow).min(now.saturating_add(WATCH_NS));
        sched::wait::wait_until_or_timeout(adapter.event_key(), "megaraid", deadline, || {
            adapter.evented.load(Ordering::Acquire)
        });
        adapter.service();
        if let Some(answer) = adapter.take_event() {
            waiting = false;
            if answer.good() {
                (refused, retry_at) = (0, 0);
                let noted = adapter.note_event();
                if let Some((seq, _)) = noted {
                    next = Some(seq.wrapping_add(1));
                }
                follow.event(sched::now_ns(), noted.is_some_and(|(_, disks)| disks));
            } else {
                refused += 1;
                retry_at = sched::now_ns().saturating_add(EVENT_RETRY_NS);
                if refused == EVENT_TRIES {
                    warn!(
                        "Disk: MegaRAID controller at {}: it refused to tell of its events ({}); \
                         what it has is asked every {} minutes",
                        adapter.place,
                        answer.why(),
                        follow::IDLE_NS / 60_000_000_000
                    );
                }
            }
        }
        if sched::now_ns() >= due(&follow) {
            if follow.looks() {
                adapter.sync();
            }
            follow = Follow::default();
            adapter.gather();
        }
    }
}

/// Has each controller write its cache and its disks' out, and shut its
/// firmware down. Runs once the disks have flushed, before the machine is
/// powered off, restarted or halted.
pub fn shutdown() {
    for adapter in ADAPTERS.iter().filter_map(Once::get) {
        // One whose firmware faulted has no cache to write out any more.
        if adapter.faulted() {
            continue;
        }
        let manage = adapter.manage.lock();
        let steps = [
            (
                opcode::CTRL_CACHE_FLUSH,
                mbox::cache_flush(),
                FLUSH_TIMEOUT_MS,
                "its cache could not be written out",
            ),
            (
                opcode::CTRL_SHUTDOWN,
                mbox::shutdown(false),
                MANAGE_TIMEOUT_MS,
                "it did not shut down",
            ),
        ];
        for (opcode, mailbox, timeout_ms, what) in steps {
            let answer =
                adapter.run(&manage.memory, Moves::Nothing, timeout_ms, |raid, runs, direction| {
                    raid.submit_dcmd(opcode, &mailbox, runs, direction)
                });
            match answer {
                Ok(answer) if answer.good() => {}
                Ok(answer) => {
                    warn!(
                        "Disk: MegaRAID controller at {}: {what}: {}",
                        adapter.place,
                        answer.why()
                    );
                }
                Err(why) => warn!("Disk: MegaRAID controller at {}: {what}: {why}", adapter.place),
            }
        }
    }
}
