// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot menu's letters (ADR 0964): the file `ob` draws from Noto Sans
//! and the boot manager reads.
//!
//! A file is "DKLT", a version byte, the count of faces and the faces,
//! sorted by size and then weight. A face is a size in pixels, a weight,
//! its ascent, descent and line height in pixels, the counts of its glyphs
//! and kerning pairs, then the glyphs sorted by character and the pairs
//! sorted by their two characters. A glyph is its character, its advance in
//! 64ths of a pixel, its left bearing and its top above the baseline in
//! pixels, and its [`Mask`]. A kerning pair is its two characters and the
//! adjustment of the first one's advance in 64ths. All numbers are little
//! endian and a character is its 16 bits, since the menu's words stay in
//! the first plane.
//!
//! [`Sheet::parse`] checks every length and every mask once, so drawing
//! never meets a short one. `ob` writes the file with [`write`] (the `make`
//! feature), and `boot-manager`'s `build.rs` puts it in the program. If the
//! menu shows no letters, compare the built file's first bytes with the
//! program's (`ob` checks that they are in it).

use alloc::vec::Vec;

use radix_look::{Mask, MaskError};

/// The first bytes of the file.
const MAGIC: &[u8; 4] = b"DKLT";
/// The version of the file's format.
const VERSION: u8 = 1;

/// How heavy a face's letters are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    /// Plain letters.
    Regular,
    /// Bold letters.
    Bold,
}

/// Why a file cannot be read or written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetError {
    /// The bytes end before a header, a count or a mask does.
    Short,
    /// The file does not start with "DKLT".
    Magic,
    /// The file is of another version.
    Version,
    /// A face's weight is neither plain nor bold.
    Weight,
    /// A character is not one.
    Character,
    /// A mask cannot be read.
    Mask(MaskError),
    /// Two faces, glyphs or pairs have the same key.
    Duplicate,
    /// Faces, glyphs or pairs are not in order.
    Unsorted,
    /// Bytes are left over after the last face.
    Trailing,
    /// A count or a number does not fit its place in the file.
    Big,
}

/// One letter of a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph<'a> {
    /// The character.
    pub character: char,
    /// How far the pen moves after it, in 64ths of a pixel.
    pub advance: u16,
    /// The column of the mask's left edge from the pen, in pixels.
    pub left: i16,
    /// The row of the mask's top edge above the baseline, in pixels.
    pub top: i16,
    /// The letter's shape, as coverage.
    pub mask: Mask<'a>,
}

/// How much closer or farther the second of two characters stands when
/// the first is followed by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kerning {
    /// The first character.
    pub left: char,
    /// The second character.
    pub right: char,
    /// What is added to the first one's advance, in 64ths of a pixel.
    pub adjust: i16,
}

/// The letters at one size and weight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Face<'a> {
    /// The size in pixels.
    pub size: u16,
    /// The weight.
    pub weight: Weight,
    /// The pixels above the baseline that a line keeps.
    pub ascent: u16,
    /// The pixels below the baseline that a line keeps.
    pub descent: u16,
    /// The distance between two lines in pixels.
    pub line_height: u16,
    glyphs: Vec<Glyph<'a>>,
    kerning: Vec<Kerning>,
}

impl<'a> Face<'a> {
    /// The glyph of `character`, if the face has it.
    #[must_use]
    pub fn glyph(&self, character: char) -> Option<&Glyph<'a>> {
        let at = self.glyphs.binary_search_by_key(&character, |glyph| glyph.character).ok()?;
        Some(&self.glyphs[at])
    }

    /// Every glyph, by character.
    #[must_use]
    pub fn glyphs(&self) -> &[Glyph<'a>] {
        &self.glyphs
    }

    /// What is added to `left`'s advance when `right` follows it, in 64ths
    /// of a pixel.
    #[must_use]
    pub fn kern(&self, left: char, right: char) -> i16 {
        let found =
            self.kerning.binary_search_by_key(&(left, right), |pair| (pair.left, pair.right));
        found.map_or(0, |at| self.kerning[at].adjust)
    }

    /// Every kerning pair, by its characters.
    #[must_use]
    pub fn kerning(&self) -> &[Kerning] {
        &self.kerning
    }
}

