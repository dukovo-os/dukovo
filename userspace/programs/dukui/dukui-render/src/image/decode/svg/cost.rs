// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bound on the memory and the work an SVG takes to draw, checked
//! before any of it is drawn.
//!
//! `resvg` draws each group that is see-through, blended, clipped, masked
//! or filtered into a layer of its own, up to five times the picture's
//! size a side, and holds the layers of all the groups around it
//! meanwhile. So a few hundred bytes of nested groups ask for gigabytes,
//! and a filter primitive or a pattern used within itself asks for hours
//! of work. [`affordable`] walks the drawing in the order `resvg` draws
//! it and adds up what each step holds and does, without a pixel made; a
//! picture past either bound is refused. Each function here is
//! named for what it follows in `resvg`'s `render.rs`, `path.rs`,
//! `clip.rs`, `mask.rs` and `filter/mod.rs`: when `resvg` is updated, read
//! those again beside this file.

use resvg::tiny_skia::{IntRect, Path, Point, Rect, Transform};
use resvg::usvg::filter::{Filter, Kind};
use resvg::usvg::{
    ClipPath, Group, Mask, Node, Opacity, Paint, Path as Shape, Pattern, Stroke, Tree,
};

use super::super::Limits;

/// The most pixels the layers of a drawing hold at one time besides the
/// picture itself, 4 bytes each: twice the largest picture, so that a
/// filter of a few primitives still draws over a whole 4K screen.
const HELD: u64 = 2 * Limits::PIXELS;

/// The most work a drawing of any size takes, in pixels filled with an
/// opaque color, about a third of a nanosecond each on one core of a
/// desktop: some five seconds. The other costs here are in the same unit,
/// as measured with `resvg` 0.50.
const WORK: u64 = 1 << 34;

/// The work each pixel of the picture allows besides: four blurs over the
/// whole of it.
const WORK_A_PIXEL: u64 = 4096;

/// The work of a pixel blended with what lies beneath: one of a color
/// that is see-through, of a gradient, or of a layer.
const BLEND: u64 = 16;

/// The work of one point of a path, or of one dash of a line.
const POINT: u64 = 256;

/// The work of each pixel an edge of a path goes by.
const EDGE: u64 = 200;

/// The most dashes `tiny-skia` cuts a line into; a line of more is drawn
/// without them.
const MOST_DASHES: f64 = 1_000_000.0;

/// Whether `tree`, drawn as `transform` places it on a picture of `width`
/// by `height`, stays within what its layers may hold and its work.
pub(in super::super) fn affordable(
    tree: &Tree,
    transform: Transform,
    width: u16,
    height: u16,
) -> bool {
    let (wide, high) = (i32::from(width), i32::from(height));
    let Some(canvas) = IntRect::from_ltrb(0, 0, wide, high) else { return false };
    let Some(bounds) = IntRect::from_ltrb(-2 * wide, -2 * high, 3 * wide, 3 * high) else {
        return false;
    };
    let mut cost = Cost { held: 0, work: WORK + area(canvas) * WORK_A_PIXEL };
    cost.nodes(tree.root(), On { canvas, bounds, transform }).is_ok()
}

/// The drawing costs more than it may.
struct TooMuch;

/// Where a node is drawn.
#[derive(Clone, Copy)]
struct On {
    /// The pixels of the layer, from zero.
    canvas: IntRect,
    /// What a layer made from here is cut to.
    bounds: IntRect,
    transform: Transform,
}

impl On {
    fn moved(self, transform: Transform) -> On {
        On { transform: self.transform.pre_concat(transform), ..self }
    }

    /// How many pixels a unit of the shapes drawn covers, at most.
    fn scale(self) -> f32 {
        let (across, down) = self.transform.get_scale();
        across.max(down)
    }

    /// How many pixels of the layer `shape` may touch.
    fn touched(self, shape: Option<Rect>) -> u64 {
        shape
            .and_then(|shape| shape.transform(self.transform))
            .and_then(|shape| shape.round_out())
            .and_then(|shape| shape.intersect(&self.canvas))
            .map_or(0, area)
    }
}

fn area(rect: IntRect) -> u64 {
    u64::from(rect.width()) * u64::from(rect.height())
}

/// What the drawing has cost so far.
struct Cost {
    /// The pixels of the layers it holds.
    held: u64,
    /// The work it may still take.
    work: u64,
}

impl Cost {
    fn works(&mut self, work: u64) -> Result<(), TooMuch> {
        self.work = self.work.checked_sub(work).ok_or(TooMuch)?;
        Ok(())
    }

    /// Counts what `f` does while it holds `layers` more layers of `pixels`
    /// each.
    fn holding(
        &mut self,
        pixels: u64,
        layers: u64,
        f: impl FnOnce(&mut Cost) -> Result<(), TooMuch>,
    ) -> Result<(), TooMuch> {
        let more = pixels.saturating_mul(layers);
        if self.held.saturating_add(more) > HELD {
            return Err(TooMuch);
        }
        self.works(more.saturating_mul(BLEND))?;
        self.held += more;
        let done = f(self);
        self.held -= more;
        done
    }

