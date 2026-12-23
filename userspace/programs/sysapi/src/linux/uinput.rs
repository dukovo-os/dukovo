// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Input devices a program makes and moves itself, through `/dev/uinput`
//! (Documentation/input/uinput.rst, linux/uinput.h), for the driver of the
//! toolkit comparison (`tools/twins/drive`). The kernel needs its `uinput`
//! module, and whoever reads the devices takes them as hardware.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;

use crate::checked;

/// The `evdev` types of an event (linux/input-event-codes.h).
pub const EV_SYN: u16 = 0;
/// A key or a button went down or came up.
pub const EV_KEY: u16 = 1;
/// A relative axis moved.
pub const EV_REL: u16 = 2;
/// An absolute axis has a new value.
pub const EV_ABS: u16 = 3;

/// `_IO('U', nr)`, `_IOW('U', nr, int)` and the two that take a struct.
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_ABS_SETUP: libc::c_ulong = 0x401c_5504;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
/// `_IOC(_IOC_READ, 'U', 44, len)`, without the length.
const UI_GET_SYSNAME: libc::c_ulong = 0x8000_552c;

/// The bytes of a `struct uinput_setup`'s name.
const NAME_BYTES: usize = 80;

/// `BUS_VIRTUAL` of linux/input.h.
const BUS_VIRTUAL: u16 = 6;

/// `struct uinput_setup`.
#[repr(C)]
struct Setup {
    bus: u16,
    vendor: u16,
    product: u16,
    version: u16,
    name: [u8; NAME_BYTES],
    effects: u32,
}

/// `struct uinput_abs_setup`, with its `struct input_absinfo` spelled out.
#[repr(C)]
struct AbsSetup {
    code: u16,
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

/// An absolute axis, which takes values from 0 to `maximum`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    /// The axis, such as `ABS_X`.
    pub code: u16,
    /// Its largest value.
    pub maximum: i32,
}

/// What a device is to be.
#[derive(Clone, Copy, Debug)]
pub struct Spec<'a> {
    /// The name the kernel gives it, of fewer than 80 bytes.
    pub name: &'a str,
    /// The keys and buttons it has.
    pub keys: &'a [u16],
    /// Its relative axes.
    pub relative: &'a [u16],
    /// Its absolute axes.
    pub absolute: &'a [Axis],
}

/// A device the kernel made, which is there until this is dropped.
#[derive(Debug)]
pub struct Device {
    file: File,
}

impl Device {
    /// Makes the device `spec` describes.
    ///
    /// # Errors
    ///
    /// When `/dev/uinput` cannot be opened, the name is too long, or the
    /// kernel refuses a part of it.
    pub fn create(spec: &Spec<'_>) -> io::Result<Device> {
        let file = OpenOptions::new().write(true).open("/dev/uinput")?;
        set_up(&file, spec)?;
        Ok(Device { file })
    }

    /// The folder of the device in `/sys/class/input`, such as `input3`,
    /// which holds its `eventN` folder.
    ///
    /// # Errors
    ///
    /// When the kernel does not say.
    pub fn sysfs_name(&self) -> io::Result<String> {
        let mut name = [0u8; 64];
        let request = UI_GET_SYSNAME | (name.len() as libc::c_ulong) << 16;
        // SAFETY: the request says the buffer's length, and the kernel
        // writes no more than that into it.
        let ioctl = unsafe {
            libc::ioctl(self.file.as_raw_fd(), request as libc::Ioctl, name.as_mut_ptr())
        };
        checked(ioctl)?;
        let length = name.iter().position(|&byte| byte == 0).unwrap_or(name.len());
        Ok(String::from_utf8_lossy(&name[..length]).into_owned())
    }

    /// Sends `events`, each a type, a code and a value, as one report: the
    /// `SYN_REPORT` that ends it is added.
    ///
    /// # Errors
    ///
    /// When the kernel takes no more, as after the device is destroyed.
    pub fn send(&self, events: &[(u16, u16, i32)]) -> io::Result<()> {
        (&self.file).write_all(&report(events))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: the request takes no argument.
        let ioctl = unsafe { libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY as libc::Ioctl) };
        // Closing the file destroys the device too.
        let _ = checked(ioctl);
    }
}

