// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The interfaces whose packets a program reads and writes itself: those of
//! phones and cameras (ADR 1232, `radix_usb::image`), of smart card readers
//! (`radix_usb::ccid`) and of security keys (`radix_usb::fido`, ADR 0988).
//! This is the controller's thread's side of `/devices/image0`,
//! `/devices/keys/card0` and `/devices/keys/fido0` and on. The program's
//! side, the files, is [`crate::fs::usb_packets`].
//!
//! Once a device is configured, [`Controller::start_packets`] makes the file
//! of such an interface; a device has at most one of each [`Kind`]. A
//! program that opens it asks for one thing at a time, through the [`Link`]
//! both sides hold: a transfer, a request of the class, or its pipes cleared.
//! The thread does what was asked at its next look ([`Controller::packets`]),
//! and a transfer's event brings the answer
//! ([`Controller::packets_transfer`]). A pipe on which a transfer failed is
//! brought back before the program hears of it.
//!
//! While the file is open, the thread also reads the interrupt pipe, a
//! packet at a time, as long as there is room to keep one. It is the only
//! way that a security key answers.
//!
//! The controller reads and writes the program's side's buffers. They are
//! given back when the file is closed, and no transfer outlives that: a
//! program waits for its transfer or has it stopped first. If the controller
//! does not answer when one is to be stopped, the buffers are lost to it
//! ([`Shared::lost`]), as a device's own memory is.
//!
//! Only xHCI controllers carry the transfers that these need.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use radix_abi::still_image::{CARD_TRANSFER_MAX, PACKET_MAX, TRANSFER_MAX};
use radix_hw::PAGE_SIZE;
use radix_hw::pci::Address;
use radix_klog::{TextBuf, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::SpinLock;
use radix_usb::EndpointDescriptor;
use radix_usb::carry::{Ask, Exchange, Fault, KEPT, Packets, Work};
use radix_usb::ccid::{self, Ccid};
use radix_usb::image::Image;
use radix_xhci::{Td, code, endpoint_index};

use super::controller::{Controller, Name, Why};
use super::hid::HidPlan;
use crate::fs::usb_packets;
use crate::sched::wait;

/// The most bytes that a request of the class carries.
pub const REQUEST_MAX: usize = radix_abi::still_image::REQUEST_MAX as usize;
/// Errors in a row on the interrupt pipe before it is given up.
const EVENT_ERRORS: u8 = 3;
/// How long the device may take for each request on its control pipe. The
/// thread waits with it, and so do the keyboard and the disks on the same
/// controller. A device that is well answers these within milliseconds.
const CONTROL_US: u64 = 1_000_000;

/// The numbers of the files there are of each [`Kind`], a bit each.
static NUMBERS: [AtomicU32; KINDS] = [const { AtomicU32::new(0) }; KINDS];

/// What an interface is whose packets are passed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A phone's or a camera's.
    Image,
    /// A smart card reader's.
    Card,
    /// A security key's.
    Fido,
}

/// How many kinds there are.
pub(super) const KINDS: usize = 3;

impl Kind {
    /// The kind at `which` in a device's [`Carried`].
    const ALL: [Kind; KINDS] = [Kind::Image, Kind::Card, Kind::Fido];

    /// What the log calls it.
    pub(super) fn what(self) -> &'static str {
        match self {
            Kind::Image => "a phone or camera",
            Kind::Card => "a smart card reader",
            Kind::Fido => "a security key",
        }
    }

    /// Its driver's name, as lsusb(1) shows it.
    pub fn driver(self) -> &'static str {
        match self {
            Kind::Image => "usb-image",
            Kind::Card => "usb-ccid",
            Kind::Fido => "usb-fido",
        }
    }

    /// Where its files are in `/devices`.
    fn folder(self) -> &'static str {
        match self {
            Kind::Image => "",
            Kind::Card | Kind::Fido => "keys/",
        }
    }

    /// The name of its file numbered `number`.
    fn file(self, number: u32) -> TextBuf<16> {
        let name = match self {
            Kind::Image => "image",
            Kind::Card => "card",
            Kind::Fido => "fido",
        };
        let mut file = TextBuf::new();
        let _ = write!(file, "{name}{number}");
        file
    }

    /// The most bytes of one transfer, which the buffers hold.
    pub fn transfer_max(self) -> usize {
        match self {
            Kind::Image => TRANSFER_MAX as usize,
            Kind::Card => CARD_TRANSFER_MAX as usize,
            // One report, which is a packet.
            Kind::Fido => PAGE_SIZE,
        }
    }
}

