// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's TPM 2.0 (`radix_tpm`, Phase 21, ADR 0972).
//!
//! [`find`] reads the ACPI `TPM2` table and drives the interface its start
//! method names, asks the chip for random bytes to mix into the pool and
//! for its maker and firmware, and logs one line:
//!
//! ```text
//! TPM: INTC 2.0, firmware 403.1.0.0, CRB at 0xFED40040
//! ```
//!
//! A TPM that does not answer is a warning that says why. The methods that
//! need AML (start methods 2 and 8) run `_DSM` of the namespace's
//! `MSFT0101` device. `tpm=off` leaves the TPM alone, and the boot test
//! `tpm` covers it.
//!
//! After that the kernel sends the TPM nothing of its own but
//! Shutdown, at power-off and restart ([`shutdown`]): programs use it
//! through `/devices/tpm0` (`fs::tpm`). The chip and the one buffer its
//! commands and answers pass through are behind a sleeping lock
//! ([`device`]), held for as long as a command runs, which may be minutes.
//!
//! [`find`] also keeps the boot module `tpm-log`, the firmware's event log
//! as the startup stub left it, for `/kernel/tpm/event-log`.

use core::fmt::{self, Write};

use radix_acpi::Sdt;
use radix_acpi::tpm2::{Tpm2, is_tpm12};
use radix_hal::boot::overlaps_ram;
use radix_hal::{BootModule, Devices as _, Timer as _};
use radix_hw::Mmio;
use radix_klog::{TextBuf, info, warn};
use radix_sync::{Mutex, Once};
use radix_tpm::crb::{self, Crb};
use radix_tpm::tis::{self, Tis};
use radix_tpm::{BUFFER_SIZE, Registers, Transport, command};
use radix_uacpi::Node;
use zeroize::Zeroize;

use crate::{Arch, sched};

/// The word on the boot loader's module line that marks the event log.
const LOG_WORD: &str = "tpm-log";

/// `_DSM`'s UUID of the TCG Physical Presence and start method interface,
/// 6bbf6cab-5463-4714-b7cd-f0203c0368d4, as a buffer holds it.
const DSM_UUID: [u8; 16] = [
    0xab, 0x6c, 0xbf, 0x6b, 0x63, 0x54, 0x14, 0x47, 0xb7, 0xcd, 0xf0, 0x20, 0x3c, 0x03, 0x68, 0xd4,
];
const DSM_REVISION: u64 = 1;
/// The function that starts a command.
const DSM_START: u64 = 1;

/// The start methods of the `TPM2` table that the kernel drives.
const METHOD_ACPI: u32 = 2;
const METHOD_FIFO: u32 = 6;
const METHOD_CRB: u32 = 7;
const METHOD_CRB_ACPI: u32 = 8;

/// Where the fixed pages of the localities end: a control area in one of them
/// has its locality's registers at the start of its page.
const LOCALITIES_END: u64 = tis::ADDRESS + 5 * tis::SIZE as u64;

/// A window of the TPM's registers or buffers.
pub struct Window {
    mmio: Mmio,
    /// The TPM's device in the namespace, for the control area of a chip
    /// that an ACPI method starts.
    device: Option<Node>,
}

impl Registers for Window {
    fn read8(&self, at: usize) -> u8 {
        self.mmio.read8(at)
    }

    fn read32(&self, at: usize) -> u32 {
        self.mmio.read32(at)
    }

    fn write8(&self, at: usize, value: u8) {
        self.mmio.write8(at, value);
    }

    fn write32(&self, at: usize, value: u32) {
        self.mmio.write32(at, value);
    }

    fn now_us(&self) -> u64 {
        Arch::now_ns() / 1000
    }

    fn wait_us(&self, us: u64) {
        // A sleep lasts at least a timer tick, far over the polls of a
        // command's first millisecond.
        if us >= 1000 {
            sched::sleep_ns(us * 1000);
        } else {
            Arch::delay_us(us);
        }
    }

    fn acpi_start(&self) -> bool {
        self.device.is_some_and(|node| node.dsm(&DSM_UUID, DSM_REVISION, DSM_START) == Ok(0))
    }
}

/// The interface the chip has.
enum Chip {
    Fifo(Tis<Window>),
    Buffer(Crb<Window>),
}

impl Transport for Chip {
    fn transmit(&mut self, buffer: &mut [u8], len: usize) -> Result<usize, radix_tpm::Error> {
        match self {
            Chip::Fifo(tis) => tis.transmit(buffer, len),
            Chip::Buffer(crb) => crb.transmit(buffer, len),
        }
    }
}

/// The TPM, and the buffer its commands and answers pass through.
pub struct Device {
    chip: Option<Chip>,
    /// A command, then its answer in its place. It is wiped once read or
    /// dropped, as either may hold a secret.
    pub buffer: [u8; BUFFER_SIZE],
}

