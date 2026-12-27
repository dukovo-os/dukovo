// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A scene written to a page.
//!
//! PDF marks each stretch of a page with the part of the document's tree it
//! belongs to. A stretch may not reach over the edge of a clip or of a
//! group, and what a group holds that is composited as one has no
//! stretches of its own: it is one stretch, begun outside.

use dukui_render::geometry::{Point, Rect, Size, Transform, Vector};
use dukui_render::paper::{Filled, Glyphs, Ink, Outline, Part, Step};
use dukui_render::picture::Picture;
use dukui_render::scene::{BlendMode, Scene};
use dukui_render::tiles::{CallingThread, Pixels, Renderer};
use krilla::geom::{Path, PathBuilder};
use krilla::mask::{Mask, MaskType};
use krilla::paint::FillRule;
use krilla::surface::Surface;
use krilla::tagging::{Artifact, ArtifactType, ContentTag, SpanTag};

use crate::font::Fonts;
use crate::ink::{self, Pictures};
use crate::tags::{self, Owner, Tags};
use crate::{Placed, SOFT};

/// What the pages of a document share.
pub(crate) struct Kept<'d> {
    pub(crate) fonts: &'d mut Fonts,
    pub(crate) pictures: &'d mut Pictures,
    pub(crate) tags: &'d mut Tags,
}

/// Writes `placed` to `surface`.
pub(crate) fn scene(
    surface: &mut Surface<'_>,
    kept: &mut Kept<'_>,
    placed: &Placed<'_>,
    gray: bool,
) {
    let scene = placed.scene;
    let scale = placed.scale / scene.scale();
    let to_page =
        Transform::scale(scale).then(&Transform::translate(placed.at - Point::new(0.0, 0.0)));
    let Some(page) = rect(Rect::new(placed.at, placed.size * placed.scale)) else { return };
    surface.push_clip_path(&page, &FillRule::NonZero);
    let texts = scene.parts().enumerate();
    let texts: Vec<usize> =
        texts.filter(|(_, part)| matches!(part, Part::Glyphs(_))).map(|(at, _)| at).collect();
    let mut writer = Writer {
        surface: &mut *surface,
        kept,
        scene,
        tags: tags::Scene::new(scene),
        texts,
        to_page,
        gray,
        open: None,
        groups: Vec::new(),
        whole: 0,
    };
    writer.write();
    surface.pop();
}

/// A group that is open: how much krilla has to end with it, and whether it
/// is composited as one.
struct Open {
    pushed: usize,
    whole: bool,
    /// The way to the page around it, where it has another inside.
    around: Option<Transform>,
}

struct Writer<'w, 's, 'd, 'c> {
    surface: &'w mut Surface<'s>,
    kept: &'w mut Kept<'d>,
    scene: &'c Scene,
    tags: tags::Scene<'c>,
    /// Which of the scene's things are words.
    texts: Vec<usize>,
    /// From the scene's pixels to the sheet's points, the groups that move
    /// what they hold included. Numbers are taken through it here and
    /// rounded, not by the file, which would say each with more digits.
    to_page: Transform,
    gray: bool,
    /// Whose stretch is being written.
    open: Option<Owner>,
    groups: Vec<Open>,
    /// How many of the open groups are composited as one.
    whole: usize,
}

