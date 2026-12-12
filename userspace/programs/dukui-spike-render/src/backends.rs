//! The renderers the spike compares, each drawing a scene into rows of
//! premultiplied RGBA, 8 bits a channel in sRGB values (section 36.3's
//! standard window).
//!
//! vello_cpu draws with either of its pipelines, and its text either as
//! outlines (as it ships) or through its experimental glyph atlas.
//! tiny-skia has no text. Every backend can instead paint cached glyph
//! coverage with the spike's own mask stage ([`blit_masks`]), which keeps
//! the scene's order by ending the renderer's pass before each run.

use std::sync::Arc;

use fearless_simd::Level;
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::kurbo::{self, Affine, BezPath, PathEl, Shape};
use vello_cpu::peniko::{ColorStop, Gradient};
use vello_cpu::{Glyph, PixmapMut, RasterizerSettings, RenderContext, RenderMode, RenderSettings, Resources, TargetInit};

use crate::font::{Coverage, Font, GlyphCache};
use crate::scene::{Item, Paint, Rgba, Scene};

/// Rows of a window's pixels to draw into: `height` rows of `width`
/// pixels, the first of which is device row `top` of the window.
pub struct Frame<'a> {
    pub target: &'a mut [u8],
    pub width: u16,
    pub height: u16,
    pub top: f64,
    pub scale: f64,
}

impl Frame<'_> {
    /// Logical coordinates to this frame's pixels.
    fn transform(&self) -> Affine {
        Affine::translate((0.0, -self.top)) * Affine::scale(self.scale)
    }
}

/// How a backend draws text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    /// vello_cpu's glyph runs as it ships them: each glyph's outline
    /// filled as a path.
    Outlines,
    /// vello_cpu's experimental atlas: each glyph drawn once into an
    /// RGBA page, then painted from it as an image.
    Atlas,
    /// Coverage cached once per glyph and painted a run at a time by the
    /// spike's own mask stage.
    Masks(Coverage),
}

pub trait Backend: Send {
    /// The backend's name in the results.
    fn name(&self) -> String;
    /// Draws `scene` into `frame`, every pixel of which it sets.
    fn draw(&mut self, scene: &Scene, frame: Frame<'_>);
    /// The cached glyph masks: how many, and their bytes.
    fn cache(&self) -> (usize, usize);
    /// Has a backend whose output is not 8-bit sRGB write those rows too,
    /// for the spike's pixel checks.
    fn set_compare_pixels(&mut self, _on: bool) {}
}

pub struct Vello {
    mode: RenderMode,
    text: Text,
    hinted: bool,
    level: Level,
    font: Arc<Font>,
    resources: Resources,
    masks: GlyphCache,
    context: Option<RenderContext>,
}

impl Vello {
    pub fn new(mode: RenderMode, text: Text, hinted: bool, level: Level, font: Arc<Font>) -> Vello {
        Vello {
            mode,
            text,
            hinted,
            level,
            font,
            resources: Resources::new(),
            masks: GlyphCache::new(hinted),
            context: None,
        }
    }

    /// A context the size of `frame`, kept while frames keep the size, as
    /// a window's renderer keeps its context between frames.
    fn context(&mut self, width: u16, height: u16) -> &mut RenderContext {
        let fits = self.context.as_ref().is_some_and(|c| c.width() == width && c.height() == height);
        if !fits {
            let settings = RenderSettings { level: self.level, num_threads: 0 };
            self.context = Some(RenderContext::new_with(width, height, settings));
        }
        let context = self.context.as_mut().expect("made above");
        context.reset();
        context
    }
}

fn color(rgba: Rgba) -> AlphaColor<Srgb> {
    AlphaColor::from_rgba8(rgba.0[0], rgba.0[1], rgba.0[2], rgba.0[3])
}

/// A fill's outline in logical units: rounded rectangles as kurbo makes
/// them, to a tenth of a logical pixel.
fn outline(rect: kurbo::Rect, radius: f64) -> BezPath {
    kurbo::RoundedRect::from_rect(rect, radius).to_path(0.1)
}

impl Backend for Vello {
    fn name(&self) -> String {
        let pipeline = match self.mode {
            RenderMode::OptimizeSpeed => "vello-u8",
            RenderMode::OptimizeQuality => "vello-f32",
        };
        let text = match self.text {
            Text::Outlines => "outlines",
            Text::Atlas => "atlas",
            Text::Masks(Coverage::Gray) => "masks-gray",
            Text::Masks(Coverage::Lcd) => "masks-lcd",
        };
        let hinting = if self.hinted { "+hinted" } else { "" };
        format!("{pipeline}/{text}{hinting}")
    }

