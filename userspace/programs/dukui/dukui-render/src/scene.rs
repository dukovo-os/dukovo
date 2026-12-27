// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scene: what a layer draws, as plain data.
//!
//! A [`Scene`] is a display list in device pixels at one scale, recorded
//! by the painter and drawn by the [renderer](crate::tiles::Renderer) in
//! the order it was recorded. It holds no reference into the state that
//! recorded it, so it moves to the thread that draws it as it is. Colors
//! are converted once, as they are recorded, into the window's format
//! (premultiplied sRGB at 8 bits a channel, section 36.3); strokes arrive
//! already expanded into fills, so the renderer draws fills only.

mod changes;

use std::sync::Arc;
use std::vec::Vec;

use vello_common::color::{AlphaColor, Srgb};
use vello_common::kurbo::{Affine, BezPath, Rect};
use vello_common::paint::Image;
use vello_common::peniko::{self, Compose, Fill as FillRule, Mix};

use crate::glyph::{Antialias, Run};

/// Says how a group's pixels combine with what is under them: the sixteen
/// modes of CSS Compositing, each composited source over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BlendMode {
    /// The group covers what is under it.
    #[default]
    Normal,
    /// Darkens: the product of the two colors.
    Multiply,
    /// Lightens: the inverse of the product of the inverses.
    Screen,
    /// Multiply or screen, as the color under it is dark or light.
    Overlay,
    /// The darker of the two, a channel at a time.
    Darken,
    /// The lighter of the two, a channel at a time.
    Lighten,
    /// Brightens what is under it to reflect the group.
    ColorDodge,
    /// Darkens what is under it to reflect the group.
    ColorBurn,
    /// A softer overlay.
    SoftLight,
    /// Multiply or screen, as the group's color is dark or light.
    HardLight,
    /// The difference of the two, a channel at a time.
    Difference,
    /// As `Difference`, with less contrast.
    Exclusion,
    /// The group's hue, with the saturation and luminosity under it.
    Hue,
    /// The group's saturation, with the hue and luminosity under it.
    Saturation,
    /// The group's hue and saturation, with the luminosity under it.
    Color,
    /// The group's luminosity, with the hue and saturation under it.
    Luminosity,
}

impl BlendMode {
    /// The mode in the renderer's terms.
    pub(crate) fn to_peniko(self) -> peniko::BlendMode {
        let mix = match self {
            Self::Normal => Mix::Normal,
            Self::Multiply => Mix::Multiply,
            Self::Screen => Mix::Screen,
            Self::Overlay => Mix::Overlay,
            Self::Darken => Mix::Darken,
            Self::Lighten => Mix::Lighten,
            Self::ColorDodge => Mix::ColorDodge,
            Self::ColorBurn => Mix::ColorBurn,
            Self::SoftLight => Mix::SoftLight,
            Self::HardLight => Mix::HardLight,
            Self::Difference => Mix::Difference,
            Self::Exclusion => Mix::Exclusion,
            Self::Hue => Mix::Hue,
            Self::Saturation => Mix::Saturation,
            Self::Color => Mix::Color,
            Self::Luminosity => Mix::Luminosity,
        };
        peniko::BlendMode::new(mix, Compose::SrcOver)
    }
}

/// A box of whole device pixels: `x0` and `y0` in, `x1` and `y1` out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounds {
    pub(crate) x0: i32,
    pub(crate) y0: i32,
    pub(crate) x1: i32,
    pub(crate) y1: i32,
}

impl Bounds {
    /// No pixels.
    pub(crate) const EMPTY: Self = Self { x0: 0, y0: 0, x1: 0, y1: 0 };

