// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Device paths (UEFI 2.10, section 10): the firmware's names for where a
//! device or a file is, as a list of nodes ending in an end node.
//!
//! A [`DevicePath`] owns a copy of the bytes, so it outlives the handle it
//! came from. The boot manager asks for a handle's path to start an image
//! from a file ([`DevicePath::file`] and [`DevicePath::join`]), and walks
//! `ConOut`'s path for the nodes that name a serial port: an ACPI node for
//! `PNP0501` with its UID ([`Node::acpi`]), or a PCI node ([`Node::pci`]).

use alloc::string::String;
use alloc::vec::Vec;
use core::slice;

use r_efi::protocols::device_path::{self, TYPE_ACPI, TYPE_END, TYPE_HARDWARE, TYPE_MEDIA};

use crate::firmware::{Firmware, Handle, open_protocol};
use crate::{Result, Status};

/// The ACPI hardware ID `PNP0501`, a 16550 serial port, as the firmware
/// stores it in an ACPI node (a compressed EISA identifier).
pub const PNP0501: u32 = 0x0501_41D0;

/// The size of a node's header: type, subtype and a 16-bit length.
const HEADER_SIZE: usize = 4;

/// The end of a whole path: kind 0x7F, subtype 0xFF, length 4.
const END_ENTIRE: [u8; HEADER_SIZE] = [TYPE_END, device_path::End::SUBTYPE_ENTIRE, 4, 0];

/// A device path: nodes, then the end node, owned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevicePath {
    bytes: Vec<u8>,
}

/// One node of a device path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node<'a> {
    /// The node's type: 1 hardware, 2 ACPI, 3 messaging, 4 media, 0x7F end.
    pub kind: u8,
    /// The kind of node within its type.
    pub subtype: u8,
    /// What follows the 4-byte header.
    pub data: &'a [u8],
}

/// An ACPI device path node (UEFI 2.10, 10.3.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acpi {
    /// The hardware ID; [`PNP0501`] is a serial port.
    pub hid: u32,
    /// The unique ID, which numbers the ports of one kind: 0 is COM1.
    pub uid: u32,
}

/// A PCI device path node (UEFI 2.10, 10.3.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pci {
    /// The device number on its bus.
    pub device: u8,
    /// The function number of the device.
    pub function: u8,
}

/// The nodes of a path. A path that holds several instances (`ConOut` does)
/// shows each end of an instance as a node of kind 0x7F and subtype 1; the
/// end of the whole path is left out.
pub struct Nodes<'a> {
    rest: &'a [u8],
}

impl<'a> Node<'a> {
    /// The node as an ACPI node, if it is one.
    pub fn acpi(&self) -> Option<Acpi> {
        if self.kind != TYPE_ACPI || self.subtype != 1 || self.data.len() < 8 {
            return None;
        }
        Some(Acpi { hid: word(&self.data[..4]), uid: word(&self.data[4..8]) })
    }

    /// The node as a PCI node, if it is one.
    pub fn pci(&self) -> Option<Pci> {
        if self.kind != TYPE_HARDWARE || self.subtype != 1 || self.data.len() < 2 {
            return None;
        }
        Some(Pci { function: self.data[0], device: self.data[1] })
    }
}

impl<'a> Iterator for Nodes<'a> {
    type Item = Node<'a>;

    fn next(&mut self) -> Option<Node<'a>> {
        let (node, rest) = split(self.rest)?;
        if node.kind == TYPE_END && node.subtype == device_path::End::SUBTYPE_ENTIRE {
            self.rest = &[];
            return None;
        }
        self.rest = rest;
        Some(node)
    }
}

/// The first node of `bytes` and what follows it, or none when `bytes`
/// does not hold a whole node.
fn split(bytes: &[u8]) -> Option<(Node<'_>, &[u8])> {
    let header = bytes.get(..HEADER_SIZE)?;
    let length = usize::from(u16::from_le_bytes([header[2], header[3]]));
    if length < HEADER_SIZE {
        return None;
    }
    let node = bytes.get(..length)?;
    Some((Node { kind: node[0], subtype: node[1], data: &node[HEADER_SIZE..] }, &bytes[length..]))
}

/// A 32-bit little-endian number from four bytes.
fn word(bytes: &[u8]) -> u32 {
    let mut word = [0; 4];
    word.copy_from_slice(bytes);
    u32::from_le_bytes(word)
}

impl DevicePath {
    /// The device path of `handle`.
    ///
    /// # Errors
    ///
    /// `EFI_NOT_FOUND` when the handle has none, or what the firmware says.
    pub fn of_handle(firmware: &Firmware, handle: Handle) -> Result<DevicePath> {
        let protocol =
            open_protocol::<device_path::Protocol>(firmware, handle, &device_path::PROTOCOL_GUID)?;
        // SAFETY: a device path protocol interface is the first node of an
        // end-terminated path the firmware keeps while the handle exists.
        unsafe { DevicePath::from_raw(protocol.as_ptr()) }
    }

