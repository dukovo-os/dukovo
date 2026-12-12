// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel/bus/hid/devices`: the HID devices whose report descriptors
//! the drivers keep ([`crate::hid::keep`]), a directory each, named as
//! Linux names a HID device: its bus, its maker's and its model's numbers
//! and the number the kernel gave it (`0018:04F3:30C4.0001`, the digits
//! hexadecimal, upper case).
//!
//! Each has `report_descriptor`, the bytes the device gave, unchanged;
//! `place`, where it is plugged in (`i2c-1-002c`, `usb-1-2/0`); and
//! `input`, the number of its input device (`/devices/input/<n>`), for a
//! device the kernel reads input from. `hardware inputs --hid` prints
//! them.

use core::fmt::{self, Write};

use radix_klog::TextBuf;
use radix_vfs::synthetic::{FixedDir, ListedDir, Listing};
use radix_vfs::{Error, Kind, NodeRef, Result, mem, next_id};

use super::value;

/// Adds `hid` to `bus`.
pub(super) fn add(bus: &FixedDir) -> Result<()> {
    let hid = bus.add_dir("hid", next_id())?;
    let devices: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(Devices)?;
    hid.add("devices", ListedDir::make(next_id(), devices)?)
}

/// A device's ID as its directory is named.
fn name_of(id: &crate::hid::Id) -> TextBuf<24> {
    let mut name = TextBuf::new();
    let _ = write!(name, "{id}");
    name
}

/// What `read` finds of the device numbered `number`, or an error to
/// read with if it has gone.
fn read_entry(number: u32, read: impl FnOnce(&crate::hid::Entry) -> fmt::Result) -> fmt::Result {
    crate::hid::with(number, read).unwrap_or(Err(fmt::Error))
}

/// `devices`.
struct Devices;

impl Listing for Devices {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        let mut position = 0;
        while let Some(id) = crate::hid::nth(position) {
            if !f(name_of(&id).as_str(), Kind::Directory) {
                return;
            }
            position += 1;
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let mut position = 0;
        let id = loop {
            let id = crate::hid::nth(position).ok_or(Error::NotFound)?;
            if name_of(&id).as_str() == name {
                break id;
            }
            position += 1;
        };
        device(id.number())
    }
}

/// The directory of the device numbered `number`.
fn device(number: u32) -> Result<NodeRef> {
    let dir = FixedDir::new(next_id())?;
    dir.add(
        "report_descriptor",
        value(move |text| read_entry(number, |entry| text.write_bytes(entry.descriptor())))?,
    )?;
    dir.add(
        "place",
        value(move |text| read_entry(number, |entry| writeln!(text, "{}", entry.place())))?,
    )?;
    if let Some(input) = crate::hid::with(number, crate::hid::Entry::input).flatten() {
        dir.add("input", value(move |text| writeln!(text, "{input}"))?)?;
    }
    Ok(dir)
}
