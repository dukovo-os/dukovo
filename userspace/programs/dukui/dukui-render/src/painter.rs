// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The painter (section 22.1 of the DukUI design): what widgets draw with.
//!
//! A [`Painter`] takes shapes, paints and groups in logical pixels and
//! records them into a [`Scene`] in device pixels, at the scene's scale and
//! under the painter's current transform. Everything that reaches the scene
//! is already in device pixels, so the renderer applies no transform of its
//! own. Colors and gradient stops are standard sRGB when recorded, so the
//! pipeline never converts between color spaces (section 36.3).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::vec::Vec;

use vello_common::color::{AlphaColor, ColorSpaceTag, Srgb};
use vello_common::kurbo::{self, Affine, BezPath, PathEl};
use vello_common::paint::{self, ImageSource};
use vello_common::peniko::{self, Extend, Fill as FillRule, ImageQuality, ImageSampler};

use crate::backdrop::Backdrops;
use crate::color::Color;
use crate::geometry::{Path, Point, Rect, Shape, Size, Transform, Vector};
use crate::glyph::{Antialias, Glyph, GlyphRun, Run, outline_path};
use crate::gradient::{Gradient, Kind};
use crate::image::Image;
use crate::live::{self, LiveScene};
use crate::paper::Spelled;
use crate::scene::{
    BlendMode, Brush, Fill, Geometry, GroupKind, Item, Posed, Scene, Shadow as SceneShadow,
};
use crate::sprite::{Pose, Sprite};
use crate::stroke::{self, Expanded, StrokeStyle};

/// The widest a stroke's flattening may stray from the true outline, in
/// device pixels.
const STROKE_TOLERANCE: f64 = 0.25;

/// Says what a shape is filled or stroked with.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Paint {
    /// One color.
    Color(Color),
    /// Colors that change along a line or out from a point.
    Gradient(Gradient),
    /// A picture at its natural size, its top left corner at the painter's
    /// origin; its edge pixels continue beyond it.
    Image(Image),
}

impl From<Color> for Paint {
    fn from(color: Color) -> Self {
        Self::Color(color)
    }
}

impl From<Gradient> for Paint {
    fn from(gradient: Gradient) -> Self {
        Self::Gradient(gradient)
    }
}

impl From<Image> for Paint {
    fn from(image: Image) -> Self {
        Self::Image(image)
    }
}

/// Cuts a layer to a coverage: what is drawn shows only where the mask does.
#[derive(Clone, Debug)]
pub struct Mask {
    source: MaskSource,
}

#[derive(Clone, Debug)]
enum MaskSource {
    Shape(Path),
    Gradient(Gradient),
    Image(Image, Rect),
}

impl Mask {
    /// The coverage of `shape`: opaque inside it, transparent outside.
    #[must_use]
    pub fn shape(shape: &impl Shape) -> Self {
        Self { source: MaskSource::Shape(shape.to_path()) }
    }

    /// The opacity of `gradient`, over everything the painter shows.
    #[must_use]
    pub fn gradient(gradient: Gradient) -> Self {
        Self { source: MaskSource::Gradient(gradient) }
    }

    /// The alpha of `image` stretched over `rect`.
    #[must_use]
    pub fn image(image: &Image, rect: Rect) -> Self {
        Self { source: MaskSource::Image(image.clone(), rect) }
    }
}

/// Describes a shadow as CSS `box-shadow` draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    offset: Vector,
    blur: f64,
    color: Color,
}

impl Shadow {
    /// A shadow of a shape moved by `offset`, blurred over `blur` logical
    /// pixels (twice the Gaussian's standard deviation, up to 64 device
    /// pixels) and drawn in `color`.
    #[must_use]
    pub const fn new(offset: Vector, blur: f64, color: Color) -> Self {
        Self { offset, blur, color }
    }
}

/// How many glyphs a run has before only those in view are drawn of it.
const LONG_RUN: usize = 256;

/// How far from where it begins a glyph draws, in sizes of its text: none of
/// a font for text goes as far.
const GLYPH_REACH: f64 = 4.0;

