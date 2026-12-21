// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The mask stage: a glyph run painted into a context from its glyphs'
//! cached coverage.
//!
//! The coverage of the run's glyphs that fall in the context, inside the
//! run's bounds, is gathered into one mask, overlapping glyphs' coverage
//! combined as source over combines it, so a run's overlaps are painted
//! once: translucent text does not darken where glyphs touch. The mask
//! becomes strips of the fine stage's shape, four rows high, which the
//! context fills in the run's color, in order with everything else; LCD
//! text keeps each pixel's three coverages beside the strips. A glyph the
//! cache holds as color pixels is not part of the mask: it is composed
//! untinted, as a picture, after the run's mask.

use std::sync::Arc;
use std::vec::Vec;

use vello_common::encode::ComponentCoverage;
use vello_common::kurbo::{Affine, Rect};
use vello_common::paint::{Image, ImageSource, PaintType};
use vello_common::peniko::{Extend, Fill as FillRule, ImageQuality, ImageSampler};
use vello_common::strip::Strip;
use vello_cpu::RenderContext;

use crate::glyph::{Antialias, Placed, Run};
use crate::scene::Bounds;

/// The fine stage's strips are this many rows high, and start on a column
/// that is a multiple of it.
const STRIP: i32 = 4;

/// LCD coverage buffers kept for reuse: a context holds one for each LCD
/// run it paints until it renders.
const LCD_BUFFERS_KEPT: usize = 16;

/// Buffers a thread paints runs with, kept between runs and frames.
#[derive(Debug, Default)]
pub(super) struct TextTools {
    mask: Vec<u8>,
    strips: Vec<Strip>,
    alphas: Vec<u8>,
    lcd: Vec<Arc<[u8]>>,
}

/// A copy of `mask` that a context may keep until it renders: one of the
/// `kept` buffers that no context holds any more, or a new one.
fn shared(kept: &mut Vec<Arc<[u8]>>, mask: &[u8]) -> Arc<[u8]> {
    for buffer in kept.iter_mut() {
        if buffer.len() >= mask.len()
            && let Some(values) = Arc::get_mut(buffer)
        {
            // The coverage reads only the first `mask.len()` values.
            values[..mask.len()].copy_from_slice(mask);
            return Arc::clone(buffer);
        }
    }
    let made: Arc<[u8]> = Arc::from(mask);
    if kept.len() < LCD_BUFFERS_KEPT {
        kept.push(Arc::clone(&made));
    } else if let Some(idle) = kept.iter().position(|buffer| Arc::strong_count(buffer) == 1) {
        kept[idle] = Arc::clone(&made);
    }
    made
}

/// Paints `run`, whose glyphs `placed` holds and which is drawn within
/// `bounds`, into `context`, whose top left is at `origin` in the scene's
/// pixels.
pub(super) fn paint(
    context: &mut RenderContext,
    run: &Run,
    bounds: Bounds,
    placed: &[Placed],
    origin: (i32, i32),
    tools: &mut TextTools,
) {
    paint_mask(context, run, bounds, placed, origin, tools);
    paint_color(context, bounds, placed, origin);
}

/// Composes the run's color glyphs as they are, each where it lies, if it
/// meets `bounds`.
fn paint_color(context: &mut RenderContext, bounds: Bounds, placed: &[Placed], origin: (i32, i32)) {
    let mut set = false;
    for glyph in placed {
        let Some(pixmap) = &glyph.coverage.rgba else { continue };
        let at = Bounds {
            x0: glyph.x,
            y0: glyph.y,
            x1: glyph.x.saturating_add(i32::from(glyph.coverage.width)),
            y1: glyph.y.saturating_add(i32::from(glyph.coverage.height)),
        };
        let area = Bounds {
            x0: origin.0,
            y0: origin.1,
            x1: origin.0.saturating_add(i32::from(context.width())),
            y1: origin.1.saturating_add(i32::from(context.height())),
        };
        if !at.meets(bounds) || !at.meets(area) {
            continue;
        }
        if !set {
            context.set_fill_rule(FillRule::NonZero);
            set = true;
        }
        let sampler = ImageSampler {
            x_extend: Extend::Pad,
            y_extend: Extend::Pad,
            quality: ImageQuality::Low,
            alpha: 1.0,
        };
        let image = Image { image: ImageSource::Pixmap(Arc::clone(pixmap)), sampler };
        let (x, y) = (f64::from(glyph.x), f64::from(glyph.y));
        context.set_paint_transform(Affine::translate((x, y)));
        context.set_paint(PaintType::Image(image));
        context.fill_rect(&Rect::new(
            x,
            y,
            x + f64::from(glyph.coverage.width),
            y + f64::from(glyph.coverage.height),
        ));
    }
    if set {
        context.reset_paint_transform();
    }
}

