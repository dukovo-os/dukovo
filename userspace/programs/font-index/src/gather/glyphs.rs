// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the glyphs of a font from elsewhere take to draw (ADR 1313).
//!
//! A glyph may be made of others, those of others again, and an outline may
//! call one of the font's subroutines a thousand times that calls another a
//! thousand times. A font of a few kilobytes then holds a letter that takes
//! years to draw, or one that is as large as a wall and takes all memory. The
//! code that draws letters bounds how deep such a letter goes and not how
//! much it comes to, and the sign-in screen draws a person's name with it. So
//! every glyph is gone through here, once, where a font that has such a one
//! is refused.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use read_fonts::ps::cff::CffFontRef;
use read_fonts::tables::colr::{Colr, Paint};
use read_fonts::tables::glyf::{Anchor, CompositeGlyphFlags, Glyf, Glyph};
use read_fonts::tables::loca::Loca;
use read_fonts::types::{F2Dot14, GlyphId, Tag};
use read_fonts::{FontRef, ReadError, TableProvider as _};

/// The most points of a glyph with all it is made of: the most that the
/// format's own `maxp` can say.
const POINTS_MAX: usize = 65_535;

/// How deep a glyph is made of others at the most. Letters with marks are two
/// or three deep.
const DEPTH_MAX: usize = 16;

/// How far from its origin a glyph reaches at the most, in ems: the widest
/// Arabic ligatures are some twenty.
const REACH_MAX: f64 = 64.0;

/// The most points and parts that all glyphs of a file are gone through for:
/// 65,535 Chinese characters have some eight million. Glyphs may share their
/// bytes, so the file's size does not bound it.
const WORK_MAX: usize = 1 << 27;

/// The most paints of a color glyph. The largest of Noto's emoji has some
/// hundreds.
const PAINTS_MAX: usize = 16_384;

/// How long the outlines of a file are read at the most. The programs of a CFF
/// font are bounded one by one, and 65,535 of them may each be as long as
/// that.
const TIME_MAX: Duration = Duration::from_secs(120);

/// The glyphs of a file's faces, gone through once each: the faces of a
/// collection share tables.
#[derive(Debug, Default)]
pub(super) struct Glyphs {
    /// Where the tables of outlines lie that were gone through.
    seen: BTreeSet<usize>,
    work: usize,
}

/// What a glyph comes to.
#[derive(Clone, Copy, Debug, Default)]
struct Comes {
    points: usize,
    /// How far it reaches from its origin along an axis, in units.
    reach: f64,
}

impl Glyphs {
    /// Goes through the glyphs of `font`, of which there are `count` and
    /// `units` to the em, or says which one is too much.
    pub(super) fn check(
        &mut self,
        font: &FontRef<'_>,
        (count, units): (u16, u16),
    ) -> Result<(), String> {
        for tag in [b"CBDT", b"sbix"] {
            if font.table_data(Tag::new(tag)).is_some() {
                return Err(format!(
                    "has pictures of glyphs ({}), which Dukovo does not draw: take that table out",
                    String::from_utf8_lossy(tag)
                ));
            }
        }
        let most = REACH_MAX * f64::from(units);
        if let Ok(colr) = font.colr() {
            self.painted(&colr, count)?;
        }
        for tag in [b"glyf", b"CFF ", b"CFF2"] {
            let Some(table) = font.table_data(Tag::new(tag)) else { continue };
            // Where it lies tells one table of the file from another.
            if !self.seen.insert(table.as_bytes().as_ptr() as usize) {
                continue;
            }
            match tag {
                b"glyf" => self.outlines(font, count, most)?,
                _ => programs(table.as_bytes(), tag == b"CFF2", (count, units, most))?,
            }
        }
        Ok(())
    }

    /// Counts `more` of what the glyphs are made of.
    fn works(&mut self, more: usize) -> Result<(), String> {
        self.work = self.work.saturating_add(more);
        if self.work > WORK_MAX {
            return Err("has outlines that come to more than any script's: take out those that \
                        nothing needs"
                .into());
        }
        Ok(())
    }

