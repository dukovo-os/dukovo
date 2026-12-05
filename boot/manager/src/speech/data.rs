// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speech.dat`, the file of the recorded voice (design 4.4), which `ob`
//! joins from `boot/speech/clips.toml` and the boot manager reads from the
//! partition it started from.
//!
//! A file is "DKSP", a version (2 bytes), the sample rate (4), the count of
//! clips (2), a table with an entry for each clip and then the clips'
//! bytes. An entry is 16 bytes: the offset of the clip's bytes from the
//! start of the file (4), their length (4), the count of samples (4), the
//! start predictor (2, signed) and the start step index (1) and a zero
//! byte. The entries follow the vocabulary's order, so a clip's entry is
//! [`Clip::index`]. All numbers are little endian.
//!
//! The boot manager names the file by the SHA-256 it was built with
//! ([`EXPECTED`], from `ob`) and reads it only if [`check`] says the whole
//! file has that hash, so [`parse`] is never given a file `ob` did not
//! write; it still checks every bound, since a damaged partition is what
//! a hash does not make safe to read. `ob` writes the file with [`write`]
//! (the `make` feature). When the menu does not speak, look first at
//! whether `EFI/Dukovo/speech-<hash>.dat` is on the partition the manager
//! started from, with the name [`file_name`] gives.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use startup_image::hash::{self, Sha256};

use super::adpcm::{Decoder, MAX_INDEX};
use super::vocabulary::{Clip, VOCABULARY};

/// The first bytes of the file.
const MAGIC: &[u8; 4] = b"DKSP";
/// The version of the file's format.
const VERSION: u16 = 1;
/// The sample rate of every clip, eSpeak NG's own.
pub const RATE: u32 = 22_050;
/// The bytes before the table.
const HEADER: usize = 12;
/// The bytes of a table entry.
const ENTRY: usize = 16;

// `EXPECTED`, the SHA-256 of the `speech.dat` this boot manager was built
// with, from `ob`'s `DUKOVO_SPEECH_SHA256`.
include!(concat!(env!("OUT_DIR"), "/speech_hash.rs"));

/// The name of the speech file for the hash `hash`:
/// `speech-<first 16 hex digits>.dat`.
#[must_use]
pub fn name_of(hash: &[u8; 32]) -> String {
    format!("speech-{}.dat", &hash::to_hex(hash)[..16])
}

/// The name of the file this boot manager reads, if it has one.
#[must_use]
pub fn file_name() -> Option<String> {
    EXPECTED.as_ref().map(name_of)
}

/// Whether `bytes` is the file with the hash `expected`.
#[must_use]
pub fn check(bytes: &[u8], expected: &[u8; 32]) -> bool {
    let mut digest = Sha256::default();
    digest.update(bytes);
    digest.finish() == *expected
}

/// Why a file cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damaged {
    /// The bytes end before the header or the table does.
    Short,
    /// The file does not start with "DKSP".
    Magic,
    /// The file is of another version.
    Version,
    /// The clips are not at [`RATE`].
    Rate,
    /// The count of clips is not the vocabulary's.
    Count,
    /// A clip's bytes are not inside the file after the table.
    Clip,
    /// A clip has more samples than its bytes hold.
    Samples,
    /// A clip starts at a step index the table does not have.
    Index,
    /// A number does not fit its place in the file.
    Big,
}

/// One clip's place in the file.
#[derive(Clone, Copy, Debug)]
struct Entry<'a> {
    bytes: &'a [u8],
    samples: usize,
    predictor: i16,
    index: u8,
}

/// The clips of a file that has been read.
#[derive(Clone, Debug)]
pub struct Speech<'a> {
    clips: Vec<Entry<'a>>,
}

/// The little-endian number at `at`, in bytes known to be long enough.
fn le(bytes: &[u8], at: usize, size: usize) -> usize {
    bytes[at..at + size].iter().rev().fold(0, |sum, &byte| (sum << 8) | usize::from(byte))
}