/// An interface whose packets are to be passed on.
pub(super) struct Pipes {
    pub(super) kind: Kind,
    /// bInterfaceNumber.
    pub(super) interface: u8,
    /// The endpoint a program reads from: a security key has none.
    input: Option<EndpointDescriptor>,
    /// The endpoint it writes to.
    output: EndpointDescriptor,
    /// The interrupt endpoint that the thread reads by itself.
    events: Option<EndpointDescriptor>,
    /// Its class descriptor, if the program is to have it.
    descriptor: Option<[u8; ccid::DESCRIPTOR_SIZE]>,
}

impl From<&Image> for Pipes {
    fn from(image: &Image) -> Pipes {
        Pipes {
            kind: Kind::Image,
            interface: image.interface,
            input: Some(image.bulk_in),
            output: image.bulk_out,
            events: image.events,
            descriptor: None,
        }
    }
}

impl From<&Ccid> for Pipes {
    fn from(reader: &Ccid) -> Pipes {
        Pipes {
            kind: Kind::Card,
            interface: reader.interface,
            input: Some(reader.bulk_in),
            output: reader.bulk_out,
            events: reader.events,
            descriptor: Some(reader.descriptor),
        }
    }
}

impl Pipes {
    /// Those of a security key, which the report descriptor of the HID
    /// interface `plan` says it is, if it has both.
    pub(super) fn of_key(plan: &HidPlan) -> Option<Pipes> {
        Some(Pipes {
            kind: Kind::Fido,
            interface: plan.interface,
            input: None,
            output: plan.output?,
            events: Some(plan.input),
            descriptor: None,
        })
    }
}

/// Where a transfer on its way is.
#[derive(Clone, Copy)]
enum Transfer {
    /// Of the buffers in [`Shared::frames`].
    Frames(Td),
    /// Of an empty packet: its TRB.
    Empty(u64),
}

/// A transfer on its way: its endpoint's device context index, and where.
type Started = (u8, Transfer);

/// What the two sides share under the link's lock.
pub struct Shared {
    exchange: Exchange<Started>,
    /// The buffers of the transfer asked for (physical address, length), one
    /// for each page of [`Kind::transfer_max`].
    pub frames: Vec<(u64, u32), Kmalloc>,
    /// The bytes of the request asked for, either way: [`REQUEST_MAX`].
    pub request: Vec<u8, Kmalloc>,
    /// The packets of the interrupt pipe.
    pub events: Packets<Vec<u8, Kmalloc>>,
    /// The controller may still use the buffers of a transfer it was to
    /// stop: they are never given back, and nothing more is asked of it.
    pub lost: bool,
}

impl Shared {
    /// Whether the device is gone.
    pub fn is_gone(&self) -> bool {
        self.exchange.is_gone()
    }
}

/// What the device's descriptors say of it, for the program.
pub struct About {
    pub vendor: u16,
    pub product: u16,
    /// 0 if it is not read from.
    pub packet_in: u16,
    pub packet_out: u16,
    /// 0 without an interrupt pipe.
    pub packet_event: u16,
}

