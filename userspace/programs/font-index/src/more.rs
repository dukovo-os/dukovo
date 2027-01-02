// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fonts of installed bundles, for a program that holds the image's fonts
//! open and finds the letters of a text in them by itself: the window
//! server's titles, the sign-in screen and the terminal (ADR 1313).
//!
//! [`More::for_text`] gives the file to read when a text has a script that no
//! face of the image writes, once for each script, so a program whose texts
//! are all in the image's scripts reads the bundles' indexes and none of
//! their fonts. Titles come from apps, which are not trusted: however many
//! scripts they have, each is looked for once, and the files given come to no
//! more than [`BYTES_MAX`].

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::folders::INDEX;
use crate::{EMOJI, Face, Index, SYMBOLS, Style, holds};

/// The most bytes of fonts that a program holds of all bundles together: some
/// more than the fonts for every living script take. A font that would go
/// beyond gives way to a smaller one, or the script shows boxes.
pub const BYTES_MAX: u64 = 96 << 20;

/// The faces of bundles, by the scripts they write.
#[derive(Debug, Default)]
pub struct More {
    /// The faces of the folders after the first, in their order, each with
    /// the whole path of its file.
    faces: Vec<(PathBuf, Face)>,
    /// The scripts that need no looking for: the image's, and those that were
    /// looked for.
    settled: BTreeSet<[u8; 4]>,
    /// The files given so far, and their bytes together.
    given: (BTreeSet<PathBuf>, u64),
}

impl More {
    /// The faces that `folders` have after those of the first, which the
    /// program holds already. A folder whose index does not read is left out.
    #[must_use]
    pub fn after_the_first(folders: &[PathBuf]) -> More {
        let mut more = More::default();
        let mut earlier: BTreeSet<String> = BTreeSet::new();
        for (number, folder) in folders.iter().enumerate() {
            let read = fs::read(folder.join(INDEX)).ok().and_then(|bytes| Index::read(&bytes).ok());
            let Some(index) = read else { continue };
            if number == 0 {
                more.settled = written(index.faces());
            }
            let mut own = BTreeSet::new();
            for face in index.faces() {
                let family = face.family.to_ascii_lowercase();
                if number > 0 && !earlier.contains(&family) {
                    more.faces.push((folder.join(&face.file), face.clone()));
                }
                own.insert(family);
            }
            earlier.extend(own);
        }
        more
    }

    /// Whether no bundle brings a font.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Whether the file of one was given.
    #[must_use]
    pub fn is_held(&self) -> bool {
        !self.given.0.is_empty()
    }

    /// Whether [`More::for_text`] looks for a font for one of `scripts`.
    #[must_use]
    pub fn looks_for(&self, scripts: &[[u8; 4]]) -> bool {
        !self.is_empty() && scripts.iter().any(|script| !self.settled.contains(script))
    }

    /// The bytes of the font files that a text in `scripts`, as ISO 15924
    /// tags, needs besides those given before. `language` is the person's, as
    /// BCP 47 writes it, which Chinese, Japanese and Korean go by. A file that
    /// is gone, or is no longer the font its index lists, gives way to the
    /// next that has the script.
    pub fn for_text(&mut self, scripts: &[[u8; 4]], language: Option<&str>) -> Vec<Vec<u8>> {
        let mut files = Vec::new();
        for script in scripts {
            if self.is_empty() || !self.settled.insert(*script) {
                continue;
            }
            let han = HAN_SCRIPTS.contains(script).then(|| han_variant(language, scripts));
            let (held, sum) = &self.given;
            let left = BYTES_MAX - sum;
            let best = self.fit(*script, han).into_iter().find_map(|(path, face)| {
                // One font for Japanese is the best for Han and for kana.
                if held.contains(path) {
                    return Some((path, None));
                }
                let size = fs::metadata(path).ok()?.len();
                let bytes = if size <= left { fs::read(path).ok()? } else { return None };
                let fits = bytes.len() as u64 <= left && holds(&bytes, face);
                fits.then_some((path, Some(bytes)))
            });
            if let Some((path, Some(bytes))) = best {
                let path = path.clone();
                self.given.0.insert(path);
                self.given.1 += bytes.len() as u64;
                files.push(bytes);
            }
        }
        files
    }

