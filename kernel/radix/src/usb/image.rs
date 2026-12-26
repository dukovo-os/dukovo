// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Phones and cameras (Phase 26, ADR 1232): the controller's thread's side
//! of `/devices/image0` and on (`radix_usb::image`). The program's side,
//! the files, is [`crate::fs::still_image`].
//!
//! Once a device is configured, [`Controller::start_image`] makes the file
//! of its still-image interface. A program that opens it asks for one thing
//! at a time, through the [`Link`] both sides hold: a transfer, a request
//! of the class, or its pipes cleared. The thread does what was asked at its
//! next look ([`Controller::images`]), and a transfer's event brings the
//! answer ([`Controller::image_transfer`]). A pipe on which a transfer
//! failed is brought back before the program hears of it.
//!
//! While the file is open, the thread also reads the interrupt pipe, a
//! packet at a time, as long as there is room to keep one.
//!
//! The controller reads and writes the program's side's buffers. They are
//! given back when the file is closed, and no transfer outlives that: a
//! program waits for its transfer or has it stopped first. If the controller
//! does not answer when one is to be stopped, the buffers are lost to it
//! ([`Shared::lost`]), as a device's own memory is.
//!
//! Only xHCI controllers carry the bulk transfers that a phone needs.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use radix_abi::still_image::PACKET_MAX;
use radix_hw::pci::Address;
use radix_klog::{TextBuf, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::SpinLock;
use radix_usb::image::carry::{Ask, Exchange, Fault, KEPT, Packets, Work};
use radix_xhci::{MAX_TD_BUFFERS, Td, code, endpoint_index};

use super::controller::{Controller, Name, Why};
use crate::fs::still_image;
use crate::sched::wait;

/// The most bytes that a request of the class carries.
pub const REQUEST_MAX: usize = radix_abi::still_image::REQUEST_MAX as usize;
/// Errors in a row on the interrupt pipe before it is given up.
const EVENT_ERRORS: u8 = 3;
/// How long the device may take for each request on its control pipe. The
/// thread waits with it, and so do the keyboard and the disks on the same
/// controller. A device that is well answers these within milliseconds.
const CONTROL_US: u64 = 1_000_000;

/// The numbers of the files there are, a bit each.
static NUMBERS: AtomicU32 = AtomicU32::new(0);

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
    /// The buffers of the transfer asked for (physical address, length), at
    /// most [`MAX_TD_BUFFERS`].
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
    pub packet_in: u16,
    pub packet_out: u16,
    /// 0 without an interrupt pipe.
    pub packet_event: u16,
}

