// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's HD Audio controller, as the output the menu's speech
//! plays through (design 1.2 step 1c, 3).
//!
//! Firmware offers no sound, so the boot manager drives the controller
//! with the kernel's own driver, `radix-hda`: one driver and one set of
//! codec quirks serve both. [`Sound::open`] runs on the first Ctrl+Alt+S
//! (or at the menu when speech is kept on), never before, so a machine
//! whose speech is off never touches its sound card. It takes the first
//! HD Audio controller that no firmware driver drives and that has an
//! analog output (a graphics card's controller has only display codecs,
//! and is passed over), turns on its memory decoding and bus mastering,
//! readies it as the kernel does (`radix_hda::prepare`), and sets up one
//! stream of 48 kHz 16-bit periods.
//!
//! Dropping a [`Sound`] puts the controller back as the firmware left it:
//! the stream stops, the controller is held in reset (`Hda::halt`), its
//! DMA memory is unmapped and freed, and the device's PCI attributes are
//! set back, so the kernel finds it as it would have. The session drops
//! it before anything starts. If speech is silent on a machine, read the
//! reason [`Sound::open`] gave (the note below the menu) and compare the
//! codec with the kernel's `audio-hda` log of the same machine.

use alloc::format;
use alloc::string::String;

use boot_manager::speech::player::{Output, PERIOD_FRAMES, PERIODS};
use boot_manager::speech::resample;
use efiapi::pci::{self, Device, Enabled};
use efiapi::{Firmware, cpu, dma, event};
use radix_hda::{ConfigSpace, Hda, Host};
use radix_hw::Dma;

use crate::times;

/// The controller's register window: BAR 0 (HD Audio 1.0a, 3.3).
const REGISTERS_BAR: u8 = 0;

/// An HD Audio controller set up to play the menu's speech.
pub struct Sound<'fw> {
    // `hda` holds the register window and the DMA memory, which go before
    // `enabled` sets the device's attributes back: fields drop in order.
    hda: Hda,
    enabled: Enabled<'fw>,
    firmware: &'fw Firmware,
    clock: Clock,
    /// The codec, as the kernel's log names it: vendor and device.
    codec: String,
}

impl<'fw> Sound<'fw> {
    /// The first HD Audio controller that plays, set up for the player.
    ///
    /// # Errors
    ///
    /// Why none plays: no controller, one a firmware driver drives, or
    /// the driver's reason for the last one tried.
    pub fn open(firmware: &'fw Firmware) -> Result<Sound<'fw>, String> {
        let clock = Clock::start(firmware)
            .ok_or_else(|| String::from("the processor's clock could not be measured"))?;
        let devices = pci::devices(firmware).map_err(|status| format!("PCI: {status}"))?;
        let mut why = String::from("no HD Audio controller");
        for device in devices {
            if !radix_hda::is_hda(&Config(&device)) {
                continue;
            }
            if device.driven_by_firmware(firmware).unwrap_or(false) {
                why = String::from("a firmware driver drives the HD Audio controller");
                continue;
            }
            match Sound::set_up(firmware, device, clock) {
                Ok(sound) => return Ok(sound),
                Err(reason) => why = reason,
            }
        }
        Err(why)
    }

    /// Sets up `device`, an HD Audio controller.
    fn set_up(firmware: &'fw Firmware, device: Device<'fw>, clock: Clock) -> Result<Self, String> {
        let enabled = device.enable().map_err(|status| format!("PCI attributes: {status}"))?;
        radix_hda::prepare(&Config(enabled.device()));
        let mmio = enabled
            .device()
            .registers(firmware, REGISTERS_BAR)
            .map_err(|status| format!("the controller's registers: {status}"))?;
        let mut glue = Glue { firmware, device: enabled.device() };
        let mut hda = Hda::new(mmio, &mut glue).map_err(|error| format!("{error}"))?;
        let channels = hda.channels();
        let bytes = u32::try_from(PERIOD_FRAMES * 2 * usize::from(channels)).unwrap_or(u32::MAX);
        if let Err(error) = hda.configure(resample::TO, channels, bytes, PERIODS, &mut glue) {
            hda.halt(&mut glue);
            return Err(format!("{error}"));
        }
        // The pins that play: the headphones if something is in their
        // jack, else the speakers and line outs.
        let _ = hda.look(&mut glue);
        let vendor = hda.codec().vendor;
        let codec = format!("{:04x}:{:04x}", vendor >> 16, vendor & 0xffff);
        Ok(Sound { hda, enabled, firmware, clock, codec })
    }

    /// The channels each period carries.
    pub fn channels(&self) -> u8 {
        self.hda.channels()
    }

    /// The codec that plays, as `vendor:device` in hexadecimal.
    pub fn codec(&self) -> &str {
        &self.codec
    }

    /// The driver's host, for one call.
    fn glue(&self) -> Glue<'_, 'fw> {
        Glue { firmware: self.firmware, device: self.enabled.device() }
    }
}

impl Output for Sound<'_> {
    fn ready(&self) -> bool {
        self.hda.can_submit()
    }

