// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Changing what is on a device.
//!
//! MTP wants to know how long a file is before its first byte, which nobody
//! who writes one here can say. Android lets a file be changed that is there
//! already, so on its phones a file is made empty and then written to. Other
//! devices only have theirs deleted.

use super::{Folder, Object, Phone};
use crate::mtp;
use crate::pipe::Pipe;
use crate::ptp::{ObjectInfo, TOP, format, operation, response};
use crate::session::Error;
use crate::wire::{self, Writer};

/// With fewer bytes free than this, a file that could not be written is
/// taken to have found no room, which phones do not say.
const NO_ROOM: u64 = 1 << 20;

/// What may be done with the files on a storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    /// Reading them.
    Read,
    /// And deleting them.
    Delete,
    /// Everything.
    Write,
}

impl<P: Pipe> Phone<P> {
    /// What may be done with the files on the storage `id`.
    #[must_use]
    pub fn access(&self, id: u32) -> Access {
        let writing = [
            operation::SEND_OBJECT_INFO,
            operation::SEND_OBJECT,
            mtp::operation::SET_OBJECT_PROP_VALUE,
            mtp::operation::BEGIN_EDIT_OBJECT,
            mtp::operation::SEND_PARTIAL_OBJECT,
            mtp::operation::TRUNCATE_OBJECT,
            mtp::operation::END_EDIT_OBJECT,
        ];
        let deletes = self.info.knows(operation::DELETE_OBJECT);
        match self.storage(id).map(|storage| storage.info.access) {
            Some(0) if deletes && writing.iter().all(|&known| self.info.knows(known)) => {
                Access::Write
            }
            Some(0 | 2) if deletes => Access::Delete,
            _ => Access::Read,
        }
    }

    /// Whether `name` is short enough for a device.
    #[must_use]
    pub fn takes_name(name: &str) -> bool {
        name.encode_utf16().count() <= wire::STRING_MAX
    }

    /// Makes an empty file or a folder `name` in `folder`, where nothing has
    /// that name; its number.
    ///
    /// # Errors
    ///
    /// Why the device did not.
    pub fn make(&mut self, folder: Folder, name: &str, is_folder: bool) -> Result<u32, Error> {
        // It is kept among the others once it is there.
        self.names(folder)?;
        let format = if is_folder { format::ASSOCIATION } else { format::UNDEFINED };
        let info = ObjectInfo {
            storage: folder.storage,
            format,
            name: name.to_owned(),
            ..ObjectInfo::default()
        };
        let parent = if folder.handle == 0 { TOP } else { folder.handle };
        let asked = [folder.storage, parent];
        let made = self.session.put(operation::SEND_OBJECT_INFO, &asked, &info.write())?;
        if !is_folder {
            self.session.put(operation::SEND_OBJECT, &[], &[])?;
        }
        let handle = made[2];
        self.keep(folder, handle, &info);
        self.touch(handle);
        Ok(handle)
    }

