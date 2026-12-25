// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Picture Transfer Protocol's messages (ISO 15740), as they go over
//! USB: the containers everything travels in, the numbers of operations,
//! answers and events, and what a device says of itself, its storages and
//! its objects. MTP adds to them what is in [`crate::mtp`].
//!
//! An object is a photo, another file or a folder. A device names each by a
//! number, its handle, which stays its own until the session ends.

use crate::wire::{Reader, Writer};

/// What a device is asked to do: the operations' numbers.
pub mod operation {
    /// Say what it is ([`DeviceInfo`](super::DeviceInfo)).
    pub const GET_DEVICE_INFO: u16 = 0x1001;
    /// Begin a session.
    pub const OPEN_SESSION: u16 = 0x1002;
    /// End it.
    pub const CLOSE_SESSION: u16 = 0x1003;
    /// Name its storages.
    pub const GET_STORAGE_IDS: u16 = 0x1004;
    /// Say what a storage is ([`StorageInfo`](super::StorageInfo)).
    pub const GET_STORAGE_INFO: u16 = 0x1005;
    /// Name the objects in a folder.
    pub const GET_OBJECT_HANDLES: u16 = 0x1007;
    /// Say what an object is ([`ObjectInfo`](super::ObjectInfo)).
    pub const GET_OBJECT_INFO: u16 = 0x1008;
    /// Send an object, whole.
    pub const GET_OBJECT: u16 = 0x1009;
    /// Send the small picture of one.
    pub const GET_THUMB: u16 = 0x100a;
    /// Delete an object, a folder with all that is in it.
    pub const DELETE_OBJECT: u16 = 0x100b;
    /// Make an object: what it is.
    pub const SEND_OBJECT_INFO: u16 = 0x100c;
    /// And then what is in it.
    pub const SEND_OBJECT: u16 = 0x100d;
    /// Say what a property of the device is set to.
    pub const GET_DEVICE_PROP_VALUE: u16 = 0x1015;
    /// Move an object to another folder.
    pub const MOVE_OBJECT: u16 = 0x1019;
    /// Send a part of an object, from below 4 GiB.
    pub const GET_PARTIAL_OBJECT: u16 = 0x101b;
}

/// How a device answers: the responses' numbers.
pub mod response {
    /// It did it.
    pub const OK: u16 = 0x2001;
    /// There is no session.
    pub const SESSION_NOT_OPEN: u16 = 0x2003;
    /// It does not know the operation.
    pub const OPERATION_NOT_SUPPORTED: u16 = 0x2005;
    /// It does not take one of the parameters.
    pub const PARAMETER_NOT_SUPPORTED: u16 = 0x2006;
    /// It has no such storage.
    pub const INVALID_STORAGE_ID: u16 = 0x2008;
    /// It has no such object.
    pub const INVALID_OBJECT_HANDLE: u16 = 0x2009;
    /// The storage has no room.
    pub const STORE_FULL: u16 = 0x200c;
    /// The object may not be changed.
    pub const OBJECT_WRITE_PROTECTED: u16 = 0x200d;
    /// The storage may not be changed.
    pub const STORE_READ_ONLY: u16 = 0x200e;
    /// It does not let this computer do it: a phone nobody has unlocked, or
    /// whose owner has not said yes.
    pub const ACCESS_DENIED: u16 = 0x200f;
    /// The storage is not there now, as a phone's is while it is locked.
    pub const STORE_NOT_AVAILABLE: u16 = 0x2013;
    /// It has something else to do.
    pub const DEVICE_BUSY: u16 = 0x2019;
    /// It has no such folder.
    pub const INVALID_PARENT_OBJECT: u16 = 0x201a;
    /// There is a session already.
    pub const SESSION_ALREADY_OPEN: u16 = 0x201e;
    /// The host took the transaction back.
    pub const TRANSACTION_CANCELLED: u16 = 0x201f;
    /// MTP: the file is larger than the storage takes.
    pub const OBJECT_TOO_LARGE: u16 = 0xa809;
}

