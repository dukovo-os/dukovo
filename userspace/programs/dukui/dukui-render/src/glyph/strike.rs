// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strike of a color glyph: a `COLR` glyph (version 0 layers or a
//! version 1 paint graph) drawn into pixels at one size and phase.
//!
//! The font's paint graph is walked by skrifa, which reports each step to
//! `Painter`: transforms, clips by a glyph's outline or a box, solid and
//! gradient fills, and layers that merge by one of the font's composite
//! modes. `Painter` replays them on a `vello_cpu` context, the same
//! pipeline that fills paths, with the glyph's units mapped to the strike's
//! pixels by one base transform. A graph that skrifa refuses (a cycle, a
//! depth past its limit, bad offsets) draws nothing, and the glyph is
//! then drawn from its outline. When a strike looks wrong, look at the
//! transform stack first: every push has its pop in the same callback
//! order skrifa walks.

use std::vec::Vec;

use skrifa::color::{
    Brush, ColorPainter, ColorStop, CompositeMode, Extend as FontExtend, Transform,
};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider as _;
use skrifa::raw::types::{BoundingBox, F2Dot14};
use skrifa::{FontRef, GlyphId, MetadataProvider as _};
use vello_common::color::{AlphaColor, DynamicColor, Srgb};
use vello_common::kurbo::{Affine, BezPath, Rect, Shape};
use vello_common::paint::PaintType;
use vello_common::peniko::{
    BlendMode, ColorStop as PenikoStop, Compose, Extend, Fill as FillRule, Gradient, Mix,
};
use vello_common::pixmap::Pixmap;
use vello_cpu::{RenderContext, Resources};

/// The most pixels a strike's fills and layers may cover in all, past which
/// the glyph is drawn from its outline: a paint graph may hold sixteen
/// thousand nodes, and each costs the area it is clipped to.
pub(super) const MOST_PIXELS_PAINTED: f64 = 16.0 * 1024.0 * 1024.0;

/// Whether `glyph`'s paint graph uses the text's color, or `None` where the
/// face has no color glyph for it or skrifa refuses its graph.
pub(super) fn foreground_use(face: &FontRef<'_>, glyph: u32) -> Option<bool> {
    let color = face.color_glyphs().get(GlyphId::new(glyph))?;
    let mut scout = Scout { foreground: false };
    color.paint(LocationRef::default(), &mut scout).ok()?;
    Some(scout.foreground)
}

/// A walk of a paint graph that draws nothing and notes whether a brush
/// takes the text's color.
struct Scout {
    foreground: bool,
}

impl ColorPainter for Scout {
    fn push_transform(&mut self, _transform: Transform) {}
    fn pop_transform(&mut self) {}
    fn push_clip_glyph(&mut self, _glyph: GlyphId) {}
    fn push_clip_box(&mut self, _clip_box: BoundingBox<f32>) {}
    fn pop_clip(&mut self) {}
    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
    fn pop_layer(&mut self) {}

    fn fill(&mut self, brush: Brush<'_>) {
        self.foreground |= match brush {
            Brush::Solid { palette_index, .. } => palette_index == FOREGROUND,
            Brush::LinearGradient { color_stops, .. }
            | Brush::RadialGradient { color_stops, .. }
            | Brush::SweepGradient { color_stops, .. } => {
                color_stops.iter().any(|stop| stop.palette_index == FOREGROUND)
            }
        };
    }
}

/// The palette entry that stands for the text's color.
const FOREGROUND: u16 = 0xFFFF;

/// Where and how a glyph is drawn into a strike.
pub(super) struct Place<'a> {
    /// Pixels an em.
    pub(super) size: f32,
    /// The variation's normalized coordinates, as F2Dot14 bits.
    pub(super) coords: &'a [i16],
    /// The glyph's origin in the strike's pixels, y down.
    pub(super) origin: (f64, f64),
    /// The strike's size in pixels.
    pub(super) width: u16,
    pub(super) height: u16,
    /// The text's color, which palette entry 0xFFFF stands for.
    pub(super) foreground: [u8; 4],
    /// The pixels the fills and layers may cover in all.
    pub(super) painted_at_most: f64,
}