    fn cache(&self) -> (usize, usize) {
        (self.masks.len(), self.masks.bytes())
    }

    fn draw(&mut self, scene: &Scene, frame: Frame<'_>) {
        let transform = frame.transform();
        let (width, height, mode, text, hinted) = (frame.width, frame.height, self.mode, self.text, self.hinted);
        let font = self.font.clone();
        let Frame { target, top, scale, .. } = frame;
        // Whether the renderer has drawn the frame's first pass, which
        // clears it; later passes draw over what is there.
        let mut cleared = false;
        let mut pending = false;
        self.context(width, height);
        for item in &scene.items {
            let context = self.context.as_mut().expect("made before the loop");
            match item {
                Item::Fill { rect, radius, paint } => {
                    context.set_transform(transform);
                    match paint {
                        Paint::Solid(rgba) => context.set_paint(color(*rgba)),
                        Paint::Linear { from, to, stops } => {
                            let stops: Vec<ColorStop> =
                                stops.iter().map(|(at, rgba)| ColorStop::from((*at, color(*rgba)))).collect();
                            context.set_paint(Gradient::new_linear(*from, *to).with_stops(stops.as_slice()));
                        }
                    }
                    if *radius > 0.0 {
                        context.fill_path(&outline(*rect, *radius));
                    } else {
                        context.fill_rect(rect);
                    }
                    pending = true;
                }
                Item::Text { x, baseline, size, color: rgba, glyphs } => match text {
                    Text::Outlines | Text::Atlas => {
                        context.set_transform(transform * Affine::translate((*x, *baseline)));
                        context.set_paint(color(*rgba));
                        let run = glyphs.iter().map(|g| Glyph { id: g.id, x: g.x, y: 0.0 });
                        // A glyph run fails only for a font it cannot read,
                        // which the spike checked when it loaded the font.
                        let _ = context
                            .glyph_run(&mut self.resources, &font.data)
                            .font_size(*size)
                            .hint(hinted)
                            .atlas_cache(text == Text::Atlas)
                            .fill_glyphs(run);
                        pending = true;
                    }
                    Text::Masks(coverage) => {
                        if pending || !cleared {
                            render_pass(context, &mut self.resources, target, width, height, mode, cleared);
                            context.reset();
                            cleared = true;
                            pending = false;
                        }
                        let run = (*x, *baseline, *size, *rgba, glyphs.as_slice());
                        blit_masks(&font, &mut self.masks, target, width, height, top, scale, run, coverage);
                    }
                },
            }
        }
        if pending || !cleared {
            let context = self.context.as_mut().expect("made before the loop");
            render_pass(context, &mut self.resources, target, width, height, mode, cleared);
        }
    }
}

/// Renders what `context` holds into `target`: clearing it first in a
/// frame's first pass, over what is there in a later one.
fn render_pass(
    context: &mut RenderContext,
    resources: &mut Resources,
    target: &mut [u8],
    width: u16,
    height: u16,
    mode: RenderMode,
    over: bool,
) {
    context.flush();
    let pixmap = PixmapMut::new(width, height, target).expect("a frame's rows are its size");
    let target_init = if over { TargetInit::SrcOver } else { TargetInit::Clear(AlphaColor::TRANSPARENT) };
    let settings = RasterizerSettings { render_mode: mode, target_init, ..Default::default() };
    context.render_with(pixmap, resources, settings);
}

pub struct TinySkia {
    font: Arc<Font>,
    coverage: Coverage,
    masks: GlyphCache,
}

impl TinySkia {
    pub fn new(coverage: Coverage, hinted: bool, font: Arc<Font>) -> TinySkia {
        TinySkia { font, coverage, masks: GlyphCache::new(hinted) }
    }
}

/// A kurbo path as tiny-skia's.
pub fn to_skia_path(path: &BezPath) -> Option<tiny_skia::Path> {
    let mut builder = tiny_skia::PathBuilder::new();
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(p) => builder.move_to(p.x as f32, p.y as f32),
            PathEl::LineTo(p) => builder.line_to(p.x as f32, p.y as f32),
            PathEl::QuadTo(c, p) => builder.quad_to(c.x as f32, c.y as f32, p.x as f32, p.y as f32),
            PathEl::CurveTo(c0, c1, p) => builder.cubic_to(
                c0.x as f32,
                c0.y as f32,
                c1.x as f32,
                c1.y as f32,
                p.x as f32,
                p.y as f32,
            ),
            PathEl::ClosePath => builder.close(),
        }
    }
    builder.finish()
}

