// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An answer packed with gzip, unpacked as it comes.
//!
//! A kilobyte of gzip can hold a megabyte of zeros. So it is unpacked in
//! small steps, and the limit is looked at after each: what is over it was
//! in memory for one step alone.

use std::io::Write;

use bytes::Bytes;
use flate2::write::MultiGzDecoder;

/// How much is unpacked before the limit is looked at. It grows to a
/// megabyte at most.
const STEP: usize = 1024;

/// Why an answer is not unpacked further.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stuck {
    /// It is larger than there is room for.
    TooLarge,
    /// It is no gzip, or a piece is missing or wrong.
    Broken,
}

/// Unpacks an answer.
pub(crate) struct Unpacker(MultiGzDecoder<Vec<u8>>);

impl Unpacker {
    pub(crate) fn new() -> Unpacker {
        Unpacker(MultiGzDecoder::new(Vec::new()))
    }

    /// What `packed`, the next piece, holds, which may be nothing yet.
    pub(crate) fn push(&mut self, packed: &[u8], room: u64) -> Result<Bytes, Stuck> {
        for step in packed.chunks(STEP) {
            self.0.write_all(step).map_err(|_| Stuck::Broken)?;
            self.fits(room)?;
        }
        Ok(self.take())
    }

    /// What is left when the last piece was pushed.
    pub(crate) fn finish(&mut self, room: u64) -> Result<Bytes, Stuck> {
        self.0.try_finish().map_err(|_| Stuck::Broken)?;
        self.fits(room)?;
        Ok(self.take())
    }

    fn fits(&self, room: u64) -> Result<(), Stuck> {
        if self.0.get_ref().len() as u64 > room { Err(Stuck::TooLarge) } else { Ok(()) }
    }

    fn take(&mut self) -> Bytes {
        std::mem::take(self.0.get_mut()).into()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;
    use crate::chance::Chances;

    pub(crate) fn packed(bytes: &[u8]) -> Vec<u8> {
        let mut packer = GzEncoder::new(Vec::new(), Compression::best());
        packer.write_all(bytes).unwrap();
        packer.finish().unwrap()
    }

    fn unpacked(packed: &[u8], piece: usize, room: u64) -> Result<Vec<u8>, Stuck> {
        let mut unpacker = Unpacker::new();
        let mut all = Vec::new();
        for piece in packed.chunks(piece) {
            all.extend_from_slice(&unpacker.push(piece, room - all.len() as u64)?);
        }
        let left = room - all.len() as u64;
        all.extend_from_slice(&unpacker.finish(left)?);
        Ok(all)
    }

    #[test]
    fn an_answer_is_the_same_in_pieces_of_any_size() {
        let text = "soup and bread, ".repeat(5_000);
        let packed = packed(text.as_bytes());
        for piece in [1, 2, 9, 1_000, packed.len()] {
            assert_eq!(unpacked(&packed, piece, 1 << 20).unwrap(), text.as_bytes(), "{piece}");
        }
    }

    #[test]
    fn a_small_answer_that_grows_stops_at_the_limit() {
        let bomb = packed(&vec![0; 50_000_000]);
        assert!(bomb.len() < 60_000);
        let mut unpacker = Unpacker::new();
        assert_eq!(unpacker.push(&bomb, 1_000_000), Err(Stuck::TooLarge));
        assert!(unpacker.0.get_ref().len() < 3_000_000, "only a step is over the limit");
        assert_eq!(unpacked(&bomb, 100, 1_000_000), Err(Stuck::TooLarge));
    }

    #[test]
    fn an_answer_that_lost_its_end_is_broken() {
        let packed = packed(b"soup and bread");
        for end in 1..packed.len() {
            assert_eq!(unpacked(&packed[..end], 5, 1_000), Err(Stuck::Broken), "{end}");
        }
    }

    #[test]
    fn bytes_by_chance_are_refused_or_fit() {
        let good = packed("soup and bread, ".repeat(50).as_bytes());
        let mut chances = Chances::new(3);
        for _ in 0..3_000 {
            let mut bytes = good.clone();
            for _ in 0..=chances.below(4) {
                let at = chances.below(bytes.len());
                bytes[at] = u8::try_from(chances.below(256)).unwrap();
            }
            bytes.truncate(chances.below(bytes.len() + 1));
            if let Ok(all) = unpacked(&bytes, 1 + chances.below(40), 2_000) {
                assert!(all.len() <= 2_000);
            }
        }
    }
}