/// The faces of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet<'a> {
    faces: Vec<Face<'a>>,
}

impl<'a> Sheet<'a> {
    /// The faces in `bytes`, which are the whole file.
    ///
    /// # Errors
    ///
    /// [`SheetError`] for a file that is short, of another kind or version,
    /// out of order, has a duplicate, or has anything after its last face.
    pub fn parse(bytes: &'a [u8]) -> Result<Sheet<'a>, SheetError> {
        let mut reader = Reader { bytes, at: 0 };
        if reader.take(MAGIC.len())? != MAGIC {
            return Err(SheetError::Magic);
        }
        if reader.u8()? != VERSION {
            return Err(SheetError::Version);
        }
        let mut faces: Vec<Face<'a>> = Vec::new();
        for _ in 0..reader.u8()? {
            let face = reader.face()?;
            if let Some(before) = faces.last() {
                rising(&(before.size, before.weight), &(face.size, face.weight))?;
            }
            faces.push(face);
        }
        if reader.at != bytes.len() {
            return Err(SheetError::Trailing);
        }
        Ok(Sheet { faces })
    }

    /// The face `size` pixels high in `weight`.
    #[must_use]
    pub fn face(&self, size: usize, weight: Weight) -> Option<&Face<'a>> {
        let size = u16::try_from(size).ok()?;
        let at = self.faces.binary_search_by_key(&(size, weight), |f| (f.size, f.weight)).ok()?;
        Some(&self.faces[at])
    }

    /// Every face, by size and weight.
    #[must_use]
    pub fn faces(&self) -> &[Face<'a>] {
        &self.faces
    }
}

/// `next` after `before` in a list that must rise.
fn rising<K: Ord>(before: &K, next: &K) -> Result<(), SheetError> {
    match before.cmp(next) {
        core::cmp::Ordering::Less => Ok(()),
        core::cmp::Ordering::Equal => Err(SheetError::Duplicate),
        core::cmp::Ordering::Greater => Err(SheetError::Unsorted),
    }
}

/// The file's bytes, read from the front.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], SheetError> {
        let end = self.at.checked_add(count).ok_or(SheetError::Short)?;
        let part = self.bytes.get(self.at..end).ok_or(SheetError::Short)?;
        self.at = end;
        Ok(part)
    }

    fn u8(&mut self) -> Result<u8, SheetError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, SheetError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn i16(&mut self) -> Result<i16, SheetError> {
        Ok(self.u16()?.cast_signed())
    }

    fn character(&mut self) -> Result<char, SheetError> {
        char::from_u32(u32::from(self.u16()?)).ok_or(SheetError::Character)
    }

    fn mask(&mut self) -> Result<Mask<'a>, SheetError> {
        let mask = Mask::parse(&self.bytes[self.at..]).map_err(SheetError::Mask)?;
        self.at += mask.encoded_len();
        Ok(mask)
    }

    fn face(&mut self) -> Result<Face<'a>, SheetError> {
        let size = self.u16()?;
        let weight = match self.u8()? {
            0 => Weight::Regular,
            1 => Weight::Bold,
            _ => return Err(SheetError::Weight),
        };
        let (ascent, descent, line_height) = (self.u16()?, self.u16()?, self.u16()?);
        let (glyph_count, kerning_count) = (self.u16()?, self.u16()?);
        let mut glyphs: Vec<Glyph<'a>> = Vec::new();
        for _ in 0..glyph_count {
            let glyph = Glyph {
                character: self.character()?,
                advance: self.u16()?,
                left: self.i16()?,
                top: self.i16()?,
                mask: self.mask()?,
            };
            if let Some(before) = glyphs.last() {
                rising(&before.character, &glyph.character)?;
            }
            glyphs.push(glyph);
        }
        let mut kerning: Vec<Kerning> = Vec::new();
        for _ in 0..kerning_count {
            let pair =
                Kerning { left: self.character()?, right: self.character()?, adjust: self.i16()? };
            if let Some(before) = kerning.last() {
                rising(&(before.left, before.right), &(pair.left, pair.right))?;
            }
            kerning.push(pair);
        }
        Ok(Face { size, weight, ascent, descent, line_height, glyphs, kerning })
    }
}

