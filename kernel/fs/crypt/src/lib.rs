// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Encrypted block devices (ADR 0976): part of a disk whose sectors are
//! decrypted as they are read and encrypted as they are written, as
//! Linux's dm-crypt has them under a LUKS volume.
//!
//! - [`soft`] is AES in software, whose time does not depend on the key or
//!   the data, and XTS with it.
//! - [`xts::Xts`] is an XTS-AES key, used with the processor's
//!   instructions where it has them (`radix_hw::aes`), which is more than
//!   ten times as fast, and in software elsewhere.
//! - [`device::Encrypted`] is the encrypted part as a block device of its
//!   own, which a filesystem mounts from or the kernel swaps to.
//! - [`convert::Converting`] is one whose filesystem is being encrypted in
//!   place while it is used, and [`record`] how far that has come.
//!
//! What a LUKS header says, and how a passphrase opens it, is for programs
//! (`userspace/programs/luks`): the kernel is given the key and where the
//! data is. BitLocker's volumes (`radix-bitlocker`) have their own layout
//! and use the two ciphers from here.

#![no_std]
#![forbid(unsafe_code)]
#![cfg_attr(any(test, feature = "device"), feature(vec_push_within_capacity))]

#[cfg(test)]
extern crate std;

#[cfg(any(test, feature = "device"))]
pub mod convert;
#[cfg(any(test, feature = "device"))]
pub mod device;
pub mod record;
pub mod soft;
#[cfg(any(test, feature = "device"))]
pub mod xts;

#[cfg(test)]
mod tests;
