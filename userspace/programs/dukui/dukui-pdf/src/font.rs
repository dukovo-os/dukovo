// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fonts a document uses, each at the variations it uses it in, and
//! its glyphs placed as a PDF places them: each by how far it is from
//! where the font's own width would have it.

use std::collections::HashMap;

use dukui_render::paper::Glyphs;
use krilla::text::{GlyphId, KrillaGlyph, Tag};
use skrifa::instance::{Location, LocationRef, Size};
use skrifa::raw::types::F2Dot14;
use skrifa::{FontRef, MetadataProvider as _};

/// How far from its place a glyph may be, in em, for the font's own width
/// to do: a file says every other distance, which makes it longer. At a
/// text of 13 points it is a fortieth of a point.
const CLOSE: f32 = 0.002;

/// The fonts used so far.
#[derive(Default)]
pub(crate) struct Fonts {
    /// By the font's number and where its variation stands.
    known: HashMap<(u64, Vec<i16>), Option<Font>>,
}

/// A font at one variation.
pub(crate) struct Font {
    pub(crate) inner: krilla::text::Font,
    /// How wide it has each glyph met so far, in em.
    widths: HashMap<u32, f32>,
    location: Location,
}

impl Fonts {
    /// The font of `glyphs`, or none when krilla cannot read it.
    pub(crate) fn of(&mut self, glyphs: Glyphs<'_>) -> Option<&mut Font> {
        let key = (glyphs.font().number(), glyphs.coords().to_vec());
        self.known.entry(key).or_insert_with(|| Font::new(glyphs)).as_mut()
    }
}

impl Font {
    fn new(glyphs: Glyphs<'_>) -> Option<Font> {
        let (file, index) = glyphs.font().file();
        let face = FontRef::from_index((*file).as_ref(), index).ok()?;
        let values = values(&face, glyphs.coords());
        let location = face.axes().location(values.iter().copied());
        let tags: Vec<(Tag, f32)> =
            values.iter().map(|(tag, value)| (Tag::new(&tag.to_be_bytes()), *value)).collect();
        let inner = krilla::text::Font::new_variable(file.clone().into(), index, &tags)?;
        Some(Font { inner, widths: HashMap::new(), location })
    }

    /// `glyphs` from the first of them on, in em, each with the bytes it
    /// stands for.
    pub(crate) fn place(&mut self, glyphs: Glyphs<'_>) -> Vec<KrillaGlyph> {
        let (size, all) = (glyphs.size(), glyphs.glyphs());
        let letters = glyphs.letters().map(|(_, of)| of);
        let missing: Vec<u32> =
            all.iter().map(|glyph| glyph.id).filter(|id| !self.widths.contains_key(id)).collect();
        if !missing.is_empty() {
            self.measure(glyphs, &missing);
        }
        let (left, baseline) = all.first().map_or((0.0, 0.0), |first| (first.x, first.y));
        let mut pen = 0.0;
        let mut placed = Vec::with_capacity(all.len());
        for (at, glyph) in all.iter().enumerate() {
            let width = self.widths.get(&glyph.id).copied().unwrap_or_default();
            let advance = match all.get(at + 1) {
                Some(next) => {
                    let wanted = (next.x - left) / size - pen;
                    if (wanted - width).abs() < CLOSE { width } else { wanted }
                }
                None => width,
            };
            pen += advance;
            let of = letters.and_then(|of| of.get(at).cloned()).unwrap_or(0..0);
            let up = (baseline - glyph.y) / size;
            let id = GlyphId::new(glyph.id);
            placed.push(KrillaGlyph::new(id, advance, 0.0, up, 0.0, of, None));
        }
        placed
    }

    fn measure(&mut self, glyphs: Glyphs<'_>, missing: &[u32]) {
        let (file, index) = glyphs.font().file();
        let Ok(face) = FontRef::from_index((*file).as_ref(), index) else { return };
        let metrics = face.glyph_metrics(Size::unscaled(), LocationRef::from(&self.location));
        let em = self.inner.units_per_em();
        for id in missing {
            let width = metrics.advance_width(skrifa::GlyphId::new(*id)).unwrap_or_default();
            self.widths.insert(*id, width / em);
        }
    }
}