    /// Goes through the outlines of `glyf`.
    fn outlines(&mut self, font: &FontRef<'_>, count: u16, most: f64) -> Result<(), String> {
        let unread = |error: ReadError| format!("does not read: {error}");
        // Without `loca` nothing finds an outline, and none is drawn.
        let (glyf, loca) = (font.glyf().map_err(unread)?, font.loca(None).map_err(unread)?);
        let mut comes = vec![None; usize::from(count)];
        for glyph in 0..count {
            let it = self.outline((&glyf, &loca), &mut comes, glyph.into(), 0);
            let it = it.map_err(|why| format!("has the glyph {glyph}, which {why}"))?;
            if it.reach > most {
                return Err(too_far(glyph));
            }
        }
        Ok(())
    }

    /// What the outline `glyph` comes to, which is `depth` deep in another.
    /// `comes` has what is known by now.
    fn outline(
        &mut self,
        tables: (&Glyf<'_>, &Loca<'_>),
        comes: &mut [Option<Comes>],
        glyph: GlyphId,
        depth: usize,
    ) -> Result<Comes, String> {
        let at = glyph.to_u32() as usize;
        if let Some(known) = comes.get(at).copied().flatten() {
            return Ok(known);
        }
        // One that is made of itself is as deep as one likes.
        if depth > DEPTH_MAX {
            return Err(format!("is made of glyphs more than {DEPTH_MAX} deep"));
        }
        let read = tables.1.get_glyf(glyph, tables.0);
        let mut it = Comes::default();
        match read.map_err(|error| format!("does not read: {error}"))? {
            None => {}
            Some(Glyph::Simple(simple)) => {
                it.points = simple.num_points();
                self.works(it.points)?;
                let far = simple.points().map(|at| at.x.unsigned_abs().max(at.y.unsigned_abs()));
                it.reach = far.max().unwrap_or(0).into();
            }
            Some(Glyph::Composite(composite)) => {
                for part in composite.components() {
                    self.works(1)?;
                    let own = self.outline(tables, comes, part.glyph, depth + 1)?;
                    it.points += own.points;
                    if it.points > POINTS_MAX {
                        break;
                    }
                    let side = |a: F2Dot14, b: F2Dot14| {
                        f64::from(a.to_f32().abs()) + f64::from(b.to_f32().abs())
                    };
                    let turn = part.transform;
                    let scale = side(turn.xx, turn.xy).max(side(turn.yx, turn.yy));
                    let moved = match part.anchor {
                        Anchor::Offset { x, y } => {
                            let moved = f64::from(x.unsigned_abs().max(y.unsigned_abs()));
                            let scaled = CompositeGlyphFlags::SCALED_COMPONENT_OFFSET;
                            moved * if part.flags.contains(scaled) { scale.max(1.0) } else { 1.0 }
                        }
                        // A point of it is put on one of those before it.
                        Anchor::Point { .. } => it.reach + own.reach * scale,
                    };
                    it.reach = it.reach.max(own.reach * scale + moved);
                }
            }
        }
        if it.points > POINTS_MAX {
            return Err(format!("has more than {POINTS_MAX} points with all it is made of"));
        }
        if let Some(known) = comes.get_mut(at) {
            *known = Some(it);
        }
        Ok(it)
    }

    /// Goes through what the color glyphs of `colr` are painted with.
    fn painted(&mut self, colr: &Colr<'_>, count: u16) -> Result<(), String> {
        for glyph in 0..count {
            let layers = colr.v0_base_glyph(glyph.into()).map_or(0, |layers| layers.len());
            let mut paints = layers;
            let first = colr.v1_base_glyph(glyph.into()).map(|(paint, _)| paint);
            let mut left: Vec<Paint<'_>> = first.into_iter().collect();
            while let Some(paint) = left.pop() {
                paints += 1;
                // What waits is as much as what was gone through at the most,
                // and the 255 layers of one paint.
                if paints + left.len() > PAINTS_MAX {
                    break;
                }
                parts_of(colr, &paint, &mut left);
            }
            if paints + left.len() > PAINTS_MAX {
                return Err(format!(
                    "has the color glyph {glyph}, which is made of more than {PAINTS_MAX} paints"
                ));
            }
            self.works(paints)?;
        }
        Ok(())
    }
}