/// Draws `glyph` into `context` (reset, at least `width` by `height`) and
/// returns its pixels cropped to what is drawn, and where the crop's top
/// left lies in the strike: `Some((None, 0, 0))` for a glyph that draws
/// nothing, `None` where the font has no color glyph or its graph fails.
pub(super) fn draw(
    context: &mut RenderContext,
    resources: &mut Resources,
    face: &FontRef<'_>,
    glyph: u32,
    place: &Place<'_>,
) -> Option<(Option<Pixmap>, i32, i32)> {
    let color = face.color_glyphs().get(GlyphId::new(glyph))?;
    let units = f64::from(face.head().ok()?.units_per_em());
    let scale = f64::from(place.size) / units;
    let base = Affine::translate(place.origin) * Affine::scale_non_uniform(scale, -scale);
    let location: Vec<F2Dot14> =
        place.coords.iter().map(|&bits| F2Dot14::from_bits(bits)).collect();
    let palette = face.color_palettes().get(0).map_or_else(Vec::new, |palette| {
        palette.colors().iter().map(|c| [c.red, c.green, c.blue, c.alpha]).collect()
    });
    let mut painter = Painter {
        context,
        face,
        location: &location,
        palette,
        foreground: place.foreground,
        stack: vec![base],
        clips: vec![Rect::new(0.0, 0.0, f64::from(place.width), f64::from(place.height))],
        painted: 0.0,
        painted_at_most: place.painted_at_most,
    };
    painter.context.set_fill_rule(FillRule::NonZero);
    color.paint(LocationRef::new(&location), &mut painter).ok()?;
    if painter.painted > place.painted_at_most {
        return None;
    }
    let mut pixmap = Pixmap::new(place.width, place.height);
    painter.context.render(&mut pixmap, resources);
    Some(crop(&pixmap))
}

/// The pixels of `pixmap` inside the box around its non-transparent ones,
/// and the box's top left.
fn crop(pixmap: &Pixmap) -> (Option<Pixmap>, i32, i32) {
    let (width, height) = (usize::from(pixmap.width()), usize::from(pixmap.height()));
    let data = pixmap.data();
    let lit = |x: usize, y: usize| data[y * width + x].a > 0;
    let rows: Vec<usize> = (0..height).filter(|&y| (0..width).any(|x| lit(x, y))).collect();
    let (Some(&top), Some(&last)) = (rows.first(), rows.last()) else {
        return (None, 0, 0);
    };
    let columns = (0..width).filter(|&x| (top..=last).any(|y| lit(x, y)));
    let (left, right) = columns.fold((width, 0), |(low, high), x| (low.min(x), high.max(x)));
    let (cropped_width, cropped_height) = (right - left + 1, last - top + 1);
    let (Ok(w), Ok(h)) = (u16::try_from(cropped_width), u16::try_from(cropped_height)) else {
        return (None, 0, 0);
    };
    let mut out = Pixmap::new(w, h);
    for y in 0..cropped_height {
        let from = (top + y) * width + left;
        let to = y * cropped_width;
        out.data_mut()[to..to + cropped_width].copy_from_slice(&data[from..from + cropped_width]);
    }
    out.recompute_may_have_transparency();
    // Both fit a u16, which `width` and `height` did.
    #[expect(clippy::cast_possible_wrap, clippy::cast_possible_truncation, reason = "below 65536")]
    let (left, top) = (left as i32, top as i32);
    (Some(out), left, top)
}

/// skrifa's walk of a paint graph, drawn on a context.
struct Painter<'a, 'f> {
    context: &'a mut RenderContext,
    face: &'a FontRef<'f>,
    location: &'a [F2Dot14],
    /// The default palette's colors, as 8-bit RGBA.
    palette: Vec<[u8; 4]>,
    foreground: [u8; 4],
    /// The transforms pushed so far, each already joined with those below
    /// it: the strike's base first.
    stack: Vec<Affine>,
    /// The pixel boxes the clips pushed so far leave, each inside the one
    /// below it: the strike's first. A fill covers only the last.
    clips: Vec<Rect>,
    /// The pixels the fills and layers so far cover, which the graph's
    /// nodes sum to.
    painted: f64,
    /// The most `painted` may reach.
    painted_at_most: f64,
}

