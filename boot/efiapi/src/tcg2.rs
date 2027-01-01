// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Measurements into the TPM: the TCG2 protocol and the final events table
//! (TCG EFI Protocol Specification, family 2.0).
//!
//! [`measure`] extends a register and logs the event. [`event_log`] copies
//! the firmware's log, which the stub hands to the kernel. Events logged
//! after the first `GetEventLog` call, such as the end of boot services, are
//! not in what it returns from then on; the firmware also keeps them in a
//! configuration table, which [`FinalEvents`] appends to the copy once boot
//! services have ended. The parsing is `measured::log`'s.
//!
//! A register that does not hold what `tpm log` replays points at an event
//! that did not reach the copy. The QEMU boot test `tpm` checks the log
//! against the chip.

use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::{self, NonNull};
use core::slice;

use measured::log::{self, Sizes};
use r_efi::base::{Boolean, Guid, Status};

use crate::acpi;
use crate::firmware::{check, locate_protocol};
use crate::memory::{MemoryType, PAGE_SIZE, Pages, Placement, allocate_pages};
use crate::{Firmware, Result, Runtime};

/// `EFI_TCG2_PROTOCOL_GUID`: 607f766c-7455-42be-930b-e4d76db2720f.
const PROTOCOL_GUID: Guid = Guid::from_fields(
    0x607f_766c,
    0x7455,
    0x42be,
    0x93,
    0x0b,
    &[0xe4, 0xd7, 0x6d, 0xb2, 0x72, 0x0f],
);

/// `EFI_TCG2_FINAL_EVENTS_TABLE_GUID`: 1e2ed096-30e2-4254-bd89-863bbef82325.
const FINAL_EVENTS_GUID: Guid = Guid::from_fields(
    0x1e2e_d096,
    0x30e2,
    0x4254,
    0xbd,
    0x89,
    &[0x86, 0x3b, 0xbe, 0xf8, 0x23, 0x25],
);

/// `EFI_TCG2_EVENT_LOG_FORMAT_TCG_2`, the crypto-agile log.
const FORMAT_TCG_2: u32 = 2;

/// `EFI_TCG2_EVENT_HEADER`'s size and version. The structure is packed: the
/// size, the version, the register and the event type, in 14 bytes.
const EVENT_HEADER_SIZE: u32 = 14;
const EVENT_HEADER_VERSION: u16 = 1;

/// The log's header event up to its data, whose length is its last word.
const LOG_HEADER_FIXED: usize = 32;

/// Bounds on what the firmware says, so that a wrong address or length
/// cannot make a copy of memory without end.
const MAX_LOG_HEADER_DATA: usize = 4096;
const MAX_LOG: usize = 16 << 20;

/// The room the copy has for the events appended after boot services end,
/// and for a log the firmware says it could not hold whole.
const ROOM: usize = 64 << 10;
const ROOM_TRUNCATED: usize = 16 << 10;

/// The final events table's header: `Version` and `NumberOfEvents`, both 64
/// bits.
const FINAL_EVENTS_COUNT: usize = 8;
const FINAL_EVENTS_FIRST: usize = 16;

/// `EFI_TCG2_BOOT_SERVICE_CAPABILITY`, whose layout is the C one.
#[repr(C)]
#[derive(Default)]
struct Capability {
    size: u8,
    structure_version: [u8; 2],
    protocol_version: [u8; 2],
    hash_algorithm_bitmap: u32,
    supported_event_logs: u32,
    tpm_present: u8,
    max_command_size: u16,
    max_response_size: u16,
    manufacturer_id: u32,
    number_of_pcr_banks: u32,
    active_pcr_banks: u32,
}

const _: () = assert!(size_of::<Capability>() == 36);

/// The protocol's first three calls; the others are not used.
#[repr(C)]
struct Protocol {
    get_capability: unsafe extern "efiapi" fn(*mut Protocol, *mut Capability) -> Status,
    get_event_log:
        unsafe extern "efiapi" fn(*mut Protocol, u32, *mut u64, *mut u64, *mut Boolean) -> Status,
    hash_log_extend_event:
        unsafe extern "efiapi" fn(*mut Protocol, u64, u64, u64, *mut c_void) -> Status,
}