fn skia_color(rgba: Rgba) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(rgba.0[0], rgba.0[1], rgba.0[2], rgba.0[3])
}

impl Backend for TinySkia {
    fn name(&self) -> String {
        let text = match self.coverage {
            Coverage::Gray => "masks-gray",
            Coverage::Lcd => "masks-lcd",
        };
        let hinting = if self.masks.hinted { "+hinted" } else { "" };
        format!("tiny-skia/{text}{hinting}")
    }

    fn cache(&self) -> (usize, usize) {
        (self.masks.len(), self.masks.bytes())
    }

    fn draw(&mut self, scene: &Scene, frame: Frame<'_>) {
        let (width, height, top, scale) = (frame.width, frame.height, frame.top, frame.scale);
        let a = frame.transform().as_coeffs().map(|c| c as f32);
        let transform = tiny_skia::Transform::from_row(a[0], a[1], a[2], a[3], a[4], a[5]);
        let target = frame.target;
        target.fill(0);
        for item in &scene.items {
            match item {
                Item::Fill { rect, radius, paint } => {
                    let mut skia = tiny_skia::Paint { anti_alias: true, ..Default::default() };
                    match paint {
                        Paint::Solid(rgba) => skia.set_color(skia_color(*rgba)),
                        Paint::Linear { from, to, stops } => {
                            let stops = stops
                                .iter()
                                .map(|(at, rgba)| tiny_skia::GradientStop::new(*at, skia_color(*rgba)))
                                .collect();
                            let start = tiny_skia::Point::from_xy(from.0 as f32, from.1 as f32);
                            let end = tiny_skia::Point::from_xy(to.0 as f32, to.1 as f32);
                            if let Some(shader) = tiny_skia::LinearGradient::new(
                                start,
                                end,
                                stops,
                                tiny_skia::SpreadMode::Pad,
                                tiny_skia::Transform::identity(),
                            ) {
                                skia.shader = shader;
                            }
                        }
                    }
                    let mut pixmap = tiny_skia::PixmapMut::from_bytes(target, u32::from(width), u32::from(height))
                        .expect("a frame's rows are its size");
                    if *radius > 0.0 {
                        if let Some(path) = to_skia_path(&outline(*rect, *radius)) {
                            pixmap.fill_path(&path, &skia, tiny_skia::FillRule::Winding, transform, None);
                        }
                    } else if let Some(rect) = tiny_skia::Rect::from_ltrb(
                        rect.x0 as f32,
                        rect.y0 as f32,
                        rect.x1 as f32,
                        rect.y1 as f32,
                    ) {
                        pixmap.fill_rect(rect, &skia, transform, None);
                    }
                }
                Item::Text { x, baseline, size, color, glyphs } => {
                    let run = (*x, *baseline, *size, *color, glyphs.as_slice());
                    blit_masks(&self.font, &mut self.masks, target, width, height, top, scale, run, self.coverage);
                }
            }
        }
    }
}