/// What the program that has the file open and the controller's thread
/// share.
pub struct Link {
    pub kind: Kind,
    pub about: About,
    /// Its class descriptor, if the program is to have it.
    pub descriptor: Option<[u8; ccid::DESCRIPTOR_SIZE]>,
    /// The interface's number.
    pub interface: u8,
    /// The controller's place on PCI, which an IOMMU knows its DMA by, and
    /// whether it reaches only the memory below 4 GiB.
    pub source: Address,
    pub below_4g: bool,
    /// The controller's index.
    controller: usize,
    pub shared: SpinLock<Shared>,
    /// Whether a program has the file open; cleared with [`Link::shared`]
    /// locked, so that no packet is kept from then on.
    pub open: AtomicBool,
    /// Whether the exchange holds an answer, which the program's wait looks
    /// at: a wait reads no more than atomics.
    answered: AtomicBool,
}

/// A shared [`Link`].
pub type LinkRef = Arc<Link, Kmalloc>;

impl Link {
    /// What the program waits under.
    pub fn key(&self) -> usize {
        core::ptr::from_ref(self).addr()
    }

    /// Whether what was asked has its answer.
    pub fn is_answered(&self) -> bool {
        self.answered.load(Ordering::Acquire)
    }

    /// Asks the thread for `ask`, once `prepare` has laid out what it needs.
    pub fn ask(&self, ask: Ask, prepare: impl FnOnce(&mut Shared)) -> Result<(), Fault> {
        self.change(|shared| {
            if shared.lost {
                return Err(Fault::Failed);
            }
            prepare(shared);
            shared.exchange.ask(ask)
        })?;
        self.wake();
        Ok(())
    }

    /// Has the thread stop what was asked, which it answers either way.
    pub fn cancel(&self) {
        self.change(|shared| shared.exchange.cancel());
        self.wake();
    }

    /// Takes the answer to what was asked.
    pub fn take_answer(&self) -> Result<usize, Fault> {
        self.change(|shared| shared.exchange.take_answer()).unwrap_or(Err(Fault::Failed))
    }

    /// Whether the device is gone.
    pub fn is_gone(&self) -> bool {
        self.shared.lock_irq().is_gone()
    }

    /// Wakes the thread: there is something to do.
    pub fn wake(&self) {
        super::wake_controller(self.controller);
    }

    /// Has `act` change the exchange, notes under the same lock whether it
    /// holds an answer, and wakes the program if it now does.
    fn change<R>(&self, act: impl FnOnce(&mut Shared) -> R) -> R {
        let (result, answered) = {
            let mut shared = self.shared.lock_irq();
            let result = act(&mut shared);
            let answered = shared.exchange.is_answered();
            let before = self.answered.swap(answered, Ordering::AcqRel);
            (result, answered && !before)
        };
        if answered {
            wait::wake_all(self.key());
        }
        result
    }
}

/// What the thread keeps of an interface whose packets it passes on.
pub(super) struct Carried {
    link: LinkRef,
    /// Its file's number.
    number: u32,
    /// The device context index of the endpoint the program reads from, if
    /// it does, and of the one it writes to.
    input: Option<u8>,
    output: u8,
    /// Its interrupt endpoint's, until it is given up.
    events: Option<u8>,
    /// The transfer waiting on the interrupt pipe, 0 for none.
    listening: u64,
    /// Errors in a row on the interrupt pipe.
    errors: u8,
}

/// A free number for a file of `kind`, taken.
fn take_number(kind: Kind) -> Option<u32> {
    let numbers = &NUMBERS[kind as usize];
    let mut now = numbers.load(Ordering::Acquire);
    loop {
        let free = (!now).trailing_zeros();
        if free >= u32::BITS {
            return None;
        }
        match numbers.compare_exchange(now, now | 1 << free, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Some(free),
            Err(seen) => now = seen,
        }
    }
}

fn give_number(kind: Kind, number: u32) {
    NUMBERS[kind as usize].fetch_and(!(1 << number), Ordering::AcqRel);
}