/// Adds to `parts` what `paint` of `colr` is made of. What does not read
/// paints nothing.
fn parts_of<'a>(colr: &Colr<'a>, paint: &Paint<'a>, parts: &mut Vec<Paint<'a>>) {
    let inner = match paint {
        Paint::ColrLayers(layers) => {
            let first = layers.first_layer_index() as usize;
            let all = first..first.saturating_add(layers.num_layers().into());
            parts.extend(all.filter_map(|at| Some(colr.v1_layer(at)?.0)));
            return;
        }
        Paint::Composite(both) => {
            parts.extend([both.source_paint(), both.backdrop_paint()].into_iter().flatten());
            return;
        }
        Paint::ColrGlyph(other) => {
            parts.extend(colr.v1_base_glyph(other.glyph_id().into()).map(|(paint, _)| paint));
            return;
        }
        Paint::Solid(_)
        | Paint::VarSolid(_)
        | Paint::LinearGradient(_)
        | Paint::VarLinearGradient(_)
        | Paint::RadialGradient(_)
        | Paint::VarRadialGradient(_)
        | Paint::SweepGradient(_)
        | Paint::VarSweepGradient(_) => return,
        Paint::Glyph(it) => it.paint(),
        Paint::Glyph2(it) => it.paint(),
        Paint::Transform(it) => it.paint(),
        Paint::VarTransform(it) => it.paint(),
        Paint::Translate(it) => it.paint(),
        Paint::VarTranslate(it) => it.paint(),
        Paint::Scale(it) => it.paint(),
        Paint::VarScale(it) => it.paint(),
        Paint::ScaleAroundCenter(it) => it.paint(),
        Paint::VarScaleAroundCenter(it) => it.paint(),
        Paint::ScaleUniform(it) => it.paint(),
        Paint::VarScaleUniform(it) => it.paint(),
        Paint::ScaleUniformAroundCenter(it) => it.paint(),
        Paint::VarScaleUniformAroundCenter(it) => it.paint(),
        Paint::Rotate(it) => it.paint(),
        Paint::VarRotate(it) => it.paint(),
        Paint::RotateAroundCenter(it) => it.paint(),
        Paint::VarRotateAroundCenter(it) => it.paint(),
        Paint::Skew(it) => it.paint(),
        Paint::VarSkew(it) => it.paint(),
        Paint::SkewAroundCenter(it) => it.paint(),
        Paint::VarSkewAroundCenter(it) => it.paint(),
    };
    parts.extend(inner);
}

fn too_far(glyph: u16) -> String {
    format!("has the glyph {glyph}, which reaches more than {REACH_MAX} ems from its origin")
}

/// Goes through the outlines of a `CFF ` table, or one of `CFF2` with
/// `is_second`: each is a program, which the reader ends after a million steps.
fn programs(
    table: &[u8],
    is_second: bool,
    (count, units, most): (u16, u16, f64),
) -> Result<(), String> {
    let units = Some(units.into());
    let font = if is_second {
        CffFontRef::new_cff2(table, units)
    } else {
        CffFontRef::new_cff(table, 0, units)
    };
    let font = font.map_err(|error| format!("does not read: {error}"))?;
    let began = Instant::now();
    let mut part = None;
    for glyph in (0..count).take(font.num_glyphs() as usize) {
        let unread = |error| format!("has the glyph {glyph}, whose outline does not read: {error}");
        let its = font.subfont_index(glyph.into()).unwrap_or(0);
        if part.as_ref().is_none_or(|(of, _)| *of != its) {
            part = Some((its, font.subfont(its, &[]).map_err(unread)?));
        }
        let Some((_, subfont)) = &part else { continue };
        let reach = font.evaluate_extents(subfont, glyph.into(), &[]).map_err(unread)?;
        let sides = reach.map(|its| [its.x_min, its.y_min, its.x_max, its.y_max]);
        if sides.into_iter().flatten().any(|side| side.to_f64().abs() > most) {
            return Err(too_far(glyph));
        }
        if began.elapsed() > TIME_MAX {
            return Err(format!(
                "has outlines that take more than {} minutes to read",
                TIME_MAX.as_secs() / 60
            ));
        }
    }
    Ok(())
}