    /// The pixels a shape with this bounding box can touch, anti-aliasing
    /// included: the box rounded out, and one pixel more on each side.
    /// Coordinates far outside any target are held at a quarter of `i32`'s
    /// range, so sums of them do not overflow.
    pub(crate) fn around(rect: Rect) -> Self {
        const LIMIT: f64 = (i32::MAX / 4) as f64;
        if !(rect.x0 <= rect.x1 && rect.y0 <= rect.y1) {
            return Self::EMPTY;
        }
        // In range after the clamp, so the casts are exact.
        #[expect(clippy::cast_possible_truncation, reason = "clamped to a quarter of i32's range")]
        let held = |value: f64| value.clamp(-LIMIT, LIMIT) as i32;
        Self {
            x0: held(rect.x0.floor()) - 1,
            y0: held(rect.y0.floor()) - 1,
            x1: held(rect.x1.ceil()) + 1,
            y1: held(rect.y1.ceil()) + 1,
        }
    }

    /// Whether it holds no pixel.
    pub(crate) fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// The pixels in both.
    pub(crate) fn intersect(self, other: Self) -> Self {
        let out = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        if out.is_empty() { Self::EMPTY } else { out }
    }

    /// The smallest box holding both.
    pub(crate) fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    /// The box moved by `dx` and `dy` pixels.
    pub(crate) fn shifted(self, dx: i32, dy: i32) -> Self {
        if self.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.saturating_add(dx),
            y0: self.y0.saturating_add(dy),
            x1: self.x1.saturating_add(dx),
            y1: self.y1.saturating_add(dy),
        }
    }

    /// The box grown by `by` pixels on every side.
    pub(crate) fn grown(self, by: i32) -> Self {
        if self.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.saturating_sub(by),
            y0: self.y0.saturating_sub(by),
            x1: self.x1.saturating_add(by),
            y1: self.y1.saturating_add(by),
        }
    }

    /// Whether the two share a pixel.
    pub(crate) fn meets(self, other: Self) -> bool {
        !self.intersect(other).is_empty()
    }

    /// Its width in pixels.
    pub(crate) fn width(self) -> u32 {
        self.x1.abs_diff(self.x0)
    }

    /// Its height in pixels.
    pub(crate) fn height(self) -> u32 {
        self.y1.abs_diff(self.y0)
    }
}

/// An outline in device pixels.
#[derive(Clone, Debug)]
pub(crate) enum Geometry {
    /// A rectangle, which the renderer fills on a faster path.
    Rect(Rect),
    /// Any other outline.
    Path(Arc<BezPath>),
}

impl Geometry {
    /// A box that holds it: for a path the one its points and handles lie
    /// in, which is found with a fraction of the work of the curves' own.
    pub(crate) fn bounding_box(&self) -> Rect {
        match self {
            Self::Rect(rect) => rect.abs(),
            Self::Path(path) => path.control_box(),
        }
    }
}

/// What fills an outline, in device pixels.
#[derive(Clone, Debug)]
pub(crate) enum Brush {
    /// A color, in sRGB already.
    Solid(AlphaColor<Srgb>),
    /// A gradient with sRGB stops, and where it lies.
    Gradient(Arc<peniko::Gradient>, Affine),
    /// Pixels, and where they lie.
    Image(Image, Affine),
}

/// An outline filled with a brush.
#[derive(Clone, Debug)]
pub(crate) struct Fill {
    pub(crate) geometry: Geometry,
    pub(crate) rule: FillRule,
    pub(crate) brush: Brush,
}

/// What a group does to what is drawn inside it.
#[derive(Clone, Debug)]
pub(crate) enum GroupKind {
    /// Clipped to an outline.
    Clip(Geometry),
    /// Drawn into a layer of its own, then composited onto what is under it
    /// at an opacity, through a mask, with a blend mode.
    Layer { opacity: f32, blend: BlendMode, mask: Option<Fill> },
    /// Drawn apart, blurred with a Gaussian of this standard deviation in
    /// device pixels, then composited source over.
    Blur { sigma: f64 },
    /// Moved by whole device pixels, right and down: what was recorded
    /// before, drawn again elsewhere ([`Scene::again`]).
    Moved { by: (i32, i32) },
}

