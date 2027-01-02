// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a bundle holds that brings fonts for every program (ADR 1313): the
//! manifest's `entries.fonts` names its folder.
//!
//! The folder has the font files, their licenses as text, and `index`,
//! dukovo-font-index(5), which programs read instead of the fonts. Signing
//! the bundle writes the index ([`index_of`]). Whoever unpacks it makes it
//! anew from the files, and it has to be the same bytes ([`Check`]): what
//! programs are told of the fonts is then what is in them. On Dukovo that is
//! the confined unpacker's work, as reading a font is where one attacks.
//! [`layout`] opens no file, so bundled(8) holds an unpacked bundle to it
//! with all its rights.

use std::fmt;
use std::path::Path;

use font_index::gather::{self, Gathering, is_font_file, room_for};
use font_index::{Index, IndexError};
use manifest::bundle::Manifest;

use crate::{MANIFEST, rollover, sbom, sums};

pub use font_index::folders::INDEX;

/// The biggest text beside the fonts: a license is some 5 KiB, and the
/// copyright lines of many fonts together a few hundred.
const TEXT_MAX: u64 = 1 << 20;

/// The most flaws that are told at once: after a few the next fix is the
/// first.
const FLAWS_MAX: usize = 100;

/// Something wrong with a bundle of fonts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flaw {
    /// The file or folder it is about, by its path in the bundle.
    pub file: String,
    /// What is wrong and what to do about it, without a full stop.
    pub why: String,
}

impl fmt::Display for Flaw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.why)
    }
}

/// A file of a bundle: its path, its size, and whether it is marked as a
/// program.
pub type Listed<'a> = (&'a str, u64, bool);

/// What is wrong with the files of `manifest`'s bundle, if it brings fonts, by
/// their names and sizes alone.
pub fn layout<'a>(manifest: &Manifest, files: impl IntoIterator<Item = Listed<'a>>) -> Vec<Flaw> {
    let Some(folder) = manifest.fonts() else { return Vec::new() };
    let icon = manifest.icon.as_ref().map(|icon| icon.0.as_str());
    let mut flaws = Vec::new();
    let (mut fonts, mut bytes) = (0, 0);
    for (path, size, runs) in files {
        let mut flaw = |why: String| flaws.push(Flaw { file: path.into(), why });
        if runs {
            flaw(
                "it is marked as a program, and a bundle of fonts has nothing that runs: take \
                  the mark off, as `chmod a-x` does"
                    .into(),
            );
        }
        let Some(inside) = below(folder, path) else {
            let known = [MANIFEST, sums::LIST, sums::SIGNATURE, sbom::SBOM, rollover::FILE];
            let is_known = known.contains(&path)
                || Some(path) == icon
                || ["i18n", "licenses"].iter().any(|own| below(own, path).is_some());
            if !is_known {
                flaw(format!(
                    "a bundle that brings fonts holds nothing beside its folder `{folder}` but \
                     its icon, its words in `i18n` and `licenses`: take it out"
                ));
            }
            continue;
        };
        if is_font_file(Path::new(inside)) {
            match room_for(fonts, bytes, size) {
                Ok(()) => (fonts, bytes) = (fonts + 1, bytes + size),
                Err(why) => flaw(why),
            }
        } else if inside == INDEX {
            if size > gather::INDEX_BYTES_MAX {
                flaw("it is bigger than the index of any bundle's fonts".into());
            }
        } else if !ends_in(inside, "txt") {
            flaw(no_font(inside).into());
        } else if size > TEXT_MAX {
            flaw("it is bigger than a license is, a MiB".into());
        }
        if flaws.len() >= FLAWS_MAX {
            return flaws;
        }
    }
    if fonts == 0 && flaws.is_empty() {
        let why = "it holds no font: the manifest names it as the folder of the .ttf, .otf and \
                   .ttc files";
        flaws.push(Flaw { file: folder.into(), why: why.into() });
    }
    flaws
}

/// The rest of `path` below the folder `folder`.
fn below<'p>(folder: &str, path: &'p str) -> Option<&'p str> {
    path.strip_prefix(folder)?.strip_prefix('/')
}

fn ends_in(path: &str, ending: &str) -> bool {
    Path::new(path).extension().is_some_and(|found| found.eq_ignore_ascii_case(ending))
}

/// What to say of a file that is neither a font nor a license.
fn no_font(path: &str) -> &'static str {
    let is = |endings: &[&str]| endings.iter().any(|ending| ends_in(path, ending));
    if is(&["woff", "woff2", "eot"]) {
        "it is a font packed for web pages: bring the .ttf or .otf file it was made of"
    } else if is(&["pfa", "pfb", "afm", "pcf", "bdf", "gz", "dfont", "suit", "fon"]) {
        "it is a kind of font that Dukovo does not read: bring it as .ttf, .otf or .ttc"
    } else {
        "a folder of fonts holds .ttf, .otf and .ttc files and their licenses as .txt files: \
         take it out"
    }
}