/// The protocol of a firmware that has a TPM to measure into.
fn protocol(firmware: &Firmware) -> Option<NonNull<Protocol>> {
    let protocol = locate_protocol::<Protocol>(firmware, &PROTOCOL_GUID).ok()?;
    let mut capability = Capability { size: 36, ..Capability::default() };
    // SAFETY: `protocol` is the firmware's interface, and GetCapability
    // writes at most the `size` bytes of `capability`.
    let status =
        unsafe { ((*protocol.as_ptr()).get_capability)(protocol.as_ptr(), &raw mut capability) };
    (!status.is_error() && capability.tpm_present != 0).then_some(protocol)
}

/// Whether the firmware can measure: it has the protocol and a TPM 2.0.
pub fn present(firmware: &Firmware) -> bool {
    protocol(firmware).is_some()
}

/// Extends the register `pcr` with the digest of `data` in every bank, and
/// logs an event of type `kind` with `event` as its data
/// (`HashLogExtendEvent`).
///
/// # Errors
///
/// `EFI_UNSUPPORTED` with no TPM, and the firmware's status otherwise:
/// `EFI_VOLUME_FULL` when the register was extended and the log is full.
pub fn measure(firmware: &Firmware, pcr: u32, kind: u32, data: &[u8], event: &[u8]) -> Result<()> {
    let protocol = protocol(firmware).ok_or(Status::UNSUPPORTED)?;
    let mut request = request(pcr, kind, event)?;
    // SAFETY: HashLogExtendEvent reads `data.len()` bytes at the data's
    // address, which is its physical address since the firmware's memory is
    // identity mapped, and the `EFI_TCG2_EVENT` in `request`, whose `Size`
    // is the buffer's length. It writes to neither.
    let status = unsafe {
        ((*protocol.as_ptr()).hash_log_extend_event)(
            protocol.as_ptr(),
            0,
            data.as_ptr().expose_provenance() as u64,
            data.len() as u64,
            request.as_mut_ptr().cast(),
        )
    };
    check(status)
}

/// The bytes of an `EFI_TCG2_EVENT`: its whole size, the header and the data,
/// with no padding.
fn request(pcr: u32, kind: u32, event: &[u8]) -> Result<Vec<u8>> {
    let size = 4 + EVENT_HEADER_SIZE as usize + event.len();
    let whole = u32::try_from(size).map_err(|_| Status::BAD_BUFFER_SIZE)?;
    let mut request = Vec::new();
    request.try_reserve_exact(size).map_err(|_| Status::OUT_OF_RESOURCES)?;
    request.extend_from_slice(&whole.to_le_bytes());
    request.extend_from_slice(&EVENT_HEADER_SIZE.to_le_bytes());
    request.extend_from_slice(&EVENT_HEADER_VERSION.to_le_bytes());
    request.extend_from_slice(&pcr.to_le_bytes());
    request.extend_from_slice(&kind.to_le_bytes());
    request.extend_from_slice(event);
    Ok(request)
}

/// A copy of the firmware's event log, in pages below 4 GiB with room for
/// the events that are still to come.
pub struct LogCopy<'fw> {
    /// The pages: the log, then the room, which is zero.
    pub pages: Pages<'fw>,
    /// The log's length.
    pub len: usize,
    /// What appends the later events.
    pub final_events: FinalEvents,
}

/// The final events table as it was when the log was copied.
#[derive(Clone, Copy, Debug)]
pub struct FinalEvents {
    /// The table, when the firmware has one.
    table: Option<NonNull<u8>>,
    /// How many of its events the copy holds already.
    copied: usize,
    sizes: Sizes,
}

/// The firmware's log, copied (`GetEventLog`); none with no TPM or no log in
/// the crypto-agile form, or no memory for the copy.
pub fn event_log(firmware: &Firmware) -> Option<LogCopy<'_>> {
    let protocol = protocol(firmware)?;
    let (mut first, mut last, mut truncated) = (0u64, 0u64, Boolean::FALSE);
    // SAFETY: GetEventLog writes the two addresses and the flag.
    let status = unsafe {
        ((*protocol.as_ptr()).get_event_log)(
            protocol.as_ptr(),
            FORMAT_TCG_2,
            &raw mut first,
            &raw mut last,
            &raw mut truncated,
        )
    };
    if status.is_error() || first == 0 {
        return None;
    }
    let table =
        acpi::find(firmware, &FINAL_EVENTS_GUID).and_then(|table| NonNull::new(table.cast_mut()));
    // Read right after the first GetEventLog: what the table holds now, the
    // log holds too.
    let copied = table.map_or(0, final_count);

    let (sizes, len) = log_extent(first, last)?;
    let room = if bool::from(truncated) { ROOM_TRUNCATED } else { ROOM };
    let mut pages = allocate_pages(
        firmware,
        (len + room).div_ceil(PAGE_SIZE),
        MemoryType::LOADER_DATA,
        Placement::Below(0xFFFF_FFFF),
    )
    .ok()?;
    pages.bytes_mut()[..len].copy_from_slice(firmware_bytes(first, len)?);
    Some(LogCopy { pages, len, final_events: FinalEvents { table, copied, sizes } })
}