/// The values of `face`'s axes, in the font's own terms (a weight of 600),
/// that normalize to `coords`: a PDF's font is cut from the file by those.
/// Each axis normalizes by itself and goes only up, so halving finds it.
fn values(face: &FontRef<'_>, coords: &[i16]) -> Vec<(skrifa::Tag, f32)> {
    let axes = face.axes();
    let normalized = |at: usize, value: f32| {
        let tag = axes.get(at).map_or(skrifa::Tag::new(b"wght"), |axis| axis.tag());
        axes.location([(tag, value)]).coords().get(at).copied().unwrap_or(F2Dot14::ZERO)
    };
    let mut values = Vec::new();
    for (at, axis) in axes.iter().enumerate() {
        let wanted = F2Dot14::from_bits(coords.get(at).copied().unwrap_or(0));
        if wanted == F2Dot14::ZERO {
            continue;
        }
        let (mut low, mut high) = (axis.min_value(), axis.max_value());
        // An axis has 16,384 steps each way at the most, so the halving ends
        // well inside one of them.
        for _ in 0..32 {
            let middle = f32::midpoint(low, high);
            if normalized(at, middle) < wanted { low = middle } else { high = middle }
        }
        let round = high.round();
        let value = if normalized(at, round) == wanted { round } else { high };
        values.push((axis.tag(), value));
    }
    values
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use dukui_render::glyph::Font;
    use skrifa::raw::TableProvider as _;
    use skrifa::{FontRef, MetadataProvider as _};

    use super::values;

    /// The test font with two axes: a weight from 100 by 400 to 900, whose
    /// `avar` bends the way up, and a width from 62.5 to 100.
    pub(crate) fn varied() -> Vec<u8> {
        let plain: &[u8] = include_bytes!("../../dukui-render/testdata/NotoSans-Ascii.ttf");
        let face = FontRef::new(plain).unwrap();
        let mut tables: Vec<([u8; 4], Vec<u8>)> = face
            .table_directory()
            .table_records()
            .iter()
            .map(|record| {
                let data = face.data_for_tag(record.tag()).unwrap();
                (record.tag().to_be_bytes(), data.as_bytes().to_vec())
            })
            .collect();
        let fixed = |value: f32| ((value * 65536.0) as i32).to_be_bytes();
        let axis = |tag: &[u8; 4], [low, usual, high]: [f32; 3]| {
            [&tag[..], &fixed(low), &fixed(usual), &fixed(high), &[0, 0, 1, 0]].concat()
        };
        let head: [u16; 8] = [1, 0, 16, 2, 2, 20, 0, 12];
        let mut fvar: Vec<u8> = head.iter().flat_map(|word| word.to_be_bytes()).collect();
        fvar.extend(axis(b"wght", [100.0, 400.0, 900.0]));
        fvar.extend(axis(b"wdth", [62.5, 100.0, 100.0]));
        tables.push((*b"fvar", fvar));
        let step = |value: f32| (value * 16384.0) as i16;
        let mut avar: Vec<i16> = vec![1, 0, 0, 2, 4, step(-1.0), step(-1.0), 0, 0];
        avar.extend([step(0.4), step(0.3), step(1.0), step(1.0)]);
        avar.extend([3, step(-1.0), step(-1.0), 0, 0, step(1.0), step(1.0)]);
        tables.push((*b"avar", avar.iter().flat_map(|word| word.to_be_bytes()).collect()));
        tables.sort_by_key(|(tag, _)| *tag);
        let mut font = [&[0, 1, 0, 0][..], &(tables.len() as u16).to_be_bytes(), &[0; 6]].concat();
        let mut at = font.len() + 16 * tables.len();
        for (tag, data) in &tables {
            let place = [0, at as u32, data.len() as u32].map(u32::to_be_bytes).concat();
            font.extend([&tag[..], &place].concat());
            at += data.len().next_multiple_of(4);
        }
        for (_, data) in &tables {
            font.extend(data);
            font.resize(font.len().next_multiple_of(4), 0);
        }
        font
    }

    /// Where the axes stand at `weight` and `width`.
    pub(crate) fn coords(weight: f32, width: f32) -> Vec<i16> {
        let font = varied();
        let face = FontRef::new(&font).unwrap();
        let location = face.axes().location([("wght", weight), ("wdth", width)]);
        location.coords().iter().map(|coord| coord.to_bits()).collect()
    }

    #[test]
    fn where_a_variation_stands_is_told_in_the_fonts_own_terms() {
        let font = varied();
        assert!(Font::new(Arc::new(font.clone()), 0).is_ok());
        let face = FontRef::new(&font).unwrap();
        assert!(face.avar().is_ok());
        for (weight, width) in [(600.0, 100.0), (700.0, 75.0), (900.0, 62.5), (250.0, 87.5)] {
            let found: Vec<f32> =
                values(&face, &coords(weight, width)).iter().map(|(_, value)| *value).collect();
            let wanted = [weight, width];
            let wanted = if width < 100.0 { &wanted[..] } else { &wanted[..1] };
            assert_eq!(found.len(), wanted.len());
            for (found, wanted) in found.iter().zip(wanted) {
                assert!((found - wanted).abs() < 0.05, "{found} is not {wanted}");
            }
        }
        assert!(values(&face, &[]).is_empty() && values(&face, &coords(400.0, 100.0)).is_empty());
    }
}
