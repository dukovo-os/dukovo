// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The image handle, the system table and the proof that boot services
//! are running, with what every other module needs to reach them.
//!
//! The firmware gives an image its handle and the system table once, at
//! the entry point; [`start`] keeps both. [`Firmware`] is the token for
//! "boot services are running": [`boot`] and the functions around it take
//! `&Firmware`, so a service cannot be called after
//! [`Firmware::exit_boot_services`] consumed it. Only the global allocator,
//! the panic handler and [`Handoff`](crate::handoff::Handoff)'s drop have
//! no token to hold; they ask [`active_boot_services`], which is empty
//! once boot services have ended.

use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::{self, NonNull};
use core::sync::atomic::{AtomicPtr, Ordering};

use r_efi::base::{Boolean, Guid, Status};
use r_efi::system::{
    BootServices, OPEN_PROTOCOL_GET_PROTOCOL, OPEN_PROTOCOL_TEST_PROTOCOL, RuntimeServices,
    SystemTable,
};

use crate::Result;
use crate::memory::MemoryMap;

/// The image's own handle, from the entry point.
static IMAGE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// The system table, from the entry point.
static SYSTEM_TABLE: AtomicPtr<SystemTable> = AtomicPtr::new(ptr::null_mut());

/// The boot services table; null once boot services have ended, which is
/// how the allocator and the panic handler tell.
static BOOT_SERVICES: AtomicPtr<BootServices> = AtomicPtr::new(ptr::null_mut());

/// An object the firmware keeps in its handle database: an image, a
/// device, a partition. The firmware owns every handle; this one is a name
/// for it, valid while boot services run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(*mut c_void);

impl Handle {
    /// The handle the firmware gave, or none for a null pointer (the
    /// firmware leaves a handle null where an object has none).
    pub(crate) fn from_raw(raw: *mut c_void) -> Option<Handle> {
        if raw.is_null() { None } else { Some(Handle(raw)) }
    }

    /// The pointer the firmware knows the handle by.
    pub(crate) fn as_raw(self) -> *mut c_void {
        self.0
    }
}

/// The proof that boot services are running. Every function that needs
/// them takes `&Firmware`, and the objects they give back borrow it, so
/// none can outlive [`Firmware::exit_boot_services`], which consumes it.
pub struct Firmware(());

/// The proof that boot services have ended: the firmware's runtime
/// services remain, and nothing else. [`Handoff::enter`] takes it, so the
/// kernel cannot be started with boot services still running.
///
/// [`Handoff::enter`]: crate::handoff::Handoff::enter
pub struct Runtime(());

/// Why the firmware did not end boot services; the [`Firmware`] comes back
/// in both cases, since boot services still run.
pub enum ExitError {
    /// The memory map changed after the key in `map` was read (the
    /// firmware answered `EFI_INVALID_PARAMETER`). Read the map again and
    /// retry; the stub does so once (design 3.4, step 8).
    StaleMapKey(Firmware),
    /// The firmware refused for another reason, which is its status.
    Refused(Firmware, Status),
}

impl Firmware {
    /// Ends boot services with the key of `map`, which must be the map
    /// read last, with nothing allocated or printed since.
    ///
    /// # Errors
    ///
    /// [`ExitError::StaleMapKey`] when the map is out of date, and
    /// [`ExitError::Refused`] for any other refusal.
    pub fn exit_boot_services(self, map: &MemoryMap<'_>) -> Result<Runtime, ExitError> {
        let image = IMAGE.load(Ordering::Relaxed);
        let boot = boot(&self);
        // SAFETY: the firmware's own ExitBootServices, called with this
        // image's handle and the key of the latest GetMemoryMap.
        let status = unsafe { (boot.exit_boot_services)(image, map.key()) };
        if status == Status::INVALID_PARAMETER {
            return Err(ExitError::StaleMapKey(self));
        }
        if status.is_error() {
            return Err(ExitError::Refused(self, status));
        }
        BOOT_SERVICES.store(ptr::null_mut(), Ordering::Relaxed);
        Ok(Runtime(()))
    }
}