/// What a device tells of by itself: the events' numbers.
pub mod event {
    /// The host's word for taking a transaction back.
    pub const CANCEL_TRANSACTION: u16 = 0x4001;
    /// An object came: its handle.
    pub const OBJECT_ADDED: u16 = 0x4002;
    /// An object went: its handle.
    pub const OBJECT_REMOVED: u16 = 0x4003;
    /// A storage came: its number.
    pub const STORE_ADDED: u16 = 0x4004;
    /// A storage went: its number.
    pub const STORE_REMOVED: u16 = 0x4005;
    /// An object is not what it was: its handle.
    pub const OBJECT_INFO_CHANGED: u16 = 0x4007;
    /// The device is not what it was.
    pub const DEVICE_INFO_CHANGED: u16 = 0x4008;
    /// It started over, and the session is gone.
    pub const DEVICE_RESET: u16 = 0x400b;
    /// A storage's room changed: its number.
    pub const STORAGE_INFO_CHANGED: u16 = 0x400c;
}

/// What an object holds: the formats' numbers.
pub mod format {
    /// Something without a number of its own.
    pub const UNDEFINED: u16 = 0x3000;
    /// A folder, or another group of objects.
    pub const ASSOCIATION: u16 = 0x3001;
}

/// The kind of an [`format::ASSOCIATION`] that is a folder.
pub const FOLDER: u16 = 0x0001;
/// The parent that stands for a storage's own top, where 0 stands for all
/// folders at once.
pub const TOP: u32 = 0xffff_ffff;
/// The size of an object of 4 GiB or more, and the length of a container of
/// that much.
pub const UNKNOWN: u32 = 0xffff_ffff;

/// The bytes a container starts with: its length, kind, code and transaction.
pub const HEADER: usize = 12;
/// The most parameters of a command, an answer or an event.
pub const PARAMETERS: usize = 5;

/// What a container holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What the device is asked.
    Command,
    /// The bytes of an operation, either way.
    Data,
    /// How the operation went.
    Response,
    /// What the device tells of by itself.
    Event,
}

/// The start of a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Its bytes, these among them; [`UNKNOWN`] for 4 GiB or more.
    pub length: u32,
    /// What it holds.
    pub kind: Kind,
    /// The operation, response or event.
    pub code: u16,
    /// The transaction it belongs to.
    pub transaction: u32,
}

impl Header {
    /// Reads the container that starts with `bytes`: its header, and what of
    /// the rest is there. None if that is no container.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<(Header, &[u8])> {
        let mut reader = Reader::new(bytes);
        let length = reader.u32().filter(|&length| length as usize >= HEADER)?;
        let kind = match reader.u16()? {
            1 => Kind::Command,
            2 => Kind::Data,
            3 => Kind::Response,
            4 => Kind::Event,
            _ => return None,
        };
        let header = Header { length, kind, code: reader.u16()?, transaction: reader.u32()? };
        let rest = reader.left();
        Some((header, &rest[..rest.len().min(length as usize - HEADER)]))
    }

    /// Its bytes.
    #[must_use]
    pub fn write(self) -> [u8; HEADER] {
        let kind: u16 = match self.kind {
            Kind::Command => 1,
            Kind::Data => 2,
            Kind::Response => 3,
            Kind::Event => 4,
        };
        let mut bytes = [0; HEADER];
        bytes[..4].copy_from_slice(&self.length.to_le_bytes());
        bytes[4..6].copy_from_slice(&kind.to_le_bytes());
        bytes[6..8].copy_from_slice(&self.code.to_le_bytes());
        bytes[8..].copy_from_slice(&self.transaction.to_le_bytes());
        bytes
    }
}

/// The parameters in the `rest` of a container; those it leaves out are 0.
#[must_use]
pub fn parameters(rest: &[u8]) -> [u32; PARAMETERS] {
    let mut reader = Reader::new(rest);
    std::array::from_fn(|_| reader.u32().unwrap_or(0))
}

/// What a device says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Whose words it speaks besides PTP's: 6 for MTP, or a camera's maker.
    pub extension: u32,
    /// The names and versions of what it adds, such as `android.com: 1.0`.
    pub extensions: String,
    /// The operations it knows.
    pub operations: Vec<u16>,
    /// The properties of its own that it tells.
    pub properties: Vec<u16>,
    /// Who made it.
    pub maker: String,
    /// What it is.
    pub model: String,
    /// Its own number.
    pub serial: String,
}

