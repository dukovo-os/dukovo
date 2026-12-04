// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secure Boot's signatures on a release's boot programs (ADR 0966).

/// The boot programs of a release that are signed for Secure Boot, by
/// their paths in the release list, which names each file from the top of
/// the slot: the boot manager (in the boot archive under `system/`, which
/// the slot leaves out), the slot's and the live system's startup images,
/// and the memory test. `ob` signs them with the test key, `ob release
/// sign` with Dukovo's, and `secureboot sign` adds an owner's; each reads
/// this list.
pub const SIGNED_BOOT_FILES: [&str; 4] =
    ["boot/dukovo/boot.efi", "startup/dukovo.efi", "startup/live.efi", "startup/memtest"];
