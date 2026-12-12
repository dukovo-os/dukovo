// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The i8042 PS/2 controller and the keyboard behind it (Phase 9, ADR
//! 0097): QEMU's default keyboard, and how laptops such as the reference
//! Dell connect theirs.
//!
//! [`start`] sets the controller up in the steps of the OSDev wiki's
//! "8042 PS/2 Controller" page, short of the self-tests, which reset some
//! controllers: it turns both ports off, empties the output buffer, and
//! writes the configuration byte back with the second port's clock off,
//! its interrupt off, and translation into scan code set 1 on, as firmware
//! leaves it (`radix-input` decodes set 1). Then it turns the first port
//! on, tells the keyboard to scan (0xF4, which some firmware leaves off),
//! routes ISA interrupt 1 to a device vector through the I/O APIC, and
//! turns the first port's interrupt on.
//!
//! The interrupt handler reads every byte waiting and passes the
//! keyboard's to the kernel's function; a mouse's go nowhere until
//! [`start_aux`] turns the second port on, which the kernel does when ACPI
//! names a PS/2 mouse or `i8042.aux=on` says so (ADR 1133): then they go
//! to that driver's function, and [`send_to_mouse`] sends it bytes. A
//! controller whose status port reads 0xFF is not there. USB keyboards
//! that the firmware emulates as PS/2 ones (until a USB driver takes the
//! controller, Phase 11) come through here too.
//!
//! The keyboard and the mouse share the controller's two ports: a byte
//! for the mouse is the command 0xD4 and then the byte, which no byte for
//! the keyboard may come between, so [`WRITING`] is held for each. The
//! configuration byte is written from the value this module kept and is
//! never read back once the interrupts run, as an interrupt would take
//! it for a keyboard's byte.

use core::sync::atomic::{AtomicU8, Ordering};

use radix_sync::{Once, SpinLock};

use crate::io::{inb, outb};
use crate::{acpi, apic, devices, smp, time};

/// The data port: bytes from the keyboard, and to it.
const DATA: u16 = 0x60;
/// The status port when read, the command port when written.
const STATUS: u16 = 0x64;

/// Status: a byte waits in the output buffer.
const OUTPUT_FULL: u8 = 1 << 0;
/// Status: the controller has not taken the last byte written yet.
const INPUT_FULL: u8 = 1 << 1;
/// Status: the waiting byte is the second (mouse) port's.
const AUX_DATA: u8 = 1 << 5;

/// Configuration: the first port's interrupt.
const CONFIG_IRQ1: u8 = 1 << 0;
/// Configuration: the second port's interrupt.
const CONFIG_IRQ12: u8 = 1 << 1;
/// Configuration: the first port's clock is off.
const CONFIG_CLOCK1_OFF: u8 = 1 << 4;
/// Configuration: the second port's clock is off.
const CONFIG_CLOCK2_OFF: u8 = 1 << 5;
/// Configuration: translation into scan code set 1.
const CONFIG_TRANSLATE: u8 = 1 << 6;

/// Commands to the controller.
const READ_CONFIG: u8 = 0x20;
const WRITE_CONFIG: u8 = 0x60;
const DISABLE_PORT2: u8 = 0xa7;
const DISABLE_PORT1: u8 = 0xad;
const ENABLE_PORT1: u8 = 0xae;
const ENABLE_PORT2: u8 = 0xa8;
/// The next byte written to the data port goes to the second port's device.
const WRITE_TO_AUX: u8 = 0xd4;

/// The keyboard's command to scan keys, and its answer.
const ENABLE_SCANNING: u8 = 0xf4;
const ACK: u8 = 0xfa;

/// The ISA interrupt of the first port, and of the second.
const IRQ_KEYBOARD: u8 = 1;
const IRQ_MOUSE: u8 = 12;

/// How long to wait for the controller, in steps of [`STEP_US`].
const TRIES: u32 = 2_000;
const STEP_US: u64 = 10;