/// Paints the run's coverage glyphs in its color.
fn paint_mask(
    context: &mut RenderContext,
    run: &Run,
    bounds: Bounds,
    placed: &[Placed],
    origin: (i32, i32),
    tools: &mut TextTools,
) {
    let canvas =
        Bounds { x0: 0, y0: 0, x1: i32::from(context.width()), y1: i32::from(context.height()) };
    let inside = Bounds {
        x0: bounds.x0.saturating_sub(origin.0),
        y0: bounds.y0.saturating_sub(origin.1),
        x1: bounds.x1.saturating_sub(origin.0),
        y1: bounds.y1.saturating_sub(origin.1),
    }
    .intersect(canvas);
    let local = |glyph: &Placed| Bounds {
        x0: glyph.x.saturating_sub(origin.0),
        y0: glyph.y.saturating_sub(origin.1),
        x1: glyph.x.saturating_sub(origin.0).saturating_add(i32::from(glyph.coverage.width)),
        y1: glyph.y.saturating_sub(origin.1).saturating_add(i32::from(glyph.coverage.height)),
    };
    let touched = placed
        .iter()
        .filter(|glyph| glyph.coverage.rgba.is_none())
        .fold(Bounds::EMPTY, |all, glyph| all.union(local(glyph)));
    let touched = touched.intersect(inside);
    if touched.is_empty() {
        return;
    }
    // Whole strips, which the context's size (a multiple of four) holds.
    let area = Bounds {
        x0: touched.x0 - touched.x0 % STRIP,
        y0: touched.y0 - touched.y0 % STRIP,
        x1: round_up(touched.x1).min(canvas.x1),
        y1: round_up(touched.y1).min(canvas.y1),
    };
    let depth: usize = match run.antialias {
        Antialias::Gray => 1,
        Antialias::Lcd(_) => 3,
    };
    let width = area.width() as usize;
    let height = area.height() as usize;
    let TextTools { mask, strips, alphas, lcd } = tools;
    mask.clear();
    mask.resize(width * height * depth, 0);
    for glyph in placed.iter().filter(|glyph| glyph.coverage.rgba.is_none()) {
        add(mask, width, depth, area, local(glyph).intersect(inside), local(glyph), glyph);
    }
    strips.clear();
    alphas.clear();
    for band in 0..height / 4 {
        let row =
            |y: usize| &mask[(band * 4 + y) * width * depth..(band * 4 + y + 1) * width * depth];
        let lit =
            |x: usize| (0..4).any(|y| row(y)[x * depth..(x + 1) * depth].iter().any(|&v| v > 0));
        let Some(first) = (0..width).find(|&x| lit(x)) else { continue };
        let last = (first..width).rev().find(|&x| lit(x)).unwrap_or(first);
        let (start, end) = (first / 4 * 4, ((last + 4) / 4 * 4).min(width));
        #[expect(
            clippy::cast_possible_truncation,
            reason = "inside a context, whose sides are u16"
        )]
        #[expect(clippy::cast_sign_loss, reason = "inside a context, so not negative")]
        let (x, y) = ((area.x0 + start as i32) as u16, (area.y0 + band as i32 * 4) as u16);
        strips.push(Strip::new(x, y, alpha_index(alphas.len()), false));
        for column in start..end {
            for y in 0..4 {
                alphas.push(match run.antialias {
                    Antialias::Gray => row(y)[column],
                    Antialias::Lcd(_) => 255,
                });
            }
        }
    }
    let Some(last) = strips.last() else { return };
    let last_y = last.y;
    strips.push(Strip::sentinel(last_y, alpha_index(alphas.len())));
    match run.antialias {
        Antialias::Gray => {
            context.reset_paint_transform();
            context.set_paint(PaintType::Solid(run.color));
            context.fill_strips(strips, alphas);
        }
        Antialias::Lcd(_) => {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "inside a context, whose sides are u16"
            )]
            let coverage = ComponentCoverage {
                values: shared(lcd, mask),
                x: area.x0,
                y: area.y0,
                width: width as u16,
                height: height as u16,
            };
            context.fill_strips_with_component_coverage(strips, alphas, run.color, coverage);
        }
    }
}