    fn submit(&mut self, period: &[u8]) -> bool {
        self.hda.submit(period)
    }

    fn collect(&mut self) {
        let now = self.clock.now_ns();
        while self.hda.collect(now).is_some() {}
    }

    fn in_flight(&self) -> u32 {
        self.hda.in_flight()
    }

    fn start(&mut self) -> bool {
        let now = self.clock.now_ns();
        let mut glue = Glue { firmware: self.firmware, device: self.enabled.device() };
        // Headphones put in since the last words take over the speakers.
        let _ = self.hda.look(&mut glue);
        self.hda.start(&mut glue, now)
    }

    fn stop(&mut self) -> bool {
        let now = self.clock.now_ns();
        let mut glue = Glue { firmware: self.firmware, device: self.enabled.device() };
        self.hda.stop(&mut glue, now) && self.hda.discard()
    }

    fn failed(&self) -> bool {
        self.hda.failed()
    }
}

impl Drop for Sound<'_> {
    fn drop(&mut self) {
        let mut glue = Glue { firmware: self.firmware, device: self.enabled.device() };
        self.hda.halt(&mut glue);
    }
}

/// What the kernel's driver needs from the boot manager: waits by the
/// firmware's `Stall`, and DMA memory mapped for the controller.
struct Glue<'d, 'fw> {
    firmware: &'fw Firmware,
    device: &'d Device<'fw>,
}

impl Host for Glue<'_, '_> {
    fn delay_us(&mut self, us: u32) {
        // A stall the firmware refuses is a shorter wait; the driver looks
        // again until its own limit.
        let _ = event::stall(self.firmware, usize::try_from(us).unwrap_or(usize::MAX));
    }

    fn alloc(&mut self, pages: usize, _low: bool) -> Option<Dma> {
        // `dma` gives memory below 4 GiB whatever is asked.
        dma::allocate(self.device, pages).ok()
    }
}

/// A PCI device's configuration space, as the driver reads it: a read
/// the firmware refuses reads as all ones, as from a device that is not
/// there, and a write it refuses is not made.
struct Config<'d, 'fw>(&'d Device<'fw>);

impl ConfigSpace for Config<'_, '_> {
    fn read8(&self, offset: usize) -> u8 {
        u32::try_from(offset).ok().and_then(|at| self.0.config_read8(at).ok()).unwrap_or(u8::MAX)
    }

    fn read16(&self, offset: usize) -> u16 {
        u32::try_from(offset).ok().and_then(|at| self.0.config_read16(at).ok()).unwrap_or(u16::MAX)
    }

    fn write8(&self, offset: usize, value: u8) {
        if let Ok(at) = u32::try_from(offset) {
            let _ = self.0.config_write8(at, value);
        }
    }

    fn write16(&self, offset: usize, value: u16) {
        if let Ok(at) = u32::try_from(offset) {
            let _ = self.0.config_write16(at, value);
        }
    }
}

/// Nanoseconds since the controller was opened, from the processor's
/// time-stamp counter, whose rate is measured once against `Stall`: the
/// driver's stream takes a stream that stands still for three seconds as
/// stalled.
#[derive(Clone, Copy)]
struct Clock {
    began: u64,
    hertz: u64,
}

impl Clock {
    fn start(firmware: &Firmware) -> Option<Clock> {
        let hertz = times::counter_hertz(firmware)?;
        Some(Clock { began: cpu::rdtsc(), hertz })
    }

    fn now_ns(&self) -> u64 {
        let cycles = cpu::rdtsc().saturating_sub(self.began);
        u64::try_from(u128::from(cycles) * 1_000_000_000 / u128::from(self.hertz))
            .unwrap_or(u64::MAX)
    }
}