/// What the program that has the file open and the controller's thread
/// share.
pub struct Link {
    pub about: About,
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

/// What the thread keeps of a phone or camera.
pub(super) struct Image {
    link: LinkRef,
    /// Its file's number.
    number: u32,
    /// Its bulk endpoints' device context indices.
    input: u8,
    output: u8,
    /// Its interrupt endpoint's, until it is given up.
    events: Option<u8>,
    /// The transfer waiting on the interrupt pipe, 0 for none.
    listening: u64,
    /// Errors in a row on the interrupt pipe.
    errors: u8,
}

/// The name of the file numbered `number`.
fn file_name(number: u32) -> TextBuf<16> {
    let mut name = TextBuf::new();
    let _ = write!(name, "image{number}");
    name
}

/// A free number, taken.
fn take_number() -> Option<u32> {
    let mut now = NUMBERS.load(Ordering::Acquire);
    loop {
        let free = (!now).trailing_zeros();
        if free >= u32::BITS {
            return None;
        }
        match NUMBERS.compare_exchange(now, now | 1 << free, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Some(free),
            Err(seen) => now = seen,
        }
    }
}

fn give_number(number: u32) {
    NUMBERS.fetch_and(!(1 << number), Ordering::AcqRel);
}

/// What the two sides share of a device whose events are `packet_event`
/// bytes at most; `None` when memory runs out.
fn shared(packet_event: usize) -> Option<Shared> {
    let heap = HEAP.with(Flags::MAY_SLEEP);
    let mut frames = Vec::new_in(heap);
    frames.try_reserve_exact(MAX_TD_BUFFERS).ok()?;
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
    /// Makes the file of the phone or camera `image`, an interface of the
    /// device just configured in slot `slot`, which calls itself by the USB
    /// numbers `vendor` and `product`.
    #[inline(never)]
    pub(super) fn start_image(
        &mut self,
        slot: u8,
        image: radix_usb::image::Image,
        (vendor, product): (u16, u16),
    ) -> Result<(), Why> {
        let at = self.find(slot).ok_or(Why::Device("it is gone"))?;
        self.devices[at].device.answers_within(CONTROL_US);
        // TAKE_EVENT has no room for more than USB's largest packet.
        let events = image.events.filter(|e| u32::from(e.max_packet()) <= PACKET_MAX);
        let packet_event = events.map_or(0, |e| e.max_packet());
        let about = About {
            vendor,
            product,
            packet_in: image.bulk_in.max_packet(),
            packet_out: image.bulk_out.max_packet(),
            packet_event,
        };
        let memory = || Why::Device("out of memory");
        let link = Link {
            about,
            interface: image.interface,
            source: self.source,
            below_4g: self.xhci.below_4g(),
            controller: self.bus - 1,
            shared: SpinLock::new(shared(usize::from(packet_event)).ok_or_else(memory)?),
            open: AtomicBool::new(false),
            answered: AtomicBool::new(false),
        };
        let link = Arc::try_new_in(link, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| memory())?;
        let number = take_number().ok_or(Why::Device("too many phones and cameras"))?;
        let name = file_name(number);
        let path = self.devices[at].path;
        // Said before the file is there, which a program opens at once.
        info!(
            "USB: {}: interface {}: a phone or camera, /devices/{name}",
            Name(self.bus, path),
            image.interface
        );
        self.devices[at].image = Some(Image {
            link: link.clone(),
            number,
            input: endpoint_index(image.bulk_in.address),
            output: endpoint_index(image.bulk_out.address),
            events: events.map(|e| endpoint_index(e.address)),
            listening: 0,
            errors: 0,
        });
        if still_image::add(name.as_str(), link).is_err() {
            self.devices[at].image = None;
            give_number(number);
            return Err(Why::Device("its file could not be made"));
        }
        Ok(())
    }

    /// Does what the programs that have a phone or camera open asked, and
    /// listens for its events; says whether there was anything to do.
    pub(super) fn images(&mut self) -> bool {
        let mut any = false;
        for at in 0..self.devices.len() {
            let Some(image) = &self.devices[at].image else { continue };
            if let Some(work) = image.link.change(|shared| shared.exchange.take()) {
                any = true;
                self.image_work(at, work);
            }
            self.image_listen(at);
        }
        any
    }

    /// Does `work` for the phone or camera of the device at `at`.
    #[inline(never)]
    fn image_work(&mut self, at: usize, work: Work<Started>) {
        let Controller { devices, xhci, host, .. } = self;
        let attached = &mut devices[at];
        let device = &mut attached.device;
        let Some(image) = &attached.image else { return };
        let link = &*image.link;
        let answer = match work {
            Work::Start(Ask::Transfer { into_host }) => {
                let index = if into_host { image.input } else { image.output };
                let mut shared = link.shared.lock_irq();
                match device.submit_frames(xhci, index, &shared.frames) {
                    Ok(td) => {
                        // Answered when its event comes.
                        shared.exchange.started((index, Transfer::Frames(td)));
                        return;
                    }
                    Err(_) => Err(Fault::Failed),
                }
            }
            Work::Start(Ask::Empty) => match device.submit_out(xhci, image.output, &[]) {
                Ok(trb) => {
                    let started = (image.output, Transfer::Empty(trb));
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
            Work::Start(Ask::ClearPipes) => [image.input, image.output]
                .into_iter()
                .try_for_each(|index| device.clear_halt(xhci, host, index))
                .map(|()| 0)
                .map_err(fault),
            Work::Stop((index, _)) => {
                if let Err(err) = device.recover(xhci, host, index, code::STOPPED) {
                    warn!(
                        "USB: {}: a transfer of a phone or camera could not be stopped: {err}",
                        Name(self.bus, attached.path)
                    );
                    link.shared.lock_irq().lost = true;
                }
                Err(Fault::Cancelled)
            }
        };
        link.change(|shared| shared.exchange.answer(answer));
    }

    /// Reads the interrupt pipe of the phone or camera of the device at
    /// `at`, if a program has it open and there is room for what comes.
    fn image_listen(&mut self, at: usize) {
        let Controller { devices, xhci, .. } = self;
        let attached = &mut devices[at];
        let Some(image) = &mut attached.image else { return };
        let Some(index) = image.events else { return };
        if image.listening != 0
            || !image.link.open.load(Ordering::Acquire)
            || image.link.shared.lock_irq().events.is_full()
        {
            return;
        }
        let length = usize::from(image.link.about.packet_event);
        match attached.device.submit_in(xhci, index, length) {
            Ok(trb) => image.listening = trb,
            Err(_) => image.events = None,
        }
    }

    /// Whether the transfer at `trb` on `endpoint` of the device at `at`,
    /// which finished with `code`, `residual` bytes of its TRB short, is
    /// its phone's or camera's; if so, tells its program.
    pub(super) fn image_transfer(
        &mut self,
        at: usize,
        trb: u64,
        endpoint: u8,
        code: u8,
        residual: u32,
    ) -> bool {
        let Some(image) = &self.devices[at].image else { return false };
        if image.listening == trb && image.events == Some(endpoint) {
            self.image_event(at, code, residual);
            return true;
        }
        let moved = {
            let shared = image.link.shared.lock_irq();
            match shared.exchange.on_its_way() {
                Some((index, Transfer::Frames(td))) if index == endpoint => {
                    td.moved(&shared.frames, trb, residual)
                }
                Some((index, Transfer::Empty(at))) if index == endpoint && at == trb => Some(0),
                _ => None,
            }
        };
        let Some(moved) = moved else { return false };
        self.image_ended(at, endpoint, code, moved);
        true
    }

    /// The transfer on `endpoint` that the program of the phone or camera of
    /// the device at `at` waits for finished with `code`, and moved `moved`
    /// bytes. If it failed, the pipe is brought back first.
    #[inline(never)]
    fn image_ended(&mut self, at: usize, endpoint: u8, code: u8, moved: usize) {
        let Controller { devices, xhci, host, .. } = self;
        let attached = &mut devices[at];
        let Some(image) = &attached.image else { return };
        let answer = match code {
            code::SUCCESS | code::SHORT_PACKET => Ok(moved),
            failed => {
                // An endpoint that is not brought back fails the next
                // transfer too.
                let _ = attached.device.recover(xhci, host, endpoint, failed);
                Err(if failed == code::STALL { Fault::Refused } else { Fault::Failed })
            }
        };
        image.link.change(|shared| shared.exchange.answer(answer));
    }

    /// The read of the interrupt pipe of the phone or camera of the device
    /// at `at` finished with `code`, `residual` bytes short: what came is
    /// kept, if a program still has it open.
    #[inline(never)]
    fn image_event(&mut self, at: usize, code: u8, residual: u32) {
        let Controller { devices, xhci, host, bus, .. } = self;
        let attached = &mut devices[at];
        let path = attached.path;
        let Some(image) = &mut attached.image else { return };
        image.listening = 0;
        let Some(index) = image.events else { return };
        match code {
            code::SUCCESS | code::SHORT_PACKET => {
                image.errors = 0;
                let length = usize::from(image.link.about.packet_event);
                let came = length.saturating_sub(residual as usize);
                let kept = {
                    let mut shared = image.link.shared.lock_irq();
                    let place = shared.events.room().filter(|_| {
                        // Nobody asked for what comes after the close.
                        image.link.open.load(Ordering::Acquire)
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
                    still_image::POLLED.changed();
                }
            }
            code::STOPPED => {}
            failed => {
                image.errors += 1;
                let back = attached.device.recover(xhci, host, index, failed).is_ok();
                if !back || image.errors > EVENT_ERRORS {
                    image.events = None;
                    warn!(
                        "USB: {}: a phone's or camera's events stopped: {}",
                        Name(*bus, path),
                        code::name(failed)
                    );
                }
            }
        }
    }
}

/// The phone or camera `image`, of a device that is gone: its file goes, and
/// the program that has it open hears. `stopped` says whether the controller
/// is known to be done with the device's transfers.
pub(super) fn gone(image: Option<Image>, stopped: bool) {
    let Some(image) = image else { return };
    still_image::remove(file_name(image.number).as_str());
    give_number(image.number);
    image.link.change(|shared| {
        shared.lost |= !stopped && shared.exchange.on_its_way().is_some();
        shared.exchange.gone();
    });
    still_image::POLLED.changed();
}