fn set_up(file: &File, spec: &Spec<'_>) -> io::Result<()> {
    if spec.name.len() >= NAME_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the device's name is too long"));
    }
    let types = [
        (EV_KEY, !spec.keys.is_empty()),
        (EV_REL, !spec.relative.is_empty()),
        (EV_ABS, !spec.absolute.is_empty()),
    ];
    for (kind, _) in types.into_iter().filter(|(_, has)| *has) {
        set_bit(file, UI_SET_EVBIT, kind)?;
    }
    for &key in spec.keys {
        set_bit(file, UI_SET_KEYBIT, key)?;
    }
    for &axis in spec.relative {
        set_bit(file, UI_SET_RELBIT, axis)?;
    }
    let mut setup = Setup {
        bus: BUS_VIRTUAL,
        vendor: 0,
        product: 0,
        version: 1,
        name: [0; NAME_BYTES],
        effects: 0,
    };
    setup.name[..spec.name.len()].copy_from_slice(spec.name.as_bytes());
    // SAFETY: the ioctl reads a `struct uinput_setup`, which `Setup` is laid
    // out as and which lives through the call.
    let ioctl =
        unsafe { libc::ioctl(file.as_raw_fd(), UI_DEV_SETUP as libc::Ioctl, &raw const setup) };
    checked(ioctl)?;
    for axis in spec.absolute {
        // Setting up an axis also turns its bit on.
        let abs = AbsSetup {
            code: axis.code,
            value: 0,
            minimum: 0,
            maximum: axis.maximum,
            fuzz: 0,
            flat: 0,
            resolution: 0,
        };
        // SAFETY: the ioctl reads a `struct uinput_abs_setup`, which
        // `AbsSetup` is laid out as and which lives through the call.
        let ioctl =
            unsafe { libc::ioctl(file.as_raw_fd(), UI_ABS_SETUP as libc::Ioctl, &raw const abs) };
        checked(ioctl)?;
    }
    // SAFETY: the request takes no argument.
    let ioctl = unsafe { libc::ioctl(file.as_raw_fd(), UI_DEV_CREATE as libc::Ioctl) };
    checked(ioctl)?;
    Ok(())
}

fn set_bit(file: &File, request: libc::c_ulong, bit: u16) -> io::Result<()> {
    // SAFETY: the request takes the bit as a number and reads no memory.
    let ioctl =
        unsafe { libc::ioctl(file.as_raw_fd(), request as libc::Ioctl, libc::c_int::from(bit)) };
    checked(ioctl).map(|_| ())
}

/// The bytes of `events` and the `SYN_REPORT` after them, each a `struct
/// input_event` of x86-64 whose time the kernel fills in.
fn report(events: &[(u16, u16, i32)]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(24 * (events.len() + 1));
    for &(kind, code, value) in events.iter().chain(&[(EV_SYN, 0, 0)]) {
        bytes.extend_from_slice(&[0; 16]);
        bytes.extend_from_slice(&kind.to_ne_bytes());
        bytes.extend_from_slice(&code.to_ne_bytes());
        bytes.extend_from_slice(&value.to_ne_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_structs_and_an_event_have_the_kernel_s_sizes() {
        assert_eq!(size_of::<Setup>(), 92);
        assert_eq!(size_of::<AbsSetup>(), 28);
        assert_eq!(size_of::<libc::input_event>(), 24);
        assert_eq!((UI_DEV_SETUP >> 16) & 0x3fff, 92);
        assert_eq!((UI_ABS_SETUP >> 16) & 0x3fff, 28);
    }

    #[test]
    fn a_report_ends_with_its_synchronization() {
        let bytes = report(&[(EV_KEY, 30, 1)]);
        assert_eq!(bytes.len(), 48);
        assert_eq!(bytes[16..24], [1, 0, 30, 0, 1, 0, 0, 0]);
        assert_eq!(bytes[24..], [0; 24]);
    }

    #[test]
    fn a_file_that_is_no_uinput_makes_no_device() {
        let file = OpenOptions::new().write(true).open("/dev/null").unwrap();
        let spec = Spec { name: "test", keys: &[30], relative: &[], absolute: &[] };
        assert!(set_up(&file, &spec).is_err());
        let long = "n".repeat(NAME_BYTES);
        let spec = Spec { name: &long, ..spec };
        assert_eq!(set_up(&file, &spec).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
}