/// Keeps the image handle and the system table and runs `main`; what
/// [`entry!`](crate::entry) calls.
///
/// # Safety
///
/// `image` and `table` are the image handle and the system table the
/// firmware gave this image's entry point, and the caller is that entry
/// point, called once.
#[doc(hidden)]
pub unsafe fn start(
    image: *mut c_void,
    table: *mut SystemTable,
    main: fn(Firmware) -> Status,
) -> Status {
    IMAGE.store(image, Ordering::Relaxed);
    SYSTEM_TABLE.store(table, Ordering::Relaxed);
    // SAFETY: the system table is valid while the image runs, and its boot
    // services pointer is set until boot services end.
    let services = unsafe { (*table).boot_services };
    BOOT_SERVICES.store(services, Ordering::Relaxed);
    main(Firmware(()))
}

/// The boot services, for as long as the borrow of the token lasts.
pub(crate) fn boot(_: &Firmware) -> &BootServices {
    // SAFETY: the pointer was set from the firmware's table in `start` and
    // is cleared only by `exit_boot_services`, which needs the token by
    // value, so none is borrowed while it is.
    unsafe { &*BOOT_SERVICES.load(Ordering::Relaxed) }
}

/// The boot services if they still run, for the code that has no token to
/// hold: the allocator, the panic handler and the hand-off's drop.
pub(crate) fn active_boot_services() -> Option<&'static BootServices> {
    // SAFETY: the pointer is the firmware's boot services table, which the
    // firmware keeps until ExitBootServices; `exit_boot_services` clears
    // the pointer first, and nothing runs in between (one thread).
    unsafe { BOOT_SERVICES.load(Ordering::Relaxed).as_ref() }
}

/// The system table, for as long as the borrow of the token lasts.
pub(crate) fn system_table(_: &Firmware) -> &SystemTable {
    // SAFETY: the firmware's system table lives as long as the image runs.
    unsafe { &*SYSTEM_TABLE.load(Ordering::Relaxed) }
}

/// The system table while boot services run, for the code that has no
/// token to hold: the panic handler writes to the console through it.
pub(crate) fn running_system_table() -> Option<&'static SystemTable> {
    active_boot_services()?;
    // SAFETY: the system table lives as long as the image runs.
    unsafe { SYSTEM_TABLE.load(Ordering::Relaxed).as_ref() }
}

/// The system table's address, the number the kernel is told it by.
pub(crate) fn system_table_address() -> usize {
    SYSTEM_TABLE.load(Ordering::Relaxed).addr()
}

/// The runtime services, for as long as the borrow of the token lasts.
pub(crate) fn runtime(firmware: &Firmware) -> &RuntimeServices {
    // SAFETY: the system table, and the runtime services it points to, live
    // as long as the image runs.
    unsafe { &*system_table(firmware).runtime_services }
}

/// The firmware's runtime services, which stay after boot services end;
/// none before the entry point has run.
pub(crate) fn runtime_services() -> Option<&'static RuntimeServices> {
    // SAFETY: the system table lives as long as the image runs, and so
    // do the runtime services it points to.
    let table = unsafe { SYSTEM_TABLE.load(Ordering::Relaxed).as_ref()? };
    // SAFETY: as above.
    unsafe { table.runtime_services.as_ref() }
}

/// The firmware's own image handle.
pub(crate) fn image_handle() -> Handle {
    Handle(IMAGE.load(Ordering::Relaxed))
}

/// `Ok` for a success or a warning, which the specification counts as one.
pub(crate) fn check(status: Status) -> Result<()> {
    if status.is_error() { Err(status) } else { Ok(()) }
}

/// The text as UTF-16 with a terminating NUL, the form every string
/// argument of the firmware takes.
pub(crate) fn utf16z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(core::iter::once(0)).collect()
}