impl Device {
    /// Sends the command in the first `len` bytes of [`Device::buffer`] and
    /// puts the answer there, whose length this returns; the rest of the
    /// buffer is wiped, and all of it if the chip gave no answer.
    ///
    /// # Errors
    ///
    /// The driver's, and [`radix_tpm::Error::NoDevice`] without a chip.
    pub fn run(&mut self, len: usize) -> Result<usize, radix_tpm::Error> {
        let sent = match &mut self.chip {
            Some(chip) => chip.transmit(&mut self.buffer, len),
            None => Err(radix_tpm::Error::NoDevice),
        };
        let answered = sent.unwrap_or(0).min(BUFFER_SIZE);
        self.buffer[answered..].zeroize();
        sent
    }
}

/// The one TPM. A command in progress holds it.
static DEVICE: Mutex<Device> = Mutex::new(Device { chip: None, buffer: [0; BUFFER_SIZE] });

/// What the chip found said of itself.
pub struct Found {
    /// Its maker's four characters, as `INTC`.
    pub maker: TextBuf<4>,
    /// Its firmware's version.
    pub firmware: [u16; 4],
    /// `crb` or `tis`.
    pub interface: &'static str,
}

static FOUND: Once<Found> = Once::new();
static EVENT_LOG: Once<&'static [u8]> = Once::new();

/// The TPM found, if one answers.
pub fn found() -> Option<&'static Found> {
    FOUND.get()
}

/// The chip and its buffer, if a TPM answers.
pub fn device() -> Option<&'static Mutex<Device>> {
    FOUND.get().map(|_| &DEVICE)
}

/// The firmware's event log; empty without one.
pub fn event_log() -> &'static [u8] {
    EVENT_LOG.get().copied().unwrap_or(&[])
}

/// Why the TPM is not used.
enum Failed {
    /// A table or an address the firmware gives is wrong.
    Firmware(&'static str),
    /// A start method the kernel does not drive.
    Method(u32),
    Chip(radix_tpm::Error),
}

impl From<radix_tpm::Error> for Failed {
    fn from(error: radix_tpm::Error) -> Failed {
        Failed::Chip(error)
    }
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failed::Firmware(what) => f.write_str(what),
            Failed::Method(method) => {
                write!(f, "the firmware names start method {method}, which Dukovo does not drive")
            }
            Failed::Chip(err) => err.fmt(f),
        }
    }
}

/// Keeps the event log of `modules` and, unless `off`, looks for the TPM,
/// logs it, and adds `/devices/tpm0` for it. Called once, after uACPI's
/// start, from a thread that may sleep.
#[inline(never)]
pub fn find(off: bool, modules: &'static [BootModule]) {
    if let Some(module) = modules.iter().find(|module| module.has_word(LOG_WORD)) {
        let _ = EVENT_LOG.set(module.bytes);
    }
    if off {
        return;
    }
    let table = |signature| Arch::firmware_table(signature).and_then(|b| Sdt::parse(0, b).ok());
    let Some(sdt) = table(b"TPM2") else {
        if table(b"TCPA").is_some_and(|sdt| is_tpm12(&sdt)) {
            say_version_12();
        }
        return;
    };
    match probe(&sdt) {
        Ok(()) => crate::fs::tpm::publish(),
        Err(Failed::Chip(radix_tpm::Error::Version12)) => say_version_12(),
        Err(why) => warn!("TPM: {why}; it is not used"),
    }
}

fn say_version_12() {
    info!("TPM: version 1.2, which Dukovo does not use");
}

/// Starts on the chip that the `TPM2` table `sdt` describes, and keeps it
/// if it answers.
fn probe(sdt: &Sdt<'_>) -> Result<(), Failed> {
    let table = Tpm2::parse(sdt).map_err(|_| Failed::Firmware("its TPM2 table is too short"))?;
    let (chip, interface, address) = match table.start_method {
        METHOD_FIFO => {
            let registers = window(tis::ADDRESS, tis::SIZE)?;
            // A chip of the profile may show a command response buffer on
            // the same page.
            if tis::is_crb(&registers) {
                let control = tis::ADDRESS + 0x40;
                (Chip::Buffer(command_buffer(control, METHOD_CRB)?), "crb", control)
            } else {
                (Chip::Fifo(Tis::new(registers)), "tis", tis::ADDRESS)
            }
        }
        method @ (METHOD_ACPI | METHOD_CRB | METHOD_CRB_ACPI) => {
            let control = table.control_area;
            (Chip::Buffer(command_buffer(control, method)?), "crb", control)
        }
        method => return Err(Failed::Method(method)),
    };
    let mut device = DEVICE.lock();
    device.chip = Some(chip);
    let found = identify(&mut device);
    device.buffer.zeroize();
    let (maker, firmware) = found?;
    info!(
        "TPM: {} 2.0, firmware {}.{}.{}.{}, {} at {address:#X}",
        maker.as_str(),
        firmware[0],
        firmware[1],
        firmware[2],
        firmware[3],
        if interface == "crb" { "CRB" } else { "TIS" },
    );
    let _ = FOUND.set(Found { maker, firmware, interface });
    Ok(())
}

