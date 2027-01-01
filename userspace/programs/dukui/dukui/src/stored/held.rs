// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app and the system's Settings agree on as they write the same
//! stored file (ADR 1273).
//!
//! Settings has bundled(8) write what the person changes on an app's page
//! there, while the app may write the file too. Whoever writes holds the lock
//! of `.dukui/stored.lock` from the look at the file to its new content, so
//! that neither writes over what it did not read. bundled names the keys it
//! set in an extended attribute of the file, which goes with the app's next
//! write: a change of those keys alone is the person's own.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use dukui_platform::files::attribute;

use super::store::OWN;
use crate::{FileError, FileErrorKind, log};

/// The lock's name in DukUI's own folder.
const LOCK: &str = "stored.lock";

/// How long another writer is waited for: one takes milliseconds. A write
/// that gave up is tried again as any that failed.
const WAIT: Duration = Duration::from_secs(5);
const AGAIN: Duration = Duration::from_millis(5);

/// The attribute with the keys that the person set in Settings, a space
/// between two.
const SET: &str = "user.dukui.set";

/// The lock of the stored files in `folder`, which is let go of as it is
/// dropped. None where there can be none, as on a disk without locks: the
/// files are written all the same.
pub(crate) fn hold(folder: &Path) -> Result<Option<File>, FileError> {
    let own = folder.join(OWN);
    let made = fs::create_dir_all(&own).and_then(|()| {
        OpenOptions::new().create(true).truncate(false).write(true).open(own.join(LOCK))
    });
    let lock = match made {
        Ok(lock) => lock,
        Err(error) => {
            log::debug(format_args!("stored files are written without a lock: {error}"));
            return Ok(None);
        }
    };
    let until = Instant::now() + WAIT;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(TryLockError::WouldBlock) if Instant::now() < until => thread::sleep(AGAIN),
            Err(TryLockError::WouldBlock) => {
                log::info(format_args!("another program holds {} and does not end", LOCK));
                return Err(FileError::of(FileErrorKind::Other));
            }
            Err(TryLockError::Error(error)) => {
                log::debug(format_args!("stored files are written without a lock: {error}"));
                return Ok(None);
            }
        }
    }
}

/// The keys of the file at `path` that the person set in Settings since the
/// app wrote it.
pub(super) fn set_in_settings(path: &Path) -> Vec<String> {
    let said = attribute(path, SET).ok().flatten().unwrap_or_default();
    String::from_utf8(said).map_or_default(|said| said.split(' ').map(str::to_owned).collect())
}