/// What [`Painter::keep`] saw drawn, in device pixels.
#[derive(Clone, Debug)]
pub struct Drawn {
    items: Box<[Item]>,
    /// The way to the device from the corner of what was drawn, as the
    /// coefficients of a matrix; the last two are where the corner was.
    space: [f64; 6],
    /// Whether its glyphs had to be gray.
    grays: bool,
}

/// Records shapes, paints and groups into a scene.
///
/// ```
/// use dukui_render::color::Color;
/// use dukui_render::geometry::{Point, Rect, Size};
/// use dukui_render::painter::Painter;
/// use dukui_render::scene::Scene;
///
/// let mut scene = Scene::new(2.0);
/// let visible = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
/// let mut painter = Painter::new(&mut scene, visible);
/// painter.fill(&visible, Color::hex("#336699"));
/// assert!(!scene.is_empty());
/// ```
#[derive(Debug)]
pub struct Painter<'a> {
    pub(crate) scene: &'a mut Scene,
    visible: Rect,
    transform: Transform,
    backdrops: Option<&'a mut Backdrops>,
}

impl<'a> Painter<'a> {
    /// A painter that records into `scene`. `visible` is the part of the
    /// scene in view, in logical pixels, which widgets skip drawing beyond.
    #[must_use]
    pub fn new(scene: &'a mut Scene, visible: Rect) -> Self {
        Self { scene, visible, transform: Transform::identity(), backdrops: None }
    }

    /// The painter with the backdrops kept since the view was drawn last,
    /// which it adds to: those that this drawing does not show are dropped
    /// at the next.
    #[must_use]
    pub fn keeping(mut self, backdrops: &'a mut Backdrops) -> Self {
        backdrops.begin();
        self.backdrops = Some(backdrops);
        self
    }

    /// How many things its scene holds so far, which tells whether what was
    /// called in between drew anything. A group that draws nothing is left
    /// out as it ends.
    #[must_use]
    pub fn drawn(&self) -> usize {
        self.scene.drawn()
    }

    /// The rectangle, in the scene's logical pixels, that holds what was
    /// drawn since the scene held `start` things, `start` being what
    /// [`drawn`](Self::drawn) said then.
    #[must_use]
    pub fn extent_from(&self, start: usize) -> Rect {
        let extent = self.scene.extent_from(start);
        let scale = self.scene.scale();
        let pixels = |count: i32| f64::from(count) / scale;
        Rect::new(
            Point::new(pixels(extent.x0), pixels(extent.y0)),
            Size::new(pixels(extent.x1 - extent.x0), pixels(extent.y1 - extent.y0)),
        )
    }

    /// The part in view, in logical pixels of the painter's current space.
    #[must_use]
    pub fn visible(&self) -> Rect {
        let Some(inverse) = self.transform.inverse() else {
            return self.visible;
        };
        moved(&inverse, &self.visible)
    }