    fn nodes(&mut self, parent: &Group, on: On) -> Result<(), TooMuch> {
        for node in parent.children() {
            match node {
                Node::Group(group) => self.group(group, on)?,
                Node::Path(path) => self.path(path, on)?,
                Node::Text(text) => self.group(text.flattened(), on)?,
                // No picture inside an SVG is read.
                Node::Image(_) => {}
            }
        }
        Ok(())
    }

    fn group(&mut self, group: &Group, on: On) -> Result<(), TooMuch> {
        self.works(1)?;
        let on = on.moved(group.transform());
        if !group.should_isolate() {
            return self.nodes(group, on);
        }
        let Some(on) = layer(group, on) else { return Ok(()) };
        let pixels = area(on.canvas);
        self.holding(pixels, 1, |cost| {
            cost.nodes(group, on)?;
            for filter in group.filters() {
                cost.filter(filter, on)?;
            }
            if let Some(clip) = group.clip_path() {
                cost.clip(clip, on)?;
            }
            group.mask().map_or(Ok(()), |mask| cost.mask(mask, on))
        })
    }

    fn path(&mut self, path: &Shape, on: On) -> Result<(), TooMuch> {
        if !path.is_visible() {
            return Ok(());
        }
        let outline = Outline::of(path.data(), on);
        if let Some(fill) = path.fill() {
            self.works(outline.edges())?;
            let pixels = on.touched(path.bounding_box());
            self.paint(fill.paint(), fill.opacity(), pixels, on)?;
        }
        if let Some(stroke) = path.stroke() {
            // A line has an edge on each side, and touches no more than
            // its length by its width.
            self.works(outline.edges().saturating_mul(2))?;
            self.works(outline.dashes(stroke).saturating_mul(POINT))?;
            let wide = f64::from(stroke.width().get() * on.scale()) + 2.0;
            let line = whole(outline.length * wide);
            let pixels = on.touched(path.stroke_bounding_box()).min(line);
            self.paint(stroke.paint(), stroke.opacity(), pixels, on)?;
        }
        Ok(())
    }

    fn paint(
        &mut self,
        paint: &Paint,
        opacity: Opacity,
        pixels: u64,
        on: On,
    ) -> Result<(), TooMuch> {
        let opaque = matches!(paint, Paint::Color(_)) && opacity == Opacity::ONE;
        self.works(if opaque { pixels } else { pixels.saturating_mul(BLEND) })?;
        match paint {
            Paint::Pattern(pattern) => self.pattern(pattern, on),
            Paint::Color(_) | Paint::LinearGradient(_) | Paint::RadialGradient(_) => Ok(()),
        }
    }

    /// A pattern's tile, which is drawn again for each shape it fills and,
    /// unlike a layer, is not cut to the picture's size.
    fn pattern(&mut self, pattern: &Pattern, on: On) -> Result<(), TooMuch> {
        let (across, down) = on.transform.pre_concat(pattern.transform()).get_scale();
        let rect = pattern.rect();
        // A side past what an `IntRect` holds saturates, and is refused.
        #[expect(clippy::cast_possible_truncation, reason = "see above")]
        let side = |length: f32| length.round() as i32;
        let (width, height) = (side(rect.width() * across), side(rect.height() * down));
        let Some(canvas) = IntRect::from_ltrb(0, 0, width, height) else { return Ok(()) };
        let (across, down) = (canvas.width() as f32, canvas.height() as f32);
        let transform = Transform::from_scale(across / rect.width(), down / rect.height());
        self.holding(area(canvas), 1, |cost| {
            cost.nodes(pattern.root(), On { canvas, transform, ..on })
        })
    }

    fn clip(&mut self, clip: &ClipPath, on: On) -> Result<(), TooMuch> {
        self.holding(area(on.canvas), 1, |cost| {
            cost.clip_nodes(clip.root(), on.moved(clip.transform()))?;
            clip.clip_path().map_or(Ok(()), |clip| cost.clip(clip, on))
        })
    }

    fn clip_nodes(&mut self, parent: &Group, on: On) -> Result<(), TooMuch> {
        for node in parent.children() {
            match node {
                Node::Path(path) => self.path(path, on)?,
                Node::Text(text) => self.clip_nodes(text.flattened(), on)?,
                Node::Group(group) => {
                    self.works(1)?;
                    let on = on.moved(group.transform());
                    match group.clip_path() {
                        Some(clip) => self.holding(area(on.canvas), 1, |cost| {
                            cost.clip_nodes(group, on)?;
                            cost.clip(clip, on)
                        })?,
                        None => self.clip_nodes(group, on)?,
                    }
                }
                Node::Image(_) => {}
            }
        }
        Ok(())
    }

    fn mask(&mut self, mask: &Mask, on: On) -> Result<(), TooMuch> {
        self.holding(area(on.canvas), 1, |cost| {
            cost.nodes(mask.root(), on)?;
            mask.mask().map_or(Ok(()), |mask| cost.mask(mask, on))
        })
    }