/// A laid-out run: its pen position, baseline, size, color and glyphs,
/// in logical units.
pub type Run<'a> = (f64, f64, f32, Rgba, &'a [crate::font::Placed]);

/// The spike's mask stage on 8-bit sRGB rows: paints each glyph of a run
/// from its cached coverage in the run's color, blending in sRGB values
/// as the standard window does (section 36.2's weight). LCD coverage
/// blends each channel by its own subpixel's coverage.
#[allow(clippy::too_many_arguments)]
pub fn blit_masks(
    font: &Font,
    cache: &mut GlyphCache,
    target: &mut [u8],
    width: u16,
    height: u16,
    top: f64,
    scale: f64,
    run: Run<'_>,
    coverage: Coverage,
) {
    let (x, baseline, size, rgba, glyphs) = run;
    let device_size = size * scale as f32;
    let origin_x = x * scale;
    let base = (baseline * scale - top).round() as i32;
    let [r, g, b, a] = rgba.0.map(u32::from);
    let stride = usize::from(width) * 4;
    for glyph in glyphs {
        let pen = (origin_x + f64::from(glyph.x) * scale) as f32;
        let (mask, whole) = cache.mask(font, glyph.id, device_size, pen, coverage);
        let left = whole + mask.left;
        let top_row = base + mask.top;
        for my in 0..mask.height {
            let y = top_row + my as i32;
            if y < 0 || y >= i32::from(height) {
                continue;
            }
            let row = &mut target[y as usize * stride..(y as usize + 1) * stride];
            let x0 = left.max(0);
            let x1 = (left + mask.width as i32).min(i32::from(width));
            for px in x0..x1 {
                let mx = (px - left) as usize;
                let at = px as usize * 4;
                let pixel = &mut row[at..at + 4];
                match coverage {
                    Coverage::Gray => {
                        let cover = mul255(u32::from(mask.alpha[my * mask.width + mx]), a);
                        if cover == 0 {
                            continue;
                        }
                        let keep = 255 - cover;
                        pixel[0] = (mul255(r, cover) + mul255(u32::from(pixel[0]), keep)) as u8;
                        pixel[1] = (mul255(g, cover) + mul255(u32::from(pixel[1]), keep)) as u8;
                        pixel[2] = (mul255(b, cover) + mul255(u32::from(pixel[2]), keep)) as u8;
                        pixel[3] = (cover + mul255(u32::from(pixel[3]), keep)) as u8;
                    }
                    Coverage::Lcd => {
                        let at = (my * mask.width + mx) * 3;
                        let covers = [0, 1, 2].map(|c| mul255(u32::from(mask.alpha[at + c]), a));
                        if covers == [0, 0, 0] {
                            continue;
                        }
                        for (c, ink) in [r, g, b].into_iter().enumerate() {
                            let cover = covers[c];
                            pixel[c] = (mul255(ink, cover) + mul255(u32::from(pixel[c]), 255 - cover)) as u8;
                        }
                        let most = covers[0].max(covers[1]).max(covers[2]);
                        pixel[3] = (most + mul255(u32::from(pixel[3]), 255 - most)) as u8;
                    }
                }
            }
        }
    }
}

/// `a * b / 255`, rounded, for 8-bit values.
#[inline]
pub fn mul255(a: u32, b: u32) -> u32 {
    let product = a * b + 128;
    (product + (product >> 8)) >> 8
}