    /// Writes `bytes` to the file `handle` from byte `at` on. The device has
    /// them then, and is done with the file after [`Phone::finish`].
    ///
    /// # Errors
    ///
    /// Why the device did not write them.
    pub fn write(&mut self, handle: u32, at: u64, bytes: &[u8]) -> Result<(), Error> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.begin_edit(handle)?;
        self.window.forget(handle);
        let [handle, low, high] = with_place(handle, at);
        let count = u32::try_from(bytes.len()).map_err(|_| Error::Broken)?;
        let asked = [handle, low, high, count];
        match self.session.put(mtp::operation::SEND_PARTIAL_OBJECT, &asked, bytes) {
            Err(Error::Said(why)) => return Err(self.why_not_written(handle, why)?),
            done => done?,
        };
        if let Some(object) = self.objects.get_mut(&handle) {
            object.size = object.size.max(at + u64::from(count));
        }
        self.touch(handle);
        Ok(())
    }

    /// Makes the file `handle` `size` bytes long.
    ///
    /// # Errors
    ///
    /// Why the device did not.
    pub fn set_size(&mut self, handle: u32, size: u64) -> Result<(), Error> {
        self.begin_edit(handle)?;
        self.session.ask(mtp::operation::TRUNCATE_OBJECT, &with_place(handle, size))?;
        self.window.forget(handle);
        if let Some(object) = self.objects.get_mut(&handle) {
            (object.size, object.has_size) = (size, true);
        }
        self.touch(handle);
        Ok(())
    }

    /// Has the device done with changing `handle`.
    ///
    /// # Errors
    ///
    /// Why it is not.
    pub fn finish(&mut self, handle: u32) -> Result<(), Error> {
        if self.edits.remove(&handle) {
            self.session.ask(mtp::operation::END_EDIT_OBJECT, &[handle])?;
        }
        Ok(())
    }

    /// Gives `handle` the name `name`, which nothing beside it has.
    ///
    /// # Errors
    ///
    /// Why the device did not.
    pub fn rename(&mut self, handle: u32, name: &str) -> Result<(), Error> {
        self.known(handle)?;
        let asked = [handle, mtp::property::NAME.into()];
        let text = Writer::default().string(name).done();
        self.session.put(mtp::operation::SET_OBJECT_PROP_VALUE, &asked, &text)?;
        if let Some(object) = self.objects.get_mut(&handle) {
            let before = std::mem::replace(&mut object.name, name.to_owned());
            if let Some(names) = self.folders.get_mut(&object.folder) {
                names.remove(&before);
                names.insert(name.to_owned(), handle);
            }
        }
        Ok(())
    }

    /// Moves `handle` to `folder`, on the same storage, where nothing has
    /// its name.
    ///
    /// # Errors
    ///
    /// Why the device did not: [`response::OPERATION_NOT_SUPPORTED`] for one
    /// that cannot.
    pub fn move_to(&mut self, handle: u32, folder: Folder) -> Result<(), Error> {
        if !self.info.knows(operation::MOVE_OBJECT) {
            return Err(Error::Said(response::OPERATION_NOT_SUPPORTED));
        }
        self.names(folder)?;
        self.known(handle)?;
        self.session.ask(operation::MOVE_OBJECT, &[handle, folder.storage, folder.handle])?;
        if let Some(object) = self.objects.get_mut(&handle) {
            let before = std::mem::replace(&mut object.folder, folder);
            let name = object.name.clone();
            if let Some(names) = self.folders.get_mut(&before) {
                names.remove(&name);
            }
            if let Some(names) = self.folders.get_mut(&folder) {
                names.insert(name, handle);
            }
        }
        Ok(())
    }

    /// Deletes `handle`, a file or an empty folder. The device would delete
    /// a folder with all that is in it, what it did not describe too, so it
    /// is asked anew right before.
    ///
    /// # Errors
    ///
    /// Why the device did not; [`Error::NotEmpty`] for a folder that it says
    /// has something in it.
    pub fn delete(&mut self, handle: u32) -> Result<(), Error> {
        self.known(handle)?;
        let _ = self.finish(handle);
        if let Some(&Object { is_folder: true, folder, .. }) = self.objects.get(&handle) {
            match self.is_empty(Folder { storage: folder.storage, handle }) {
                Ok(true) | Err(Error::Said(response::INVALID_OBJECT_HANDLE)) => {}
                Ok(false) => return Err(Error::NotEmpty),
                Err(error) => return Err(error),
            }
            // The session may be another by now, and its numbers with it.
            self.known(handle)?;
        }
        match self.session.ask(operation::DELETE_OBJECT, &[handle, 0]) {
            // It is gone already.
            Ok(_) | Err(Error::Said(response::INVALID_OBJECT_HANDLE)) => {
                self.forget(handle);
                Ok(())
            }
            Err(error) => {
                // Some of a folder may be gone.
                let object = self.objects.get(&handle);
                if let Some(&Object { is_folder: true, folder, .. }) = object {
                    self.folders.remove(&Folder { storage: folder.storage, handle });
                }
                Err(error)
            }
        }
    }

    fn begin_edit(&mut self, handle: u32) -> Result<(), Error> {
        self.known(handle)?;
        if !self.edits.contains(&handle) {
            self.session.ask(mtp::operation::BEGIN_EDIT_OBJECT, &[handle])?;
            self.edits.insert(handle);
        }
        Ok(())
    }

    /// What an error `why` of writing to `handle` was: phones do not say
    /// that they are full.
    fn why_not_written(&mut self, handle: u32, why: u16) -> Result<Error, Error> {
        let storage = self.objects.get(&handle).map(|object| object.folder.storage);
        let is_full = match storage {
            Some(storage) => self.free(storage)? < NO_ROOM,
            None => false,
        };
        Ok(Error::Said(if is_full { response::STORE_FULL } else { why }))
    }

    /// Notes that `handle` was changed now.
    fn touch(&mut self, handle: u32) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        if let Some(object) = self.objects.get_mut(&handle) {
            object.changed = now.ok().and_then(|now| i64::try_from(now.as_secs()).ok());
        }
    }
}

/// The parameters for byte `at` of `handle`.
pub(super) fn with_place(handle: u32, at: u64) -> [u32; 3] {
    [handle, (at & 0xffff_ffff) as u32, (at >> 32) as u32]
}