/// The start of a group; its contents follow it, up to its `End`.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub(crate) kind: GroupKind,
    /// The pixels the group can touch, known once it ends.
    pub(crate) bounds: Bounds,
    /// The index of its `End`, known once it ends.
    pub(crate) end: usize,
}

/// A shadow of an outline: its coverage blurred and filled with a color.
#[derive(Clone, Debug)]
pub(crate) struct Shadow {
    /// The outline, already offset.
    pub(crate) geometry: Geometry,
    pub(crate) color: AlphaColor<Srgb>,
    /// The Gaussian's standard deviation, in device pixels.
    pub(crate) sigma: f64,
}

/// One thing a scene draws.
#[derive(Clone, Debug)]
pub(crate) enum Item {
    Fill(Fill, Bounds),
    Glyphs(Run, Bounds),
    Shadow(Shadow, Bounds),
    Begin(Group),
    End,
}

impl Item {
    /// The pixels it can touch.
    pub(crate) fn bounds(&self) -> Bounds {
        match self {
            Self::Fill(_, bounds) | Self::Glyphs(_, bounds) | Self::Shadow(_, bounds) => *bounds,
            Self::Begin(group) => group.bounds,
            Self::End => Bounds::EMPTY,
        }
    }
}

/// The largest standard deviation of a blur or a shadow, in device
/// pixels: a wider one shows little more than a flat tint, and would cost
/// a buffer larger than the screen every frame.
pub(crate) const LARGEST_SIGMA: f64 = 64.0;

/// How far a Gaussian of standard deviation `sigma` reaches: three
/// deviations, past which it adds less than half an 8-bit step.
pub(crate) fn reach(sigma: f64) -> i32 {
    // Held below a quarter of i32's range, so the cast is exact.
    #[expect(clippy::cast_possible_truncation, reason = "held far inside i32's range")]
    let reach = (3.0 * sigma).ceil().clamp(0.0, f64::from(i32::MAX / 4)) as i32;
    reach
}

/// What a layer draws: a display list in device pixels at one scale.
#[derive(Clone, Debug)]
pub struct Scene {
    scale: f64,
    pub(crate) items: Vec<Item>,
    /// The `Begin`s not yet ended, innermost last, while recording.
    pub(crate) open: Vec<usize>,
    /// What a scene for paper keeps besides.
    pub(crate) paper: Option<Box<crate::paper::Paper>>,
    /// The words it draws, in the order they are drawn.
    #[cfg(feature = "testing")]
    pub(crate) words: Vec<crate::words::Words>,
    /// The number of who draws now.
    #[cfg(feature = "testing")]
    pub(crate) by: u64,
    /// How many groups were open when it began.
    #[cfg(feature = "testing")]
    pub(crate) around: usize,
}

impl Scene {
    /// An empty scene for a layer at `scale` device pixels a logical pixel.
    #[must_use]
    pub fn new(scale: f64) -> Self {
        Self {
            scale,
            items: Vec::new(),
            open: Vec::new(),
            paper: None,
            #[cfg(feature = "testing")]
            words: Vec::new(),
            #[cfg(feature = "testing")]
            by: 0,
            #[cfg(feature = "testing")]
            around: 0,
        }
    }

    /// The device pixels a logical pixel.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// Whether it draws nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// How many items it holds so far, groups still open included.
    pub(crate) fn drawn(&self) -> usize {
        self.items.len()
    }

    /// The pixels the items from `start` on lie in, without the pixel around
    /// each that its edge may touch.
    pub(crate) fn extent_from(&self, start: usize) -> Bounds {
        let all = top_level(&self.items, start, self.items.len())
            .fold(Bounds::EMPTY, |all, item| all.union(item.bounds()));
        let inner = all.grown(-1);
        if inner.is_empty() { Bounds::EMPTY } else { inner }
    }