/// The index of the fonts of `manifest`'s bundle, whose files are `files`
/// and whose bytes `read` gives; none for a bundle that brings no fonts.
///
/// # Errors
///
/// Each thing wrong with the files.
pub fn index_of(
    manifest: &Manifest,
    files: &[(String, u64, bool)],
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Option<Vec<u8>>, Vec<Flaw>> {
    let Some(folder) = manifest.fonts() else { return Ok(None) };
    let mut flaws =
        layout(manifest, files.iter().map(|(path, size, runs)| (&**path, *size, *runs)));
    let mut gathering = Gathering::default();
    for (path, _, _) in files {
        let Some(inside) = below(folder, path).map(Path::new) else { continue };
        // What the layout refuses, a size above all, is not read.
        if !is_font_file(inside) || flaws.iter().any(|flaw| flaw.file == *path) {
            continue;
        }
        let taken = read(path).and_then(|bytes| gathering.add(inside, &bytes).map_err(in_file));
        if let Err(why) = taken {
            flaws.push(Flaw { file: path.clone(), why });
        }
        if flaws.len() >= FLAWS_MAX {
            break;
        }
    }
    let index = gathering.index().write();
    if index.len() as u64 > gather::INDEX_BYTES_MAX {
        let why = "the names of its faces and files are too long for an index: make two bundles";
        flaws.push(Flaw { file: folder.into(), why: why.into() });
    }
    if flaws.is_empty() { Ok(Some(index)) } else { Err(flaws) }
}

/// What is wrong in a file, without its name, which whoever tells it adds as
/// the bundle has it.
fn in_file(error: IndexError) -> String {
    match error {
        IndexError::Font(_, why) => why,
        other => other.to_string(),
    }
}

/// The check of a bundle's fonts while it is unpacked, each file as its
/// bytes come.
#[derive(Debug)]
pub struct Check<'m> {
    /// The folder of fonts; none for a bundle that brings none.
    folder: Option<&'m str>,
    gathering: Gathering,
    index: Option<Vec<u8>>,
}

impl<'m> Check<'m> {
    /// Begins with the files of `manifest`'s bundle.
    ///
    /// # Errors
    ///
    /// The first thing wrong with them by their names and sizes.
    pub fn new<'a>(
        manifest: &'m Manifest,
        files: impl IntoIterator<Item = Listed<'a>>,
    ) -> Result<Check<'m>, String> {
        match layout(manifest, files).first() {
            Some(flaw) => Err(flaw.to_string()),
            None => {
                Ok(Check { folder: manifest.fonts(), gathering: Gathering::default(), index: None })
            }
        }
    }

    /// Whether the check reads the file `path`, whose size the layout holds
    /// to its bound.
    #[must_use]
    pub fn wants(&self, path: &str) -> bool {
        let inside = self.folder.and_then(|folder| below(folder, path));
        inside.is_some_and(|inside| inside == INDEX || is_font_file(Path::new(inside)))
    }

    /// Takes the file `path`, which it [`wants`](Check::wants), whole.
    ///
    /// # Errors
    ///
    /// What is wrong with the font, with its path.
    pub fn take(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), String> {
        let Some(inside) = self.folder.and_then(|folder| below(folder, path)) else {
            return Ok(());
        };
        if inside == INDEX {
            self.index = Some(bytes);
            return Ok(());
        }
        self.gathering
            .add(Path::new(inside), &bytes)
            .map_err(|error| format!("{path}: {}", in_file(error)))
    }

    /// Holds the bundle's index to the fonts taken.
    ///
    /// # Errors
    ///
    /// If it has none, or another than its fonts give.
    pub fn finish(self) -> Result<(), String> {
        let Some(folder) = self.folder else { return Ok(()) };
        let again = "`dukovo pack` and `bundle sign` of this release write it";
        let Some(index) = self.index else {
            return Err(format!("{folder}/{INDEX}: the index of its fonts is not there: {again}"));
        };
        if self.gathering.index().write() == index {
            return Ok(());
        }
        Err(match Index::read(&index) {
            Err(IndexError::Version(version)) => format!(
                "{folder}/{INDEX}: it is of version {version}, and this release reads version {}: \
                 {again}",
                font_index::VERSION
            ),
            _ => format!("{folder}/{INDEX}: it does not say what is in the fonts: {again}"),
        })
    }
}

#[cfg(test)]
mod tests;
