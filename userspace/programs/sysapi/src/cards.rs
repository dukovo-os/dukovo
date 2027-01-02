// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Giving network cards their addresses (radix-network(2)), for a program
//! with a network capability: netd(8) and ip(8), and unlock-root(8), which
//! asks a key server before netd runs.

use std::net::Ipv4Addr;

use radix_abi::Status;
use radix_abi::errors::Kernel;
use radix_abi::network::{self, InterfaceAddress};
use radix_abi::startup::{NETWORK_SLOTS, SLOT_NETWORK};

use crate::kernel::SYS;

/// Calls `call` with each network capability's slot in turn until one
/// allows it.
///
/// # Errors
///
/// What the kernel refuses the call with that allows it, or that none does.
pub fn through_slots<T>(mut call: impl FnMut(u32) -> Result<T, Status>) -> Result<T, Status> {
    let mut refusal = Kernel::EmptySlot.status(0);
    for slot in SLOT_NETWORK..SLOT_NETWORK + NETWORK_SLOTS {
        match call(slot) {
            Ok(done) => return Ok(done),
            Err(status) => match Kernel::from_status(status) {
                Some(Kernel::MissingRights) => refusal = status,
                Some(Kernel::NoSuchSlot | Kernel::EmptySlot | Kernel::WrongKind) => {}
                _ => return Err(status),
            },
        }
    }
    Err(refusal)
}

/// Gives interface `index` `addresses`, each with the length of its
/// network's prefix, the first the one it sends from, and `router`, in place
/// of those it had.
///
/// # Errors
///
/// What the kernel refuses it with.
pub fn configure(
    index: u32,
    addresses: &[(Ipv4Addr, u8)],
    router: Option<Ipv4Addr>,
) -> Result<(), Status> {
    let mut bytes = Vec::with_capacity(addresses.len() * InterfaceAddress::SIZE);
    for (ip, prefix) in addresses {
        bytes.extend_from_slice(&ip.octets());
        bytes.extend_from_slice(&[*prefix, 0, 0, 0]);
    }
    let router = router.map(|router| router.octets());
    let router: &[u8] = router.as_ref().map_or(&[], |router| router);
    through_slots(|slot| network::configure(&SYS, slot, index, &bytes, router))
}