impl DeviceInfo {
    /// Reads the dataset `bytes`. Some devices leave out what comes after
    /// their operations, which then is empty.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<DeviceInfo> {
        let mut reader = Reader::new(bytes);
        let _version = reader.u16()?;
        let extension = reader.u32()?;
        let _extension_version = reader.u16()?;
        let extensions = reader.string()?;
        let _mode = reader.u16()?;
        let mut info = DeviceInfo {
            extension,
            extensions,
            operations: reader.u16s()?,
            ..DeviceInfo::default()
        };
        let _ = info.read_rest(&mut reader);
        Some(info)
    }

    fn read_rest(&mut self, reader: &mut Reader) -> Option<()> {
        let _events = reader.u16s()?;
        self.properties = reader.u16s()?;
        let (_makes, _shows) = (reader.u16s()?, reader.u16s()?);
        self.maker = reader.string()?;
        self.model = reader.string()?;
        let _version = reader.string()?;
        self.serial = reader.string()?;
        Some(())
    }

    /// Whether it knows `operation`.
    #[must_use]
    pub fn knows(&self, operation: u16) -> bool {
        self.operations.contains(&operation)
    }
}

/// What a device says of a storage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageInfo {
    /// How its files are laid out: 1 for a list with no folders, 2 for
    /// folders, 3 for a camera's `DCIM`.
    pub layout: u16,
    /// What may be done: 0 all, 1 only reading, 2 reading and deleting.
    pub access: u16,
    /// Its bytes.
    pub capacity: u64,
    /// The bytes free.
    pub free: u64,
    /// What it is, such as `Internal shared storage`.
    pub description: String,
    /// The name its owner gave it.
    pub label: String,
}

impl StorageInfo {
    /// Reads the dataset `bytes`.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<StorageInfo> {
        let mut reader = Reader::new(bytes);
        let _kind = reader.u16()?;
        let (layout, access) = (reader.u16()?, reader.u16()?);
        let (capacity, free) = (reader.u64()?, reader.u64()?);
        let _photos = reader.u32()?;
        let description = reader.string().unwrap_or_default();
        let label = reader.string().unwrap_or_default();
        Some(StorageInfo { layout, access, capacity, free, description, label })
    }
}

/// What a device says of an object.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectInfo {
    /// The storage it is on.
    pub storage: u32,
    /// What it holds.
    pub format: u16,
    /// Its bytes; [`UNKNOWN`] for as many or more.
    pub size: u64,
    /// The bytes of its small picture; 0 for none.
    pub thumb: u32,
    /// The folder it is in; 0 for the storage's own top.
    pub parent: u32,
    /// Its name.
    pub name: String,
    /// When it was taken, by the device's clock.
    pub taken: String,
    /// When it was changed last, likewise.
    pub changed: String,
}