impl Painter<'_, '_> {
    /// The whole pixels the clips leave, `None` where nothing is left or
    /// the strike has already cost its share.
    fn region(&self) -> Option<Rect> {
        let clip = self.clips.last()?;
        let region = Rect::new(clip.x0.floor(), clip.y0.floor(), clip.x1.ceil(), clip.y1.ceil());
        (region.width() > 0.0 && region.height() > 0.0 && self.painted <= self.painted_at_most)
            .then_some(region)
    }

    /// Pushes the pixel box a clip of `shape` leaves inside the current one.
    fn clip_to(&mut self, shape: &impl Shape) {
        let bounds = (self.current() * shape.to_path(0.1)).bounding_box();
        let inside = self.clips.last().map_or(bounds, |clip| clip.intersect(bounds));
        self.clips.push(inside);
    }

    fn current(&self) -> Affine {
        self.stack.last().copied().unwrap_or(Affine::IDENTITY)
    }

    /// The color of palette entry `index` with `alpha` on top; 0xFFFF is
    /// the text's color.
    fn color(&self, index: u16, alpha: f32) -> AlphaColor<Srgb> {
        let [r, g, b, a] = if index == FOREGROUND {
            self.foreground
        } else {
            self.palette.get(usize::from(index)).copied().unwrap_or([0, 0, 0, 0])
        };
        let channel = |value: u8| f32::from(value) / 255.0;
        AlphaColor::new([channel(r), channel(g), channel(b), channel(a) * alpha.clamp(0.0, 1.0)])
    }

    fn gradient(
        &self,
        mut gradient: Gradient,
        stops: &[ColorStop],
        extend: FontExtend,
    ) -> Gradient {
        gradient.extend = match extend {
            FontExtend::Repeat => Extend::Repeat,
            FontExtend::Reflect => Extend::Reflect,
            _ => Extend::Pad,
        };
        for stop in stops {
            let color = DynamicColor::from_alpha_color(self.color(stop.palette_index, stop.alpha));
            gradient.stops.0.push(PenikoStop { offset: stop.offset, color });
        }
        gradient
    }

    /// The outline of `glyph` in font units, y up.
    fn outline(&self, glyph: GlyphId) -> BezPath {
        let mut pen = UnitsPen(BezPath::new());
        let drawn = self.face.outline_glyphs().get(glyph).and_then(|outline| {
            let settings =
                DrawSettings::unhinted(Size::unscaled(), LocationRef::new(self.location));
            outline.draw(settings, &mut pen).ok()
        });
        // A glyph that cannot be drawn clips everything away.
        if drawn.is_none() {
            pen.0 = BezPath::new();
        }
        pen.0
    }
}

impl ColorPainter for Painter<'_, '_> {
    fn push_transform(&mut self, transform: Transform) {
        let t = Affine::new([
            f64::from(transform.xx),
            f64::from(transform.yx),
            f64::from(transform.xy),
            f64::from(transform.yy),
            f64::from(transform.dx),
            f64::from(transform.dy),
        ]);
        let joined = self.current() * t;
        self.stack.push(joined);
    }

    fn pop_transform(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        let path = self.outline(glyph);
        self.clip_to(&path);
        self.context.set_transform(self.current());
        self.context.push_clip_path(&path);
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        let rect = Rect::new(
            f64::from(clip_box.x_min),
            f64::from(clip_box.y_min),
            f64::from(clip_box.x_max),
            f64::from(clip_box.y_max),
        );
        self.clip_to(&rect);
        self.context.set_transform(self.current());
        self.context.push_clip_rect(&rect);
    }