/// The kernel's function for the keyboard's bytes.
static BYTE: Once<fn(u8)> = Once::new();
/// The kernel's function for the second port's bytes, once it is on.
static AUX_BYTE: Once<fn(u8)> = Once::new();
/// The configuration byte as last written.
static CONFIG: AtomicU8 = AtomicU8::new(0);
/// Held while a byte, or a command and its byte, goes to a device: the
/// keyboard's thread and the mouse's write to the same ports.
static WRITING: SpinLock<()> = SpinLock::new(());

fn status() -> u8 {
    // SAFETY: reading the 8042's status register has no side effects.
    unsafe { inb(STATUS) }
}

/// Waits until the controller can take a byte.
fn wait_writable() -> bool {
    for _ in 0..TRIES {
        if status() & INPUT_FULL == 0 {
            return true;
        }
        time::delay_us(STEP_US);
    }
    false
}

/// Waits for a byte from the controller and takes it.
fn read_waiting() -> Option<u8> {
    for _ in 0..TRIES {
        if status() & OUTPUT_FULL != 0 {
            // SAFETY: the data port holds the byte the status announced;
            // nothing else reads it while the controller is set up.
            return Some(unsafe { inb(DATA) });
        }
        time::delay_us(STEP_US);
    }
    None
}

/// Writes `byte` to the port `port` once the controller can take it.
fn write(port: u16, byte: u8) -> bool {
    if !wait_writable() {
        return false;
    }
    // SAFETY: `port` is the 8042's data or command port, and every byte
    // written here is a command or argument the controller and keyboard
    // document; neither touches memory.
    unsafe { outb(port, byte) };
    true
}

/// Throws away the bytes waiting in the output buffer.
fn drain() {
    for _ in 0..16 {
        if status() & OUTPUT_FULL == 0 {
            break;
        }
        // SAFETY: as in `read_waiting`.
        let _ = unsafe { inb(DATA) };
    }
}

/// Reads, changes and writes back the configuration byte.
fn configure(change: impl FnOnce(u8) -> u8) -> bool {
    if !write(STATUS, READ_CONFIG) {
        return false;
    }
    let Some(config) = read_waiting() else { return false };
    write_config(change(config))
}

/// Writes the configuration byte, and keeps what it was.
fn write_config(config: u8) -> bool {
    let written = write(STATUS, WRITE_CONFIG) && write(DATA, config);
    if written {
        CONFIG.store(config, Ordering::Release);
    }
    written
}

/// Sets up the controller and its keyboard, with `byte` for what the
/// keyboard sends. Returns its name, or `None` if there is none.
pub fn start(byte: fn(u8)) -> Option<&'static str> {
    if status() == 0xff || BYTE.get().is_some() {
        return None;
    }
    let ready = write(STATUS, DISABLE_PORT1) && write(STATUS, DISABLE_PORT2);
    drain();
    let configured = ready
        && configure(|config| {
            (config & !(CONFIG_IRQ1 | CONFIG_IRQ12 | CONFIG_CLOCK1_OFF))
                | CONFIG_CLOCK2_OFF
                | CONFIG_TRANSLATE
        })
        && write(STATUS, ENABLE_PORT1);
    if !configured {
        radix_klog::warn!("Keyboard: the i8042 controller does not answer");
        return None;
    }
    // Scanning on. A keyboard that does not answer may still send keys.
    let answered = write(DATA, ENABLE_SCANNING) && read_waiting() == Some(ACK);
    BYTE.call_once(|| byte);
    let Some((vector, _)) = devices::allocate(None, 0, interrupt, 0) else {
        radix_klog::warn!("Keyboard: no interrupt vector is free");
        return None;
    };
    let destination = smp::info(0).map_or(0, |cpu| cpu.hardware_id);
    let madt = acpi::get().and_then(|acpi| acpi.madt.as_ref());
    let Some(gsi) = apic::route_isa(madt, IRQ_KEYBOARD, vector as u8, destination) else {
        radix_klog::warn!("Keyboard: ISA interrupt {IRQ_KEYBOARD} could not be routed");
        devices::free(vector);
        return None;
    };
    if !configure(|config| config | CONFIG_IRQ1) {
        radix_klog::warn!("Keyboard: the i8042 controller does not take its interrupt");
        return None;
    }
    // A byte that came while the interrupt was off would hold its line
    // high, and an edge-triggered input would never see another edge.
    drain();
    radix_klog::info!(
        "Keyboard: PS/2 keyboard on the i8042 controller, interrupt {IRQ_KEYBOARD} (GSI {gsi}, \
         vector {vector:#x}){}",
        if answered { "" } else { "; it did not answer the scan command" }
    );
    Some("PS/2 keyboard (i8042)")
}