    /// The first path in `bytes`: nodes up to and including the first end
    /// of a whole path, as a boot option's file path list begins.
    ///
    /// # Errors
    ///
    /// `EFI_INVALID_PARAMETER` when a node is shorter than its header or
    /// runs past the bytes, or no end node follows.
    pub fn from_bytes(bytes: &[u8]) -> Result<DevicePath> {
        let mut rest = bytes;
        loop {
            let (node, after) = split(rest).ok_or(Status::INVALID_PARAMETER)?;
            rest = after;
            if node.kind == TYPE_END && node.subtype == device_path::End::SUBTYPE_ENTIRE {
                return Ok(DevicePath { bytes: bytes[..bytes.len() - rest.len()].to_vec() });
            }
        }
    }

    /// A copy of the path that starts at `first`.
    ///
    /// # Safety
    ///
    /// `first` is the first node of a path that ends with an end node of
    /// a whole path, in memory the firmware keeps for this call.
    pub(crate) unsafe fn from_raw(first: *const device_path::Protocol) -> Result<DevicePath> {
        let start = first.cast::<u8>();
        let mut length = 0;
        loop {
            // SAFETY: each node's header lies inside the path, which ends
            // before any header that would lie outside it.
            let header = unsafe { slice::from_raw_parts(start.add(length), HEADER_SIZE) };
            let node_length = usize::from(u16::from_le_bytes([header[2], header[3]]));
            if node_length < HEADER_SIZE {
                return Err(Status::INVALID_PARAMETER);
            }
            length += node_length;
            if header[0] == TYPE_END && header[1] == device_path::End::SUBTYPE_ENTIRE {
                break;
            }
        }
        // SAFETY: the nodes just walked cover `length` bytes from `start`.
        let bytes = unsafe { slice::from_raw_parts(start, length) }.to_vec();
        Ok(DevicePath { bytes })
    }

    /// The path as the firmware wants it for `LoadImage` and
    /// `LocateDevicePath`, which read it and never write.
    pub(crate) fn as_raw(&self) -> *mut device_path::Protocol {
        self.bytes.as_ptr().cast_mut().cast()
    }

    /// The path's bytes, nodes and end node, as boot options store them.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The nodes of the path.
    pub fn nodes(&self) -> Nodes<'_> {
        Nodes { rest: &self.bytes }
    }

    /// The `\`-separated path the file nodes of this path name, one after
    /// another; empty when the path has none. The stub finds the folder of
    /// its own image here.
    pub fn file_path(&self) -> String {
        let mut path = String::new();
        for node in self.nodes().filter(|node| {
            node.kind == TYPE_MEDIA && node.subtype == device_path::Media::SUBTYPE_FILE_PATH
        }) {
            let units = node
                .data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .take_while(|&unit| unit != 0);
            path.extend(
                char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
            );
        }
        path
    }

    /// The path of the file `path`, to [`join`](DevicePath::join) to the
    /// path of the device that holds it: one file node, `\`-separated as
    /// the firmware's file systems take it, then the end node.
    ///
    /// # Errors
    ///
    /// `EFI_INVALID_PARAMETER` for a path too long for a node's 16-bit
    /// length.
    pub fn file(path: &str) -> Result<DevicePath> {
        let units: Vec<u16> = path.encode_utf16().chain(core::iter::once(0)).collect();
        let length =
            u16::try_from(HEADER_SIZE + units.len() * 2).map_err(|_| Status::INVALID_PARAMETER)?;
        let mut bytes = Vec::with_capacity(usize::from(length) + END_ENTIRE.len());
        bytes.extend_from_slice(&[TYPE_MEDIA, device_path::Media::SUBTYPE_FILE_PATH]);
        bytes.extend_from_slice(&length.to_le_bytes());
        bytes.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        bytes.extend_from_slice(&END_ENTIRE);
        Ok(DevicePath { bytes })
    }

    /// This path without its first node: what follows the partition node
    /// of a path that starts at its partition, to [`join`](DevicePath::join)
    /// to the partition's own path. A path of the end node alone stays as
    /// it is.
    #[must_use]
    pub fn without_first(&self) -> DevicePath {
        match split(&self.bytes) {
            Some((node, rest)) if node.kind != TYPE_END => DevicePath { bytes: rest.to_vec() },
            _ => self.clone(),
        }
    }

    /// This path followed by `tail`: this path's nodes without its end
    /// node, then all of `tail`.
    pub fn join(&self, tail: &DevicePath) -> DevicePath {
        let head = &self.bytes[..self.bytes.len() - END_ENTIRE.len()];
        let mut bytes = Vec::with_capacity(head.len() + tail.bytes.len());
        bytes.extend_from_slice(head);
        bytes.extend_from_slice(&tail.bytes);
        DevicePath { bytes }
    }

    /// How far into the path `remaining` points, for the pointer
    /// `LocateDevicePath` leaves at the nodes it did not match.
    pub(crate) fn offset_of(&self, remaining: *const device_path::Protocol) -> usize {
        remaining.addr().wrapping_sub(self.bytes.as_ptr().addr())
    }

    /// Whether the node at `offset` is the end of the whole path.
    pub(crate) fn ends_at(&self, offset: usize) -> bool {
        self.bytes.get(offset..).is_some_and(|rest| rest == END_ENTIRE)
    }
}
