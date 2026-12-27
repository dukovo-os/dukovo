// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Scenes for paper: what a page of a PDF is written from.
//!
//! A scene for a window keeps what a renderer needs to paint it. A page
//! that is searched, copied from and read aloud needs more: the letters
//! each glyph stands for, and which of it is a heading, a paragraph or a
//! table's cell. [`Scene::for_paper`] makes a scene that keeps both, and
//! [`Scene::parts`] lets another crate read what a scene draws, which no
//! window needs.
//!
//! A scene for paper keeps every run of glyphs as a run: one that is
//! turned, or larger than the glyph cache takes, is an outline in a
//! window's scene, and has no letters. So a scene for paper is not one to
//! draw in a window. A piece of it is ([`Scene::piece`]): a shadow or a
//! blur, which a page holds as a picture.

use std::ops::Range;
use std::sync::Arc;

use vello_common::color::{AlphaColor, Srgb};
use vello_common::kurbo::{Affine, BezPath, PathEl, Shape as _};
use vello_common::paint::ImageSource;
use vello_common::peniko::{self, Fill as FillRule, GradientKind};
use vello_common::pixmap::Pixmap;

use crate::geometry::{Point, Rect, Size, Transform};
use crate::glyph::{Font, Glyph, Run, outline_path};
use crate::painter::Painter;
use crate::scene::{BlendMode, Brush, Fill, Geometry, Group, GroupKind, Item, Scene};

/// What a part of a page is, for who has it read aloud.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Tag {
    /// A part that holds others and is nothing by itself.
    Group,
    /// A heading of a level, 1 to 6.
    Heading(u8),
    /// A paragraph.
    Paragraph,
    /// A list, which holds its items.
    List,
    /// An item of a list.
    Item,
    /// A table, which holds its rows.
    Table,
    /// A row of a table, which holds its cells.
    Row,
    /// A cell that names its column.
    ColumnHeader,
    /// A cell.
    Cell,
    /// A picture and what it shows, in words.
    Figure(Arc<str>),
    /// What only decorates the page, which is not read.
    Artifact,
    /// The page's number, which is not read as a part of the text.
    PageNumber,
}

/// A part of a page that was told what it is, with [`Painter::tagged`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tagged {
    /// What it is.
    pub tag: Tag,
    /// What tells it apart from others of the document, for a part that
    /// goes on over the edge of a page: the two halves have the same key.
    pub key: Option<u64>,
    /// The tagged part it lies in, in [`Scene::tags`].
    pub inside: Option<usize>,
    /// What draws it, in [`Scene::parts`].
    pub parts: Range<usize>,
}

/// What a scene for paper keeps besides what it draws.
#[derive(Clone, Debug, Default)]
pub(crate) struct Paper {
    tags: Vec<Tagged>,
    /// The tagged parts being drawn, innermost last.
    open: Vec<usize>,
}

/// The letters a run's glyphs stand for.
#[derive(Clone, Debug)]
pub(crate) struct Letters {
    pub(crate) text: Arc<str>,
    /// The bytes of `text` each glyph stands for: glyphs that are one
    /// letter together have the same.
    pub(crate) of: Arc<[Range<usize>]>,
}

/// A run as it was given, before the way to the device.
#[derive(Debug)]
pub(crate) struct Spelled {
    pub(crate) letters: Option<Letters>,
    pub(crate) size: f32,
    pub(crate) glyphs: Arc<[Glyph]>,
    /// From the run's own space to device pixels.
    pub(crate) space: Transform,
    /// Whether the renderer can draw the run from its cached glyphs.
    pub(crate) straight: bool,
}

/// One thing a scene draws, in device pixels.
#[derive(Debug)]
pub enum Part<'a> {
    /// An outline, filled.
    Fill(Filled<'a>),
    /// Glyphs of one font.
    Glyphs(Glyphs<'a>),
    /// The shadow of an outline, which only [`Scene::piece`] draws.
    Shadow,
    /// What is made of pixels, as a sprite is and what a game's loop drew
    /// last, which only [`Scene::piece`] draws.
    Picture,
    /// The start of a group that shows only inside an outline.
    Clip(Outline<'a>),
    /// The start of a group that is composited as one.
    Layer {
        /// How much of it shows, from 0 to 1.
        opacity: f32,
        /// How it blends with what is under it.
        blend: BlendMode,
        /// What lets it through: as much as the fill is opaque.
        mask: Option<Filled<'a>>,
    },
    /// The start of a group that is blurred, which only [`Scene::piece`]
    /// draws. The number is the index of its end.
    Blur(usize),
    /// The start of a group moved by whole pixels, right and down.
    Moved(i32, i32),
    /// The end of the group begun last.
    End,
}

/// An outline and what fills it.
#[derive(Clone, Copy, Debug)]
pub struct Filled<'a> {
    fill: &'a Fill,
}

/// An outline, in device pixels.
#[derive(Clone, Copy, Debug)]
pub struct Outline<'a> {
    geometry: &'a Geometry,
}

