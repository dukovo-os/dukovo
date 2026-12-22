// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The jacks of the machine's cards (ADR 0678): the module in a cage, which
//! is read when somebody asks and tended for its driver, and the lights,
//! which blink for a while so that a person at the rack finds the port.
//!
//! A jack has a lock of its own, which nothing that sends or receives takes:
//! a module takes tens of milliseconds to read.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use radix_klog::info;
use radix_mm::{Kmalloc, bytes};
use radix_nic::{Error, Filtered, Light, MODULE, Receive, read_module};
use radix_sync::Mutex;

use super::{Card, Interface, delay, kmalloc};
use crate::sched;

/// How long the lights are on, and then off, as they blink.
const HALF_NS: u64 = 250_000_000;
/// How often a cage is seen to.
const TEND_NS: u64 = 1_000_000_000;

/// A card's jack.
pub struct Jack {
    driver: Mutex<Box<dyn radix_nic::Jack, Kmalloc>>,
    /// Whether modules go in it.
    is_cage: bool,
    /// Whether it has something to be tended.
    tends: bool,
    /// Whether its lights can be told what to show.
    has_lights: bool,
    /// Until when its lights blink: 0 if they do not.
    until: AtomicU64,
    /// When they change next.
    next: AtomicU64,
    /// When the cage is seen to next.
    tend_at: AtomicU64,
}

impl Jack {
    /// The jack of a card, by its driver's `jack`: `None` without the memory
    /// for it.
    pub fn new(mut jack: impl radix_nic::Jack + 'static) -> Option<Jack> {
        let (is_cage, tends) = (jack.is_cage(), jack.tends());
        let has_lights = jack.light(Light::Usual).is_ok();
        let driver: Box<dyn radix_nic::Jack, Kmalloc> = Box::try_new_in(jack, kmalloc()).ok()?;
        let (until, next, tend_at) = Default::default();
        Some(Jack { driver: Mutex::new(driver), is_cage, tends, has_lights, until, next, tend_at })
    }

    /// Whether modules go in it, which [`Jack::module`] reads.
    pub fn is_cage(&self) -> bool {
        self.is_cage
    }

    /// Whether its lights blink when told ([`Interface::blink`]).
    pub fn has_lights(&self) -> bool {
        self.has_lights
    }

    /// What the module in it says of itself, as [`read_module`] has it:
    /// empty if there is none.
    ///
    /// # Errors
    ///
    /// As the driver says, or NoMemory.
    pub fn module(&self) -> Result<Vec<u8, Kmalloc>, Error> {
        let mut memory = [0; MODULE];
        let len = read_module(&mut **self.driver.lock(), &mut memory, &mut |us| delay(us))?;
        let mut module = Vec::new_in(kmalloc());
        bytes::extend(&mut module, &memory[..len]).map_err(|_| Error::NoMemory)?;
        Ok(module)
    }
}

impl Interface {
    /// Has the lights of its card blink for `seconds`, or no longer for 0.
    ///
    /// # Errors
    ///
    /// Unsupported if they cannot be told to.
    pub fn blink(&self, seconds: u32) -> Result<(), Error> {
        let jack = self.jack.get().ok_or(Error::Unsupported("its lights"))?;
        jack.driver.lock().light(if seconds > 0 { Light::On } else { Light::Usual })?;
        let now = sched::now_ns();
        jack.next.store(now + HALF_NS, Ordering::Relaxed);
        let until = if seconds > 0 { now + u64::from(seconds) * 1_000_000_000 } else { 0 };
        if jack.until.swap(until, Ordering::Relaxed) == 0 && until > 0 {
            info!("Net: the lights of {} blink", self.name);
        }
        Ok(())
    }

    /// Has its card take the frames of `receive` besides those of its own
    /// address, by its driver or, where the card's firmware does that, by its
    /// jack's: for its thread, which holds no lock, as that one may sleep.
    ///
    /// # Errors
    ///
    /// Unsupported if neither can.
    pub(super) fn set_receive(&self, receive: Receive<'_>) -> Result<Filtered, Error> {
        let told = self.stack.lock().link().set_receive(receive);
        match self.jack.get() {
            Some(jack) if matches!(told, Err(Error::Unsupported(_))) => {
                jack.driver.lock().set_receive(receive, &mut |us| delay(us))
            }
            _ => told,
        }
    }

    /// Has its cage's driver see to a module put in or taken out, about
    /// once a second, and at once if it has news: for its thread, at each
    /// turn, which holds no lock, as the driver may sleep.
    pub(super) fn tend_cage(&self) {
        let Some(jack) = self.jack.get().filter(|jack| jack.tends) else { return };
        // Not while somebody reads the module, which would hold up frames.
        let Some(mut driver) = jack.driver.try_lock() else { return };
        let now = sched::now_ns();
        if now < jack.tend_at.load(Ordering::Relaxed) && !driver.has_news() {
            return;
        }
        jack.tend_at.store(now + TEND_NS, Ordering::Relaxed);
        let (link, found) = driver.tend(&mut |us| delay(us));
        drop(driver);
        if let Some(link) = link
            && let Card::Nic { nic, .. } = self.stack.lock().link()
        {
            nic.set_link(link);
        }
        if let Some(module) = found {
            info!("Net: {}: {module}", self.name);
        }
    }

    /// Changes the lights of its card if they blink and it is time: for its
    /// thread, at each turn, which holds no lock.
    pub(super) fn light(&self) {
        let Some(jack) = self.jack.get() else { return };
        let (until, next) = (jack.until.load(Ordering::Relaxed), jack.next.load(Ordering::Relaxed));
        let now = sched::now_ns();
        if until == 0 || now < next {
            return;
        }
        let light = if now >= until {
            Light::Usual
        } else if ((until - now) / HALF_NS).is_multiple_of(2) {
            Light::On
        } else {
            Light::Off
        };
        let mut driver = jack.driver.lock();
        // Unless it was told of another time meanwhile.
        if jack.until.load(Ordering::Relaxed) == until {
            let _ = driver.light(light);
            jack.next.store(now + HALF_NS, Ordering::Relaxed);
            if light == Light::Usual {
                jack.until.store(0, Ordering::Relaxed);
            }
        }
    }
}
