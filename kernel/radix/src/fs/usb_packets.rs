// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/devices/image0`, `/devices/keys/card0`, `/devices/keys/fido0` and on:
//! the phones and cameras (ADR 1232), the smart card readers and the
//! security keys (ADR 0988) on USB, as the program that speaks their protocol
//! sees them (radix-abi `still_image`). The controller's thread's side is
//! [`crate::usb::packets`].
//!
//! The kernel's part ends at the packets: a read or a write is one transfer
//! on a pipe, and `control` takes the interrupt pipe's packets and makes the
//! class's requests. What they hold it does not look at.
//!
//! One program at a time has a file open ([`Opened`]), with buffers of its
//! own that the controller reads and writes: a program's memory would have
//! to stay in place for as long as a device takes to answer, which is as long
//! as somebody takes to touch it. One transfer or
//! request goes at a time. It waits for its answer, and if a signal comes or
//! its time is up first, has it stopped and waits for that, so that no
//! transfer outlives the call that asked for it.

use alloc::vec::Vec;
use core::any::Any;
use core::sync::atomic::{AtomicU32, Ordering};

use radix_abi::Status;
use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::still_image::{
    ABOUT, CARD_TRANSFER_MAX, CLASS_DESCRIPTOR, CLEAR_PIPES, END_TRANSFER, PACKET_MAX,
    RECEIVE_REQUEST, REQUEST_MAX, SEND_REQUEST, StillImageAbout, TAKE_EVENT, TIME_LIMIT,
    TRANSFER_MAX,
};
use radix_hal::Devices;
use radix_hw::{Dma, PAGE_SIZE};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::Mutex;
use radix_usb::Setup;
use radix_usb::carry::{Ask, Fault};
use radix_vfs::{Access, In, Kind, Node, NodeRef, Out, Stat, mem, next_id, want};

use crate::Arch;
use crate::sched::{self, wait};
use crate::usb::packets::{Kind as Interface, LinkRef, Shared};
use crate::user::posix::poll::{self, Polled};
use crate::user::posix::signal::{Restart, interrupted};

/// What polls of every such file look at: a packet of an
/// interrupt pipe, or a device unplugged, wakes them.
pub static POLLED: Polled = Polled::new();

/// The most pages of the buffers of a transfer, each one of its TRBs.
const PAGES_MAX: usize = TRANSFER_MAX as usize / PAGE_SIZE;
/// The pages asked for at once, while memory has them side by side.
const PAGES_TOGETHER: usize = 16;

const _: () = assert!(PAGES_MAX <= radix_xhci::MAX_TD_BUFFERS);
const _: () = assert!(CARD_TRANSFER_MAX <= TRANSFER_MAX);
const _: () = assert!(REQUEST_MAX as usize <= crate::usb::packets::REQUEST_MAX);

/// What `stat` says of either node.
fn device(id: u64) -> Stat {
    Stat {
        kind: Kind::CharDevice,
        size: 0,
        allocated: 0,
        id,
        created: 0,
        modified: 0,
        accessed: 0,
        changed: 0,
        links: 1,
        device: 0,
    }
}

/// Root's alone: whoever has it can read and delete a person's photos, or
/// use up the tries of their key's PIN. A program is given it open.
const ACCESS: Access = Access { owner: 0, group: 0, mode: 0o600 };

/// The file of such an interface, as `/devices` holds it.
struct UsbPackets {
    id: u64,
    link: LinkRef,
}

impl Node for UsbPackets {
    fn access(&self) -> Access {
        ACCESS
    }

