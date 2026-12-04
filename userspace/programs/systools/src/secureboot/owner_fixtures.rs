// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of the owner's own keys build on: a folder of keys made
//! once for the whole run (an RSA key takes seconds to make in a test
//! build), copied for each test that writes in it, none of them the test
//! signing key that signs Dukovo's programs; and partitions in memory
//! that hold programs signed as a release is.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use authenticode::auth2::Time;
use authenticode::key::KeyFile;

use super::fixtures;
use super::keys::{self, Role};
use super::passphrase::Passphrase;
use crate::sysupdate::esp_slot::Partition;
use crate::sysupdate::esp_slot::fake::Fake;

/// When the owner's keys were made.
pub const MADE: Time = Time { year: 2026, month: 12, day: 4, hour: 9, minute: 0, second: 0 };

/// The passphrase of the keys.
pub fn passphrase() -> Passphrase {
    Passphrase::new(b"correct horse".to_vec()).unwrap()
}

/// The folder the keys were made in, which no test writes to.
fn template() -> &'static Path {
    static MADE_ONCE: OnceLock<PathBuf> = OnceLock::new();
    MADE_ONCE.get_or_init(|| {
        let folder = fixtures::scratch("owner-template");
        // A work factor of 2 (N = 4) keeps the tests quick.
        keys::create(&folder, "tower", MADE, &passphrase(), Some(2)).unwrap();
        folder
    })
}

/// A folder of the test's own holding a copy of the owner's keys.
pub fn owner_state(test: &str) -> PathBuf {
    let folder = fixtures::scratch(test);
    for role in Role::ALL {
        for name in [role.certificate_file(), role.key_file()] {
            std::fs::copy(template().join(name), folder.join(name)).unwrap();
        }
    }
    folder
}

/// The owner's key for `role`, with its certificate.
pub fn owner_key(role: Role) -> KeyFile {
    keys::unlock(template(), role, &passphrase()).unwrap()
}

/// A partition that holds Dukovo's boot manager at both its paths and the
/// slot a's startup image, signed by the test key as `ob` signs a test
/// build, and Windows' boot manager as Microsoft signed it (not by anyone
/// here).
pub fn dukovo_partition(name: &str) -> Fake {
    let mut partition = Fake::new(name);
    let manager = fixtures::signed(&fixtures::program(1));
    for (path, bytes) in [
        ("EFI/Dukovo/boot.efi", manager.clone()),
        ("EFI/BOOT/BOOTX64.EFI", manager),
        ("EFI/Dukovo/a/startup.efi", fixtures::signed(&fixtures::program(2))),
        ("EFI/Microsoft/Boot/bootmgfw.efi", fixtures::program(9)),
    ] {
        partition.write(path, &bytes).unwrap();
    }
    partition
}