/// The interface of protocol `guid` on `handle`, if the handle offers it.
/// The firmware keeps it until boot services end.
pub(crate) fn open_protocol<P>(
    firmware: &Firmware,
    handle: Handle,
    guid: &Guid,
) -> Result<NonNull<P>> {
    let mut interface: *mut c_void = ptr::null_mut();
    // SAFETY: OpenProtocol writes the interface pointer into `interface`;
    // GET_PROTOCOL opens nothing that needs closing, and the agent is this
    // image's handle.
    let status = unsafe {
        (boot(firmware).open_protocol)(
            handle.as_raw(),
            ptr::from_ref(guid).cast_mut(),
            &raw mut interface,
            image_handle().as_raw(),
            ptr::null_mut(),
            OPEN_PROTOCOL_GET_PROTOCOL,
        )
    };
    check(status)?;
    NonNull::new(interface.cast()).ok_or(Status::NOT_FOUND)
}

/// Whether `handle` offers protocol `guid`, which may be a tag with no
/// interface, as the Console Out Device protocol is.
pub(crate) fn offers(firmware: &Firmware, handle: Handle, guid: &Guid) -> bool {
    // SAFETY: with TEST_PROTOCOL, OpenProtocol only says whether the
    // handle offers the protocol, and writes no interface.
    let status = unsafe {
        (boot(firmware).open_protocol)(
            handle.as_raw(),
            ptr::from_ref(guid).cast_mut(),
            ptr::null_mut(),
            image_handle().as_raw(),
            ptr::null_mut(),
            OPEN_PROTOCOL_TEST_PROTOCOL,
        )
    };
    status == Status::SUCCESS
}

/// The first interface of protocol `guid` that any handle offers.
pub(crate) fn locate_protocol<P>(firmware: &Firmware, guid: &Guid) -> Result<NonNull<P>> {
    let mut interface: *mut c_void = ptr::null_mut();
    // SAFETY: LocateProtocol writes the interface pointer into `interface`
    // and takes no registration key.
    let status = unsafe {
        (boot(firmware).locate_protocol)(
            ptr::from_ref(guid).cast_mut(),
            ptr::null_mut(),
            &raw mut interface,
        )
    };
    check(status)?;
    NonNull::new(interface.cast()).ok_or(Status::NOT_FOUND)
}

/// Every handle that offers protocol `guid`; none is an `Ok` empty list.
pub(crate) fn locate_handles(firmware: &Firmware, guid: &Guid) -> Result<Vec<Handle>> {
    let mut count = 0;
    let mut buffer: *mut r_efi::base::Handle = ptr::null_mut();
    // SAFETY: LocateHandleBuffer writes the count and a pool buffer of that
    // many handles, or nothing when it fails.
    let status = unsafe {
        (boot(firmware).locate_handle_buffer)(
            r_efi::system::BY_PROTOCOL,
            ptr::from_ref(guid).cast_mut(),
            ptr::null_mut(),
            &raw mut count,
            &raw mut buffer,
        )
    };
    if status == Status::NOT_FOUND {
        return Ok(Vec::new());
    }
    check(status)?;
    // SAFETY: on success `buffer` holds `count` handles, until it is freed.
    let raw = unsafe { core::slice::from_raw_parts(buffer, count) };
    let handles = raw.iter().filter_map(|&handle| Handle::from_raw(handle)).collect();
    free_pool(firmware, buffer.cast());
    Ok(handles)
}

/// Asks the firmware to start every driver that can manage `handle`, then
/// every driver on the handles those make, down to the last (UEFI 2.10,
/// 7.3, `ConnectController` with `Recursive`). A driver that will not
/// start leaves its handle as it was: the caller finds less, not an error.
pub(crate) fn connect(firmware: &Firmware, handle: Handle) {
    // SAFETY: ConnectController takes the handle, no list of drivers and no
    // remaining path; it writes nothing the program owns.
    let _ = unsafe {
        (boot(firmware).connect_controller)(
            handle.as_raw(),
            ptr::null_mut(),
            ptr::null_mut(),
            Boolean::TRUE,
        )
    };
}

/// Gives a pool buffer the firmware allocated for the program back.
pub(crate) fn free_pool(firmware: &Firmware, buffer: *mut c_void) {
    // A pool buffer that cannot be freed stays allocated until the
    // kernel starts; there is nothing the caller could do about it.
    // SAFETY: `buffer` came from the firmware's pool and is not used again.
    let _ = unsafe { (boot(firmware).free_pool)(buffer) };
}