    /// A filter over a layer, which holds the result of each of its
    /// primitives to the end, and up to three more copies of the layer
    /// while a primitive reads its inputs.
    fn filter(&mut self, filter: &Filter, on: On) -> Result<(), TooMuch> {
        let pixels = area(on.canvas);
        let (across, down) = on.transform.get_scale();
        self.holding(pixels, filter.primitives().len() as u64 + 3, |cost| {
            for primitive in filter.primitives() {
                let work = match primitive.kind() {
                    Kind::GaussianBlur(_) | Kind::DropShadow(_) => 1000,
                    // Each octave is worked out for four channels.
                    Kind::Turbulence(noise) => u64::from(noise.num_octaves()) * 400,
                    Kind::ConvolveMatrix(matrix) => {
                        let (columns, rows) = (matrix.matrix().columns(), matrix.matrix().rows());
                        u64::from(columns) * u64::from(rows) * 32
                    }
                    Kind::Morphology(shape) => {
                        window(shape.radius_x().get() * across, on.canvas.width())
                            * window(shape.radius_y().get() * down, on.canvas.height())
                            * 4
                    }
                    Kind::Merge(merge) => merge.inputs().len() as u64 * 32,
                    Kind::Image(image) => {
                        // Drawn where its primitive lies, and at most over
                        // the whole layer.
                        let transform = Transform::from_scale(across, down);
                        let bounds = on.canvas;
                        cost.nodes(image.root(), On { bounds, transform, ..on })?;
                        32
                    }
                    _ => 250,
                };
                cost.works(pixels.saturating_mul(work))?;
            }
            Ok(())
        })
    }
}

/// The pixels a window of `radius` around a pixel covers along a side of
/// `length` pixels.
fn window(radius: f32, length: u32) -> u64 {
    whole(f64::from(radius).ceil() * 2.0 + 1.0).min(u64::from(length))
}

/// The layer of `group`, drawn as `on` has it, and what its content is
/// drawn with there; none where it has no size.
fn layer(group: &Group, on: On) -> Option<On> {
    let transform = on.transform;
    let filtered = !group.filters().is_empty();
    // A filter's layer is upright: what turns or slants the group is left
    // for when the layer is drawn.
    let rest = if filtered {
        let (sx, sy) = (transform.sx.hypot(transform.ky), transform.kx.hypot(transform.sy));
        let (kx, ky) = (transform.kx / sy, transform.ky / sx);
        Transform::from_row(transform.sx / sx, ky, kx, transform.sy / sy, 0.0, 0.0).invert()?
    } else {
        Transform::identity()
    };
    let bounds = on.bounds.to_rect().transform(rest)?.round_out()?;
    let transform = rest.pre_concat(transform);
    let place = group.layer_bounding_box()?.transform(transform)?.to_rect().round_out()?;
    // Room for the smoothed edge, which a filter's region cuts.
    let place = if filtered { place } else { place.make_outset(2, 2)? };
    let place = place.intersect(&bounds)?;
    let canvas = place.translate_to(0, 0)?;
    #[expect(clippy::cast_precision_loss, reason = "a layer's place is a few pixels exact")]
    let shift = Transform::from_translate(-place.x() as f32, -place.y() as f32);
    Some(On { canvas, bounds, transform: shift.pre_concat(transform) })
}

/// What a path's points and the ways between them come to.
struct Outline {
    points: u64,
    /// How long the path is where it is drawn, in pixels, each way between
    /// two points no longer than across the layer, as the rest is cut.
    length: f64,
    /// How long it is before it is placed.
    own_length: f64,
}

impl Outline {
    fn of(path: &Path, on: On) -> Outline {
        let scale = f64::from(on.scale());
        let across = f64::from(on.canvas.width()) + f64::from(on.canvas.height());
        let mut outline = Outline { points: 0, length: 0.0, own_length: 0.0 };
        let mut last = Point::zero();
        for point in path.points() {
            // A curve is no longer than the way along its control points.
            let way = f64::from(last.distance(*point));
            outline.points += 1;
            outline.own_length += way;
            outline.length += (way * scale).min(across);
            last = *point;
        }
        outline
    }

    /// The work of finding the pixels between the path's edges.
    fn edges(&self) -> u64 {
        whole(self.length).saturating_mul(EDGE).saturating_add(self.points * POINT)
    }

    /// How many dashes `stroke` cuts the path into, at most.
    fn dashes(&self, stroke: &Stroke) -> u64 {
        let Some(array) = stroke.dasharray() else { return 0 };
        let interval: f32 = array.iter().sum();
        let dashes = self.own_length / f64::from(interval) * array.len() as f64;
        whole(dashes.min(MOST_DASHES))
    }
}

/// `number` as a whole one; none for what is no number.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "saturates")]
fn whole(number: f64) -> u64 {
    number as u64
}

#[cfg(test)]
mod tests;