/// A glyph to write.
#[cfg(any(test, feature = "make"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlyphDraft {
    /// The character.
    pub character: char,
    /// How far the pen moves after it, in 64ths of a pixel.
    pub advance: u16,
    /// The column of the mask's left edge from the pen, in pixels.
    pub left: i16,
    /// The row of the mask's top edge above the baseline, in pixels.
    pub top: i16,
    /// The mask as `radix_look::encode` makes it.
    pub mask: Vec<u8>,
}

/// A face to write.
#[cfg(any(test, feature = "make"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceDraft {
    /// The size in pixels.
    pub size: u16,
    /// The weight.
    pub weight: Weight,
    /// The pixels above the baseline that a line keeps.
    pub ascent: u16,
    /// The pixels below the baseline that a line keeps.
    pub descent: u16,
    /// The distance between two lines in pixels.
    pub line_height: u16,
    /// The glyphs, in any order.
    pub glyphs: Vec<GlyphDraft>,
    /// The pairs, in any order.
    pub kerning: Vec<Kerning>,
}

/// The file for `faces`, whatever order they are given in: the same faces
/// make the same bytes.
///
/// # Errors
///
/// [`SheetError::Duplicate`] for two faces, glyphs or pairs with the same
/// key, [`SheetError::Mask`] for a mask that is not one, and
/// [`SheetError::Big`] for a count, number or character that does not fit.
#[cfg(any(test, feature = "make"))]
pub fn write(mut faces: Vec<FaceDraft>) -> Result<Vec<u8>, SheetError> {
    faces.sort_by_key(|face| (face.size, face.weight));
    for pair in faces.windows(2) {
        rising(&(pair[0].size, pair[0].weight), &(pair[1].size, pair[1].weight))?;
    }
    let mut out = Vec::from(&MAGIC[..]);
    out.push(VERSION);
    out.push(u8::try_from(faces.len()).map_err(|_| SheetError::Big)?);
    for mut face in faces {
        face.glyphs.sort_by_key(|glyph| glyph.character);
        face.kerning.sort_by_key(|pair| (pair.left, pair.right));
        for pair in face.glyphs.windows(2) {
            rising(&pair[0].character, &pair[1].character)?;
        }
        for pair in face.kerning.windows(2) {
            rising(&(pair[0].left, pair[0].right), &(pair[1].left, pair[1].right))?;
        }
        put16(&mut out, face.size);
        out.push(match face.weight {
            Weight::Regular => 0,
            Weight::Bold => 1,
        });
        for number in [face.ascent, face.descent, face.line_height] {
            put16(&mut out, number);
        }
        for count in [face.glyphs.len(), face.kerning.len()] {
            put16(&mut out, u16::try_from(count).map_err(|_| SheetError::Big)?);
        }
        for glyph in &face.glyphs {
            put_character(&mut out, glyph.character)?;
            put16(&mut out, glyph.advance);
            put16(&mut out, glyph.left.cast_unsigned());
            put16(&mut out, glyph.top.cast_unsigned());
            let mask = Mask::parse(&glyph.mask).map_err(SheetError::Mask)?;
            if mask.encoded_len() != glyph.mask.len() {
                return Err(SheetError::Mask(MaskError::Rows));
            }
            out.extend_from_slice(&glyph.mask);
        }
        for pair in &face.kerning {
            put_character(&mut out, pair.left)?;
            put_character(&mut out, pair.right)?;
            put16(&mut out, pair.adjust.cast_unsigned());
        }
    }
    Ok(out)
}

#[cfg(any(test, feature = "make"))]
fn put16(out: &mut Vec<u8>, number: u16) {
    out.extend_from_slice(&number.to_le_bytes());
}

