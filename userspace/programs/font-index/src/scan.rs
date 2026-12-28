// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scan of a fonts folder: each face's names, style, weight, width
//! and scripts, read from its tables as fontique reads them, so the index
//! and the text layout agree on what a face is.

use std::fs;
use std::path::{Component, Path, PathBuf};

use read_fonts::tables::cmap::CmapIterLimits;
use read_fonts::tables::head::MacStyle;
use read_fonts::tables::os2::SelectionFlags;
use read_fonts::types::NameId;
use read_fonts::{FileRef, FontRef, ReadError, TableProvider as _};

use crate::scripts::{EMOJI, SCRIPTS, is_for_emoji, script_of};
use crate::{Face, IndexError, Style};

/// The kinds of font file the index lists.
const EXTENSIONS: [&str; 3] = ["ttf", "otf", "ttc"];

/// Windows' language ID for English as the United States writes it, the
/// language a font's own family name is given in.
const ENGLISH: u16 = 0x0409;

pub(crate) fn scan(fonts: &Path) -> Result<Vec<Face>, IndexError> {
    let mut faces = Vec::new();
    let mut folders = vec![(fonts.to_path_buf(), PathBuf::new())];
    while let Some((at, relative)) = folders.pop() {
        let entries = fs::read_dir(&at).map_err(|error| IndexError::Io(at.clone(), error))?;
        for entry in entries {
            let entry = entry.map_err(|error| IndexError::Io(at.clone(), error))?;
            let path = entry.path();
            let file = relative.join(entry.file_name());
            // A link to a folder is not followed, so a link back up cannot
            // make the scan go round for ever.
            let kind = entry.file_type().map_err(|error| IndexError::Io(path.clone(), error))?;
            if kind.is_dir() {
                folders.push((path, file));
            } else if is_font_file(&path) {
                let bytes = fs::read(&path).map_err(|error| IndexError::Io(path.clone(), error))?;
                faces.extend(describe(&bytes, &file)?);
            }
        }
    }
    Ok(faces)
}

pub(crate) fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| EXTENSIONS.iter().any(|kind| kind.eq_ignore_ascii_case(extension)))
}

/// The faces of the font file or collection in `bytes`, as the index lists
/// them with `file` as their file. A face with no character map is left
/// out, as fontique leaves it out: no text can be set in it.
///
/// # Errors
///
/// [`IndexError::Font`] where `bytes` is not a font file, a face does not
/// read, or a face has no family name, and where `file` is not a path the
/// index can keep (UTF-8, and inside the fonts folder).
pub fn describe(bytes: &[u8], file: &Path) -> Result<Vec<Face>, IndexError> {
    let failed = |why: String| IndexError::Font(file.to_path_buf(), why);
    let inside = file.components().all(|part| matches!(part, Component::Normal(_)));
    if file.to_str().is_none() || !inside || file.as_os_str().is_empty() {
        return Err(failed("the index keeps only UTF-8 paths inside the fonts folder".into()));
    }
    let fonts = FileRef::new(bytes).map_err(|error| failed(format!("not a font file: {error}")))?;
    let mut faces = Vec::new();
    for (index, font) in (0u32..).zip(fonts.fonts()) {
        let unreadable = |error: ReadError| failed(format!("face {index} does not read: {error}"));
        let font = font.map_err(unreadable)?;
        font.head().map_err(unreadable)?;
        let Some(scripts) = scripts(&font).map_err(unreadable)? else {
            continue;
        };
        let family =
            family(&font).ok_or_else(|| failed(format!("face {index} has no family name")))?;
        let (style, weight, width) = attributes(&font);
        let monospace = font.post().is_ok_and(|post| post.is_fixed_pitch() != 0);
        faces.push(Face {
            family,
            style,
            weight,
            width,
            scripts,
            file: file.into(),
            index,
            monospace,
        });
    }
    Ok(faces)
}