/// What the two sides share of an interface of `kind` whose events are
/// `packet_event` bytes at most; `None` when memory runs out.
fn shared(kind: Kind, packet_event: usize) -> Option<Shared> {
    let heap = HEAP.with(Flags::MAY_SLEEP);
    let mut frames = Vec::new_in(heap);
    frames.try_reserve_exact(kind.transfer_max().div_ceil(PAGE_SIZE)).ok()?;
    Some(Shared {
        exchange: Exchange::default(),
        frames,
        request: radix_mm::bytes::zeroed(REQUEST_MAX, heap).ok()?,
        events: Packets::new(radix_mm::bytes::zeroed(packet_event * KEPT, heap).ok()?),
        lost: false,
    })
}

/// What the program is told of a request that failed with `error`.
fn fault(error: radix_xhci::Error) -> Fault {
    match error {
        radix_xhci::Error::Completion(code::STALL) => Fault::Refused,
        radix_xhci::Error::TimedOut => Fault::TimedOut,
        _ => Fault::Failed,
    }
}

impl Controller {
    /// Makes the file of `pipes`, an interface of the device just configured
    /// in slot `slot`, which calls itself by the USB numbers `vendor` and
    /// `product`.
    #[inline(never)]
    pub(super) fn start_packets(
        &mut self,
        slot: u8,
        pipes: &Pipes,
        (vendor, product): (u16, u16),
    ) -> Result<(), Why> {
        let at = self.find(slot).ok_or(Why::Device("it is gone"))?;
        let kind = pipes.kind;
        if self.devices[at].carried[kind as usize].is_some() {
            return Err(Why::Device("only the first of its kind on a device is used"));
        }
        self.devices[at].device.answers_within(CONTROL_US);
        // TAKE_EVENT has no room for more than USB's largest packet.
        let events = pipes.events.filter(|e| u32::from(e.max_packet()) <= PACKET_MAX);
        let packet_event = events.map_or(0, |e| e.max_packet());
        let about = About {
            vendor,
            product,
            packet_in: pipes.input.map_or(0, |e| e.max_packet()),
            packet_out: pipes.output.max_packet(),
            packet_event,
        };
        let memory = || Why::Device("out of memory");
        let shared = shared(kind, usize::from(packet_event)).ok_or_else(memory)?;
        let link = Link {
            kind,
            about,
            descriptor: pipes.descriptor,
            interface: pipes.interface,
            source: self.source,
            below_4g: self.xhci.below_4g(),
            controller: self.bus - 1,
            shared: SpinLock::new(shared),
            open: AtomicBool::new(false),
            answered: AtomicBool::new(false),
        };
        let link = Arc::try_new_in(link, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| memory())?;
        let number = take_number(kind).ok_or(Why::Device("there are too many of its kind"))?;
        let name = kind.file(number);
        let path = self.devices[at].path;
        // Said before the file is there, which a program opens at once.
        info!(
            "USB: {}: interface {}: {}, /devices/{}{name}",
            Name(self.bus, path),
            pipes.interface,
            kind.what(),
            kind.folder()
        );
        self.devices[at].carried[kind as usize] = Some(Carried {
            link: link.clone(),
            number,
            input: pipes.input.map(|e| endpoint_index(e.address)),
            output: endpoint_index(pipes.output.address),
            events: events.map(|e| endpoint_index(e.address)),
            listening: 0,
            errors: 0,
        });
        if usb_packets::add(name.as_str(), link).is_err() {
            self.devices[at].carried[kind as usize] = None;
            give_number(kind, number);
            return Err(Why::Device("its file could not be made"));
        }
        Ok(())
    }

    /// Does what the programs that have such a file open asked, and listens
    /// for its events; says whether there was anything to do.
    pub(super) fn packets(&mut self) -> bool {
        let mut any = false;
        for (at, kind) in (0..self.devices.len()).flat_map(|at| Kind::ALL.map(|kind| (at, kind))) {
            let Some(carried) = &self.devices[at].carried[kind as usize] else { continue };
            if let Some(work) = carried.link.change(|shared| shared.exchange.take()) {
                any = true;
                self.packets_work((at, kind), work);
            }
            self.packets_listen((at, kind));
        }
        any
    }

