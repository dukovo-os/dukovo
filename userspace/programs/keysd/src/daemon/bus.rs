// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is plugged in, and the way to it: the files of `/devices/keys`, or
//! a test's devices.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use security_key::hid::Reports;
use smart_card::ccid::{Pipe, SlotChange};
use smart_card::device::FOLDER;

/// What a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A security key.
    Key,
    /// A card reader.
    Reader,
}

/// A device that is plugged in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugged {
    /// Its name, as `fido0`.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// Its file's number, which tells it from the one that had the name
    /// before it.
    pub file: u64,
}

/// An open security key. What it is as a descriptor is readable once it has
/// a report to take.
pub trait KeyLink: Reports + AsFd + Send {}

impl<T: Reports + AsFd + Send> KeyLink for T {}

/// An open card reader. What it is as a descriptor is readable once it has
/// something to say of its slot.
pub trait ReaderLink: Pipe + AsFd + Send {
    /// The latest word on the slot since this was last asked.
    ///
    /// # Errors
    ///
    /// If the reader is unplugged.
    fn slot_change(&mut self) -> io::Result<Option<SlotChange>>;
}

/// Where the devices are.
pub trait Bus: Send + Sync {
    /// The devices that are plugged in.
    ///
    /// # Errors
    ///
    /// Why they cannot be listed.
    fn list(&self) -> io::Result<Vec<Plugged>>;

    /// Opens the security key `name`.
    ///
    /// # Errors
    ///
    /// Why it did not open.
    fn open_key(&self, name: &str) -> io::Result<Box<dyn KeyLink>>;

    /// Opens the card reader `name`, and gives its class descriptor too.
    ///
    /// # Errors
    ///
    /// Why it did not open.
    fn open_reader(&self, name: &str) -> io::Result<(Box<dyn ReaderLink>, Vec<u8>)>;
}

/// The devices on USB, as the kernel passes their packets.
pub struct Usb;

impl ReaderLink for smart_card::device::Device {
    fn slot_change(&mut self) -> io::Result<Option<SlotChange>> {
        smart_card::device::Device::slot_change(self)
    }
}

impl Bus for Usb {
    fn list(&self) -> io::Result<Vec<Plugged>> {
        let names = security_key::device::list()?.into_iter().map(|name| (Kind::Key, name));
        let readers = smart_card::device::list()?
            .into_iter()
            .filter_map(|path| Some((Kind::Reader, path.file_name()?.to_str()?.to_owned())));
        let devices = names.chain(readers).filter_map(|(kind, name)| {
            // One that is gone since the folder was read is no device.
            let file = std::fs::metadata(Path::new(FOLDER).join(&name)).ok()?.ino();
            Some(Plugged { name, kind, file })
        });
        Ok(devices.collect())
    }

    fn open_key(&self, name: &str) -> io::Result<Box<dyn KeyLink>> {
        Ok(Box::new(security_key::device::Device::open(name)?))
    }

    fn open_reader(&self, name: &str) -> io::Result<(Box<dyn ReaderLink>, Vec<u8>)> {
        let (device, descriptor) = smart_card::device::Device::open(&Path::new(FOLDER).join(name))?;
        Ok((Box::new(device), descriptor))
    }
}