    /// Empties it for recording again at `scale`, keeping its memory.
    pub fn clear(&mut self, scale: f64) {
        self.scale = scale;
        self.items.clear();
        self.open.clear();
        self.paper = self.paper.is_some().then(Box::default);
        #[cfg(feature = "testing")]
        self.words.clear();
    }

    /// The items, in drawing order. Every group has ended.
    pub(crate) fn items(&self) -> &[Item] {
        debug_assert!(self.open.is_empty(), "a group was begun and not ended");
        &self.items
    }

    /// Where the clips that are open end, but for the outermost `but`
    /// groups, in logical pixels: the box that holds what they all show.
    #[cfg(feature = "testing")]
    pub(crate) fn clip(&self, but: usize) -> Option<crate::geometry::Rect> {
        let clips = self.open.iter().skip(but).filter_map(|begin| match &self.items[*begin] {
            Item::Begin(Group { kind: GroupKind::Clip(shape), .. }) => Some(shape.bounding_box()),
            _ => None,
        });
        let all = clips.reduce(|one, other| one.intersect(other))?;
        let [x0, y0, x1, y1] = [all.x0, all.y0, all.x1, all.y1].map(|at| at / self.scale);
        let corner = crate::geometry::Point::new;
        Some(crate::geometry::Rect::from_points(corner(x0, y0), corner(x1, y1)))
    }

    /// The pixels the scene can touch.
    #[must_use]
    pub(crate) fn bounds(&self) -> Bounds {
        top_level(&self.items, 0, self.items.len())
            .fold(Bounds::EMPTY, |all, item| all.union(item.bounds()))
    }

    /// Whether it covers all under every pixel of a picture of `width` by
    /// `height`: the first it draws, on nothing or inside clips that
    /// leave the whole picture, fills all of it with an opaque color.
    /// What is drawn over that leaves it covered, since every blend is
    /// composited source over.
    #[must_use]
    pub(crate) fn covers(&self, width: u16, height: u16) -> bool {
        let holds = |geometry: &Geometry| {
            let Geometry::Rect(rect) = geometry else { return false };
            let rect = rect.abs();
            rect.x0 <= 0.0
                && rect.y0 <= 0.0
                && rect.x1 >= f64::from(width)
                && rect.y1 >= f64::from(height)
        };
        for item in self.items() {
            match item {
                Item::Begin(Group { kind: GroupKind::Clip(clip), .. }) if holds(clip) => {}
                Item::Fill(Fill { geometry, brush: Brush::Solid(color), .. }, _) => {
                    return color.components[3] >= 1.0 && holds(geometry);
                }
                _ => return false,
            }
        }
        false
    }

    /// Records a fill.
    pub(crate) fn fill(&mut self, fill: Fill) {
        let bounds = Bounds::around(fill.geometry.bounding_box());
        if !bounds.is_empty() {
            self.items.push(Item::Fill(fill, bounds));
        }
    }

    /// Whether glyphs recorded now are gray whatever smoothing they ask
    /// for. LCD text is drawn only where it can be right (section 36.2): at
    /// a scale under 1.5, and outside any layer or blur, which may fade it
    /// or show it over what is not opaque.
    pub(crate) fn grays_glyphs(&self) -> bool {
        self.scale >= 1.5
            || self.open.iter().any(|&begin| {
                let Item::Begin(group) = &self.items[begin] else { return false };
                matches!(group.kind, GroupKind::Layer { .. } | GroupKind::Blur { .. })
            })
    }

    /// Records a glyph run, gray where [`Scene::grays_glyphs`] says.
    pub(crate) fn glyphs(&mut self, mut run: Run) {
        if self.grays_glyphs() {
            run.antialias = Antialias::Gray;
        }
        let bounds = run.bounds();
        if !bounds.is_empty() && !run.glyphs.is_empty() {
            self.items.push(Item::Glyphs(run, bounds));
        }
    }

