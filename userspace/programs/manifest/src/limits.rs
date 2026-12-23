// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The limits of the system call interface that a service file or a
//! manifest is held to.
//!
//! `radix-abi` generates these from `abi/*.ridl`, which only the source
//! tree has. This crate is also built without the tree, for the SDK's
//! `dukovo` on a developer's computer, so it keeps the numbers itself and a
//! test in the tree holds them to the interface.

/// The CPU weight of a resource domain that names none (abi's
/// `resource_domain` WEIGHT_DEFAULT).
pub(crate) const WEIGHT_DEFAULT: u32 = 100;
/// The greatest CPU weight (`resource_domain` WEIGHT_MAX).
pub(crate) const WEIGHT_MAX: u32 = 10_000;
/// The disk I/O weight of a domain that names none (`resource_domain`
/// IO_WEIGHT_DEFAULT).
pub(crate) const IO_WEIGHT_DEFAULT: u32 = 100;
/// The greatest disk I/O weight (`resource_domain` IO_WEIGHT_MAX).
pub(crate) const IO_WEIGHT_MAX: u32 = 10_000;
/// The longest name of a resource domain, in bytes (`resource_domain`
/// NAME_MAX).
pub(crate) const NAME_MAX: u64 = 23;
/// The network capabilities a program can be given (`startup`
/// NETWORK_SLOTS).
pub(crate) const NETWORK_SLOTS: u32 = 8;
/// The device capabilities a program can be given (`startup` DEVICE_SLOTS).
pub(crate) const DEVICE_SLOTS: u32 = 4;
/// The longest name a socket in a folder keeps (`file` SOCKET_NAME_MAX).
pub(crate) const SOCKET_NAME_MAX: u64 = 107;

#[cfg(test)]
mod tests {
    #[test]
    fn the_limits_are_those_of_the_system_call_interface() {
        use radix_abi::{file, resource_domain, startup};
        assert_eq!(super::WEIGHT_DEFAULT, resource_domain::WEIGHT_DEFAULT);
        assert_eq!(super::WEIGHT_MAX, resource_domain::WEIGHT_MAX);
        assert_eq!(super::IO_WEIGHT_DEFAULT, resource_domain::IO_WEIGHT_DEFAULT);
        assert_eq!(super::IO_WEIGHT_MAX, resource_domain::IO_WEIGHT_MAX);
        assert_eq!(super::NAME_MAX, resource_domain::NAME_MAX);
        assert_eq!(super::NETWORK_SLOTS, startup::NETWORK_SLOTS);
        assert_eq!(super::DEVICE_SLOTS, startup::DEVICE_SLOTS);
        assert_eq!(super::SOCKET_NAME_MAX, file::SOCKET_NAME_MAX);
    }
}