/// A step of an outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Begins a stretch at a point.
    Move(Point),
    /// A line to a point.
    Line(Point),
    /// A quadratic curve by a handle to a point.
    Quad(Point, Point),
    /// A cubic curve by two handles to a point.
    Cubic(Point, Point, Point),
    /// Closes the stretch.
    Close,
}

/// What fills an outline.
#[derive(Debug)]
pub enum Ink<'a> {
    /// A color: sRGB and its opacity, from 0 to 1.
    Color([f32; 4]),
    /// A gradient.
    Gradient(Shading),
    /// A picture's pixels, premultiplied sRGB from the top row down, and
    /// the way from them to the device.
    Picture {
        /// The pixels.
        pixels: Pixels<'a>,
        /// From the picture's pixels to the device's.
        space: Transform,
    },
}

/// The pixels of a picture a scene draws.
#[derive(Clone, Copy, Debug)]
pub struct Pixels<'a> {
    pixmap: &'a Arc<Pixmap>,
}

/// A gradient's line or circle, its colors and where it lies.
#[derive(Clone, Debug)]
pub struct Shading {
    /// Whether it goes out from `from`, `to` being on its circle, and not
    /// along the line between them.
    pub radial: bool,
    /// Where it begins, in its own space.
    pub from: Point,
    /// Where it ends.
    pub to: Point,
    /// Its colors, sRGB and opacity, to be blended as they are.
    pub stops: Vec<(f32, [f32; 4])>,
    /// From its own space to the device's.
    pub space: Transform,
}

/// Glyphs a scene draws.
#[derive(Clone, Copy, Debug)]
pub struct Glyphs<'a> {
    run: &'a Run,
}

impl Scene {
    /// An empty scene for paper at `scale` device pixels a point, which
    /// keeps the letters of its glyphs and its tags.
    #[must_use]
    pub fn for_paper(scale: f64) -> Scene {
        let mut scene = Scene::new(scale);
        scene.paper = Some(Box::default());
        scene
    }

    /// The parts that were told what they are, each after what it lies in.
    /// A scene for a window has none.
    #[must_use]
    pub fn tags(&self) -> &[Tagged] {
        self.paper.as_ref().map_or(&[], |paper| &paper.tags)
    }

    /// What it draws, in order, each group between its start and its end.
    pub fn parts(&self) -> impl ExactSizeIterator<Item = Part<'_>> {
        self.items().iter().map(|item| match item {
            Item::Fill(fill, _) => Part::Fill(Filled { fill }),
            Item::Glyphs(run, _) => Part::Glyphs(Glyphs { run }),
            Item::Shadow(..) => Part::Shadow,
            Item::Sprite(..) | Item::Live(..) => Part::Picture,
            Item::Begin(Group { kind, end, .. }) => match kind {
                GroupKind::Clip(geometry) => Part::Clip(Outline { geometry }),
                GroupKind::Layer { opacity, blend, mask } => Part::Layer {
                    opacity: *opacity,
                    blend: *blend,
                    mask: mask.as_ref().map(|fill| Filled { fill }),
                },
                GroupKind::Blur { .. } => Part::Blur(*end),
                GroupKind::Moved { by: (x, y) } => Part::Moved(*x, *y),
                GroupKind::Part { .. } => Part::Moved(0, 0),
            },
            Item::End => Part::End,
        })
    }

    /// A scene of the part at `index` alone, and the group it begins if it
    /// begins one, with the place it has in this scene in device pixels:
    /// for a shadow or a blur, which a page holds as a picture.
    #[must_use]
    pub fn piece(&self, index: usize) -> (Scene, Rect) {
        let item = &self.items()[index];
        let bounds = item.bounds();
        let end = if let Item::Begin(group) = item { group.end } else { index };
        let mut scene = Scene::new(self.scale());
        let begins_at = |item: &Item| match item {
            Item::Begin(group) => Item::Begin(Group { end: group.end - index, ..group.clone() }),
            Item::Glyphs(run, bounds) => match run.outlined() {
                Some(outline) => Item::Fill(outline, *bounds),
                None => item.clone(),
            },
            item => item.clone(),
        };
        let items: Vec<Item> = self.items()[index..=end].iter().map(begins_at).collect();
        scene.again(&items, (-bounds.x0, -bounds.y0));
        let place = Rect::new(
            Point::new(bounds.x0.into(), bounds.y0.into()),
            Size::new(bounds.width().into(), bounds.height().into()),
        );
        (scene, place)
    }

    /// Notes that the items from `begin` on draw nothing and are gone.
    pub(crate) fn untag_from(&mut self, begin: usize) {
        let Some(paper) = &mut self.paper else { return };
        for tagged in paper.tags.iter_mut().rev().take_while(|tagged| tagged.parts.start >= begin) {
            tagged.parts = begin..begin;
        }
    }
}

