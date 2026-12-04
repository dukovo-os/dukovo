// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secure Boot's signatures on a release's boot programs, and the keys
//! that make them (ADRs 0965 and 0966). Dukovo's Secure Boot CA is in
//! slot 93 of both project YubiKeys and each YubiKey's own signing key in
//! slot 94, which the CA certified; `releases/keys/secure-boot/` holds the
//! certificates.
//!
//! - [`sign`]: `secure-boot sign` replaces the test signature of each
//!   boot program of a tree with a signature made on a YubiKey, after
//!   checking that the program is the one the builds agreed on, and
//!   names Rescue's archive anew in `live.efi`.
//! - [`served`]: `secure-boot fetch` and `verify-build` read the boot
//!   programs of a release as the update server serves it, and check that
//!   they are the build of the checkout with a signature on them.
//! - [`keys`]: `secure-boot check-keys` checks the certificates the key
//!   ceremony made.
//! - [`update`]: `secure-boot update` makes a db or dbx update signed by
//!   the CA.
//! - [`signer`]: the YubiKey as an [`authenticode::Signer`].
//!
//! When a signature will not make or check, run `tools/yubikey-piv.py
//! public SERIAL 94` and compare the key with `releases/keys/secure-boot/
//! yubikey-SERIAL.pem`, which `check-keys --yubikey-helper` does.

pub mod keys;
pub mod served;
pub mod sign;
pub mod signer;
pub mod update;

use authenticode::esl::Guid;

/// The boot programs of a release that are signed for Secure Boot, by
/// their paths in the release list, which names each file from the top of
/// the slot: the boot manager (in the boot archive under `system/`, which
/// the slot leaves out), the slot's and the live system's startup images,
/// and the memory test. `ob` signs them with the test key, `ob release
/// sign` with Dukovo's, and `secureboot sign` adds an owner's; each reads
/// this list.
pub const SIGNED_BOOT_FILES: [&str; 4] =
    ["boot/dukovo/boot.efi", "startup/dukovo.efi", "startup/live.efi", "startup/memtest"];

/// The PIV slot of the Secure Boot CA's key: its certificate signs the
/// signing keys' certificates and Dukovo's updates of db and dbx.
pub const CA_SLOT: &str = "93";

/// The PIV slot of each YubiKey's Secure Boot signing key, which signs
/// the boot programs.
pub const SIGNING_SLOT: &str = "94";

/// Dukovo's owner GUID, which its entries in db and dbx carry.
pub const OWNER: Guid = Guid::from_fields(
    0x96c9_6c7b,
    0xf041,
    0x4575,
    [0x9b, 0x13, 0x5a, 0xb2, 0xe0, 0xf5, 0x28, 0xae],
);

/// The common name of the CA's certificate.
pub const CA_NAME: &str = "Dukovo Secure Boot CA 2026";

#[cfg(test)]
mod tests;
