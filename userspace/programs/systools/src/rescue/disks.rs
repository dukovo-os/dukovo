// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The disks of an encrypted root, for Rescue (ADR 0978), which asks for
//! what opens them ([`root_encryption::asking`]) before it looks for the
//! root.

use std::path::Path;

use root_encryption::{asking, members};

use crate::unlock::memory_kib;

/// Unlocks the disks of the root whose Btrfs is `uuid`, if it is on
/// encrypted ones, and gives the names of those that are mounted as they
/// are, being plain still.
///
/// # Errors
///
/// Why the root cannot be used: nobody gave what opens it, or a disk did not
/// open.
pub(super) fn open(uuid: &str) -> Result<Vec<String>, String> {
    let wanted = uuid.to_ascii_lowercase();
    let mut say = |why: String| println!("Rescue: {why}");
    let mut locked = members::find(Some(&wanted), true, &mut say)
        .map_err(|err| format!("the disks cannot be listed: {err}"))?;
    // What an earlier run of this program, on this console or another, has
    // unlocked or mounted is left as it is.
    locked.retain(|member| !asking::is_unlocked(&member.name));
    let mounted = |name: &String| Path::new("/volumes").join(name).join("@state").is_dir();
    let mut plain: Vec<String> =
        locked.iter().map(|member| member.name.clone()).filter(mounted).collect();
    locked.retain(|member| !plain.contains(&member.name));
    if !locked.is_empty() {
        plain.extend(asking::open(locked, memory_kib(), &mut say)?);
    }
    Ok(plain)
}
