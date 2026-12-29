// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the Media Transfer Protocol adds to PTP (MTP 1.1), as far as files
//! need it: the properties of objects, singly and as a list of a whole
//! folder's, and Android's operations to change a file in its place.

use crate::wire::Reader;

/// The number of MTP among the extensions of PTP.
pub const EXTENSION: u32 = 6;
/// The number that Windows' own devices give, which speak MTP too.
pub const EXTENSION_WINDOWS: u32 = 0xffff_ffff;

/// The operations' numbers.
pub mod operation {
    /// Say what a property of an object is.
    pub const GET_OBJECT_PROP_VALUE: u16 = 0x9803;
    /// Set one.
    pub const SET_OBJECT_PROP_VALUE: u16 = 0x9804;
    /// Say what the properties of many objects are.
    pub const GET_OBJECT_PROP_LIST: u16 = 0x9805;
    /// Android: send a part of an object, from anywhere in it.
    pub const GET_PARTIAL_OBJECT_64: u16 = 0x95c1;
    /// Android: write a part of an object.
    pub const SEND_PARTIAL_OBJECT: u16 = 0x95c2;
    /// Android: cut an object, or make it longer.
    pub const TRUNCATE_OBJECT: u16 = 0x95c3;
    /// Android: begin to change an object.
    pub const BEGIN_EDIT_OBJECT: u16 = 0x95c4;
    /// Android: the changes are done.
    pub const END_EDIT_OBJECT: u16 = 0x95c5;
}

/// The numbers of the properties of an object.
pub mod property {
    /// The storage it is on.
    pub const STORAGE: u16 = 0xdc01;
    /// What it holds.
    pub const FORMAT: u16 = 0xdc02;
    /// Its bytes, however many.
    pub const SIZE: u16 = 0xdc04;
    /// Its name.
    pub const NAME: u16 = 0xdc07;
    /// When it was taken or made.
    pub const CREATED: u16 = 0xdc08;
    /// When it was changed last.
    pub const CHANGED: u16 = 0xdc09;
    /// The folder it is in.
    pub const PARENT: u16 = 0xdc0b;
}

/// The numbers of the properties of a device.
pub mod device {
    /// The name its owner gave it.
    pub const NAME: u16 = 0xd402;
    /// What sort of device it takes itself for.
    pub const SORT: u16 = 0xd407;
}

/// All properties at once, in a request for a list.
pub const EVERY_PROPERTY: u32 = 0xffff_ffff;

/// The value of a property. Those that no file needs are read, so that what
/// comes after them is found, and are [`Value::Other`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A number of up to eight bytes, without a sign.
    Number(u64),
    /// A string.
    Text(String),
    /// A number with a sign or of sixteen bytes, or an array.
    Other,
}

/// The type of a number of four bytes.
pub const UINT32: u16 = 6;
/// The type of a string.
pub const STRING: u16 = 0xffff;
/// Set in the type of an array of what the rest of it says.
const ARRAY: u16 = 0x4000;

impl Value {
    /// Reads a value of the type numbered `kind`.
    pub fn read(kind: u16, reader: &mut Reader) -> Option<Value> {
        if kind == STRING {
            return reader.string().map(Value::Text);
        }
        // INT8 to UINT128, from 1 on, the signed ones odd.
        let size = |kind: u16| match kind {
            1 | 2 => Some(1),
            3 | 4 => Some(2),
            5 | 6 => Some(4),
            7 | 8 => Some(8),
            9 | 10 => Some(16),
            _ => None,
        };
        if kind & ARRAY != 0 {
            let size: usize = size(kind & !ARRAY)?;
            let count = usize::try_from(reader.u32()?).ok()?;
            reader.take(count.checked_mul(size)?)?;
            return Some(Value::Other);
        }
        Some(match kind {
            2 => Value::Number(reader.u8()?.into()),
            4 => Value::Number(reader.u16()?.into()),
            UINT32 => Value::Number(reader.u32()?.into()),
            8 => Value::Number(reader.u64()?),
            _ => {
                reader.take(size(kind)?)?;
                Value::Other
            }
        })
    }

    /// The number it is.
    #[must_use]
    pub fn number(&self) -> Option<u64> {
        if let Value::Number(number) = self { Some(*number) } else { None }
    }

    /// The text it is.
    #[must_use]
    pub fn into_text(self) -> Option<String> {
        if let Value::Text(text) = self { Some(text) } else { None }
    }
}

/// Reads the list of properties `bytes`, and calls `each` with the handle,
/// the property and the value of every one. False if it breaks off before
/// as many as it says; what was read until then has been told.
pub fn read_list(bytes: &[u8], mut each: impl FnMut(u32, u16, Value)) -> bool {
    let mut reader = Reader::new(bytes);
    let Some(count) = reader.u32() else { return false };
    (0..count).all(|_| {
        let mut next = || {
            let (handle, property) = (reader.u32()?, reader.u16()?);
            let kind = reader.u16()?;
            Some((handle, property, Value::read(kind, &mut reader)?))
        };
        next().map(|(handle, property, value)| each(handle, property, value)).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::{Value, property, read_list};
    use crate::wire::{Reader, Writer};

    /// All that `read_list` tells of `bytes`, and whether they were whole.
    fn listed(bytes: &[u8]) -> (Vec<(u32, u16, Value)>, bool) {
        let mut all = Vec::new();
        let whole = read_list(bytes, |handle, property, value| all.push((handle, property, value)));
        (all, whole)
    }

    #[test]
    fn a_list_is_read_past_what_no_file_needs() {
        let list = Writer::default()
            .u32(4)
            .u32(9)
            .u16(property::SIZE)
            .u16(8)
            .u64(5 << 30)
            // A UINT128, and an array of UINT16.
            .u32(9)
            .u16(0xdc41)
            .u16(10)
            .u64(1)
            .u64(2)
            .u32(9)
            .u16(0xd000)
            .u16(0x4004)
            .u32(2)
            .u16(7)
            .u16(8)
            .u32(9)
            .u16(property::NAME)
            .u16(0xffff)
            .string("a.mp4")
            .done();
        let (all, whole) = listed(&list);
        assert!(whole);
        assert_eq!(all[0], (9, property::SIZE, Value::Number(5 << 30)));
        assert_eq!((&all[1].2, &all[2].2), (&Value::Other, &Value::Other));
        assert_eq!(all[3], (9, property::NAME, Value::Text("a.mp4".into())));
        // One byte less, and it says so.
        let (all, whole) = listed(&list[..list.len() - 1]);
        assert_eq!((all.len(), whole), (3, false));
    }

    #[test]
    fn a_count_that_nothing_follows_ends_at_once() {
        assert_eq!(listed(&[0xff; 4]), (Vec::new(), false));
        assert_eq!(listed(&[0; 4]), (Vec::new(), true));
        assert_eq!(listed(&[0; 3]), (Vec::new(), false));
    }

    #[test]
    fn a_type_there_is_not_is_no_value() {
        for kind in [0, 11, 0x4000, 0x400b, 0x8002] {
            assert_eq!(Value::read(kind, &mut Reader::new(&[0; 32])), None, "{kind:#x}");
        }
        let long = [0xff; 32];
        assert_eq!(Value::read(0x400a, &mut Reader::new(&long)), None);
    }
}