    fn pop_clip(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
        self.context.pop_clip();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let Some(region) = self.region() else { return };
        self.painted += region.area();
        // Where the brush's own frame lies against the glyph's units.
        let mut frame = Affine::IDENTITY;
        let paint = match brush {
            Brush::Solid { palette_index, alpha } => {
                PaintType::Solid(self.color(palette_index, alpha))
            }
            Brush::LinearGradient { p0, p1, color_stops, extend } => {
                let gradient = Gradient::new_linear(
                    (f64::from(p0.x), f64::from(p0.y)),
                    (f64::from(p1.x), f64::from(p1.y)),
                );
                PaintType::Gradient(self.gradient(gradient, color_stops, extend))
            }
            Brush::RadialGradient { c0, r0, c1, r1, color_stops, extend } => {
                let gradient = Gradient::new_two_point_radial(
                    (f64::from(c0.x), f64::from(c0.y)),
                    r0,
                    (f64::from(c1.x), f64::from(c1.y)),
                    r1,
                );
                PaintType::Gradient(self.gradient(gradient, color_stops, extend))
            }
            Brush::SweepGradient { c0, start_angle, end_angle, color_stops, extend } => {
                // skrifa's angles run clockwise on a y-down page; in the
                // glyph's y-up units that is a reflection about the sweep's
                // center, which `frame` undoes for the pixels.
                let center = (f64::from(c0.x), f64::from(c0.y));
                frame = Affine::translate(center)
                    * Affine::scale_non_uniform(1.0, -1.0)
                    * Affine::translate((-center.0, -center.1));
                let gradient =
                    Gradient::new_sweep(center, start_angle.to_radians(), end_angle.to_radians());
                PaintType::Gradient(self.gradient(gradient, color_stops, extend))
            }
        };
        // The brush's points are in the glyph's units: the paint transform
        // takes them to the strike's pixels, and the fill covers the pixels
        // the clips already pushed leave.
        self.context.reset_transform();
        match paint {
            PaintType::Solid(_) => self.context.reset_paint_transform(),
            _ => self.context.set_paint_transform(self.current() * frame),
        }
        self.context.set_paint(paint);
        self.context.fill_rect(&region);
    }

    fn push_layer(&mut self, composite_mode: CompositeMode) {
        self.painted += self.region().map_or(0.0, |region| region.area());
        self.context.push_layer(None, Some(blend_mode(composite_mode)), None, None, None);
    }

    fn pop_layer(&mut self) {
        self.context.pop_layer();
    }
}

/// The blend a font's composite mode asks for; a mode skrifa does not
/// know composes as source over.
fn blend_mode(mode: CompositeMode) -> BlendMode {
    let compose = |compose| BlendMode::new(Mix::Normal, compose);
    let mix = |mix| BlendMode::new(mix, Compose::SrcOver);
    match mode {
        CompositeMode::Clear => compose(Compose::Clear),
        CompositeMode::Src => compose(Compose::Copy),
        CompositeMode::Dest => compose(Compose::Dest),
        CompositeMode::DestOver => compose(Compose::DestOver),
        CompositeMode::SrcIn => compose(Compose::SrcIn),
        CompositeMode::DestIn => compose(Compose::DestIn),
        CompositeMode::SrcOut => compose(Compose::SrcOut),
        CompositeMode::DestOut => compose(Compose::DestOut),
        CompositeMode::SrcAtop => compose(Compose::SrcAtop),
        CompositeMode::DestAtop => compose(Compose::DestAtop),
        CompositeMode::Xor => compose(Compose::Xor),
        CompositeMode::Plus => compose(Compose::Plus),
        CompositeMode::Screen => mix(Mix::Screen),
        CompositeMode::Overlay => mix(Mix::Overlay),
        CompositeMode::Darken => mix(Mix::Darken),
        CompositeMode::Lighten => mix(Mix::Lighten),
        CompositeMode::ColorDodge => mix(Mix::ColorDodge),
        CompositeMode::ColorBurn => mix(Mix::ColorBurn),
        CompositeMode::HardLight => mix(Mix::HardLight),
        CompositeMode::SoftLight => mix(Mix::SoftLight),
        CompositeMode::Difference => mix(Mix::Difference),
        CompositeMode::Exclusion => mix(Mix::Exclusion),
        CompositeMode::Multiply => mix(Mix::Multiply),
        CompositeMode::HslHue => mix(Mix::Hue),
        CompositeMode::HslSaturation => mix(Mix::Saturation),
        CompositeMode::HslColor => mix(Mix::Color),
        CompositeMode::HslLuminosity => mix(Mix::Luminosity),
        _ => mix(Mix::Normal),
    }
}

/// Collects an outline in font units, y up.
struct UnitsPen(BezPath);

impl OutlinePen for UnitsPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(cx0), f64::from(cy0)), (f64::from(x), f64::from(y)));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to(
            (f64::from(cx0), f64::from(cy0)),
            (f64::from(cx1), f64::from(cy1)),
            (f64::from(x), f64::from(y)),
        );
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}