    fn stat(&self) -> Stat {
        device(self.id)
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    fn open(&self, wanted: u16) -> radix_vfs::Result<Option<NodeRef>> {
        if wanted & (want::READ | want::WRITE) == 0 {
            return Ok(None);
        }
        let opened: NodeRef = mem::arc(Opened::new(self.id, &self.link)?)?;
        Ok(Some(opened))
    }

    fn read(&self, _offset: u64, _out: &mut dyn Out) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn write(&self, _offset: u64, _data: &dyn In) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Adds the file `name` of the interface behind `link`, with the phones and
/// cameras in `/devices` itself and the others in its folder `keys`.
///
/// # Errors
///
/// NoMemory, and Exists for a name there is.
pub fn add(name: &str, link: LinkRef) -> radix_vfs::Result<()> {
    let kind = link.kind;
    let node: NodeRef = mem::arc(UsbPackets { id: next_id(), link })?;
    match kind {
        Interface::Image => super::devfs::add(name, node),
        Interface::Card | Interface::Fido => super::devfs::add_key(name, node),
    }
}

/// Takes the file `name` of an interface of `kind` away: its device is gone.
/// A program that has it open keeps it, and is told so by all it does with
/// it.
pub fn remove(kind: Interface, name: &str) {
    match kind {
        Interface::Image => super::devfs::remove(name),
        Interface::Card | Interface::Fido => super::devfs::remove_key(name),
    }
}

/// The memory a transfer goes through, and a page for the program's bytes
/// on their way there and back.
struct Buffers {
    memory: Vec<Dma, Kmalloc>,
    page: Vec<u8, Kmalloc>,
}

/// Each page of `memory`: the part it is in, and where.
fn pages(memory: &[Dma]) -> impl Iterator<Item = (&Dma, usize)> {
    memory.iter().flat_map(|dma| (0..dma.len()).step_by(PAGE_SIZE).map(move |at| (dma, at)))
}

/// How `length` bytes lie on pages: where each page's bytes start among
/// them, and how many there are.
fn on_pages(length: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..length).step_by(PAGE_SIZE).map(move |start| (start, (length - start).min(PAGE_SIZE)))
}

impl Buffers {
    /// Buffers of the most bytes that a transfer of the device behind `link`
    /// has; `None` when memory runs out.
    fn new(link: &LinkRef) -> Option<Buffers> {
        let heap = HEAP.with(Flags::MAY_SLEEP);
        let mut memory = Vec::new_in(heap);
        let pages = link.kind.transfer_max().div_ceil(PAGE_SIZE);
        memory.try_reserve_exact(pages).ok()?;
        let (mut left, mut together) = (pages, PAGES_TOGETHER);
        while left > 0 {
            together = together.min(left);
            match <Arch as Devices>::alloc_dma(link.source, together, link.below_4g) {
                Some(dma) => {
                    left -= together;
                    // Room for a part a page was made above.
                    let _ = memory.push_within_capacity(dma);
                }
                None if together > 1 => together /= 2,
                None => return None,
            }
        }
        Some(Buffers { memory, page: radix_mm::bytes::zeroed(PAGE_SIZE, heap).ok()? })
    }

    /// Lays the first `length` bytes out in `frames`, one for each page.
    fn lay_out(&self, length: usize, frames: &mut Vec<(u64, u32), Kmalloc>) {
        frames.clear();
        for ((dma, at), (_, len)) in pages(&self.memory).zip(on_pages(length)) {
            // Room for the most was made with the link.
            let _ = frames.push_within_capacity((dma.phys() + at as u64, len as u32));
        }
    }

    /// Copies the first `length` bytes to `out`.
    fn copy_to(&mut self, length: usize, out: &mut dyn Out) -> radix_vfs::Result<()> {
        for ((dma, at), (start, len)) in pages(&self.memory).zip(on_pages(length)) {
            let bytes = &mut self.page[..len];
            dma.read(at, bytes);
            out.put(start, bytes)?;
        }
        Ok(())
    }