/// How often, and after how many ns each time, a chip that asks for a command
/// again gets it: a second in all, which its tests of itself take at most.
const TRIES: u32 = 50;
const PAUSE_NS: u64 = 20_000_000;

/// Sends `command` again for as long as the chip asks for that, as it does
/// while it tests itself after a start.
fn patiently<T>(
    mut command: impl FnMut() -> Result<T, radix_tpm::Error>,
) -> Result<T, radix_tpm::Error> {
    for _ in 1..TRIES {
        match command() {
            Err(err) if command::asks_again(&err) => sched::sleep_ns(PAUSE_NS),
            done => return done,
        }
    }
    command()
}

/// Mixes 32 bytes of the chip's generator into the pool, which claims no
/// entropy for them, and asks the chip who made it.
fn identify(device: &mut Device) -> Result<(TextBuf<4>, [u16; 4]), Failed> {
    let Device { chip, buffer } = device;
    let chip = chip.as_mut().ok_or(radix_tpm::Error::NoDevice)?;
    let mut random = [0; 32];
    let got = patiently(|| command::random(chip, buffer, &mut random))?;
    radix_random::mix(&random[..got]);
    random.zeroize();
    let properties = patiently(|| command::properties(chip, buffer))?;
    let mut maker = TextBuf::<4>::new();
    for byte in properties.manufacturer.into_iter().take_while(|&byte| byte != 0) {
        let _ = maker.write_char(if byte.is_ascii_graphic() { char::from(byte) } else { ' ' });
    }
    Ok((maker, properties.firmware))
}

/// The command response buffer whose control area is at `control`, started
/// as `method` says.
fn command_buffer(control: u64, method: u32) -> Result<Crb<Window>, Failed> {
    let acpi = method != METHOD_CRB;
    let mut area = window(control, crb::CONTROL_SIZE)?;
    if acpi {
        let node = acpi_device().ok_or(Failed::Firmware(
            "an ACPI method starts it, and no MSFT0101 device has one the kernel can run",
        ))?;
        area.device = Some(node);
    }
    let locality = if !acpi && (tis::ADDRESS..LOCALITIES_END).contains(&control) {
        Some(window(control & !(tis::SIZE as u64 - 1), crb::LOCALITY_SIZE)?)
    } else {
        None
    };
    let buffers = crb::buffers(&area)?;
    let windows = crb::Windows {
        command: window(buffers.command, buffers.command_len)?,
        response: window(buffers.response, buffers.response_len)?,
        control: area,
        locality,
    };
    Ok(Crb::new(windows, buffers, acpi))
}

/// Maps `len` bytes of the TPM at `address`, uncached, if they are no RAM.
fn window(address: u64, len: usize) -> Result<Window, Failed> {
    let end = address
        .checked_add(len as u64)
        .filter(|_| address != 0 && address.is_multiple_of(4))
        .ok_or(Failed::Firmware("the firmware gives it an address that cannot be one"))?;
    let map = crate::boot_summary().map_or(&[][..], |boot| boot.memory_map);
    if overlaps_ram(map, address..end) {
        return Err(Failed::Firmware("the firmware gives it an address in RAM"));
    }
    let mmio = Arch::map_device(address, len)
        .ok_or(Failed::Firmware("its registers could not be mapped"))?;
    Ok(Window { mmio, device: None })
}

/// The namespace's TPM device.
fn acpi_device() -> Option<Node> {
    if !crate::acpi::running() {
        return None;
    }
    let mut found = None;
    radix_uacpi::find_devices(c"MSFT0101", &mut |node| {
        if found.is_none() && node.present() {
            found = Some(node);
        }
    });
    found
}

/// Tells the TPM the machine is going off or restarting, so that it does not
/// count an unclean stop toward its lockout. Called once the programs are
/// gone. A command that is still running is not waited for: the machine
/// ends all the same.
pub fn shutdown() {
    let Some(device) = device() else { return };
    let Some(mut device) = device.try_lock() else {
        warn!("TPM: busy with a command, so it is not told that the machine is going off");
        return;
    };
    let Device { chip, buffer } = &mut *device;
    let Some(chip) = chip else { return };
    if let Err(err) = command::send(chip, buffer, &command::SHUTDOWN_CLEAR) {
        warn!("TPM: Shutdown failed: {err}");
    }
}
