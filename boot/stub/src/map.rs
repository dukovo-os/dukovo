// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A look at the firmware's memory map while boot services still run.
//!
//! The stub looks to claim the kernel's range (design 3.4 step 4) and to
//! size the buffers the final map and the boot information go in (step 7).
//! The map that counts is read again just before boot services end.

use alloc::vec;
use alloc::vec::Vec;

use efiapi::Firmware;
use efiapi::memory::{map_size, memory_map};
use startup_image::memory::Descriptor;

use crate::message::{Failure, firmware_call};

/// Room after the map's own size for the descriptors that allocating the
/// buffer adds: 4096 bytes is more than 80 of the usual 48.
const SLACK_BYTES: usize = 4096;

/// How many times a map that grew while it was read is read again.
const TRIES: usize = 3;

/// The map as it was at one moment.
pub struct Snapshot {
    pub descriptors: Vec<Descriptor>,
    /// The map's size in bytes.
    pub bytes: usize,
    /// The distance between two descriptors.
    pub descriptor_size: usize,
}

/// Reads the memory map.
pub fn snapshot(firmware: &Firmware) -> Result<Snapshot, Failure> {
    let reading = firmware_call("cannot read the firmware's memory map");
    for _ in 0..TRIES {
        let wanted = map_size(firmware).map_err(&reading)? + SLACK_BYTES;
        let mut buffer = vec![0u8; wanted];
        match memory_map(firmware, &mut buffer) {
            Ok(map) => {
                let descriptors = map
                    .descriptors()
                    .map(|descriptor| Descriptor {
                        kind: descriptor.memory_type.0,
                        start: descriptor.physical_start,
                        pages: descriptor.pages,
                    })
                    .collect();
                return Ok(Snapshot {
                    descriptors,
                    bytes: map.bytes().len(),
                    descriptor_size: map.descriptor_size(),
                });
            }
            Err(efiapi::Status::BUFFER_TOO_SMALL) => {}
            Err(status) => return Err(reading(status)),
        }
    }
    Err(reading(efiapi::Status::BUFFER_TOO_SMALL))
}