    /// Copies the first `length` bytes from `data`.
    fn copy_from(&mut self, length: usize, data: &dyn In) -> radix_vfs::Result<()> {
        for ((dma, at), (start, len)) in pages(&self.memory).zip(on_pages(length)) {
            let bytes = &mut self.page[..len];
            data.get(start, bytes)?;
            dma.write(at, bytes);
        }
        Ok(())
    }
}

/// Such a file as the one program that has it open holds it.
pub struct Opened {
    id: u64,
    link: LinkRef,
    /// Held for as long as a transfer or request goes: `None` once the
    /// controller may still use them for one it did not stop.
    buffers: Mutex<Option<Buffers>>,
    /// The most milliseconds a transfer may take; 0 for no limit.
    limit_ms: AtomicU32,
}

impl Opened {
    /// Opens the file of the interface behind `link`, whose node has the
    /// number `id`.
    fn new(id: u64, link: &LinkRef) -> radix_vfs::Result<Opened> {
        if link.is_gone() {
            return Err(radix_vfs::Error::NoDevice);
        }
        if link.open.swap(true, Ordering::AcqRel) {
            return Err(radix_vfs::Error::InUse);
        }
        // From here, letting go of it closes the link, made or not.
        let mut opened = Opened {
            id,
            link: link.clone(),
            buffers: Mutex::new(None),
            limit_ms: AtomicU32::new(0),
        };
        *opened.buffers.get_mut() = Some(Buffers::new(link).ok_or(radix_vfs::Error::NoMemory)?);
        // The controller's thread listens for its events now.
        link.wake();
        Ok(opened)
    }

    /// Asks for `ask`, with `prepare` having laid out what it needs, and
    /// waits for its answer. A transfer's time is limited, and a signal ends
    /// it early; a request of the class ends by itself, in a second or two.
    fn ask(&self, ask: Ask, prepare: impl FnOnce(&mut Shared)) -> Result<usize, Status> {
        let link = &*self.link;
        link.ask(ask, prepare).map_err(|fault| status(fault, None))?;
        let limit = match (ask, self.limit_ms.load(Ordering::Relaxed)) {
            (Ask::Transfer { .. } | Ask::Empty, ms) if ms > 0 => u64::from(ms) * 1_000_000,
            _ => u64::MAX,
        };
        let deadline = sched::now_ns().saturating_add(limit);
        let mut stopped = None;
        let waits = link.kind.driver();
        let in_time = wait::wait_until_or_timeout(link.key(), waits, deadline, || {
            link.is_answered() || sched::interrupted()
        });
        if !link.is_answered() {
            stopped = Some(if in_time {
                interrupted(Restart::Never)
            } else {
                Kernel::TimedOut.status(0)
            });
            link.cancel();
            wait::wait_until(link.key(), waits, || link.is_answered());
        }
        link.take_answer().map_err(|fault| status(fault, stopped))
    }

    /// Runs `act` with the buffers, unless another transfer or request has
    /// them; if the controller may still use them after, they are never
    /// given back.
    fn with_buffers<T>(
        &self,
        act: impl FnOnce(&mut Buffers) -> Result<T, Status>,
    ) -> Result<T, Status> {
        let mut kept = self.buffers.try_lock().ok_or(Kernel::Busy.status(0))?;
        let result = act(kept.as_mut().ok_or(FileError::Io.status(0))?);
        if self.link.shared.lock_irq().lost {
            core::mem::forget(kept.take());
        }
        result
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // No transfer is on its way: whoever asked for one held the file.
        let mut shared = self.link.shared.lock_irq();
        shared.events.clear();
        self.link.open.store(false, Ordering::Release);
    }
}

/// The status of `fault`; `stopped` is why the program had the ask stopped,
/// if it did.
fn status(fault: Fault, stopped: Option<Status>) -> Status {
    match (fault, stopped) {
        (Fault::Refused, _) => Kernel::Gone.status(0),
        (Fault::Cancelled, Some(why)) => why,
        (Fault::TimedOut, _) => Kernel::TimedOut.status(0),
        (Fault::Gone, _) => FileError::NoDevice.status(0),
        (Fault::Cancelled | Fault::Failed, _) => FileError::Io.status(0),
    }
}

impl Node for Opened {
    fn access(&self) -> Access {
        ACCESS
    }