impl Painter<'_> {
    /// Whether it draws for paper, so that a text says what its glyphs
    /// stand for ([`crate::glyph::GlyphRun::standing_for`]).
    #[must_use]
    pub fn for_paper(&self) -> bool {
        self.scene.paper.is_some()
    }

    /// Calls `f` to draw a part of a page that is `tag`, for who has the
    /// page read aloud. A part that goes on over the edge of a page has the
    /// same `key` on both. In a window it only calls `f`.
    pub fn tagged(&mut self, tag: Tag, key: Option<u64>, f: impl FnOnce(&mut Painter<'_>)) {
        let start = self.scene.drawn();
        let Some(paper) = &mut self.scene.paper else {
            f(self);
            return;
        };
        let at = paper.tags.len();
        let inside = paper.open.last().copied();
        paper.tags.push(Tagged { tag, key, inside, parts: start..start });
        paper.open.push(at);
        f(self);
        let end = self.scene.drawn();
        if let Some(paper) = &mut self.scene.paper {
            paper.open.pop();
            paper.tags[at].parts.end = end.max(paper.tags[at].parts.start);
        }
    }
}

impl Run {
    /// Its glyphs as one outline, where the renderer has none cached for
    /// how it lies.
    fn outlined(&self) -> Option<Fill> {
        let spelled = self.spelled.as_ref().filter(|spelled| !spelled.straight)?;
        let mut path = BezPath::new();
        let space = affine(&spelled.space);
        for glyph in spelled.glyphs.iter() {
            let outline = outline_path(&self.font, glyph.id, spelled.size, &self.coords);
            let at = Affine::translate((f64::from(glyph.x), f64::from(glyph.y)));
            path.extend(outline.into_iter().flat_map(|outline| (space * at * outline).into_iter()));
        }
        Some(Fill {
            geometry: Geometry::Path(Arc::new(path)),
            rule: FillRule::NonZero,
            brush: Brush::Solid(self.color),
        })
    }
}

impl<'a> Filled<'a> {
    /// The outline.
    #[must_use]
    pub fn outline(&self) -> Outline<'a> {
        Outline { geometry: &self.fill.geometry }
    }

    /// Whether a point inside two stretches of the outline is outside it,
    /// as a stroke's band is made.
    #[must_use]
    pub fn even_odd(&self) -> bool {
        self.fill.rule == FillRule::EvenOdd
    }

    /// What fills it.
    ///
    /// # Panics
    ///
    /// Never: the painter makes no gradient that sweeps, and no picture that
    /// is not pixels.
    #[must_use]
    pub fn ink(&self) -> Ink<'a> {
        match &self.fill.brush {
            Brush::Solid(color) => Ink::Color(color.components),
            Brush::Gradient(gradient, space) => Ink::Gradient(shading(gradient, space)),
            Brush::Image(image, space) => {
                let ImageSource::Pixmap(pixmap) = &image.image else {
                    unreachable!("the painter gives a picture's pixels")
                };
                Ink::Picture { pixels: Pixels { pixmap }, space: Transform::new_of(*space) }
            }
        }
    }
}

impl Outline<'_> {
    /// The rectangle it is, if it is one that stands straight.
    #[must_use]
    pub fn rect(&self) -> Option<Rect> {
        let Geometry::Rect(rect) = self.geometry else { return None };
        let rect = rect.abs();
        Some(Rect::from_points(Point::new(rect.x0, rect.y0), Point::new(rect.x1, rect.y1)))
    }

    /// Calls `each` with every step of it.
    pub fn steps(&self, mut each: impl FnMut(Step)) {
        let point = |point: vello_common::kurbo::Point| Point::new(point.x, point.y);
        let mut step = |element: PathEl| {
            each(match element {
                PathEl::MoveTo(to) => Step::Move(point(to)),
                PathEl::LineTo(to) => Step::Line(point(to)),
                PathEl::QuadTo(by, to) => Step::Quad(point(by), point(to)),
                PathEl::CurveTo(one, two, to) => Step::Cubic(point(one), point(two), point(to)),
                PathEl::ClosePath => Step::Close,
            });
        };
        match self.geometry {
            Geometry::Rect(rect) => rect.path_elements(0.1).for_each(&mut step),
            Geometry::Path(path) => path.elements().iter().copied().for_each(&mut step),
        }
    }
}