/// Sends `byte` to the keyboard.
pub fn send(byte: u8) -> bool {
    if BYTE.get().is_none() {
        return false;
    }
    let _writing = WRITING.lock_irq();
    write(DATA, byte)
}

/// Turns on the second port, and the interrupt of its device, with `byte`
/// for what the device sends. Returns what the port is, for the log, or
/// `None` if the controller is not set up, the port is on already, or no
/// interrupt is to be had for it.
pub fn start_aux(byte: fn(u8)) -> Option<&'static str> {
    if BYTE.get().is_none() || AUX_BYTE.get().is_some() {
        return None;
    }
    let Some((vector, _)) = devices::allocate(None, 0, interrupt, 0) else {
        radix_klog::warn!("Mouse: no interrupt vector is free");
        return None;
    };
    let destination = smp::info(0).map_or(0, |cpu| cpu.hardware_id);
    let madt = acpi::get().and_then(|acpi| acpi.madt.as_ref());
    let Some(gsi) = apic::route_isa(madt, IRQ_MOUSE, vector as u8, destination) else {
        radix_klog::warn!("Mouse: ISA interrupt {IRQ_MOUSE} could not be routed");
        devices::free(vector);
        return None;
    };
    // Set before the port is on, so that its first bytes reach the mouse;
    // once set, the port counts as started, and is not tried again.
    AUX_BYTE.call_once(|| byte);
    let on = {
        let _writing = WRITING.lock_irq();
        let config = (CONFIG.load(Ordering::Acquire) & !CONFIG_CLOCK2_OFF) | CONFIG_IRQ12;
        write(STATUS, ENABLE_PORT2) && write_config(config)
    };
    if !on {
        radix_klog::warn!("Mouse: the i8042 controller does not turn its second port on");
        // Nothing is to come on it: its interrupt goes, and its vector.
        apic::mask_gsi(gsi);
        devices::free(vector);
        return None;
    }
    radix_klog::info!(
        "Mouse: i8042 second port on, interrupt {IRQ_MOUSE} (GSI {gsi}, vector {vector:#x})"
    );
    Some("PS/2 aux port (i8042)")
}

/// Sends `byte` to the device on the second port.
pub fn send_to_mouse(byte: u8) -> bool {
    if AUX_BYTE.get().is_none() {
        return false;
    }
    let _writing = WRITING.lock_irq();
    write(STATUS, WRITE_TO_AUX) && write(DATA, byte)
}

/// The controller's interrupts: pass every byte waiting to the function
/// of the port it came from.
fn interrupt(_: usize) {
    let Some(&keyboard) = BYTE.get() else { return };
    for _ in 0..16 {
        let status = status();
        if status & OUTPUT_FULL == 0 {
            break;
        }
        // SAFETY: the data port holds the byte the status announced; only
        // this handler reads it once the controller is set up.
        let data = unsafe { inb(DATA) };
        if status & AUX_DATA == 0 {
            keyboard(data);
        } else if let Some(&mouse) = AUX_BYTE.get() {
            mouse(data);
        }
    }
}