    fn stat(&self) -> Stat {
        device(self.id)
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    // The kernel's own reads and writes through the node find nothing: the
    // descriptions' are `read` and `write` below.
    fn read(&self, _offset: u64, _out: &mut dyn Out) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn write(&self, _offset: u64, _data: &dyn In) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The open file of this kind that `node` is, if it is one.
pub fn opened_of(node: &NodeRef) -> Option<&Opened> {
    radix_vfs::downcast::<Opened>(&**node)
}

/// The program that has `opened` reads one transfer into `out`: how many
/// bytes came, 0 for an empty packet.
///
/// # Errors
///
/// As radix-abi `still_image` says: invalid_argument for a buffer that no
/// packet fits in and for a security key, which is not read from, busy while
/// another transfer goes, and why the transfer failed.
pub fn read(opened: &Opened, out: &mut dyn Out) -> Result<usize, Status> {
    let most = out.len().min(opened.link.kind.transfer_max());
    let packets = most.checked_div(usize::from(opened.link.about.packet_in)).unwrap_or(0);
    let length = packets * usize::from(opened.link.about.packet_in);
    if length == 0 {
        return Err(Kernel::InvalidArgument.status(0));
    }
    opened.with_buffers(|buffers| {
        let came = opened.ask(Ask::Transfer { into_host: true }, |shared| {
            buffers.lay_out(length, &mut shared.frames);
        })?;
        buffers.copy_to(came.min(length), out).map_err(super::status)?;
        Ok(came)
    })
}

/// The program that has `opened` writes one transfer, of the first bytes of
/// `data`: how many it took.
///
/// # Errors
///
/// As [`read`]'s; invalid_argument for what is not one report of a security
/// key, and bad_address before anything is sent.
pub fn write(opened: &Opened, data: &dyn In) -> Result<usize, Status> {
    let link = &opened.link;
    if link.kind == Interface::Fido && data.len() != usize::from(link.about.packet_out) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let length = data.len().min(link.kind.transfer_max());
    if length == 0 {
        return Ok(0);
    }
    opened.with_buffers(|buffers| {
        buffers.copy_from(length, data).map_err(super::status)?;
        opened.ask(Ask::Transfer { into_host: false }, |shared| {
            buffers.lay_out(length, &mut shared.frames);
        })
    })
}

/// What a poll of `opened` finds: readable while an event waits, readable
/// and in error once the device is gone.
pub fn events(opened: &Opened) -> u16 {
    if opened.link.is_gone() {
        return poll::READABLE | poll::ERROR;
    }
    if opened.link.shared.lock_irq().events.is_empty() { 0 } else { poll::READABLE }
}

/// `control`'s requests of `opened`: `request` with its `argument` and the
/// `size` bytes at a buffer that `copy_in` reads and `copy_out` writes.
///
/// # Errors
///
/// As radix-abi `still_image` says, and the copies'; not_terminal for
/// another request.
#[inline(never)]
pub fn control(
    opened: &Opened,
    (request, argument): (u32, u64),
    size: u64,
    copy_in: impl Fn(&mut [u8]) -> Result<(), Status>,
    copy_out: impl Fn(&[u8]) -> Result<(), Status>,
) -> Result<u64, Status> {
    let invalid = || Kernel::InvalidArgument.status(0);
    let kind = opened.link.kind;
    match request {
        END_TRANSFER | SEND_REQUEST | RECEIVE_REQUEST if kind == Interface::Fido => Err(invalid()),
        CLASS_DESCRIPTOR => {
            let bytes = opened.link.descriptor.as_ref().map_or(&[][..], |bytes| &bytes[..]);
            if size < bytes.len() as u64 {
                return Err(invalid());
            }
            if !bytes.is_empty() {
                copy_out(bytes)?;
            }
            Ok(bytes.len() as u64)
        }
        ABOUT if size < StillImageAbout::SIZE as u64 => Err(invalid()),
        ABOUT => copy_out(&about(opened)).map(|()| 0),
        TAKE_EVENT => take_event(opened, size, copy_out),
        TIME_LIMIT => {
            let ms = u32::try_from(argument).map_err(|_| invalid())?;
            opened.limit_ms.store(ms, Ordering::Relaxed);
            Ok(0)
        }
        END_TRANSFER => opened.with_buffers(|_| opened.ask(Ask::Empty, |_| ())).map(|_| 0),
        CLEAR_PIPES => opened.with_buffers(|_| opened.ask(Ask::ClearPipes, |_| ())).map(|_| 0),
        SEND_REQUEST | RECEIVE_REQUEST => {
            let (number, value) = (argument as u8, argument >> 8);
            let value = u16::try_from(value).map_err(|_| invalid())?;
            if value != 0 && kind != Interface::Card {
                return Err(invalid());
            }
            let length = usize::try_from(size)
                .ok()
                .filter(|&n| n <= REQUEST_MAX as usize)
                .ok_or_else(invalid)?;
            let mut bytes = [0u8; REQUEST_MAX as usize];
            let bytes = &mut bytes[..length];
            let into_host = request == RECEIVE_REQUEST;
            if !into_host && length > 0 {
                copy_in(bytes)?;
            }
            // One goes at a time, a transfer among them.
            opened.with_buffers(|_| {
                let interface = opened.link.interface;
                let setup =
                    Setup::class_request(interface, number, value, into_host, length as u16);
                let came = opened.ask(Ask::Request(setup), |shared| {
                    shared.request[..length].copy_from_slice(bytes);
                })?;
                if into_host {
                    let came = came.min(length);
                    bytes[..came].copy_from_slice(&opened.link.shared.lock_irq().request[..came]);
                    if came > 0 {
                        copy_out(&bytes[..came])?;
                    }
                    return Ok(came as u64);
                }
                Ok(0)
            })
        }
        _ => Err(Kernel::NotTerminal.status(0)),
    }
}

/// ABOUT's answer.
fn about(opened: &Opened) -> [u8; StillImageAbout::SIZE] {
    let about = &opened.link.about;
    let mut bytes = [0u8; StillImageAbout::SIZE];
    for (at, value) in [
        (StillImageAbout::OFFSET_VENDOR, about.vendor),
        (StillImageAbout::OFFSET_PRODUCT, about.product),
        (StillImageAbout::OFFSET_PACKET_IN, about.packet_in),
        (StillImageAbout::OFFSET_PACKET_OUT, about.packet_out),
        (StillImageAbout::OFFSET_PACKET_EVENT, about.packet_event),
    ] {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// TAKE_EVENT's: the oldest packet of the interrupt pipe, to a buffer of
/// `size` bytes.
#[inline(never)]
fn take_event(
    opened: &Opened,
    size: u64,
    copy_out: impl Fn(&[u8]) -> Result<(), Status>,
) -> Result<u64, Status> {
    let mut bytes = [0u8; PACKET_MAX as usize];
    let room = usize::try_from(size).map_or(bytes.len(), |size| size.min(bytes.len()));
    let length = {
        let mut shared = opened.link.shared.lock_irq();
        let taken = shared.events.take(&mut bytes[..room]);
        if taken == Ok(0) && shared.is_gone() {
            return Err(FileError::NoDevice.status(0));
        }
        taken.map_err(|_| Kernel::MessageTooLong.status(0))?
    };
    if length == 0 {
        return Err(Kernel::WouldBlock.status(0));
    }
    // There is room for another.
    opened.link.wake();
    copy_out(&bytes[..length])?;
    Ok(length as u64)
}