    /// Does `work` for the interface of `kind` of the device at `at`.
    #[inline(never)]
    fn packets_work(&mut self, (at, kind): (usize, Kind), work: Work<Started>) {
        let Controller { devices, xhci, host, .. } = self;
        let attached = &mut devices[at];
        let device = &mut attached.device;
        let Some(carried) = &attached.carried[kind as usize] else { return };
        let link = &*carried.link;
        let answer = match work {
            Work::Start(Ask::Transfer { into_host }) => {
                let index = if into_host { carried.input } else { Some(carried.output) };
                let mut shared = link.shared.lock_irq();
                let started = index.and_then(|index| {
                    let td = device.submit_frames(xhci, index, &shared.frames).ok()?;
                    Some((index, Transfer::Frames(td)))
                });
                if let Some(started) = started {
                    // Answered when its event comes.
                    shared.exchange.started(started);
                    return;
                }
                Err(Fault::Failed)
            }
            Work::Start(Ask::Empty) => match device.submit_out(xhci, carried.output, &[]) {
                Ok(trb) => {
                    let started = (carried.output, Transfer::Empty(trb));
                    link.shared.lock_irq().exchange.started(started);
                    return;
                }
                Err(_) => Err(Fault::Failed),
            },
            Work::Start(Ask::Request(setup)) => {
                let mut data = [0u8; REQUEST_MAX];
                let length = usize::from(setup.length).min(data.len());
                let data = &mut data[..length];
                let result = if setup.device_to_host() {
                    device.control_in(xhci, host, setup, data)
                } else {
                    data.copy_from_slice(&link.shared.lock_irq().request[..length]);
                    device.control_out(xhci, host, setup, data).map(|()| length)
                };
                if let Ok(came) = result {
                    link.shared.lock_irq().request[..came].copy_from_slice(&data[..came]);
                }
                result.map_err(fault)
            }
            Work::Start(Ask::ClearPipes) => [carried.input, Some(carried.output)]
                .into_iter()
                .flatten()
                .try_for_each(|index| device.clear_halt(xhci, host, index))
                .map(|()| 0)
                .map_err(fault),
            Work::Stop((index, _)) => {
                if let Err(err) = device.recover(xhci, host, index, code::STOPPED) {
                    warn!(
                        "USB: {}: a transfer of {} could not be stopped: {err}",
                        Name(self.bus, attached.path),
                        kind.what()
                    );
                    link.shared.lock_irq().lost = true;
                }
                Err(Fault::Cancelled)
            }
        };
        link.change(|shared| shared.exchange.answer(answer));
    }

    /// Reads the interrupt pipe of the interface of `kind` of the device at
    /// `at`, if a program has it open and there is room for what comes.
    fn packets_listen(&mut self, (at, kind): (usize, Kind)) {
        let Controller { devices, xhci, .. } = self;
        let attached = &mut devices[at];
        let Some(carried) = &mut attached.carried[kind as usize] else { return };
        let Some(index) = carried.events else { return };
        if carried.listening != 0
            || !carried.link.open.load(Ordering::Acquire)
            || carried.link.shared.lock_irq().events.is_full()
        {
            return;
        }
        let length = usize::from(carried.link.about.packet_event);
        match attached.device.submit_in(xhci, index, length) {
            Ok(trb) => carried.listening = trb,
            Err(_) => carried.events = None,
        }
    }