/// The digest sizes of the log from `first` and its length up to the end of
/// the entry at `last`, which the firmware does not say.
fn log_extent(first: u64, last: u64) -> Option<(Sizes, usize)> {
    let fixed = firmware_bytes(first, LOG_HEADER_FIXED)?;
    let data = u32::from_le_bytes(fixed[28..].try_into().ok()?) as usize;
    if data > MAX_LOG_HEADER_DATA {
        return None;
    }
    let (sizes, header) = Sizes::of(firmware_bytes(first, LOG_HEADER_FIXED + data)?).ok()?;
    // A log with no event yet has its header as its last entry.
    if last == first {
        return Some((sizes, header));
    }
    let before = usize::try_from(last.checked_sub(first)?).ok().filter(|&len| len < MAX_LOG)?;
    let start = with_address(last)?;
    // SAFETY: `last` is the address of the log's last entry, which is whole,
    // and `event_len` asks for no byte beyond it.
    let entry = sizes.event_len(|n| unsafe { slice::from_raw_parts(start.as_ptr(), n) })?;
    Some((sizes, before + entry))
}

/// The pointer for a physical address the firmware gave; none for zero.
fn with_address(address: u64) -> Option<NonNull<u8>> {
    let address = usize::try_from(address).ok()?;
    NonNull::new(ptr::with_exposed_provenance_mut(address))
}

/// `len` bytes of the firmware's log at `address`.
fn firmware_bytes<'a>(address: u64, len: usize) -> Option<&'a [u8]> {
    let start = with_address(address)?;
    // SAFETY: the caller asks only for bytes of the log `GetEventLog` gave,
    // which the firmware keeps, identity mapped, and does not move.
    Some(unsafe { slice::from_raw_parts(start.as_ptr(), len) })
}

/// `NumberOfEvents` of the final events table.
fn final_count(table: NonNull<u8>) -> usize {
    // SAFETY: the configuration table the firmware lists under the GUID
    // starts with two 64-bit words, and stays after boot services end.
    let count = unsafe { table.add(FINAL_EVENTS_COUNT).cast::<u64>().read_unaligned() };
    usize::try_from(count).unwrap_or(usize::MAX)
}

impl FinalEvents {
    /// Appends to the log in `room[..filled]` the events the firmware logged
    /// after the copy, and returns the log's new length. Nothing is
    /// allocated: this runs after boot services have ended, which `Runtime`
    /// proves, so the table no longer changes.
    pub fn append(&self, _: &Runtime, room: &mut [u8], filled: usize) -> usize {
        let Some(table) = self.table else {
            return filled;
        };
        let mut left = final_count(table);
        // SAFETY: the entries start after the table's two words.
        let mut next = unsafe { table.add(FINAL_EVENTS_FIRST) };
        let sizes = self.sizes;
        let entries = core::iter::from_fn(move || {
            left = left.checked_sub(1)?;
            let start = next;
            // SAFETY: the table holds `NumberOfEvents` whole entries, one
            // after the other, and `event_len` asks for no byte beyond the
            // one it is measuring.
            let len = sizes.event_len(|n| unsafe { slice::from_raw_parts(start.as_ptr(), n) })?;
            // SAFETY: as above: the next entry, or the table's end, is `len`
            // bytes on.
            next = unsafe { start.add(len) };
            // SAFETY: the `len` bytes at `start` are the entry just measured.
            Some(unsafe { slice::from_raw_parts(start.as_ptr(), len) })
        });
        log::after(room, filled, entries, self.copied)
    }
}
