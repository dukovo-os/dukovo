// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the snapshots of drives are, told by the path alone.

use crate::split;

/// Where the snapshots of the computer's own disk are read.
pub const SHOWN: &str = "/snapshots";

/// The folder of snapshots at the top of each drive that has any.
pub const OF_DRIVE: &str = "@snapshots";

/// Where the drives are, each in a folder of its name.
pub(crate) const DRIVES: &str = "/volumes";

/// Whether the folder at `path` holds the snapshots of a drive: copies of
/// all that is on it, each as it was at a time.
#[must_use]
pub fn holds(path: &str) -> bool {
    let is_top = |folder| split(folder).is_some_and(|(above, _)| above == DRIVES);
    path == SHOWN || split(path).is_some_and(|(folder, name)| name == OF_DRIVE && is_top(folder))
}

/// Whether `path` is in a snapshot, however deep: an earlier version of what
/// the drive has or had.
#[must_use]
pub fn is_version(path: &str) -> bool {
    let mut at = path;
    while let Some((above, _)) = split(at) {
        if holds(above) {
            return true;
        }
        at = above;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{holds, is_version};

    #[test]
    fn a_version_is_what_is_in_the_snapshots_of_a_drive() {
        for path in ["/snapshots/daily-3/users/dana/a", "/volumes/Photos/@snapshots/daily-3/a"] {
            assert!(is_version(path) && !holds(path), "{path}");
        }
        for path in ["/snapshots", "/volumes/Photos/@snapshots"] {
            assert!(holds(path) && !is_version(path), "{path}");
        }
        for path in ["/users/dana/@snapshots/a", "/volumes/@snapshots", "/volumes/P/a/@snapshots/b"]
        {
            assert!(!holds(path) && !is_version(path), "{path}");
        }
    }
}