#[cfg(any(test, feature = "make"))]
fn put_character(out: &mut Vec<u8>, character: char) -> Result<(), SheetError> {
    put16(out, u16::try_from(u32::from(character)).map_err(|_| SheetError::Big)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn glyph(character: char, advance: u16, width: usize) -> GlyphDraft {
        let alphas = vec![255; width * 2];
        GlyphDraft {
            character,
            advance,
            left: 1,
            top: 2,
            mask: radix_look::encode(width, 2, &alphas),
        }
    }

    fn face(size: u16, weight: Weight) -> FaceDraft {
        FaceDraft {
            size,
            weight,
            ascent: 20,
            descent: 6,
            line_height: 29,
            glyphs: vec![glyph('b', 700, 3), glyph('a', 650, 4), glyph('\u{2192}', 900, 0)],
            kerning: vec![
                Kerning { left: 'b', right: 'a', adjust: -12 },
                Kerning { left: 'a', right: 'b', adjust: 5 },
            ],
        }
    }

    fn file() -> Vec<u8> {
        write(vec![face(24, Weight::Regular), face(24, Weight::Bold), face(18, Weight::Regular)])
            .unwrap()
    }

    #[test]
    fn a_file_reads_back_as_it_was_written() {
        let bytes = file();
        let sheet = Sheet::parse(&bytes).unwrap();
        let sizes: Vec<_> = sheet.faces().iter().map(|face| (face.size, face.weight)).collect();
        assert_eq!(
            sizes,
            [(18, Weight::Regular), (24, Weight::Regular), (24, Weight::Bold)],
            "faces are sorted by size and then weight"
        );
        let face = sheet.face(24, Weight::Bold).unwrap();
        assert_eq!((face.ascent, face.descent, face.line_height), (20, 6, 29));
        let a = face.glyph('a').unwrap();
        assert_eq!((a.advance, a.left, a.top), (650, 1, 2));
        assert_eq!((a.mask.width(), a.mask.height()), (4, 2));
        let chars: Vec<_> = face.glyphs().iter().map(|glyph| glyph.character).collect();
        assert_eq!(chars, ['a', 'b', '\u{2192}']);
        assert_eq!(face.glyph('\u{2192}').unwrap().mask.width(), 0);
        assert!(face.glyph('c').is_none());
        assert!(sheet.face(24, Weight::Regular).is_some());
        assert!(sheet.face(25, Weight::Regular).is_none());
        assert!(sheet.face(70_000, Weight::Regular).is_none());
    }

    #[test]
    fn the_same_faces_in_another_order_make_the_same_bytes() {
        let mut shuffled = face(24, Weight::Regular);
        shuffled.glyphs.reverse();
        shuffled.kerning.reverse();
        let one = write(vec![face(18, Weight::Regular), shuffled]).unwrap();
        let other = write(vec![face(24, Weight::Regular), face(18, Weight::Regular)]).unwrap();
        assert_eq!(one, other);
    }

    #[test]
    fn a_kerning_pair_is_found_by_both_its_characters() {
        let bytes = file();
        let sheet = Sheet::parse(&bytes).unwrap();
        let face = sheet.face(18, Weight::Regular).unwrap();
        assert_eq!(face.kern('b', 'a'), -12);
        assert_eq!(face.kern('a', 'b'), 5);
        assert_eq!(face.kern('a', 'a'), 0);
        assert_eq!(face.kerning().len(), 2);
    }

    #[test]
    fn a_file_that_is_not_one_is_refused_for_what_is_wrong_with_it() {
        let good = file();
        let with = |at: usize, value: u8| {
            let mut bytes = good.clone();
            bytes[at] = value;
            bytes
        };
        assert_eq!(Sheet::parse(&[]), Err(SheetError::Short));
        assert_eq!(Sheet::parse(&with(0, b'X')), Err(SheetError::Magic));
        assert_eq!(Sheet::parse(&with(4, 2)), Err(SheetError::Version));
        // The first face's weight follows the magic, version, count and size.
        assert_eq!(Sheet::parse(&with(8, 2)), Err(SheetError::Weight));
        let mut longer = good.clone();
        longer.push(0);
        assert_eq!(Sheet::parse(&longer), Err(SheetError::Trailing));
        for cut in [good.len() - 1, 10, 6, 5] {
            assert_eq!(Sheet::parse(&good[..cut]), Err(SheetError::Short), "cut at {cut}");
        }
    }

    /// Where a one-face file's first glyph starts: the magic, the version
    /// and the count, then the face's size, weight, three metrics and two
    /// counts.
    const FIRST_GLYPH: usize = 4 + 1 + 1 + 2 + 1 + 6 + 4;
    /// Where its mask starts: after its character, advance, left and top.
    const FIRST_MASK: usize = FIRST_GLYPH + 2 + 2 + 2 + 2;

    fn one_face(glyphs: Vec<GlyphDraft>) -> Vec<u8> {
        write(vec![FaceDraft { glyphs, kerning: Vec::new(), ..face(18, Weight::Regular) }]).unwrap()
    }

    #[test]
    fn a_mask_that_is_wrong_is_refused() {
        let mut bytes = one_face(vec![glyph('a', 1, 4)]);
        // The mask's width, which no row of runs makes up.
        bytes[FIRST_MASK] = 0xff;
        assert!(matches!(Sheet::parse(&bytes), Err(SheetError::Mask(_))));
    }

    #[test]
    fn a_character_that_is_not_one_is_refused() {
        let mut bytes = one_face(vec![glyph('a', 1, 1)]);
        // A surrogate.
        bytes[FIRST_GLYPH..FIRST_GLYPH + 2].copy_from_slice(&0xd800u16.to_le_bytes());
        assert_eq!(Sheet::parse(&bytes), Err(SheetError::Character));
    }

    #[test]
    fn glyphs_out_of_order_or_twice_are_refused_in_a_file() {
        let mut bytes = one_face(vec![glyph('a', 1, 1), glyph('b', 1, 1)]);
        bytes[FIRST_GLYPH] = b'z';
        assert_eq!(Sheet::parse(&bytes), Err(SheetError::Unsorted));
        bytes[FIRST_GLYPH] = b'b';
        assert_eq!(Sheet::parse(&bytes), Err(SheetError::Duplicate));
    }

    #[test]
    fn the_writer_refuses_duplicates() {
        let dupe = |faces: Vec<FaceDraft>| write(faces).unwrap_err();
        assert_eq!(
            dupe(vec![face(18, Weight::Regular), face(18, Weight::Regular)]),
            SheetError::Duplicate
        );
        let mut twice = face(18, Weight::Regular);
        twice.glyphs.push(glyph('a', 1, 1));
        assert_eq!(dupe(vec![twice]), SheetError::Duplicate);
        let mut pairs = face(18, Weight::Regular);
        pairs.kerning.push(Kerning { left: 'a', right: 'b', adjust: 1 });
        assert_eq!(dupe(vec![pairs]), SheetError::Duplicate);
    }

    #[test]
    fn a_file_with_a_face_twice_or_out_of_order_is_refused() {
        let mut bytes = write(vec![face(18, Weight::Regular), face(24, Weight::Regular)]).unwrap();
        // Both faces are as long as each other, so the second starts half
        // way through what follows the header.
        let second = 6 + (bytes.len() - 6) / 2;
        bytes[second..second + 2].copy_from_slice(&18u16.to_le_bytes());
        assert_eq!(Sheet::parse(&bytes), Err(SheetError::Duplicate));
        bytes[second..second + 2].copy_from_slice(&12u16.to_le_bytes());
        assert_eq!(Sheet::parse(&bytes), Err(SheetError::Unsorted));
    }

    #[test]
    fn what_does_not_fit_the_file_is_refused_by_the_writer() {
        let mut far = face(18, Weight::Regular);
        far.glyphs = vec![glyph('\u{1f600}', 1, 1)];
        assert_eq!(write(vec![far]).unwrap_err(), SheetError::Big);
        let mut loose = face(18, Weight::Regular);
        loose.glyphs[0].mask.push(0);
        assert!(matches!(write(vec![loose]).unwrap_err(), SheetError::Mask(_)));
        let many: Vec<_> = (0..256).map(|size| face(size, Weight::Regular)).collect();
        assert_eq!(write(many).unwrap_err(), SheetError::Big);
    }
}