impl Writer<'_, '_, '_, '_> {
    fn write(&mut self) {
        let scene = self.scene;
        // Where a group ends that is drawn already, or that does not show.
        let mut past = 0;
        for (at, part) in scene.parts().enumerate() {
            if at < past {
                continue;
            }
            match part {
                Part::Fill(filled) => {
                    self.stretch(self.tags.owner(at, false));
                    self.fill(filled);
                }
                Part::Glyphs(glyphs) => {
                    let owner = self.tags.owner(at, true);
                    self.glyphs(at, owner, glyphs);
                    if let Some(first) = glyphs.glyphs().first() {
                        let top = Point::new(first.x.into(), (first.y - glyphs.size()).into());
                        let top = glyphs.space().then(&self.to_page).apply(top);
                        self.kept.tags.title(&self.tags, owner, glyphs, point(top));
                    }
                }
                Part::Shadow => {
                    self.stretch(self.tags.owner(at, false));
                    self.picture(at, self.soft());
                }
                Part::Picture => {
                    self.stretch(self.tags.owner(at, false));
                    self.picture(at, 1);
                }
                Part::Blur(end) => {
                    self.stretch(self.tags.owner_of_group(at, end, &self.texts));
                    self.picture(at, self.soft());
                    past = end + 1;
                }
                Part::Clip(outline) => {
                    let Some(path) = path(outline, &self.to_page) else {
                        past = self.end_of(at) + 1;
                        continue;
                    };
                    self.end_stretch();
                    self.surface.push_clip_path(&path, &FillRule::NonZero);
                    self.groups.push(Open { pushed: 1, whole: false, around: None });
                }
                Part::Moved(x, y) => {
                    let around = self.to_page;
                    let by = Vector::new(f64::from(x), f64::from(y));
                    self.to_page = Transform::translate(by).then(&around);
                    self.groups.push(Open { pushed: 0, whole: false, around: Some(around) });
                }
                Part::Layer { opacity, blend, mask } => {
                    if self.whole == 0 {
                        self.end_stretch();
                        self.stretch(self.tags.owner_of_group(at, self.end_of(at), &self.texts));
                    }
                    self.begin_layer(opacity, blend, mask);
                    self.whole += 1;
                }
                Part::End => {
                    let Some(group) = self.groups.pop() else { continue };
                    if let Some(around) = group.around {
                        self.to_page = around;
                    }
                    if !group.whole && group.pushed > 0 {
                        self.end_stretch();
                    }
                    for _ in 0..group.pushed {
                        self.surface.pop();
                    }
                    if group.whole {
                        self.whole -= 1;
                        self.end_stretch();
                    }
                }
            }
        }
        self.end_stretch();
    }

    /// Where the group begun at `from` ends.
    fn end_of(&self, from: usize) -> usize {
        let mut deep = 0;
        for (at, part) in self.scene.parts().enumerate().skip(from) {
            match part {
                Part::End => deep -= 1,
                Part::Clip(_) | Part::Layer { .. } | Part::Blur(_) | Part::Moved(..) => deep += 1,
                _ => {}
            }
            if deep == 0 {
                return at;
            }
        }
        self.scene.parts().len()
    }

    /// Has what is written next belong to `owner`.
    fn stretch(&mut self, owner: Owner) {
        if self.open != Some(owner) {
            self.begin_stretch(owner, None);
        }
    }

    /// Begins a stretch of `owner`, which stands for `words` where what it
    /// draws has none.
    fn begin_stretch(&mut self, owner: Owner, words: Option<&str>) {
        if self.whole > 0 {
            return;
        }
        self.end_stretch();
        let artifact = |kind| ContentTag::Artifact(Artifact::with_kind(kind));
        let tag = match owner {
            Owner::Decoration => artifact(ArtifactType::Other),
            Owner::Number => artifact(ArtifactType::PageNumber),
            owner if self.tags.figure(owner) => ContentTag::Other,
            Owner::Part(_) | Owner::Untold => {
                ContentTag::Span(SpanTag::empty().with_actual_text(words))
            }
        };
        let stretch = self.surface.start_tagged(tag);
        self.kept.tags.add(&mut self.tags, owner, stretch);
        self.open = Some(owner);
    }

    fn end_stretch(&mut self) {
        if self.whole == 0 && self.open.take().is_some() {
            self.surface.end_tagged();
        }
    }

    fn begin_layer(&mut self, opacity: f32, blend: BlendMode, mask: Option<Filled<'_>>) {
        let mut pushed = 1;
        if blend != BlendMode::Normal {
            self.surface.push_blend_mode(mode(blend));
            pushed += 1;
        }
        if opacity < 1.0 {
            self.surface.push_opacity(ink::fraction(opacity));
            pushed += 1;
        }
        match mask.map(|mask| self.mask(mask)) {
            Some(mask) => self.surface.push_mask(mask),
            None if opacity < 1.0 => pushed -= 1,
            None => self.surface.push_isolated(),
        }
        self.groups.push(Open { pushed, whole: true, around: None });
    }