/// Whether the font file in `bytes` has a face of `face`'s family at its
/// number. A program asks it before it takes a file that an index lists, as
/// the file may have changed since, and a face of another family would take
/// that family's text.
#[must_use]
pub fn holds(bytes: &[u8], face: &Face) -> bool {
    let font = FileRef::new(bytes).ok().and_then(|file| file.fonts().nth(face.index as usize));
    font.and_then(Result::ok).and_then(|font| family(&font)).as_ref() == Some(&face.family)
}

/// The typographic family (name ID 16), or the family (ID 1) where the
/// face has none: the name that groups regular, bold and italic faces.
fn family(font: &FontRef<'_>) -> Option<String> {
    let name = font.name().ok()?;
    let data = name.string_data();
    let records = name.name_record();
    [NameId::TYPOGRAPHIC_FAMILY_NAME, NameId::FAMILY_NAME].into_iter().find_map(|id| {
        // Windows' English name first, then any Unicode one, then the
        // Macintosh Roman one older fonts carry alone.
        let ranked = |platform: u16, language: Option<u16>| {
            records.iter().find(|record| {
                record.name_id() == id
                    && record.platform_id() == platform
                    && language.is_none_or(|language| record.language_id() == language)
            })
        };
        let record = ranked(3, Some(ENGLISH))
            .or_else(|| ranked(3, None))
            .or_else(|| ranked(0, None))
            .or_else(|| ranked(1, Some(0)))?;
        let text: String = record.string(data).ok()?.chars().collect();
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    })
}

/// The style, weight and width from `OS/2`, or from `head`'s style bits
/// in a face without it, as fontique reads them.
fn attributes(font: &FontRef<'_>) -> (Style, u16, u16) {
    if let Ok(os2) = font.os2() {
        let selection = os2.fs_selection();
        let style = if selection.contains(SelectionFlags::ITALIC) {
            Style::Italic
        } else if selection.contains(SelectionFlags::OBLIQUE) {
            Style::Oblique
        } else {
            Style::Normal
        };
        return (style, os2.us_weight_class(), os2.us_width_class());
    }
    let mac_style = font.head().map_or_default(|head| head.mac_style());
    let style = if mac_style.contains(MacStyle::ITALIC) { Style::Italic } else { Style::Normal };
    let weight = if mac_style.contains(MacStyle::BOLD) { 700 } else { 400 };
    (style, weight, 5)
}

/// The scripts the face's character map covers, or `None` for a face that
/// has no character map for Unicode.
fn scripts(font: &FontRef<'_>) -> Result<Option<Vec<[u8; 4]>>, ReadError> {
    let cmap = match font.cmap() {
        Ok(cmap) => cmap,
        Err(ReadError::TableIsMissing(_)) => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some((_, _, subtable)) = cmap.best_subtable() else {
        return Ok(None);
    };
    let mut seen = vec![false; SCRIPTS.len()];
    for (code_point, _) in subtable.iter_with_limits(CmapIterLimits::default_for_font(font)) {
        if let Some(place) = script_of(code_point) {
            seen[place] = true;
        }
    }
    let glyph =
        |code_point: u32| subtable.map_codepoint(code_point).filter(|glyph| glyph.to_u32() != 0);
    let has = |code_point: u32| glyph(code_point).is_some();
    let mut covered: Vec<[u8; 4]> = SCRIPTS
        .iter()
        .zip(seen)
        .filter(|(script, seen)| *seen && script.covered(has))
        .map(|(script, _)| script.tag)
        .collect();
    // Bitmaps and SVG pictures are colors too, and nothing here draws them.
    if let Ok(colr) = font.colr() {
        let paints = |glyph| {
            colr.v1_base_glyph(glyph).is_some()
                || colr.v0_base_glyph(glyph).is_some_and(|layers| !layers.is_empty())
        };
        if is_for_emoji(|code_point| glyph(code_point).is_some_and(paints)) {
            covered.push(EMOJI);
        }
    }
    covered.sort_unstable();
    covered.dedup();
    Ok(Some(covered))
}