    /// Device pixels to a logical pixel.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.scene.scale()
    }

    /// How many times larger than its own size what is drawn here shows, by
    /// the transforms around it: 2 where one doubles it, whichever way it is
    /// turned.
    #[must_use]
    pub fn magnified(&self) -> f64 {
        let origin = self.transform.apply(Point::default());
        let across = self.transform.apply(Point::new(1.0, 0.0)) - origin;
        let down = self.transform.apply(Point::new(0.0, 1.0)) - origin;
        across.x.hypot(across.y).max(down.x.hypot(down.y))
    }

    /// Fills `shape` with `paint`.
    pub fn fill(&mut self, shape: &impl Shape, paint: impl Into<Paint>) {
        let Some(brush) = self.brush(&paint.into()) else {
            return;
        };
        let geometry = geometry(&shape.to_path(), &self.device());
        self.scene.fill(Fill { geometry, rule: FillRule::NonZero, brush });
    }

    /// Draws `image` stretched over `rect`.
    pub fn image(&mut self, image: &Image, rect: Rect) {
        if !(rect.size.width > 0.0 && rect.size.height > 0.0) {
            return;
        }
        let geometry = geometry(&rect.to_path(), &self.device());
        let brush = self.image_brush(image, Some(rect));
        self.scene.fill(Fill { geometry, rule: FillRule::NonZero, brush });
    }

    /// Shows `sprite` as `pose` puts it: its middle on a point, or turned,
    /// sized, tinted or faded. It costs what its pixels do, however much was
    /// drawn in it.
    pub fn sprite(&mut self, sprite: &Sprite, pose: impl Into<Pose>) {
        let pose = pose.into();
        let to_space = pose.transform(sprite.size()).then(&self.transform);
        let [a, b, c, d, e, f] = to_space.to_kurbo().as_coeffs();
        let scale = self.scene.scale();
        // Exactly 1 on the display it was drawn for.
        let stretch = scale / sprite.scale();
        let turned = [a, b, c, d].map(|part| part * stretch);
        let [a, b, c, d] = turned;
        let to_scene = Affine::new([a, b, c, d, e * scale, f * scale]);
        if to_scene.as_coeffs().iter().all(|part| part.is_finite()) {
            let (factors, light) = (pose.factors(), pose.is_light());
            self.scene.sprite(Posed { sprite: sprite.clone(), to_scene, factors, light });
        }
    }

    /// Shows in `rect` what `live` is given to show, from its top left corner
    /// on, now and in later frames. Where the painter only moves what it
    /// draws, `rect` is taken to whole device pixels, so that the live
    /// scene's own land on them.
    pub fn live(&mut self, live: &LiveScene, rect: Rect) {
        let [a, b, c, d, ..] = self.transform.to_kurbo().as_coeffs();
        let device = self.device();
        let near = device.apply(rect.origin);
        let (to_scene, far) = if [a, b, c, d] == [1.0, 0.0, 0.0, 1.0] {
            let far = device.apply(Point::new(rect.right(), rect.bottom()));
            let corner = Vector::new(near.x.round(), near.y.round());
            let size = Point::new(far.x.round() - corner.x, far.y.round() - corner.y);
            (Affine::translate((corner.x, corner.y)), size)
        } else {
            let scale = self.scene.scale();
            let size = Point::new(rect.size.width * scale, rect.size.height * scale);
            (Affine::new([a, b, c, d, near.x, near.y]), Point::new(size.x.round(), size.y.round()))
        };
        if !to_scene.is_finite() {
            return;
        }
        // Held to what a target may measure, so the cast is exact.
        #[expect(clippy::cast_possible_truncation, reason = "held inside u16's range")]
        #[expect(clippy::cast_sign_loss, reason = "held above 0")]
        let side = |length: f64| length.clamp(0.0, f64::from(u16::MAX)) as u16;
        let size = (side(far.x), side(far.y));
        self.scene.live(live::Placed { live: live.clone(), to_scene, size });
    }

    /// Shows what lies behind the rest of the view, over all of it. In a
    /// game's loop, and wherever the painter keeps backdrops, `draw` is
    /// called only when `key`, the view's size or the display's scale is
    /// another than before, and its pixels are kept: `key` holds what it
    /// looks like, as the level's number and the theme's do. Elsewhere it is
    /// drawn as the rest is.
    ///
    /// It is drawn once however the painter moves it, so a view that shakes
    /// or scrolls by a little moves it whole.
    ///
    /// The first one of a view is there at once. One that takes its place in
    /// a game's loop, as the next level's does, is drawn on another thread,
    /// and the one before it shows until it is there: some frames on a large
    /// display. So what has to show in the very frame that it happens in, as
    /// lightning does, is drawn over the backdrop and not in it.
    pub fn backdrop(&mut self, key: impl Hash, draw: impl FnOnce(&mut Painter<'_>)) {
        let shown_in = (self.visible, self.scale());
        let Some(backdrops) = &mut self.backdrops else {
            draw(self);
            return;
        };
        let sprite = backdrops.show(key, shown_in, draw);
        self.sprite(&sprite, Pose::from_corner(self.visible.origin));
    }

    /// Calls `f` to draw one thing among many, known by `id` from one
    /// drawing to the next: a card, a falling brick, the score. What is
    /// drawn again after a change is found by comparing each part with what
    /// it was, so a part that stays the same costs nothing, whatever comes
    /// or goes before it. A sprite is a part of itself.
    pub fn part(&mut self, id: impl Hash, f: impl FnOnce(&mut Painter<'_>)) {
        let mut hasher = DefaultHasher::new();
        id.hash(&mut hasher);
        self.group(GroupKind::Part { id: hasher.finish() }, f);
    }

    /// Draws `run` in `color`, each glyph's origin where the painter's space
    /// puts it. Where the transform only moves and scales evenly, the
    /// glyphs come from the cache of rasterized coverage, smoothed by
    /// `antialias` (LCD only where it can be right);
    /// elsewhere, and for glyphs too large to cache, each glyph's outline is
    /// filled, in gray.
    pub fn glyphs(&mut self, run: &GlyphRun, color: Color, antialias: Antialias) {
        let color = standard(color);
        if color.components[3] == 0.0 || run.glyphs.is_empty() {
            return;
        }
        let device = self.device();
        let [a, b, c, d, e, f] = device.to_kurbo().as_coeffs();
        #[expect(clippy::cast_possible_truncation, reason = "a text size is a small number")]
        let size = (f64::from(run.size) * a) as f32;
        let cached =
            b == 0.0 && c == 0.0 && a == d && a > 0.0 && size > 0.0 && size <= LARGEST_CACHED;
        let paper = self.for_paper();
        if cached || paper {
            // How large they are however they are turned, for the pixels they touch.
            #[expect(clippy::cast_possible_truncation, reason = "a text size is a small number")]
            let size = if cached { size } else { run.size * self.length_scale() as f32 };
            // Of a line far longer than any window what is in view is drawn: a
            // log's line has thousands of glyphs, and all of them would be
            // looked at for each tile it touches.
            let long = cached && !paper && run.glyphs.len() > LONG_RUN;
            let scale = self.scene.scale();
            let around = f64::from(size) * GLYPH_REACH;
            let seen = self.visible.left() * scale - around..self.visible.right() * scale + around;
            #[expect(clippy::cast_possible_truncation, reason = "device pixels fit an f32")]
            let glyphs: Vec<Glyph> = run
                .glyphs
                .iter()
                .map(|glyph| (glyph.id, f64::from(glyph.x), f64::from(glyph.y)))
                .map(|(id, x, y)| Glyph {
                    id,
                    x: (a * x + c * y + e) as f32,
                    y: (b * x + d * y + f) as f32,
                })
                .filter(|glyph| glyph.x.is_finite() && glyph.y.is_finite())
                .filter(|glyph| !long || seen.contains(&f64::from(glyph.x)))
                .collect();
            self.scene.glyphs(Run {
                font: run.font.clone(),
                size,
                coords: Arc::clone(&run.coords),
                glyphs: glyphs.into(),
                one_position: run.one_position,
                color,
                antialias,
                spelled: paper.then(|| Arc::new(spelled(run, device, cached))),
            });
            return;
        }
        for glyph in &run.glyphs {
            let Some(outline) = outline_path(&run.font, glyph.id, run.size, &run.coords) else {
                continue;
            };
            let at = Vector::new(f64::from(glyph.x), f64::from(glyph.y));
            let path = map_path(&outline, &Transform::translate(at).then(&device));
            self.scene.fill(Fill {
                geometry: Geometry::Path(Arc::new(path)),
                rule: FillRule::NonZero,
                brush: Brush::Solid(color),
            });
        }
    }

    /// Strokes the outline of `shape` with `paint` in the style `style`.
    pub fn stroke(&mut self, shape: &impl Shape, paint: impl Into<Paint>, style: &StrokeStyle) {
        self.stroke_kept(shape, paint, style, None);
    }

    /// As [`stroke`](Self::stroke), with what the stroke was expanded to in
    /// `kept`, which is of this shape and this style alone.
    pub(crate) fn stroke_kept(
        &mut self,
        shape: &impl Shape,
        paint: impl Into<Paint>,
        style: &StrokeStyle,
        kept: Option<&Expanded>,
    ) {
        if !style.draws() {
            return;
        }
        // The Frobenius norm of the matrix bounds its largest scale from above.
        let [a, b, c, d, ..] = self.transform.to_kurbo().as_coeffs();
        let largest = (a * a + b * b + c * c + d * d).sqrt() * self.scene.scale();
        if !(largest > 0.0 && largest.is_finite()) {
            return;
        }
        let Some(brush) = self.brush(&paint.into()) else {
            return;
        };
        if let Some(band) = shape.band(style) {
            let geometry = geometry(&band, &self.device());
            self.scene.fill(Fill { geometry, rule: FillRule::EvenOdd, brush });
            return;
        }
        let expand =
            |tolerance| Arc::new(stroke::stroke(&shape.to_path().to_kurbo(), style, tolerance));
        let tolerance = STROKE_TOLERANCE / largest;
        let outline = kept.map_or_else(|| expand(tolerance), |kept| kept.get(tolerance, expand));
        let geometry = Geometry::Path(Arc::new(map_path(&outline, &self.device())));
        self.scene.fill(Fill { geometry, rule: FillRule::NonZero, brush });
    }

    /// Calls `f` to draw what shows inside `shape` only.
    ///
    /// A rectangle whose sides lie on those of device pixels costs nothing.
    /// Any other shape cuts through pixels, so that all inside it is drawn
    /// apart first: many sprites in one take several times as long. A
    /// field's rectangle is brought onto the pixels by `FieldFit::clip`.
    pub fn clip(&mut self, shape: &impl Shape, f: impl FnOnce(&mut Painter<'_>)) {
        let clip = geometry(&shape.to_path(), &self.device());
        self.group(GroupKind::Clip(clip), f);
    }

    /// Calls `f` to draw in a space moved by `transform`: a point `f` draws
    /// at `p` lands where the current transform takes `transform.apply(p)`.
    pub fn transform(&mut self, transform: Transform, f: impl FnOnce(&mut Painter<'_>)) {
        let outer = self.transform;
        self.transform = transform.then(&outer);
        f(self);
        self.transform = outer;
    }

    /// Calls `f` to draw what shows at `fraction` of its opacity, from 0 to 1.
    pub fn opacity(&mut self, fraction: f32, f: impl FnOnce(&mut Painter<'_>)) {
        let fraction = held(fraction);
        if fraction >= 1.0 {
            f(self);
        } else if fraction > 0.0 {
            self.layer(fraction, None, f);
        }
    }

    /// Calls `f` to draw something of which only what lies in `rect` shows,
    /// and nothing beyond is in view: a page's part of what is longer than
    /// the page. What `f` leaves out because it is not in view is not in the
    /// scene, where a clip alone would only hide it.
    pub fn only(&mut self, rect: Rect, f: impl FnOnce(&mut Painter<'_>)) {
        let outer = self.visible;
        self.visible = moved(&self.transform, &rect);
        self.clip(&rect, f);
        self.visible = outer;
    }

    /// Calls `f` to draw a layer shown at `opacity` (0 to 1) and cut to `mask`.
    pub fn layer(&mut self, opacity: f32, mask: Option<Mask>, f: impl FnOnce(&mut Painter<'_>)) {
        let mask = mask.and_then(|mask| self.mask_fill(&mask));
        self.group(GroupKind::Layer { opacity: held(opacity), blend: BlendMode::Normal, mask }, f);
    }

    /// Calls `f` to draw what blends with what lies beneath by `mode`.
    pub fn blend(&mut self, mode: BlendMode, f: impl FnOnce(&mut Painter<'_>)) {
        self.group(GroupKind::Layer { opacity: 1.0, blend: mode, mask: None }, f);
    }

    /// Calls `f` to draw what shows blurred by a Gaussian of standard
    /// deviation `radius` logical pixels, as CSS `filter: blur()`, up to
    /// 64 device pixels: a wider blur is drawn as that one.
    pub fn blur(&mut self, radius: f64, f: impl FnOnce(&mut Painter<'_>)) {
        if radius.is_nan() || radius <= 0.0 {
            f(self);
            return;
        }
        self.group(GroupKind::Blur { sigma: radius * self.length_scale() }, f);
    }

    /// Draws the shadow of `shape`.
    pub fn shadow(&mut self, shape: &impl Shape, shadow: &Shadow) {
        let moved = Transform::translate(shadow.offset).then(&self.device());
        self.scene.shadow(SceneShadow {
            geometry: geometry(&shape.to_path(), &moved),
            color: standard(shadow.color),
            sigma: shadow.blur.max(0.0) / 2.0 * self.length_scale(),
        });
    }

    /// Calls `f` to draw something that lies at `place`, and keeps what it
    /// drew, for [`Painter::draw_again`]: all of it, so that `f` sees the
    /// whole of `place` in view, wherever it is now.
    pub fn keep(&mut self, place: Rect, f: impl FnOnce(&mut Painter<'_>)) -> Drawn {
        let space = self.space(place.origin);
        let grays = self.scene.grays_glyphs();
        let in_view = self.visible;
        self.visible = in_view.union(&moved(&self.transform, &place));
        self.scene.begin(GroupKind::Moved { by: (0, 0) });
        let start = self.scene.len();
        f(self);
        let items = self.scene.since(start);
        self.scene.end();
        self.visible = in_view;
        Drawn { items, space, grays }
    }

    /// Draws `drawn` again with its corner at `corner`, without the work of
    /// making it. Returns whether it did: not where it would look other than
    /// drawn anew, as at another scale or a part of a pixel further.
    pub fn draw_again(&mut self, drawn: &Drawn, corner: Point) -> bool {
        let now = self.space(corner);
        let by = [4, 5].map(|at| whole(now[at] - drawn.space[at]));
        let ([Some(across), Some(down)], true) =
            (by, now[..4] == drawn.space[..4] && self.scene.grays_glyphs() == drawn.grays)
        else {
            return false;
        };
        self.scene.again(&drawn.items, (across, down));
        true
    }

    /// The way from the painter's space, moved to `corner`, to the device.
    fn space(&self, corner: Point) -> [f64; 6] {
        let to = Transform::translate(Vector::new(corner.x, corner.y)).then(&self.device());
        to.to_kurbo().as_coeffs()
    }

    /// Calls `draw` to draw words, which `words` tells of, given what puts a
    /// rectangle of the painter's space in the scene. Words that draw
    /// nothing are not kept.
    #[cfg(feature = "testing")]
    pub fn words(
        &mut self,
        words: impl FnOnce(&dyn Fn(Rect) -> Rect) -> crate::words::Words,
        draw: impl FnOnce(&mut Painter<'_>),
    ) {
        let from = self.scene.items.len();
        draw(self);
        let items = from..self.scene.items.len();
        if items.is_empty() {
            return;
        }
        let (transform, stretch) = (self.transform.to_kurbo(), self.stretch());
        let to_scene = move |rect: Rect| {
            let own = kurbo::Rect::new(rect.left(), rect.top(), rect.right(), rect.bottom());
            let bounds = transform.transform_rect_bbox(own);
            Rect::from_points(Point::new(bounds.x0, bounds.y0), Point::new(bounds.x1, bounds.y1))
        };
        let scene = &mut *self.scene;
        let (by, clip, own_clip) = (scene.by, scene.clip(0), scene.clip(scene.around));
        let words = words(&to_scene);
        let size = words.size * stretch;
        scene.words.push(crate::words::Words { items, by, clip, own_clip, size, ..words });
    }

    /// Calls `f` to draw what the words in it say was drawn by `number`.
    #[cfg(feature = "testing")]
    pub fn drawn_by(&mut self, number: u64, f: impl FnOnce(&mut Painter<'_>)) {
        let around = (self.scene.by, self.scene.around);
        (self.scene.by, self.scene.around) = (number, self.scene.open.len());
        f(self);
        (self.scene.by, self.scene.around) = around;
    }

    /// The transform from the painter's space to device pixels.
    fn device(&self) -> Transform {
        self.transform.then(&Transform::scale(self.scene.scale()))
    }

    /// Device pixels to a logical length.
    fn length_scale(&self) -> f64 {
        self.stretch() * self.scene.scale()
    }

    /// How much longer the transform makes a length: the square root of its
    /// determinant's size.
    fn stretch(&self) -> f64 {
        let [a, b, c, d, ..] = self.transform.to_kurbo().as_coeffs();
        (a * d - b * c).abs().sqrt()
    }

    fn group(&mut self, kind: GroupKind, f: impl FnOnce(&mut Painter<'_>)) {
        self.scene.begin(kind);
        f(self);
        self.scene.end();
    }

    /// The brush for `paint`, or `None` where it paints nothing.
    fn brush(&self, paint: &Paint) -> Option<Brush> {
        match paint {
            Paint::Color(color) => Some(Brush::Solid(standard(*color))),
            Paint::Image(image) => Some(self.image_brush(image, None)),
            Paint::Gradient(gradient) => {
                let stops: Vec<(f32, AlphaColor<Srgb>)> = gradient
                    .ramp()
                    .iter()
                    .map(|&(offset, color)| (offset, AlphaColor::new(clamped(color))))
                    .collect();
                if stops.is_empty() {
                    return None;
                }
                let mut peniko_gradient = match gradient.kind() {
                    Kind::Linear { from, to } => {
                        peniko::Gradient::new_linear((from.x, from.y), (to.x, to.y))
                    }
                    Kind::Radial { center, radius } => {
                        #[expect(
                            clippy::cast_possible_truncation,
                            reason = "the pipeline takes f32"
                        )]
                        let radius = radius as f32;
                        peniko::Gradient::new_radial((center.x, center.y), radius)
                    }
                };
                // The stops are already in the pipeline's own space, so
                // that it blends them as they are.
                peniko_gradient.interpolation_cs = ColorSpaceTag::Srgb;
                peniko_gradient.extend = Extend::Pad;
                let peniko_gradient = peniko_gradient.with_stops(stops.as_slice());
                Some(Brush::Gradient(Arc::new(peniko_gradient), self.device().to_kurbo()))
            }
        }
    }

    /// The brush that paints `image` over `rect`, or at its natural size at
    /// the origin where `rect` is `None`, sampled as finely as the scale needs.
    fn image_brush(&self, image: &Image, rect: Option<Rect>) -> Brush {
        let pixmap = image.pixmap();
        let placement = rect.map_or(Affine::IDENTITY, |rect| {
            let stretch = Affine::scale_non_uniform(
                rect.size.width / f64::from(pixmap.width()),
                rect.size.height / f64::from(pixmap.height()),
            );
            Affine::translate((rect.left(), rect.top())) * stretch
        });
        let to_device = self.device().to_kurbo() * placement;
        let sampler = ImageSampler {
            x_extend: Extend::Pad,
            y_extend: Extend::Pad,
            quality: sampling(&to_device),
            alpha: 1.0,
        };
        let image = paint::Image { image: ImageSource::Pixmap(pixmap), sampler };
        Brush::Image(image, to_device)
    }

    /// The fill a layer's mask records: a shape's coverage in white, or a
    /// gradient over everything in view.
    fn mask_fill(&self, mask: &Mask) -> Option<Fill> {
        let white = Brush::Solid(AlphaColor::WHITE);
        let (geometry, brush) = match &mask.source {
            MaskSource::Shape(path) => (geometry(path, &self.device()), white),
            MaskSource::Image(image, rect) => {
                (geometry(&rect.to_path(), &self.device()), self.image_brush(image, Some(*rect)))
            }
            MaskSource::Gradient(gradient) => {
                let scale = self.scene.scale();
                let visible = kurbo::Rect::new(
                    self.visible.left() * scale,
                    self.visible.top() * scale,
                    self.visible.right() * scale,
                    self.visible.bottom() * scale,
                );
                (Geometry::Rect(visible), self.brush(&Paint::Gradient(gradient.clone()))?)
            }
        };
        Some(Fill { geometry, rule: FillRule::NonZero, brush })
    }
}

/// `run` as it was given, for a page.
fn spelled(run: &GlyphRun, space: Transform, straight: bool) -> Spelled {
    Spelled {
        letters: run.letters.as_deref().cloned(),
        size: run.size,
        glyphs: run.glyphs.as_slice().into(),
        space,
        straight,
    }
}

/// The filtering a picture needs under `to_device`, which takes its pixels
/// to device pixels: none for a move by whole pixels, a wider kernel where
/// the picture shrinks by more than half, and bilinear otherwise.
fn sampling(to_device: &Affine) -> ImageQuality {
    let [a, b, c, d, e, f] = to_device.as_coeffs();
    if a == 1.0 && d == 1.0 && b == 0.0 && c == 0.0 && e == e.round() && f == f.round() {
        return ImageQuality::Low;
    }
    let (across, down) = ((a * a + b * b).sqrt(), (c * c + d * d).sqrt());
    if across < 0.5 || down < 0.5 { ImageQuality::High } else { ImageQuality::Medium }
}

/// The largest text, in device pixels an em, drawn from cached coverage:
/// larger glyphs are filled from their outlines, which costs little at
/// that size and keeps the cache for the many small ones.
const LARGEST_CACHED: f32 = 256.0;

/// `fraction` held from 0 to 1, where not a number is 0.
fn held(fraction: f32) -> f32 {
    if fraction > 0.0 { fraction.min(1.0) } else { 0.0 }
}

/// The rectangle around `rect` as `transform` moves it.
fn moved(transform: &Transform, rect: &Rect) -> Rect {
    let corners = [
        Point::new(rect.left(), rect.top()),
        Point::new(rect.right(), rect.top()),
        Point::new(rect.right(), rect.bottom()),
        Point::new(rect.left(), rect.bottom()),
    ]
    .map(|corner| transform.apply(corner));
    let [first, rest @ ..] = corners;
    let (low, high) = rest.iter().fold((first, first), |(low, high), p| {
        (Point::new(low.x.min(p.x), low.y.min(p.y)), Point::new(high.x.max(p.x), high.y.max(p.y)))
    });
    Rect::from_points(low, high)
}

/// `distance` as whole device pixels, if it is that but for the rounding of
/// the sums it comes from.
fn whole(distance: f64) -> Option<i32> {
    const ROUNDING: f64 = 1e-6;
    const FARTHEST: f64 = (i32::MAX / 4) as f64;
    let nearest = distance.round();
    // In range after the check, so the cast is exact.
    #[expect(clippy::cast_possible_truncation, reason = "checked to be in i32's range")]
    let whole = |nearest: f64| nearest as i32;
    ((distance - nearest).abs() < ROUNDING && nearest.abs() < FARTHEST).then(|| whole(nearest))
}

fn clamped(channels: [f32; 4]) -> [f32; 4] {
    channels.map(|channel| channel.clamp(0.0, 1.0))
}

/// `color` as the pipeline paints it: non-premultiplied sRGB inside 0 to 1.
fn standard(color: Color) -> AlphaColor<Srgb> {
    AlphaColor::new(clamped(color.to_standard()))
}

/// `path` under `transform`, as the rectangle it is where the transform
/// keeps axes straight, and as a path otherwise.
fn geometry(path: &Path, transform: &Transform) -> Geometry {
    let [a, b, c, d, e, f] = transform.to_kurbo().as_coeffs();
    if let Some(rect) = path.as_rect()
        && b == 0.0
        && c == 0.0
    {
        let (x0, x1) = (a * rect.left() + e, a * rect.right() + e);
        let (y0, y1) = (d * rect.top() + f, d * rect.bottom() + f);
        return Geometry::Rect(kurbo::Rect::new(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)));
    }
    Geometry::Path(Arc::new(map_path(&path.to_kurbo(), transform)))
}

/// `path` with each point taken through `transform`, by the arithmetic of
/// [`Transform::apply`] on every processor.
fn map_path(path: &BezPath, transform: &Transform) -> BezPath {
    let [a, b, c, d, e, f] = transform.to_kurbo().as_coeffs();
    let map = |p: kurbo::Point| kurbo::Point::new(a * p.x + c * p.y + e, b * p.x + d * p.y + f);
    let elements = path.elements().iter().map(|element| match *element {
        PathEl::MoveTo(p) => PathEl::MoveTo(map(p)),
        PathEl::LineTo(p) => PathEl::LineTo(map(p)),
        PathEl::QuadTo(p1, p2) => PathEl::QuadTo(map(p1), map(p2)),
        PathEl::CurveTo(p1, p2, p3) => PathEl::CurveTo(map(p1), map(p2), map(p3)),
        PathEl::ClosePath => PathEl::ClosePath,
    });
    BezPath::from_vec(elements.collect())
}

#[cfg(test)]
mod tests;
