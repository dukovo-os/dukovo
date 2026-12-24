// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A volume's label changed (ADR 1223): the name of its `$Volume` file, in
//! an attribute of that file's record, which `$MFTMirr` has a copy of. The
//! volume is written under the same rules as when it is mounted: not while
//! Windows sleeps on it, and marked dirty until all is written.

use radix_block::DeviceRef;
use radix_vfs::Error;

use crate::edit;
use crate::fs::{NtfsFs, records, zeroed};
use crate::record::kind;
use crate::shrink::Refused;

/// Calls the volume on `device`, which is mounted nowhere, `name`, in
/// UTF-16 as the disk has it.
///
/// # Errors
///
/// [`Refused::Kept`] for a volume Radix would not write, and
/// [`Refused::Failed`].
pub fn set(device: DeviceRef, name: &[u8]) -> Result<(), Refused> {
    // A mount that writes nothing says why Radix would not write it.
    if let Some(why) = NtfsFs::mount(device.clone(), true)?.kept_from_writing() {
        return Err(Refused::Kept(why));
    }
    let fs = NtfsFs::mount(device, false)?;
    let inner = &fs.inner;
    // The mark that something changes is in the same record, so it goes
    // before the record is read.
    inner.changing()?;
    let mut record = zeroed(inner.vol.geo.record_size as usize)?;
    inner.vol.read_record(records::VOLUME, &mut record)?;
    match edit::find(&record, kind::VOLUME_NAME, &[]) {
        Some(at) => edit::set_value(&mut record, at, name)?,
        // Its attributes are in several records, as no `$Volume` needs.
        None if edit::find(&record, kind::ATTRIBUTE_LIST, &[]).is_some() => {
            return Err(Error::NotSupported.into());
        }
        None => {
            let instance = edit::next_instance(&mut record);
            let attr = edit::resident(kind::VOLUME_NAME, &[], instance, name, false)?;
            edit::insert(&mut record, &attr)?;
        }
    }
    inner.vol.write_record(records::VOLUME, &record, true)?;
    Ok(inner.sync_all()?)
}
