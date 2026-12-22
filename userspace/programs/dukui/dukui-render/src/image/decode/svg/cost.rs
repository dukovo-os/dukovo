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

use resvg::tiny_skia::{IntRect, Path, PathSegment, PathStroker, Rect, Transform};
use resvg::usvg::filter::{EdgeMode, Filter, Kind, Primitive};
use resvg::usvg::{
    ClipPath, Group, LineCap, LineJoin, Mask, Node, Opacity, Paint, Path as Shape, Pattern, Stop,
    Stroke, Tree,
};

use super::super::Limits;

mod outline;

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

/// The most work a drawing takes however large it is: some twenty seconds.
const MOST_WORK: u64 = 1 << 36;

/// The work of a pixel of a see-through color, blended with what lies
/// beneath.
const BLEND: u64 = 16;

/// The work of a pixel of a gradient of two colors, and of each color more.
const GRADIENT: u64 = 24;
const STOP: u64 = 2;

/// The work of a pixel of a pattern, which is worked out from 16 pixels of
/// its tile where that is turned or does not fit the picture's pixels.
const TILED: u64 = 208;

/// The work of a pixel of a layer: to clear it, and to blend it with what
/// lies beneath in the costliest of the ways there are.
const LAYER: u64 = 40;

/// The work of making a layer of any size.
const MADE: u64 = 10_000;

/// The work of the tables that a turbulence is worked out from, however few
/// its pixels are.
const NOISE: u64 = 300_000;

/// The work of a pixel of a mask besides its layer's.
const MASKED: u64 = 48;

/// The work of one point of a path, or of one dash of a hairline.
const POINT: u64 = 256;

/// The work of the outline at one point of a line or one end of a dash,
/// where the outline is of straight pieces, and where it has curves.
const STRAIGHT_JOINT: u64 = 2 * POINT;
const CURVED_JOINT: u64 = 8 * POINT;

/// The work of each pixel along a line no wider than one.
const HAIR: u64 = 600;

/// The longest curve of a wide line or of one with dashes, in pixels: four
/// times the longest picture. `tiny-skia` cuts one into a few hundred pieces
/// up to about this length, and into millions a little past it, where the
/// numbers it is worked out with are too coarse for its steps to end.
const LONGEST_CURVE: f64 = 262_144.0;

/// What a point of a path holds while the path is filled, in pixels of 4
/// bytes.
const FILLED_POINT: u64 = 32;

/// What a point of a line and an end of a dash hold while the outline of
/// the line is made and filled, where that is of straight pieces, and where
/// it has curves, each of them many points where the line is wide.
const STRAIGHT_POINT: u64 = 192;
const CURVED_POINT: u64 = 512;

/// The most dashes `tiny-skia` cuts a line into; a line of more is not
/// drawn.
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
    let work = (WORK + area(canvas) * WORK_A_PIXEL).min(MOST_WORK);
    let mut cost = Cost { held: 0, work };
    cost.nodes(tree.root(), On { canvas, bounds, transform, sized: false }).is_ok()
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
    /// Whether it is within a group whose size was asked for.
    sized: bool,
}

impl On {
    fn moved(self, transform: Transform) -> On {
        On { transform: self.transform.pre_concat(transform), ..self }
    }

    /// How many pixels a unit of the shapes drawn covers in the direction
    /// that it covers the most in.
    fn scale(self) -> f32 {
        let Transform { sx, kx, ky, sy, .. } = self.transform;
        ((sx + sy).hypot(ky - kx) + (sx - sy).hypot(ky + kx)) / 2.0
    }

    /// Whether a line of `width` along `path` is drawn a pixel wide, and
    /// paler the thinner it is, as `treat_as_hairline` of `tiny-skia` finds;
    /// any other line has an outline made and filled.
    fn is_hairline(self, path: &Shape, width: f32) -> bool {
        let long = |across: f32, down: f32| {
            let (across, down) = ((across * width).abs(), (down * width).abs());
            across.max(down) + across.min(down) / 2.0
        };
        let Transform { sx, kx, ky, sy, .. } = self.transform;
        path.rendering_mode().use_shape_antialiasing() && long(sx, ky) <= 1.0 && long(kx, sy) <= 1.0
    }

    /// How many pixels of the layer `shape` may touch.
    fn touched(self, shape: Rect) -> u64 {
        shape
            .transform(self.transform)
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
        self.works(more.saturating_mul(LAYER).saturating_add(layers.saturating_mul(MADE)))?;
        self.held += more;
        let done = f(self);
        self.held -= more;
        done
    }