    /// A mask that lets through as much as `filled` is opaque.
    fn mask(&mut self, filled: Filled<'_>) -> Mask {
        let mut stream = self.surface.stream_builder();
        let mut surface = stream.surface();
        fill(&mut surface, self.kept.pictures, filled, &self.to_page, self.gray);
        surface.finish();
        Mask::new(stream.finish(), MaskType::Alpha)
    }

    fn fill(&mut self, filled: Filled<'_>) {
        fill(self.surface, self.kept.pictures, filled, &self.to_page, self.gray);
    }

    fn glyphs(&mut self, at: usize, owner: Owner, glyphs: Glyphs<'_>) {
        // An emoji's colors are the font's own, so in gray it is a picture.
        let in_gray = self.gray && glyphs.in_colors();
        let font = if in_gray { None } else { self.kept.fonts.of(glyphs) };
        let (Some(font), Some(first)) = (font, glyphs.glyphs().first()) else {
            let words = glyphs.letters().and_then(|(text, of)| {
                let start = of.iter().map(|range| range.start).min()?;
                text.get(start..of.iter().map(|range| range.end).max()?)
            });
            self.begin_stretch(owner, words);
            self.picture(at, 1);
            self.end_stretch();
            return;
        };
        let (placed, font) = (font.place(glyphs), font.inner.clone());
        self.stretch(owner);
        let text = glyphs.letters().map_or("", |(text, _)| text);
        let space = glyphs.space().then(&self.to_page);
        self.surface.set_fill(Some(ink::solid(glyphs.color(), false, self.gray)));
        let start = Point::new(first.x.into(), first.y.into());
        if let Some(scale) = ink::scales(&space) {
            let start = point(space.apply(start));
            let size = rounded(f64::from(glyphs.size()) * scale);
            self.surface.draw_glyphs(start, &placed, font, text, size, false);
        } else {
            let start = krilla::geom::Point::from_xy(first.x, first.y);
            self.surface.push_transform(&ink::transform(&space));
            self.surface.draw_glyphs(start, &placed, font, text, glyphs.size(), false);
            self.surface.pop();
        }
    }

    /// How many pixels a side of the scene go into one of a soft picture.
    fn soft(&self) -> u32 {
        (self.scene.scale() * 72.0 / SOFT).round().max(1.0) as u32
    }

    /// Draws the thing at `at` as a picture, `by` pixels of the scene a side
    /// to one of the picture.
    fn picture(&mut self, at: usize, by: u32) {
        let (piece, place) = self.scene.piece(at);
        let sides =
            [place.width(), place.height()].map(|side| side.min(f64::from(u16::MAX)) as u16);
        let [width, height] = sides;
        let mut data = vec![0; usize::from(width) * usize::from(height) * 4];
        let Some(mut pixels) = Pixels::new(&mut data, width, height, usize::from(width) * 4) else {
            return;
        };
        Renderer::new().draw(&piece, &mut pixels, None, &CallingThread);
        let image = self.kept.pictures.drawn(&Picture { width, height, data }, by);
        let (across, down) = image.size();
        let size = Size::new(f64::from(across * by), f64::from(down * by));
        let Some(size) = ink::size(size) else { return };
        let place = Transform::translate(place.origin - Point::new(0.0, 0.0)).then(&self.to_page);
        self.surface.push_transform(&ink::transform(&place));
        self.surface.draw_image(image, size);
        self.surface.pop();
    }
}