    /// Whether the transfer at `trb` on `endpoint` of the device at `at`,
    /// which finished with `code`, `residual` bytes of its TRB short, is one
    /// of those started here; if so, tells its program.
    pub(super) fn packets_transfer(
        &mut self,
        at: usize,
        trb: u64,
        endpoint: u8,
        code: u8,
        residual: u32,
    ) -> bool {
        for kind in Kind::ALL {
            let Some(carried) = &self.devices[at].carried[kind as usize] else { continue };
            if carried.listening == trb && carried.events == Some(endpoint) {
                self.packets_event((at, kind), code, residual);
                return true;
            }
            let moved = {
                let shared = carried.link.shared.lock_irq();
                match shared.exchange.on_its_way() {
                    Some((index, Transfer::Frames(td))) if index == endpoint => {
                        td.moved(&shared.frames, trb, residual)
                    }
                    Some((index, Transfer::Empty(at))) if index == endpoint && at == trb => Some(0),
                    _ => None,
                }
            };
            if let Some(moved) = moved {
                self.packets_ended((at, kind), endpoint, code, moved);
                return true;
            }
        }
        false
    }

    /// The transfer on `endpoint` that the program of the interface of `kind`
    /// of the device at `at` waits for finished with `code`, and moved
    /// `moved` bytes. If it failed, the pipe is brought back first.
    #[inline(never)]
    fn packets_ended(&mut self, (at, kind): (usize, Kind), endpoint: u8, code: u8, moved: usize) {
        let Controller { devices, xhci, host, .. } = self;
        let attached = &mut devices[at];
        let Some(carried) = &attached.carried[kind as usize] else { return };
        let answer = match code {
            code::SUCCESS | code::SHORT_PACKET => Ok(moved),
            failed => {
                // An endpoint that is not brought back fails the next
                // transfer too.
                let _ = attached.device.recover(xhci, host, endpoint, failed);
                Err(if failed == code::STALL { Fault::Refused } else { Fault::Failed })
            }
        };
        carried.link.change(|shared| shared.exchange.answer(answer));
    }

    /// The read of the interrupt pipe of the interface of `kind` of the
    /// device at `at` finished with `code`, `residual` bytes short: what came
    /// is kept, if a program still has it open.
    #[inline(never)]
    fn packets_event(&mut self, (at, kind): (usize, Kind), code: u8, residual: u32) {
        let Controller { devices, xhci, host, bus, .. } = self;
        let attached = &mut devices[at];
        let path = attached.path;
        let Some(carried) = &mut attached.carried[kind as usize] else { return };
        carried.listening = 0;
        let Some(index) = carried.events else { return };
        match code {
            code::SUCCESS | code::SHORT_PACKET => {
                carried.errors = 0;
                let length = usize::from(carried.link.about.packet_event);
                let came = length.saturating_sub(residual as usize);
                let kept = {
                    let mut shared = carried.link.shared.lock_irq();
                    let place = shared.events.room().filter(|_| {
                        // Nobody asked for what comes after the close.
                        carried.link.open.load(Ordering::Acquire)
                    });
                    let read = place
                        .and_then(|place| place.get_mut(..came))
                        .is_some_and(|out| attached.device.received(index, out).is_ok());
                    if read {
                        shared.events.came(came);
                    }
                    read
                };
                if kept {
                    usb_packets::POLLED.changed();
                }
            }
            code::STOPPED => {}
            failed => {
                carried.errors += 1;
                let back = attached.device.recover(xhci, host, index, failed).is_ok();
                if !back || carried.errors > EVENT_ERRORS {
                    carried.events = None;
                    warn!(
                        "USB: {}: the events of {} stopped: {}",
                        Name(*bus, path),
                        kind.what(),
                        code::name(failed)
                    );
                }
            }
        }
    }
}

/// `carried`, of a device that is gone: their files go, and the programs
/// that have them open hear. `stopped` says whether the controller is known
/// to be done with the device's transfers.
pub(super) fn gone(carried: [Option<Carried>; KINDS], stopped: bool) {
    for carried in carried.into_iter().flatten() {
        let kind = carried.link.kind;
        usb_packets::remove(kind, kind.file(carried.number).as_str());
        give_number(kind, carried.number);
        carried.link.change(|shared| {
            shared.lost |= !stopped && shared.exchange.on_its_way().is_some();
            shared.exchange.gone();
        });
        usb_packets::POLLED.changed();
    }
}