    /// Records a shadow.
    pub(crate) fn shadow(&mut self, mut shadow: Shadow) {
        shadow.sigma = shadow.sigma.min(LARGEST_SIGMA);
        let bounds = Bounds::around(shadow.geometry.bounding_box()).grown(reach(shadow.sigma));
        if !bounds.is_empty() {
            self.items.push(Item::Shadow(shadow, bounds));
        }
    }

    /// Begins a group: what is recorded until the matching
    /// [`end`](Self::end) is drawn inside it.
    pub(crate) fn begin(&mut self, mut kind: GroupKind) {
        if let GroupKind::Blur { sigma } = &mut kind {
            *sigma = sigma.min(LARGEST_SIGMA);
        }
        self.open.push(self.items.len());
        self.items.push(Item::Begin(Group { kind, bounds: Bounds::EMPTY, end: 0 }));
    }

    /// Ends the innermost group, or a group that drew nothing is dropped.
    ///
    /// # Panics
    ///
    /// If no group is open: the painter pairs every begin with an end.
    pub(crate) fn end(&mut self) {
        let begin = self.open.pop().expect("a group ends only after it begins");
        let end = self.items.len();
        let contents = top_level(&self.items, begin + 1, end)
            .fold(Bounds::EMPTY, |all, item| all.union(item.bounds()));
        let Item::Begin(group) = &mut self.items[begin] else {
            unreachable!("`open` holds the indexes of begins")
        };
        let bounds = match &group.kind {
            GroupKind::Clip(geometry) => {
                contents.intersect(Bounds::around(geometry.bounding_box()))
            }
            GroupKind::Layer { mask: None, .. } => contents,
            GroupKind::Layer { mask: Some(mask), .. } => {
                contents.intersect(Bounds::around(mask.geometry.bounding_box()))
            }
            GroupKind::Blur { sigma } => contents.grown(reach(*sigma)),
            GroupKind::Moved { by: (x, y) } => contents.shifted(*x, *y),
        };
        if bounds.is_empty() {
            self.items.truncate(begin);
            self.untag_from(begin);
            #[cfg(feature = "testing")]
            self.words.retain(|words| words.items.end <= begin);
            return;
        }
        group.bounds = bounds;
        group.end = end;
        self.items.push(Item::End);
    }

    /// How many items it has, a place for [`Scene::since`].
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    /// What was recorded since it had `start` items, for [`Scene::again`]:
    /// every group begun since then has ended.
    pub(crate) fn since(&self, start: usize) -> Box<[Item]> {
        debug_assert!(self.open.last().is_none_or(|begin| *begin < start), "a group is open");
        let ends_from = |item: &Item| match item {
            Item::Begin(group) => Item::Begin(Group { end: group.end - start, ..group.clone() }),
            item => item.clone(),
        };
        self.items[start..].iter().map(ends_from).collect()
    }

    /// Records `items`, from [`Scene::since`], again, moved right and down
    /// `by` whole pixels.
    pub(crate) fn again(&mut self, items: &[Item], by: (i32, i32)) {
        self.begin(GroupKind::Moved { by });
        let start = self.items.len();
        self.items.extend(items.iter().map(|item| match item {
            Item::Begin(group) => Item::Begin(Group { end: group.end + start, ..group.clone() }),
            item => item.clone(),
        }));
        self.end();
    }
}

/// The items from `start` up to `stop` outside any group among them, as a
/// group's contents count in the group's bounds. Every group among them
/// has ended, so its `End` is where its `end` says.
fn top_level(items: &[Item], start: usize, stop: usize) -> impl Iterator<Item = &Item> {
    let mut index = start;
    core::iter::from_fn(move || {
        if index >= stop {
            return None;
        }
        let item = &items[index];
        index = match item {
            Item::Begin(group) => group.end + 1,
            _ => index + 1,
        };
        Some(item)
    })
}