    /// The faces that write `script`, the best first: those of the variant
    /// `han`, then those not made for symbols, then the upright, then by how
    /// near they are to plain letters.
    fn fit(&self, script: [u8; 4], han: Option<&str>) -> Vec<&(PathBuf, Face)> {
        let mut fit: Vec<_> =
            self.faces.iter().filter(|(_, face)| face.scripts.contains(&script)).collect();
        // A stable sort: among those alike the earliest folder's is first. A
        // face for symbols has letters of scripts it cannot write with, as
        // those of mathematics have Arabic ones that never join.
        fit.sort_by_key(|(_, face)| {
            let variant = han.is_some_and(|han| face.family.split(' ').any(|word| word == han));
            let signs = script != SYMBOLS && face.scripts.contains(&SYMBOLS);
            (!variant, signs, face.style != Style::Normal, face.weight.abs_diff(400))
        });
        fit
    }
}

/// The scripts that `faces` write. The letters that a face for symbols has
/// beside the signs are for formulas: a script that no other face has is not
/// written.
fn written(faces: &[Face]) -> BTreeSet<[u8; 4]> {
    let mut written = BTreeSet::new();
    for face in faces {
        let is_sign = |script: &[u8; 4]| [SYMBOLS, EMOJI].contains(script);
        let for_signs = face.scripts.iter().any(is_sign);
        written.extend(face.scripts.iter().filter(|script| !for_signs || is_sign(script)));
    }
    written
}

/// The files that have letters for formulas of a script that no other face of
/// the index in `folder` writes, whole paths. Noto's font for mathematics has
/// Arabic letters that never join: a program takes a letter from it after
/// every other font, a bundle's as well.
#[must_use]
pub fn for_formulas(folder: &Path) -> BTreeSet<PathBuf> {
    let read = fs::read(folder.join(INDEX)).ok().and_then(|bytes| Index::read(&bytes).ok());
    let Some(index) = read else { return BTreeSet::new() };
    let written = written(index.faces());
    let of_formulas = |face: &&Face| face.scripts.iter().any(|script| !written.contains(script));
    index.faces().iter().filter(of_formulas).map(|face| folder.join(&face.file)).collect()
}

/// The files whose faces are for emoji alone, by the index in `folder`, whole
/// paths. A program that cannot draw glyphs in color layers leaves them out:
/// such a glyph has no outline, so that program would show nothing where an
/// emoji is, and a name with one would look like the name without it. With no
/// such font, a box says that something is there.
#[must_use]
pub fn for_emoji_alone(folder: &Path) -> BTreeSet<PathBuf> {
    let read = fs::read(folder.join(INDEX)).ok().and_then(|bytes| Index::read(&bytes).ok());
    let Some(index) = read else { return BTreeSet::new() };
    let (alone, others): (Vec<_>, Vec<_>) =
        index.faces().iter().partition(|face| face.scripts == [EMOJI]);
    let others: BTreeSet<_> = others.into_iter().map(|face| &face.file).collect();
    let alone = alone.into_iter().map(|face| &face.file).filter(|file| !others.contains(file));
    alone.map(|file| folder.join(file)).collect()
}

/// The scripts whose fallback font follows the language: Chinese,
/// Japanese and Korean share Han characters but draw them differently.
pub const HAN_SCRIPTS: [[u8; 4]; 5] = [*b"Hani", *b"Hira", *b"Kana", *b"Hang", *b"Bopo"];

/// The variant of the Han characters for `language`, as font names carry
/// it, or, with no language, the one the text's kana or hangul point to.
#[must_use]
pub fn han_variant(language: Option<&str>, scripts: &[[u8; 4]]) -> &'static str {
    if let Some(language) = language {
        let lower = language.to_ascii_lowercase();
        let mut parts = lower.split(['-', '_']);
        let rest: Vec<&str> = parts.clone().skip(1).collect();
        match parts.next() {
            Some("ja") => return "JP",
            Some("ko") => return "KR",
            Some("zh") if rest.iter().any(|part| matches!(*part, "hk" | "mo")) => return "HK",
            Some("zh") if rest.iter().any(|part| matches!(*part, "hant" | "tw")) => return "TC",
            Some("zh") => return "SC",
            _ => {}
        }
    }
    if scripts.iter().any(|script| matches!(script, b"Hira" | b"Kana")) {
        "JP"
    } else if scripts.contains(b"Hang") {
        "KR"
    } else if scripts.contains(b"Bopo") {
        "TC"
    } else {
        "SC"
    }
}

#[cfg(test)]
mod tests;
