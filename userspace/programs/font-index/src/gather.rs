// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The index of fonts that came from elsewhere, made of one file after the
//! other within bounds (ADR 1313).
//!
//! Every program reads the fonts of an installed bundle, and one that is
//! wrong is wrong in all of them. [`Gathering`] holds each file to more than
//! [`describe`] asks of the image's own: that its faces have what text is
//! set and drawn from, that a list shows their names as they are, and that no
//! file and no bundle takes more than its share of time and memory. What
//! breaks a rule is said with what to do about it, as a developer reads it
//! in `dukovo check`.

use std::path::Path;

use read_fonts::types::Tag;
use read_fonts::{FileRef, FontRef, TableProvider as _};

use crate::{Face, Index, IndexError, describe};

mod glyphs;

/// The most font files a bundle brings: Noto's sans and serif for every
/// script in four faces each are some 700.
pub const FILES_MAX: usize = 2048;

/// The biggest font file. A program holds each file it needs in memory
/// whole; the biggest collection that Noto has for one weight of Chinese,
/// Japanese and Korean is 30 MiB.
pub const FILE_BYTES_MAX: u64 = 64 << 20;

/// The most bytes of all the font files of a bundle together.
pub const BYTES_MAX: u64 = 512 << 20;

/// The most faces of one file: nine weights of ten families are 90.
pub const FACES_IN_FILE_MAX: usize = 128;

/// The most faces of a bundle. Each program reads a line of each at its
/// start.
pub const FACES_MAX: usize = 4096;

/// The biggest index: what [`FACES_MAX`] faces with long names take.
pub const INDEX_BYTES_MAX: u64 = 4 << 20;

/// The most characters of a family's name, which a list shows on one line.
pub const FAMILY_MAX: usize = 100;

/// What a face's units on the em square may be, by the OpenType
/// specification of `head`.
const UNITS_PER_EM: std::ops::RangeInclusive<u16> = 16..=16384;

/// Whether the name of `file` is one of a font file, by its ending.
#[must_use]
pub fn is_font_file(file: &Path) -> bool {
    crate::scan::is_font_file(file)
}

/// The faces of the font files given so far.
#[derive(Debug, Default)]
pub struct Gathering {
    files: usize,
    bytes: u64,
    faces: Vec<Face>,
}

impl Gathering {
    /// Takes the faces of the font file `bytes`, whose path below the fonts
    /// folder is `file`.
    ///
    /// # Errors
    ///
    /// [`IndexError::Font`] with what is wrong with the file, or with it
    /// beside those before it. None of its faces is taken then.
    pub fn add(&mut self, file: &Path, bytes: &[u8]) -> Result<(), IndexError> {
        let failed = |why: String| IndexError::Font(file.to_path_buf(), why);
        let size = bytes.len() as u64;
        room_for(self.files, self.bytes, size).map_err(failed)?;
        // A collection lists as many faces as it likes, all of them one, so
        // they are counted before any is read.
        let fonts = FileRef::new(bytes)
            .map_err(|_| failed("it is no font: its ending says what it is not".into()))?;
        if let FileRef::Collection(collection) = &fonts
            && collection.len() as usize > FACES_IN_FILE_MAX
        {
            return Err(failed(format!(
                "it lists {} faces, and a file has at most {FACES_IN_FILE_MAX}",
                collection.len()
            )));
        }
        let mut glyphs = glyphs::Glyphs::default();
        for (number, font) in fonts.fonts().enumerate() {
            let font = font.map_err(|error| failed(format!("face {number}: {error}")))?;
            let sound = drawable(&font).and_then(|size| glyphs.check(&font, size));
            sound.map_err(|why| failed(format!("face {number} {why}")))?;
        }
        let faces = describe(bytes, file)?;
        if faces.is_empty() {
            return Err(failed("it has no Unicode character map, so no text finds it".into()));
        }
        if let Some(face) = faces.iter().find(|face| !is_plain(&face.family)) {
            return Err(failed(format!(
                "face {} is called {:?}: a family's name is at most {FAMILY_MAX} characters, \
                 none of which is a control character",
                face.index,
                face.family.chars().take(FAMILY_MAX).collect::<String>()
            )));
        }
        if self.faces.len() + faces.len() > FACES_MAX {
            return Err(failed(format!(
                "with it the bundle has more than {FACES_MAX} faces: make two of it"
            )));
        }
        self.files += 1;
        self.bytes += size;
        self.faces.extend(faces);
        Ok(())
    }

    /// The index of the faces given, whose bytes are the same whatever the
    /// order of the files was.
    #[must_use]
    pub fn index(self) -> Index {
        Index::new(self.faces)
    }
}

/// Whether a font file of `size` bytes fits beside `files` others of `bytes`
/// together, or why it does not: known before the file is read.
///
/// # Errors
///
/// The bound it passes, in words that follow the file's name.
pub fn room_for(files: usize, bytes: u64, size: u64) -> Result<(), String> {
    if size > FILE_BYTES_MAX {
        Err(format!("it is bigger than a font file may be, {} MiB", FILE_BYTES_MAX >> 20))
    } else if files >= FILES_MAX {
        Err(format!("with it the bundle has more than {FILES_MAX} font files: make two of it"))
    } else if bytes.saturating_add(size) > BYTES_MAX {
        Err(format!(
            "with it the fonts take more than {} MiB together: make two bundles of them",
            BYTES_MAX >> 20
        ))
    } else {
        Ok(())
    }
}

/// Whether a list can show `name` as it is.
fn is_plain(name: &str) -> bool {
    // The marks that turn the direction of what stands beside them are no
    // control characters to `char`, and have no use in a name.
    let turns = |c: char| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    name.chars().count() <= FAMILY_MAX && !name.chars().any(|c| c.is_control() || turns(c))
}

/// How many glyphs `font` has and how many units to the em, if it has what text
/// is measured by and its letters are drawn from. What it lacks is said in words
/// that follow its number.
fn drawable(font: &FontRef<'_>) -> Result<(u16, u16), String> {
    let units = font.head().map_err(|error| format!("does not read: {error}"))?.units_per_em();
    if !UNITS_PER_EM.contains(&units) {
        return Err(format!("says {units} units to the em, which is from 16 to 16384"));
    }
    let glyphs = font.maxp().map_err(|error| format!("does not read: {error}"))?.num_glyphs();
    if glyphs == 0 {
        return Err("has no glyphs".into());
    }
    font.hhea().map_err(|error| format!("does not read: {error}"))?;
    font.hmtx().map_err(|error| format!("does not read: {error}"))?;
    let has = |tag: &[u8; 4]| font.table_data(Tag::new(tag)).is_some();
    let outlines = (has(b"glyf") && has(b"loca")) || has(b"CFF ") || has(b"CFF2");
    if !outlines {
        return Err("has no outlines: Dukovo draws letters from outlines (glyf, CFF or CFF2), \
                    and none from bitmaps or SVG pictures"
            .into());
    }
    Ok((glyphs, units))
}

#[cfg(test)]
mod tests;
