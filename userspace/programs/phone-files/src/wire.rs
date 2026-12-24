// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bytes PTP and MTP are written in (ISO 15740, 5.3): little-endian
//! numbers, strings of UTF-16 with their length first, and arrays with their
//! count first.
//!
//! All that [`Reader`] reads was written by a phone. It never reads past
//! the end, and makes nothing larger than the bytes there are.

/// Reads what a phone wrote, from the start on. Each read says `None` when
/// too little is left, and then leaves the reader where it was.
#[derive(Clone, Debug)]
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// Reads `bytes`.
    #[must_use]
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader(bytes)
    }

    /// The bytes not read yet.
    #[must_use]
    pub fn left(&self) -> &'a [u8] {
        self.0
    }

    /// The next `count` bytes.
    pub fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, left) = self.0.split_at_checked(count)?;
        self.0 = left;
        Some(taken)
    }

    fn number<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (number, left) = self.0.split_first_chunk::<N>()?;
        self.0 = left;
        Some(*number)
    }

    /// A UINT8.
    pub fn u8(&mut self) -> Option<u8> {
        self.number::<1>().map(|[byte]| byte)
    }

    /// A UINT16.
    pub fn u16(&mut self) -> Option<u16> {
        self.number().map(u16::from_le_bytes)
    }

    /// A UINT32.
    pub fn u32(&mut self) -> Option<u32> {
        self.number().map(u32::from_le_bytes)
    }

    /// A UINT64.
    pub fn u64(&mut self) -> Option<u64> {
        self.number().map(u64::from_le_bytes)
    }

    /// A string: how many units of UTF-16 it has, its end among them, and
    /// the units. What is no text in it reads as U+FFFD.
    pub fn string(&mut self) -> Option<String> {
        let mut ahead = self.clone();
        let count = usize::from(ahead.u8()?);
        let units = ahead.take(2 * count)?.as_chunks::<2>().0;
        let units =
            units.iter().map(|&unit| u16::from_le_bytes(unit)).take_while(|&unit| unit != 0);
        let text = char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
        let text = text.collect();
        *self = ahead;
        Some(text)
    }

    /// An array of UINT16.
    pub fn u16s(&mut self) -> Option<Vec<u16>> {
        self.array(|each: &[u8; 2]| u16::from_le_bytes(*each))
    }

    /// An array of UINT32.
    pub fn u32s(&mut self) -> Option<Vec<u32>> {
        self.array(|each: &[u8; 4]| u32::from_le_bytes(*each))
    }

    fn array<T, const N: usize>(&mut self, read: impl Fn(&[u8; N]) -> T) -> Option<Vec<T>> {
        let mut ahead = self.clone();
        let count = usize::try_from(ahead.u32()?).ok()?;
        let elements = ahead.take(count.checked_mul(N)?)?.as_chunks::<N>().0;
        *self = ahead;
        Some(elements.iter().map(read).collect())
    }
}

/// The most units of UTF-16 a string has, without its end.
pub const STRING_MAX: usize = 254;

/// Writes what a phone reads, one after the other.
#[derive(Clone, Debug, Default)]
pub struct Writer(Vec<u8>);

impl Writer {
    /// Adds a UINT8.
    #[must_use]
    pub fn u8(mut self, number: u8) -> Writer {
        self.0.push(number);
        self
    }

    /// Adds a UINT16.
    #[must_use]
    pub fn u16(mut self, number: u16) -> Writer {
        self.0.extend(number.to_le_bytes());
        self
    }

    /// Adds a UINT32.
    #[must_use]
    pub fn u32(mut self, number: u32) -> Writer {
        self.0.extend(number.to_le_bytes());
        self
    }

    /// Adds a UINT64.
    #[must_use]
    pub fn u64(mut self, number: u64) -> Writer {
        self.0.extend(number.to_le_bytes());
        self
    }

    /// Adds `text`, cut to [`STRING_MAX`] units.
    #[must_use]
    pub fn string(mut self, text: &str) -> Writer {
        let mut units = Vec::with_capacity(text.len() + 1);
        for c in text.chars().take_while(|&c| c != '\0') {
            if units.len() + c.len_utf16() > STRING_MAX {
                break;
            }
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
        if units.is_empty() {
            return self.u8(0);
        }
        units.push(0);
        // At most STRING_MAX and the end.
        self.0.push(u8::try_from(units.len()).unwrap_or(u8::MAX));
        self.0.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        self
    }

    /// All that was added.
    #[must_use]
    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{Reader, STRING_MAX, Writer};

    #[test]
    fn what_is_written_reads_back() {
        let bytes =
            Writer::default().u8(1).u16(2).u32(3).u64(4).string("Pâté 🐕").string("").done();
        let mut reader = Reader::new(&bytes);
        assert_eq!((reader.u8(), reader.u16()), (Some(1), Some(2)));
        assert_eq!((reader.u32(), reader.u64()), (Some(3), Some(4)));
        assert_eq!(reader.string().as_deref(), Some("Pâté 🐕"));
        assert_eq!(reader.string().as_deref(), Some(""));
        assert!(reader.left().is_empty());
    }

    #[test]
    fn a_count_the_bytes_do_not_hold_reads_as_nothing_and_moves_nothing() {
        let mut reader = Reader::new(&[0xff, 0xff, 0xff, 0xff, 1, 0, 0, 0]);
        assert_eq!(reader.u32s(), None);
        assert_eq!(reader.u16s(), None);
        assert_eq!(reader.string(), None);
        assert_eq!(reader.left().len(), 8);
        let mut reader = Reader::new(&[2, 0, 0, 0, 1, 0, 0, 0, 9, 0, 0, 0]);
        assert_eq!(reader.u32s(), Some(vec![1, 9]));
    }

    #[test]
    fn a_string_ends_at_its_end_and_reads_half_a_character_as_a_mark() {
        assert_eq!(Reader::new(&[3, b'a', 0, 0, 0, b'b', 0]).string().as_deref(), Some("a"));
        assert_eq!(Reader::new(&[1, b'a', 0]).string().as_deref(), Some("a"));
        assert_eq!(Reader::new(&[1, 0, 0xd8]).string().as_deref(), Some("\u{fffd}"));
    }

    #[test]
    fn a_long_name_is_cut_between_two_characters() {
        let bytes = Writer::default().string(&"🐕".repeat(200)).done();
        assert_eq!(usize::from(bytes[0]), STRING_MAX + 1);
        assert_eq!(Reader::new(&bytes).string(), Some("🐕".repeat(127)));
    }
}