/// Reads the file `bytes`, which is the whole of it.
///
/// # Errors
///
/// [`Damaged`] for a file that is short, of another kind, version or rate,
/// that has not the vocabulary's count of clips, or whose clips are outside
/// it, hold fewer samples than they say or start at a step the table lacks.
pub fn parse(bytes: &[u8]) -> Result<Speech<'_>, Damaged> {
    if bytes.len() < HEADER {
        return Err(Damaged::Short);
    }
    if &bytes[..4] != MAGIC {
        return Err(Damaged::Magic);
    }
    if le(bytes, 4, 2) != usize::from(VERSION) {
        return Err(Damaged::Version);
    }
    if le(bytes, 6, 4) != RATE as usize {
        return Err(Damaged::Rate);
    }
    if le(bytes, 10, 2) != VOCABULARY.len() {
        return Err(Damaged::Count);
    }
    // The count is the vocabulary's, a few hundred, so this cannot overflow.
    let table_end = HEADER + VOCABULARY.len() * ENTRY;
    if bytes.len() < table_end {
        return Err(Damaged::Short);
    }
    let mut clips = Vec::with_capacity(VOCABULARY.len());
    for at in (HEADER..table_end).step_by(ENTRY) {
        let entry = &bytes[at..at + ENTRY];
        let (offset, length, samples) = (le(entry, 0, 4), le(entry, 4, 4), le(entry, 8, 4));
        let end = offset.checked_add(length).ok_or(Damaged::Clip)?;
        if offset < table_end || end > bytes.len() {
            return Err(Damaged::Clip);
        }
        if samples > length.saturating_mul(2) {
            return Err(Damaged::Samples);
        }
        if entry[14] > MAX_INDEX {
            return Err(Damaged::Index);
        }
        clips.push(Entry {
            bytes: &bytes[offset..end],
            samples,
            predictor: i16::from_le_bytes([entry[12], entry[13]]),
            index: entry[14],
        });
    }
    Ok(Speech { clips })
}

impl<'a> Speech<'a> {
    /// The samples of `clip`, at [`RATE`].
    #[must_use]
    pub fn clip(&self, clip: Clip) -> Decoder<'a> {
        // `parse` made an entry for each of the vocabulary's clips.
        let entry = &self.clips[clip.index()];
        Decoder::new(entry.predictor, entry.index, entry.bytes, entry.samples)
    }
}

