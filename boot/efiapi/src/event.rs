// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Events, timers and `Stall` (UEFI 2.10, 7.1).
//!
//! The boot manager never spins on a clock: it waits on a keyboard event
//! and a timer together with [`wait_for_event`], which sleeps in the
//! firmware until one is signaled. A timer is an [`Event`] the firmware
//! signals after a delay, once or repeatedly; it is closed when dropped. The
//! keyboard's event ([`Keyboard::event`](crate::input::Keyboard::event))
//! belongs to the firmware, so dropping it closes nothing.

use core::ffi::c_void;
use core::ptr;
use core::time::Duration;

use r_efi::base::Status;
use r_efi::system::{EVT_TIMER, TIMER_PERIODIC, TIMER_RELATIVE, TPL_CALLBACK};

use crate::firmware::{boot, check};
use crate::{Firmware, Result};

/// The most events one [`wait_for_event`] takes.
const MAX_WAITED: usize = 8;

/// The firmware's unit of time for timers: 100 ns.
const TICK_NANOSECONDS: u128 = 100;

/// An event: a timer that this value created, or the firmware's own event
/// for a device (a key waiting).
pub struct Event<'fw> {
    raw: *mut c_void,
    owned: bool,
    firmware: &'fw Firmware,
}

impl<'fw> Event<'fw> {
    /// A timer that is signaled once, `delay` from now. [`Event::restart`]
    /// sets it again.
    ///
    /// # Errors
    ///
    /// The firmware's status, `EFI_OUT_OF_RESOURCES` when it has no event
    /// to give.
    pub fn one_shot(firmware: &'fw Firmware, delay: Duration) -> Result<Event<'fw>> {
        let event = Event::timer(firmware)?;
        event.set_timer(TIMER_RELATIVE, delay)?;
        Ok(event)
    }

    /// A timer that is signaled every `interval`.
    ///
    /// # Errors
    ///
    /// As [`Event::one_shot`].
    pub fn periodic(firmware: &'fw Firmware, interval: Duration) -> Result<Event<'fw>> {
        let event = Event::timer(firmware)?;
        event.set_timer(TIMER_PERIODIC, interval)?;
        Ok(event)
    }

    /// An event the firmware owns, which stays open when this value goes.
    pub(crate) fn borrowed(firmware: &'fw Firmware, raw: *mut c_void) -> Event<'fw> {
        Event { raw, owned: false, firmware }
    }

    /// A timer event that is not set.
    fn timer(firmware: &'fw Firmware) -> Result<Event<'fw>> {
        let mut raw = ptr::null_mut();
        // SAFETY: CreateEvent writes the new event into `raw`; a timer
        // event needs no notification function or context.
        let status = unsafe {
            (boot(firmware).create_event)(
                EVT_TIMER,
                TPL_CALLBACK,
                None,
                ptr::null_mut(),
                &raw mut raw,
            )
        };
        check(status)?;
        Ok(Event { raw, owned: true, firmware })
    }

    /// Sets the timer to be signaled `delay` from now, once.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn restart(&self, delay: Duration) -> Result<()> {
        self.set_timer(TIMER_RELATIVE, delay)
    }

    /// Arms the timer to the mode and the time `SetTimer` takes.
    fn set_timer(&self, mode: u32, time: Duration) -> Result<()> {
        let ticks = u64::try_from(time.as_nanos() / TICK_NANOSECONDS).unwrap_or(u64::MAX);
        // SAFETY: `raw` is an event this value holds open.
        let status = unsafe { (boot(self.firmware).set_timer)(self.raw, mode, ticks) };
        check(status)
    }

    /// Whether the event is signaled now; a signaled timer is cleared by
    /// the question, so it answers true once for each time it fires.
    ///
    /// # Errors
    ///
    /// The firmware's status, other than `EFI_NOT_READY`, which is the
    /// answer "not yet".
    pub fn is_signaled(&self) -> Result<bool> {
        // SAFETY: `raw` is an event this value holds open.
        let status = unsafe { (boot(self.firmware).check_event)(self.raw) };
        if status == Status::NOT_READY {
            return Ok(false);
        }
        check(status)?;
        Ok(true)
    }
}

impl Drop for Event<'_> {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }
        // An event that cannot be closed stays until the kernel starts; a
        // drop has no way to say so.
        // SAFETY: `raw` is an event this value created and closes once.
        let _ = unsafe { (boot(self.firmware).close_event)(self.raw) };
    }
}

/// Waits until one of `events` is signaled, and says which: its index in
/// the slice.
///
/// # Errors
///
/// `EFI_INVALID_PARAMETER` for no events or more than eight, or the
/// firmware's status.
pub fn wait_for_event(firmware: &Firmware, events: &[&Event<'_>]) -> Result<usize> {
    if events.is_empty() || events.len() > MAX_WAITED {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut raw = [ptr::null_mut(); MAX_WAITED];
    for (slot, event) in raw.iter_mut().zip(events) {
        *slot = event.raw;
    }
    let mut index = 0;
    // SAFETY: WaitForEvent reads `events.len()` event pointers from `raw`,
    // each an open event, and writes the index of the signaled one.
    let status =
        unsafe { (boot(firmware).wait_for_event)(events.len(), raw.as_mut_ptr(), &raw mut index) };
    check(status)?;
    Ok(index)
}

/// Waits `microseconds` in the firmware, which may round up.
///
/// # Errors
///
/// The firmware's status.
pub fn stall(firmware: &Firmware, microseconds: usize) -> Result<()> {
    // SAFETY: Stall takes a number of microseconds and nothing else.
    let status = unsafe { (boot(firmware).stall)(microseconds) };
    check(status)
}