impl ObjectInfo {
    /// Reads the dataset `bytes`.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<ObjectInfo> {
        let info = Self::read_with(bytes, false)?;
        // Some of Samsung's phones write the size in eight bytes, which
        // puts the name four bytes on: then there is none where it belongs.
        if info.name.is_empty()
            && let Some(wide) = Self::read_with(bytes, true)
            && !wide.name.is_empty()
        {
            return Some(wide);
        }
        Some(info)
    }

    /// [`ObjectInfo::read`], with a size of eight bytes if it `is_wide`.
    fn read_with(bytes: &[u8], is_wide: bool) -> Option<ObjectInfo> {
        let mut reader = Reader::new(bytes);
        let (storage, format) = (reader.u32()?, reader.u16()?);
        let _protection = reader.u16()?;
        let size = if is_wide { reader.u64()? } else { reader.u32()?.into() };
        let _thumb_format = reader.u16()?;
        let thumb = reader.u32()?;
        // The widths, heights and depth of both pictures.
        reader.take(5 * 4)?;
        let parent = reader.u32()?;
        // What kind of folder it is, and its place in a sequence.
        reader.take(2 + 4 + 4)?;
        Some(ObjectInfo {
            storage,
            format,
            size,
            thumb,
            parent,
            name: reader.string()?,
            taken: reader.string().unwrap_or_default(),
            changed: reader.string().unwrap_or_default(),
        })
    }

    /// The dataset that makes such an object.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let folder = if self.format == format::ASSOCIATION { FOLDER } else { 0 };
        let pictures = [0; 5];
        let head = Writer::default()
            .u32(self.storage)
            .u16(self.format)
            .u16(0)
            .u32(u32::try_from(self.size).unwrap_or(UNKNOWN))
            .u16(0)
            .u32(self.thumb);
        pictures
            .into_iter()
            .fold(head, Writer::u32)
            .u32(self.parent)
            .u16(folder)
            .u32(0)
            .u32(0)
            .string(&self.name)
            .string(&self.taken)
            .string(&self.changed)
            .string("")
            .done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_container_reads_as_it_was_written_and_no_longer_than_it_says() {
        let header = Header { length: 16, kind: Kind::Response, code: 0x2001, transaction: 7 };
        let mut bytes = header.write().to_vec();
        bytes.extend([5, 0, 0, 0, 9, 9]);
        let (read, rest) = Header::read(&bytes).unwrap();
        assert_eq!((read, rest), (header, &[5, 0, 0, 0][..]));
        assert_eq!(parameters(rest), [5, 0, 0, 0, 0]);
        assert_eq!(Header::read(&bytes[..11]), None);
        bytes[0] = 11;
        assert_eq!(Header::read(&bytes), None, "shorter than its own start");
        bytes[0] = 16;
        bytes[4] = 5;
        assert_eq!(Header::read(&bytes), None, "no kind there is");
    }

    #[test]
    fn a_device_that_stops_after_its_operations_is_read() {
        let start = Writer::default().u16(100).u32(6).u16(100).string("android.com: 1.0;").u16(0);
        let cut = start.u32(1).u16(operation::GET_OBJECT);
        let info = DeviceInfo::read(&cut.clone().done()).unwrap();
        assert!(info.knows(operation::GET_OBJECT) && !info.knows(operation::GET_THUMB));
        assert_eq!(info.model, "");
        let whole = cut.u32(0).u32(1).u16(0xd402).u32(0).u32(0);
        let whole = whole.string("Google").string("Pixel 9").string("1").string("X1").done();
        let info = DeviceInfo::read(&whole).unwrap();
        assert_eq!((info.maker.as_str(), info.model.as_str()), ("Google", "Pixel 9"));
        assert_eq!((info.properties, info.serial.as_str()), (vec![0xd402], "X1"));
        assert_eq!(DeviceInfo::read(&whole[..20]), None);
    }

    #[test]
    fn an_object_reads_as_it_was_written() {
        let info = ObjectInfo {
            storage: 0x1_0001,
            format: 0x3801,
            size: 3_000_000,
            thumb: 0,
            parent: 12,
            name: "IMG_0001.JPG".into(),
            taken: "20261224T080910".into(),
            changed: String::new(),
        };
        assert_eq!(ObjectInfo::read(&info.write()), Some(info.clone()));
        let large = ObjectInfo { size: 5 << 30, ..info };
        assert_eq!(ObjectInfo::read(&large.write()).unwrap().size, u64::from(UNKNOWN));
    }

    #[test]
    fn a_size_of_eight_bytes_is_seen_by_where_the_name_is() {
        let bytes = Writer::default().u32(1).u16(0x3801).u16(0).u64(77).u16(0).u32(5);
        let bytes = [0; 5].into_iter().fold(bytes, Writer::u32).u32(3).u16(0).u32(0).u32(0);
        let info = ObjectInfo::read(&bytes.string("a.jpg").string("").string("").done()).unwrap();
        assert_eq!((info.size, info.parent, info.name.as_str()), (77, 3, "a.jpg"));
    }

    #[test]
    fn a_storage_without_names_is_read() {
        let bytes = Writer::default().u16(3).u16(2).u16(0).u64(100).u64(40).u32(UNKNOWN).done();
        let info = StorageInfo::read(&bytes).unwrap();
        assert_eq!((info.capacity, info.free, info.description.as_str()), (100, 40, ""));
    }
}
