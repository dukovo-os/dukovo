// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The VM Generation ID (Microsoft's "Virtual Machine Generation ID",
//! ADR 1253): a device by which a virtual machine learns that it is no
//! longer the machine it was, because it was taken up from a snapshot or
//! copied.
//!
//! Its `ADDR` gives the physical address of 16 bytes that the host writes
//! anew each time. The kernel evaluates it (`Node::package`) and hands the
//! package here.

use core::ffi::CStr;

use crate::power::Fields;

/// The device's `_CID`s, by one of which every host's is found: each has a
/// `_HID` of its own. The first is Microsoft's; the second is the same in
/// capitals, as Linux compares it; and Hyper-V has the third beside the
/// first, which is longer than ACPI lets a `_CID` be.
pub const IDS: [&CStr; 3] = [c"VM_Gen_Counter", c"VM_GEN_COUNTER", c"VMGENCTR"];

/// The address that `ADDR` gave as two integers of 32 bits, the low half
/// first. `None` for anything else, and for address 0, which a host gives
/// that has no number to show.
pub fn address(package: &impl Fields) -> Option<u64> {
    if package.count() != 2 {
        return None;
    }
    let half = |index| package.integer(index).and_then(|half| u32::try_from(half).ok());
    let address = u64::from(half(1)?) << 32 | u64::from(half(0)?);
    (address != 0).then_some(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A package of integers; `None` is an element of another kind.
    struct Package<'a>(&'a [Option<u64>]);

    impl Fields for Package<'_> {
        fn count(&self) -> usize {
            self.0.len()
        }

        fn integer(&self, index: usize) -> Option<u64> {
            *self.0.get(index)?
        }

        fn text(&self, _index: usize) -> Option<&[u8]> {
            None
        }
    }

    #[test]
    fn the_address_is_two_halves_with_the_low_one_first() {
        let of = |halves: &[Option<u64>]| address(&Package(halves));
        assert_eq!(of(&[Some(0x7f9e_f028), Some(0)]), Some(0x7f9e_f028));
        assert_eq!(of(&[Some(0x28), Some(0x12)]), Some(0x12_0000_0028));
        assert_eq!(of(&[Some(0xffff_fff8), Some(0xffff_ffff)]), Some(u64::MAX - 7));
    }

    #[test]
    fn a_package_of_another_form_gives_no_address() {
        let of = |halves: &[Option<u64>]| address(&Package(halves));
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[Some(0x28)]), None, "one half");
        assert_eq!(of(&[Some(0x28), Some(0), Some(0)]), None, "three");
        assert_eq!(of(&[None, Some(0)]), None, "a half that is no integer");
        assert_eq!(of(&[Some(0x1_0000_0028), Some(0)]), None, "a half of more than 32 bits");
        assert_eq!(of(&[Some(0), Some(0)]), None, "a host without a number");
    }
}