    fn nodes(&mut self, parent: &Group, on: On) -> Result<(), TooMuch> {
        for node in parent.children() {
            match node {
                Node::Group(group) => {
                    if group.should_isolate() && !on.sized {
                        self.lines(node)?;
                    }
                    self.group(group, on)?;
                }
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

    /// Counts the outlines of the lines in `node` and in all that it uses,
    /// which are made once more to find the size of a group's layer.
    fn lines(&mut self, node: &Node) -> Result<(), TooMuch> {
        match node {
            Node::Group(group) => {
                group.children().iter().try_for_each(|child| self.lines(child))?;
            }
            Node::Path(path) => {
                if let Some(stroke) = path.stroke() {
                    self.joints(path.data(), 0, stroke)?;
                }
            }
            Node::Text(_) | Node::Image(_) => {}
        }
        let mut counted = Ok(());
        node.subroots(|root| {
            if counted.is_ok() {
                counted = root.children().iter().try_for_each(|child| self.lines(child));
            }
        });
        counted
    }

    /// Counts the making of the outline of a line along `path`, cut into
    /// dashes with `ends`.
    fn joints(&mut self, path: &Path, ends: u64, stroke: &Stroke) -> Result<(), TooMuch> {
        let curved = stroke.linecap() == LineCap::Round
            || stroke.linejoin() == LineJoin::Round
            || path
                .segments()
                .any(|part| matches!(part, PathSegment::QuadTo(..) | PathSegment::CubicTo(..)));
        let joints = ends + path.points().len() as u64;
        let (held, work) =
            if curved { (CURVED_POINT, CURVED_JOINT) } else { (STRAIGHT_POINT, STRAIGHT_JOINT) };
        self.holds(joints, held)?;
        self.works(joints.saturating_mul(work))
    }

    /// Refuses `points` that hold `pixels` each for a moment, where there is
    /// no room for them.
    fn holds(&self, points: u64, pixels: u64) -> Result<(), TooMuch> {
        let more = points.saturating_mul(pixels);
        if self.held.saturating_add(more) > HELD { Err(TooMuch) } else { Ok(()) }
    }

    fn path(&mut self, path: &Shape, on: On) -> Result<(), TooMuch> {
        if !path.is_visible() {
            return Ok(());
        }
        let data = path.data();
        if let Some(fill) = path.fill() {
            let pixels = on.touched(data.bounds());
            self.outline(data, pixels, on)?;
            self.paint(fill.paint(), fill.opacity(), pixels, on)?;
        }
        if let Some(stroke) = path.stroke() {
            let pixels = self.line(path, stroke, on)?;
            self.paint(stroke.paint(), stroke.opacity(), pixels, on)?;
        }
        Ok(())
    }

    /// Finds the pixels of `outline`, at most `touched`.
    fn outline(&mut self, outline: &Path, touched: u64, on: On) -> Result<(), TooMuch> {
        self.holds(outline.points().len() as u64, FILLED_POINT)?;
        self.works(outline::work(outline, on, touched))
    }

    /// Finds the pixels of the line along `path`, and returns how many it
    /// touches at most.
    fn line(&mut self, shape: &Shape, stroke: &Stroke, on: On) -> Result<u64, TooMuch> {
        let path = shape.data();
        let hairline = on.is_hairline(shape, stroke.width().get());
        if !hairline || stroke.dasharray().is_some() {
            curves(path, stroke, on.scale())?;
        }
        let ends = stroke.dasharray().map_or(0, |dashes| {
            // Each dash and each gap ends once.
            let interval: f32 = dashes.iter().sum();
            let long = outline::ways(path, |way| way);
            let ends = long / f64::from(interval) * dashes.len() as f64;
            whole(ends.min(2.0 * MOST_DASHES))
        });
        if hairline {
            let points = ends + path.points().len() as u64;
            self.holds(points, FILLED_POINT)?;
            self.works(points.saturating_mul(POINT))?;
        } else {
            self.joints(path, ends, stroke)?;
        }

        let scale = PathStroker::compute_resolution_scale(&on.transform);
        let line = stroke.to_tiny_skia();
        let dashed = match &line.dash {
            Some(dash) => match path.dash(dash, scale) {
                Some(dashed) => Some(dashed),
                None => return Ok(0),
            },
            None => None,
        };
        let path = dashed.as_ref().unwrap_or(path);
        let wide = f64::from(stroke.width().get() * on.scale());
        let long = outline::length(path, on);
        // Each point may have a cap or a corner around it, about as large as
        // the square of the width, or as long as its miter goes.
        let around = (f64::from(stroke.miterlimit().get()) / 4.0).max(1.0) * (wide + 2.0);
        let pixels = whole((long + path.points().len() as f64 * around) * (wide + 2.0));
        if hairline {
            self.works(whole(long).saturating_mul(HAIR))?;
            return Ok(pixels.min(on.touched(path.bounds())));
        }
        let Some(outline) = path.stroke(&line, scale) else { return Ok(0) };
        let pixels = pixels.min(on.touched(outline.bounds()));
        self.outline(&outline, pixels, on)?;
        Ok(pixels)
    }

    fn paint(
        &mut self,
        paint: &Paint,
        opacity: Opacity,
        pixels: u64,
        on: On,
    ) -> Result<(), TooMuch> {
        let gradient = |stops: &[Stop]| GRADIENT + STOP * stops.len() as u64;
        let each = match paint {
            Paint::Color(_) if opacity == Opacity::ONE => 1,
            Paint::Color(_) => BLEND,
            Paint::LinearGradient(colors) => gradient(colors.stops()),
            Paint::RadialGradient(colors) => gradient(colors.stops()),
            Paint::Pattern(pattern) => {
                self.pattern(pattern, on)?;
                TILED
            }
        };
        self.works(pixels.saturating_mul(each))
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

    /// What a clip lets through is filled alone, with no lines, and wiped
    /// from its layer, which takes the work of a blend.
    fn clip_nodes(&mut self, parent: &Group, on: On) -> Result<(), TooMuch> {
        for node in parent.children() {
            match node {
                Node::Path(path) => {
                    if let Some(fill) = path.fill().filter(|_| path.is_visible()) {
                        let pixels = on.touched(path.data().bounds());
                        self.outline(path.data(), pixels, on)?;
                        self.works(pixels.saturating_mul(BLEND))?;
                        self.paint(fill.paint(), fill.opacity(), pixels, on)?;
                    }
                }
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
        let pixels = area(on.canvas);
        self.holding(pixels, 1, |cost| {
            cost.works(pixels.saturating_mul(MASKED))?;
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
                    Kind::Turbulence(noise) => {
                        cost.works(NOISE)?;
                        u64::from(noise.num_octaves()) * 400
                    }
                    Kind::ConvolveMatrix(convolve) => {
                        let matrix = convolve.matrix();
                        // A place outside the layer that is taken from its
                        // other side is found a layer's side at a time.
                        let sides = match convolve.edge_mode() {
                            EdgeMode::Wrap => {
                                u64::from(matrix.target_x() / on.canvas.width())
                                    + u64::from(matrix.target_y() / on.canvas.height())
                            }
                            EdgeMode::None | EdgeMode::Duplicate => 0,
                        };
                        (u64::from(matrix.columns()) * u64::from(matrix.rows()))
                            .saturating_mul(32 + sides)
                    }
                    Kind::Morphology(shape) => {
                        window(shape.radius_x().get() * across, on.canvas.width())
                            * window(shape.radius_y().get() * down, on.canvas.height())
                            * 4
                    }
                    Kind::Merge(merge) => merge.inputs().len() as u64 * 32,
                    Kind::Image(image) => {
                        if let Some(on) = image_place(filter, primitive, on) {
                            cost.nodes(image.root(), on)?;
                        }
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

/// Refuses a line along `path` with a curve that is too long where a unit
/// covers `scale` pixels.
fn curves(path: &Path, stroke: &Stroke, scale: f32) -> Result<(), TooMuch> {
    let most = LONGEST_CURVE / f64::from(scale) - f64::from(stroke.width().get());
    let longest = outline::longest_curve(path);
    if longest > 0.0 && longest > most { Err(TooMuch) } else { Ok(()) }
}

/// The pixels a window of `radius` around a pixel covers along a side of
/// `length` pixels.
fn window(radius: f32, length: u32) -> u64 {
    whole(f64::from(radius).ceil() * 2.0 + 1.0).min(u64::from(length))
}

/// Where the image that `primitive` of `filter` draws goes: over the
/// filter's region, from the corner of the primitive's.
fn image_place(filter: &Filter, primitive: &Primitive, on: On) -> Option<On> {
    let region = filter.rect().transform(on.transform)?.to_int_rect().intersect(&on.canvas)?;
    let place = primitive.rect().transform(on.transform)?.to_int_rect();
    let (across, down) = on.transform.get_scale();
    let canvas = region.translate_to(0, 0)?;
    #[expect(clippy::cast_precision_loss, reason = "an image's place is a few pixels exact")]
    let transform = Transform::from_row(
        across,
        0.0,
        0.0,
        down,
        place.x().saturating_sub(region.x()) as f32,
        place.y().saturating_sub(region.y()) as f32,
    );
    Some(On { canvas, bounds: canvas, transform, ..on })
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
    Some(On { canvas, bounds, transform: shift.pre_concat(transform), sized: true })
}

/// `number` as a whole one; none for what is no number.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "saturates")]
fn whole(number: f64) -> u64 {
    number as u64
}

#[cfg(test)]
mod tests;
