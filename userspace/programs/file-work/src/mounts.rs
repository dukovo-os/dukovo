// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is attached where, for a program that works on a person's files.
//!
//! The kernel lists what is attached in the tree that everybody shares. A
//! folder that is served to one person alone ([`Folder`]) stands in the root
//! of that person's view (ADR 1231) and in no list of the kernel's: by that
//! list, what is on another computer or on a phone would be on the main disk.

use sysapi::mounts::Mount;

use crate::served::Folder;

/// What is attached, as the kernel lists it, and the folders that are served
/// to the person alone. Those stand here for a person who has none too, in
/// whose view nothing is at their paths.
#[must_use]
pub fn mounts() -> Vec<Mount> {
    // With no list there is one drive to everybody who reads it.
    let mounts = sysapi::mounts::mounts().unwrap_or_default();
    mounts.into_iter().chain(Folder::ALL.map(served)).collect()
}

/// How `folder` would be listed.
fn served(folder: Folder) -> Mount {
    Mount {
        source: folder.name().to_owned(),
        path: folder.path().into(),
        kind: "fuse".to_owned(),
        read_only: false,
        label: None,
        owner: None,
        unwritten: false,
    }
}

#[cfg(test)]
mod tests {
    use super::mounts;

    #[test]
    fn the_folders_that_are_served_to_a_person_are_attached_apart() {
        let mounts = mounts();
        for path in ["/network", "/phones"] {
            let mount = mounts.iter().find(|mount| mount.path == path).unwrap();
            assert_eq!((mount.kind.as_str(), mount.read_only), ("fuse", false));
        }
    }
}