/// Adds the part `wanted` of one glyph's coverage, whose pixels lie at
/// `at`, into the mask over `area`: `a + b - ab`, rounded, for each value.
fn add(
    mask: &mut [u8],
    width: usize,
    depth: usize,
    area: Bounds,
    wanted: Bounds,
    at: Bounds,
    glyph: &Placed,
) {
    let meet = wanted.intersect(area);
    if meet.is_empty() {
        return;
    }
    debug_assert_eq!(usize::from(glyph.coverage.depth), depth, "a run's glyphs share its depth");
    let glyph_width = usize::from(glyph.coverage.width);
    let columns = meet.width() as usize * depth;
    for y in meet.y0..meet.y1 {
        let from = (to_usize(y - at.y0) * glyph_width + to_usize(meet.x0 - at.x0)) * depth;
        let to = (to_usize(y - area.y0) * width + to_usize(meet.x0 - area.x0)) * depth;
        let source = &glyph.coverage.values[from..from + columns];
        for (into, &value) in mask[to..to + columns].iter_mut().zip(source) {
            *into = union(*into, value);
        }
    }
}

/// Two coverages combined as source over combines them.
fn union(a: u8, b: u8) -> u8 {
    let (a, b) = (u32::from(a), u32::from(b));
    // a·b/255, rounded, in integers; at most 255.
    let product = a * b + 128;
    let both = (product + (product >> 8)) >> 8;
    #[expect(clippy::cast_possible_truncation, reason = "a + b - ab/255 is at most 255")]
    let out = (a + b - both) as u8;
    out
}

fn round_up(value: i32) -> i32 {
    value.saturating_add(STRIP - 1) / STRIP * STRIP
}

/// A non-negative length or offset inside a context.
fn to_usize(value: i32) -> usize {
    usize::try_from(value).expect("inside a context, so not negative")
}

/// An index into a context's alphas, which holds at most a context's pixels.
fn alpha_index(len: usize) -> u32 {
    u32::try_from(len).expect("a context's pixels number fewer than 2³¹")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcd_buffers_are_reused_once_no_context_holds_them() {
        let mut kept = Vec::new();
        let first = shared(&mut kept, &[1, 2, 3]);
        let held = shared(&mut kept, &[4, 5, 6]);
        assert!(!Arc::ptr_eq(&first, &held), "the first is still held");
        drop(first);
        let again = shared(&mut kept, &[7, 8]);
        assert_eq!(again[..2], [7, 8]);
        assert_eq!(kept.len(), 2, "an idle buffer large enough was reused");
        assert_eq!(*held, [4, 5, 6]);
    }

    #[test]
    fn union_is_source_over_on_coverage() {
        assert_eq!(union(0, 0), 0);
        assert_eq!(union(255, 0), 255);
        assert_eq!(union(0, 255), 255);
        assert_eq!(union(255, 255), 255);
        assert_eq!(union(128, 128), 192);
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let exact = f64::from(a) + f64::from(b) - f64::from(a) * f64::from(b) / 255.0;
                assert!((f64::from(union(a, b)) - exact).abs() <= 0.5 + 1e-9, "{a} {b}");
                assert_eq!(union(a, b), union(b, a));
            }
        }
    }
}
