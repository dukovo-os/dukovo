// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Suspending the USB devices that nothing uses (Phase 22b, ADR 1184): what
//! the kernel setting `usb.unused` chooses.
//!
//! A device that no driver runs, such as a fingerprint reader or a
//! Bluetooth adapter, still keeps its link up and the controller at work.
//! With the setting at `suspended`, each controller's thread suspends such a device
//! as soon as it is set up, and resumes it when the setting is changed
//! back. A suspended device's port still says when it is unplugged, and its
//! descriptors are kept ([`super::shown`]), so nothing that can be asked of
//! it is missed: no program reaches a device but through a driver.
//!
//! A device that charges from the port is left alone, since a suspended
//! device has to stop: one that says that it has power of its own, and asks
//! for more than a hub's port may give ([`charges`]).
//!
//! Devices on the older controllers ([`super::legacy`]) are not suspended.

use core::sync::atomic::{AtomicBool, Ordering};

use radix_klog::{info, warn};
use radix_usb::Setup;
use radix_usb::hub::feature;

use super::controller::{Attached, Controller, Name, Why};
use super::shown::{self, Shown};
use crate::sched;

/// Whether unused devices are to be suspended.
static SUSPENDED: AtomicBool = AtomicBool::new(false);

/// How long a device has after its resume before it is spoken to (USB 2.0,
/// 7.1.7.7).
const RECOVERY_NS: u64 = 10_000_000;
/// How long a hub may take to resume the device on one of its ports, and
/// how often it is asked.
const HUB_RESUME_NS: u64 = 200_000_000;
const HUB_POLL_NS: u64 = 10_000_000;
/// The USB 3 link states that a hub's port is asked for, in the high byte
/// of the request's index beside the port (USB 3.2, 10.16.2.10).
const HUB_LINK_UP: u16 = 0;
const HUB_LINK_SUSPENDED: u16 = 3 << 8;

/// bmAttributes: the device has power of its own.
const SELF_POWERED: u8 = 1 << 6;
/// The most that a device without power of its own may draw from a hub that
/// has none either.
const HUB_PORT_MA: u16 = 100;

/// Whether unused devices are suspended.
pub fn suspended() -> bool {
    SUSPENDED.load(Ordering::Relaxed)
}

/// Has every controller's thread suspend the devices that nothing uses, or
/// resume them.
pub fn set_suspended(suspended: bool) {
    if SUSPENDED.swap(suspended, Ordering::Relaxed) != suspended {
        super::wake_threads();
    }
}

/// Whether the device charges a battery from its port: a phone does, and a
/// laptop's own webcam or Bluetooth adapter does not.
fn charges(shown: &Shown) -> bool {
    shown.attributes & SELF_POWERED != 0 && shown.max_power_ma > HUB_PORT_MA
}

impl Attached {
    /// Whether a driver runs any part of it.
    fn is_used(&self) -> bool {
        self.hub.is_some()
            || !self.hids.is_empty()
            || self.storage.is_some()
            || !self.serials.is_empty()
            || self.ethernet.is_some()
            || self.audio.is_some()
            || self.carried.iter().any(Option::is_some)
    }
}

impl Controller {
    /// Suspends the devices that nothing uses, or resumes them, as the
    /// setting says; says whether there was one to change.
    pub(super) fn unused(&mut self) -> bool {
        let wanted = suspended();
        let mut changed = false;
        for at in 0..self.devices.len() {
            let device = &self.devices[at];
            if device.suspended == wanted || device.is_used() {
                continue;
            }
            // Set even if it fails or is not to be done, so that each
            // change of the setting tries it once.
            self.devices[at].suspended = wanted;
            changed = true;
            self.change(at, wanted);
        }
        changed
    }

    /// Suspends the unused device at `at` in the list, or resumes it.
    #[inline(never)]
    fn change(&mut self, at: usize, suspend: bool) {
        let path = self.devices[at].path;
        let Some(shown) = shown::of(self.bus, path) else { return };
        if charges(&shown) {
            return;
        }
        let device = Name(self.bus, path);
        let name = self.devices[at].name.clone();
        match if suspend { self.suspend(at) } else { self.resume(at) } {
            Ok(()) => {
                shown::set_suspended(self.bus, path, suspend);
                let now = if suspend { "is suspended: nothing uses it" } else { "is resumed" };
                info!("USB: {device}: {name} {now}");
            }
            Err(why) => {
                let what = if suspend { "suspended" } else { "resumed" };
                warn!("USB: {device}: {name} could not be {what}: {why}");
            }
        }
    }

    fn suspend(&mut self, at: usize) -> Result<(), Why> {
        let device = &mut self.devices[at];
        let path = device.path;
        device.device.stop_endpoints(&mut self.xhci, &mut self.host)?;
        let Some((slot, port, usb3)) = self.hub_of(at) else {
            self.xhci.suspend_port(path.root_port);
            return Ok(());
        };
        if usb3 {
            self.hub_link(slot, port, HUB_LINK_SUSPENDED)
        } else {
            self.hub_out(slot, Setup::set_port_feature(port, feature::PORT_SUSPEND))
        }
    }

    fn resume(&mut self, at: usize) -> Result<(), Why> {
        let path = self.devices[at].path;
        let resumed = match self.hub_of(at) {
            None => self.xhci.resume_port(path.root_port, &mut self.host),
            Some((slot, port, usb3)) => {
                if usb3 {
                    self.hub_link(slot, port, HUB_LINK_UP)?;
                } else {
                    self.hub_out(slot, Setup::clear_port_feature(port, feature::PORT_SUSPEND))?;
                }
                self.wait_for_hub(slot, port, usb3)?
            }
        };
        if !resumed {
            return Err(Why::Device("its port did not wake"));
        }
        sched::sleep_ns(RECOVERY_NS);
        Ok(())
    }

    /// Waits until the hub in slot `slot` has resumed the device on its
    /// port `port`; false if it does not.
    fn wait_for_hub(&mut self, slot: u8, port: u8, usb3: bool) -> Result<bool, Why> {
        let deadline = sched::now_ns() + HUB_RESUME_NS;
        loop {
            sched::sleep_ns(HUB_POLL_NS);
            let status = self.port_status(slot, port, usb3)?;
            if !status.connected() {
                return Ok(false);
            }
            if !status.suspended() {
                return Ok(true);
            }
            if sched::now_ns() >= deadline {
                return Ok(false);
            }
        }
    }

    /// Asks the USB 3 hub in slot `slot` for link state `state` on its port
    /// `port`.
    fn hub_link(&mut self, slot: u8, port: u8, state: u16) -> Result<(), Why> {
        let mut setup = Setup::set_port_feature(port, feature::PORT_LINK_STATE);
        setup.index |= state;
        self.hub_out(slot, setup)
    }

    /// The hub that the device at `at` in the list is on: its slot, the
    /// port of it, and whether it is a USB 3 hub; `None` for a device on a
    /// root port.
    fn hub_of(&self, at: usize) -> Option<(u8, u8, bool)> {
        let path = self.devices[at].path;
        self.devices.iter().find_map(|device| {
            let hub = device.hub.as_ref()?;
            let port = (1..=radix_usb::hub::MAX_PORTS)
                .find(|&port| device.path.child(port) == Some(path))?;
            Some((device.device.slot(), port, hub.usb3))
        })
    }
}