impl<'a> Pixels<'a> {
    /// The width, in pixels.
    #[must_use]
    pub fn width(&self) -> u16 {
        self.pixmap.width()
    }

    /// The height, in pixels.
    #[must_use]
    pub fn height(&self) -> u16 {
        self.pixmap.height()
    }

    /// RGBA, sRGB premultiplied by its opacity, from the top row down.
    #[must_use]
    pub fn rgba(&self) -> &'a [u8] {
        self.pixmap.data_as_u8_slice()
    }

    /// A clone of them that costs nothing and can be kept, to tell later
    /// whether others are the same.
    #[must_use]
    pub fn kept(&self) -> KeptPixels {
        KeptPixels { pixmap: Arc::clone(self.pixmap) }
    }
}

/// The pixels of a picture that was drawn, kept to know them again.
#[derive(Clone, Debug)]
pub struct KeptPixels {
    pixmap: Arc<Pixmap>,
}

impl KeptPixels {
    /// Whether `pixels` are these, and not only alike.
    #[must_use]
    pub fn are(&self, pixels: &Pixels<'_>) -> bool {
        Arc::ptr_eq(&self.pixmap, pixels.pixmap)
    }
}

impl<'a> Glyphs<'a> {
    /// The font.
    #[must_use]
    pub fn font(&self) -> &'a Font {
        &self.run.font
    }

    /// Where the font's variation stands: a normalized coordinate for each
    /// of its axes, as F2Dot14 bits, or none at its default.
    #[must_use]
    pub fn coords(&self) -> &'a [i16] {
        &self.run.coords
    }

    /// The color: sRGB and its opacity, from 0 to 1.
    #[must_use]
    pub fn color(&self) -> [f32; 4] {
        self.run.color.components
    }

    /// Whether a glyph of them is painted in colors of its own.
    #[must_use]
    pub fn in_colors(&self) -> bool {
        self.run.glyphs.iter().any(|glyph| self.run.font.in_colors(glyph.id))
    }

    /// How large they are, in units an em of [`space`](Self::space).
    #[must_use]
    pub fn size(&self) -> f32 {
        self.run.spelled.as_ref().map_or(self.run.size, |spelled| spelled.size)
    }

    /// The glyphs, each where it begins on its baseline in
    /// [`space`](Self::space).
    #[must_use]
    pub fn glyphs(&self) -> &'a [Glyph] {
        self.run.spelled.as_ref().map_or(&self.run.glyphs, |spelled| &spelled.glyphs)
    }

    /// From where the glyphs are placed to device pixels.
    #[must_use]
    pub fn space(&self) -> Transform {
        self.run.spelled.as_ref().map_or_else(Transform::identity, |spelled| spelled.space)
    }

    /// The text they are of, and the bytes of it each glyph stands for.
    #[must_use]
    pub fn letters(&self) -> Option<(&'a str, &'a [Range<usize>])> {
        let letters = self.run.spelled.as_ref()?.letters.as_ref()?;
        Some((&letters.text, &letters.of))
    }
}

/// A gradient of the painter's, as its line or circle and its colors.
fn shading(gradient: &peniko::Gradient, space: &Affine) -> Shading {
    let point = |point: vello_common::kurbo::Point| Point::new(point.x, point.y);
    let (radial, from, to) = match gradient.kind {
        GradientKind::Linear(line) => (false, point(line.start), point(line.end)),
        GradientKind::Radial(circle) => {
            let center = point(circle.end_center);
            (true, center, Point::new(center.x + f64::from(circle.end_radius), center.y))
        }
        GradientKind::Sweep(_) => unreachable!("the painter makes no gradient that sweeps"),
    };
    let stops = gradient.stops.iter().map(|stop| {
        let color: AlphaColor<Srgb> = stop.color.to_alpha_color();
        (stop.offset, color.components)
    });
    Shading { radial, from, to, stops: stops.collect(), space: Transform::new_of(*space) }
}

/// `transform` in the renderer's terms.
fn affine(transform: &Transform) -> Affine {
    transform.to_kurbo()
}

#[cfg(test)]
mod tests;