fn fill(
    surface: &mut Surface<'_>,
    pictures: &mut Pictures,
    filled: Filled<'_>,
    to_page: &Transform,
    gray: bool,
) {
    let outline = filled.outline();
    let Some(path) = path(outline, to_page) else { return };
    let even_odd = filled.even_odd();
    let paint = match filled.ink() {
        Ink::Color(ink) => ink::solid(ink, even_odd, gray),
        Ink::Gradient(shading) => ink::gradient(&shading, to_page, even_odd, gray),
        Ink::Picture { pixels, space } => {
            let (width, height) = (pixels.width(), pixels.height());
            let on_page = space.then(to_page);
            let image = pictures.image(pixels, ink::shrunk(&on_page));
            let whole = Size::new(width.into(), height.into());
            let Some(size) = ink::size(whole) else { return };
            // A picture as its own rectangle needs no clip around it.
            let fits = outline.rect().zip(ink::lies(&space, width, height)).is_some_and(
                |(outline, lies)| {
                    (outline.left() - lies.left()).abs() < 1.0
                        && (outline.top() - lies.top()).abs() < 1.0
                        && (outline.right() - lies.right()).abs() < 1.0
                        && (outline.bottom() - lies.bottom()).abs() < 1.0
                },
            );
            let rule = if even_odd { FillRule::EvenOdd } else { FillRule::NonZero };
            if !fits {
                surface.push_clip_path(&path, &rule);
            }
            surface.push_transform(&ink::transform(&on_page));
            surface.draw_image(image, size);
            surface.pop();
            if !fits {
                surface.pop();
            }
            return;
        }
    };
    surface.set_fill(Some(paint));
    surface.draw_path(&path);
}

/// `rect` as a path, or none when it holds nothing.
fn rect(rect: Rect) -> Option<Path> {
    let [left, top, right, bottom] =
        [rect.left(), rect.top(), rect.right(), rect.bottom()].map(rounded);
    if right <= left || bottom <= top {
        return None;
    }
    let mut path = PathBuilder::new();
    path.push_rect(krilla::geom::Rect::from_ltrb(left, top, right, bottom)?);
    path.finish()
}

/// `number` to a thousandth of a point, which no printer shows.
fn rounded(number: f64) -> f32 {
    ((number * 1000.0).round() / 1000.0) as f32
}

fn point(at: Point) -> krilla::geom::Point {
    krilla::geom::Point::from_xy(rounded(at.x), rounded(at.y))
}

/// `outline` on the page, which `to_page` takes it to.
fn path(outline: Outline<'_>, to_page: &Transform) -> Option<Path> {
    if let Some(all) = outline.rect() {
        let end = Point::new(all.right(), all.bottom());
        return rect(Rect::from_points(to_page.apply(all.origin), to_page.apply(end)));
    }
    let mut path = PathBuilder::new();
    let at = |point: Point| {
        let at = to_page.apply(point);
        (rounded(at.x), rounded(at.y))
    };
    outline.steps(|step| match step {
        Step::Move(to) => {
            let (x, y) = at(to);
            path.move_to(x, y);
        }
        Step::Line(to) => {
            let (x, y) = at(to);
            path.line_to(x, y);
        }
        Step::Quad(by, to) => {
            let ((x1, y1), (x, y)) = (at(by), at(to));
            path.quad_to(x1, y1, x, y);
        }
        Step::Cubic(one, two, to) => {
            let ((x1, y1), (x2, y2), (x, y)) = (at(one), at(two), at(to));
            path.cubic_to(x1, y1, x2, y2, x, y);
        }
        Step::Close => path.close(),
    });
    path.finish()
}

/// `blend` in PDF's terms.
fn mode(blend: BlendMode) -> krilla::blend::BlendMode {
    use krilla::blend::BlendMode as Pdf;
    match blend {
        BlendMode::Multiply => Pdf::Multiply,
        BlendMode::Screen => Pdf::Screen,
        BlendMode::Overlay => Pdf::Overlay,
        BlendMode::Darken => Pdf::Darken,
        BlendMode::Lighten => Pdf::Lighten,
        BlendMode::ColorDodge => Pdf::ColorDodge,
        BlendMode::ColorBurn => Pdf::ColorBurn,
        BlendMode::SoftLight => Pdf::SoftLight,
        BlendMode::HardLight => Pdf::HardLight,
        BlendMode::Difference => Pdf::Difference,
        BlendMode::Exclusion => Pdf::Exclusion,
        BlendMode::Hue => Pdf::Hue,
        BlendMode::Saturation => Pdf::Saturation,
        BlendMode::Color => Pdf::Color,
        BlendMode::Luminosity => Pdf::Luminosity,
        _ => Pdf::Normal,
    }
}