/// The file for `clips`, in the vocabulary's order.
///
/// # Errors
///
/// [`Damaged::Count`] when there is not a clip for each entry of the
/// vocabulary, [`Damaged::Index`] for a clip that starts at a step the
/// table lacks, and [`Damaged::Big`] for a number that does not fit.
#[cfg(any(test, feature = "make"))]
pub fn write(clips: &[super::adpcm::Encoded]) -> Result<Vec<u8>, Damaged> {
    if clips.len() != VOCABULARY.len() {
        return Err(Damaged::Count);
    }
    let big = |_| Damaged::Big;
    let mut out = Vec::from(&MAGIC[..]);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&u16::try_from(clips.len()).map_err(big)?.to_le_bytes());
    let mut offset = HEADER + clips.len() * ENTRY;
    for clip in clips {
        if clip.index > MAX_INDEX {
            return Err(Damaged::Index);
        }
        out.extend_from_slice(&u32::try_from(offset).map_err(big)?.to_le_bytes());
        out.extend_from_slice(&u32::try_from(clip.bytes.len()).map_err(big)?.to_le_bytes());
        out.extend_from_slice(&u32::try_from(clip.samples).map_err(big)?.to_le_bytes());
        out.extend_from_slice(&clip.predictor.to_le_bytes());
        out.extend_from_slice(&[clip.index, 0]);
        offset += clip.bytes.len();
    }
    for clip in clips {
        out.extend_from_slice(&clip.bytes);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::adpcm::{self, Encoded};
    use super::*;

    /// One clip for each entry of the vocabulary, the entry's own length
    /// in samples of a rising tone, so that each clip differs.
    fn clips() -> Vec<Encoded> {
        (0..VOCABULARY.len())
            .map(|at| {
                let sound: Vec<i16> = (0..(at % 9 + 3) * 10)
                    .map(|n| i16::try_from((n * 37 + at * 11) % 3000).unwrap())
                    .collect();
                adpcm::encode(&sound)
            })
            .collect()
    }

    fn good() -> Vec<u8> {
        write(&clips()).unwrap()
    }

    #[test]
    fn a_file_reads_back_as_it_was_written() {
        let (written, bytes) = (clips(), good());
        let speech = parse(&bytes).unwrap();
        for (at, clip) in written.iter().enumerate() {
            let heard: Vec<i16> = speech.clip(Clip(u16::try_from(at).unwrap())).collect();
            let wanted: Vec<i16> =
                Decoder::new(clip.predictor, clip.index, &clip.bytes, clip.samples).collect();
            assert_eq!(heard, wanted, "{}", VOCABULARY[at]);
            assert_eq!(heard.len(), clip.samples);
        }
        assert_eq!(&bytes[..4], b"DKSP");
    }

    #[test]
    fn the_same_clips_make_the_same_file() {
        assert_eq!(good(), good());
    }

    /// `bytes` with the number at `at` (of `size` bytes) set to `value`.
    fn with(mut bytes: Vec<u8>, at: usize, size: usize, value: usize) -> Vec<u8> {
        bytes[at..at + size].copy_from_slice(&value.to_le_bytes()[..size]);
        bytes
    }

    /// The table entry of clip `at`, as an offset into the file.
    fn entry(at: usize) -> usize {
        HEADER + at * ENTRY
    }

    #[test]
    fn each_kind_of_damage_is_named() {
        let bytes = good();
        assert_eq!(parse(&bytes[..HEADER - 1]).unwrap_err(), Damaged::Short);
        assert_eq!(parse(&[]).unwrap_err(), Damaged::Short);
        let mut wrong = bytes.clone();
        wrong[0] = b'X';
        assert_eq!(parse(&wrong).unwrap_err(), Damaged::Magic);
        assert_eq!(parse(&with(bytes.clone(), 4, 2, 2)).unwrap_err(), Damaged::Version);
        assert_eq!(parse(&with(bytes.clone(), 6, 4, 48_000)).unwrap_err(), Damaged::Rate);
        let fewer = VOCABULARY.len() - 1;
        assert_eq!(parse(&with(bytes.clone(), 10, 2, fewer)).unwrap_err(), Damaged::Count);
        assert_eq!(parse(&with(bytes.clone(), 10, 2, 0)).unwrap_err(), Damaged::Count);
        let table_end = entry(VOCABULARY.len());
        assert_eq!(parse(&bytes[..table_end - 1]).unwrap_err(), Damaged::Short, "a short table");
        assert_eq!(parse(&bytes[..table_end]).unwrap_err(), Damaged::Clip, "no clips after it");
    }

    #[test]
    fn a_clip_outside_the_file_is_refused() {
        let bytes = good();
        let last = entry(VOCABULARY.len() - 1);
        let (offset, length) = (le(&bytes, last, 4), le(&bytes, last + 4, 4));
        assert_eq!(offset + length, bytes.len(), "the last clip ends the file");
        let past = with(bytes.clone(), last + 4, 4, length + 1);
        assert_eq!(parse(&past).unwrap_err(), Damaged::Clip);
        let beyond = with(bytes.clone(), last, 4, bytes.len());
        assert_eq!(parse(&beyond).unwrap_err(), Damaged::Clip);
        let overflow = with(bytes.clone(), entry(3) + 4, 4, 0xffff_ffff);
        assert_eq!(parse(&overflow).unwrap_err(), Damaged::Clip);
        let inside_table = with(bytes.clone(), entry(3), 4, HEADER);
        assert_eq!(parse(&inside_table).unwrap_err(), Damaged::Clip);
    }

    #[test]
    fn a_count_of_samples_the_bytes_cannot_hold_is_refused() {
        let bytes = good();
        let length = le(&bytes, entry(5) + 4, 4);
        let exact = with(bytes.clone(), entry(5) + 8, 4, length * 2);
        assert!(parse(&exact).is_ok());
        let more = with(bytes, entry(5) + 8, 4, length * 2 + 1);
        assert_eq!(parse(&more).unwrap_err(), Damaged::Samples);
    }

    #[test]
    fn a_start_step_past_the_table_is_refused() {
        let bytes = good();
        let last = with(bytes.clone(), entry(2) + 14, 1, usize::from(MAX_INDEX));
        assert!(parse(&last).is_ok());
        let past = with(bytes, entry(2) + 14, 1, usize::from(MAX_INDEX) + 1);
        assert_eq!(parse(&past).unwrap_err(), Damaged::Index);
    }

    #[test]
    fn the_writer_refuses_what_the_file_cannot_hold() {
        let mut few = clips();
        few.pop();
        assert_eq!(write(&few).unwrap_err(), Damaged::Count);
        let mut high = clips();
        high[0].index = MAX_INDEX + 1;
        assert_eq!(write(&high).unwrap_err(), Damaged::Index);
        assert_eq!(write(&[]).unwrap_err(), Damaged::Count);
    }

    #[test]
    fn the_hash_names_the_file_and_vouches_for_its_bytes() {
        let bytes = good();
        let mut digest = Sha256::default();
        digest.update(&bytes);
        let hash = digest.finish();
        assert!(check(&bytes, &hash));
        let mut changed = bytes.clone();
        changed[bytes.len() / 2] ^= 1;
        assert!(!check(&changed, &hash));
        assert!(!check(&bytes[..bytes.len() - 1], &hash));
        let name = name_of(&hash);
        assert_eq!(name.len(), "speech-".len() + 16 + ".dat".len());
        assert!(name.starts_with("speech-") && name.rsplit('.').next() == Some("dat"));
        assert_eq!(&name[7..23], &hash::to_hex(&hash)[..16]);
    }

    #[test]
    fn a_build_without_the_hash_has_no_file_to_read() {
        // Cargo's tests are built without DUKOVO_SPEECH_SHA256.
        if option_env!("DUKOVO_SPEECH_SHA256").is_none() {
            assert_eq!(EXPECTED, None);
            assert_eq!(file_name(), None);
        }
    }
}
