// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system icon set (section 15.5 of the DukUI design): its index, and
//! each icon's SVG file read into the shapes and paints the painter draws.
//!
//! The set is a folder with one SVG file for each icon and an `index.toml`
//! that lists them, installed at `/system/resources/icons`
//! ([`SYSTEM_ICONS`]) and kept in this crate's `icons` folder, which
//! `extract-icons.py` writes. An [`IconSet`] reads the index when it is
//! opened, and an [`Icon`] reads and parses its file the first time it is
//! drawn, so a program pays for the icons it shows. A file that does not
//! parse draws nothing; [`Icon::check`] says why.
//!
//! The files use the part of SVG the sprite needs: paths, rectangles,
//! circles, ellipses, groups, transforms, solid colors, linear and radial
//! gradients, strokes with dashes, and opacity. usvg reads them and turns
//! each shape into a path, so what is drawn here is paths, fills and
//! strokes. A file that uses anything else (a clip path, a mask, a filter,
//! a pattern, an image, text, a blend mode, the even-odd fill rule) is
//! refused by [`Icon::check`], which the set's test runs on every icon.
//!
//! The index is read as the lines `extract-icons.py` writes: `[[icon]]`
//! starts an entry, and `name`, `size` and `mirrors` are read from lines
//! of `key = value`. The other keys (`shows`, `keywords`) are for people
//! and tools that search the set.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path as FilePath, PathBuf};
use std::sync::OnceLock;

use usvg::tiny_skia_path::PathSegment;

use crate::color::{Color, ColorSpace};
use crate::geometry::{Path, Point, Transform, Vector};
use crate::gradient::Gradient;
use crate::painter::{Paint, Painter};
use crate::stroke::{Cap, Expanded, Join, StrokeStyle};

/// Where the system's icon set is installed.
pub const SYSTEM_ICONS: &str = "/system/resources/icons";

/// The folder of the tests' set, in this crate's sources.
#[cfg(any(test, feature = "testing"))]
const TESTS_ICONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/icons");

/// Why an icon set or an icon could not be read.
#[derive(Debug)]
pub enum IconError {
    /// A file could not be read.
    Read {
        /// The file.
        path: PathBuf,
        /// What the system said.
        source: std::io::Error,
    },
    /// The index has a line that cannot be read, or an entry that lacks
    /// its name or size.
    Index {
        /// The index file.
        path: PathBuf,
        /// The line, counted from 1.
        line: usize,
        /// What is wrong with it.
        reason: String,
    },
    /// An icon's file is not an SVG that this reader draws.
    Drawing {
        /// The icon's name.
        name: String,
        /// What is wrong with it.
        reason: String,
    },
}

impl fmt::Display for IconError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Index { path, line, reason } => {
                write!(f, "{}, line {line}: {reason}", path.display())
            }
            Self::Drawing { name, reason } => write!(f, "the icon {name}: {reason}"),
        }
    }
}

impl std::error::Error for IconError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// A set of icons by name.
#[derive(Debug)]
pub struct IconSet {
    directory: PathBuf,
    icons: BTreeMap<String, Icon>,
}

impl IconSet {
    /// The system's set, read from the index at
    /// `/system/resources/icons/index.toml`.
    ///
    /// # Errors
    ///
    /// When the index is missing or cannot be read.
    pub fn system() -> Result<IconSet, IconError> {
        IconSet::open(SYSTEM_ICONS)
    }

    /// The set in this crate's `icons` folder, which tests draw from. The
    /// code names the folder of the checkout, so only tests have it: a
    /// program built with it differs by where it was built (ADR 0535).
    ///
    /// # Panics
    ///
    /// When the folder's index cannot be read, which the set's own test
    /// reports.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn for_tests() -> IconSet {
        IconSet::open(TESTS_ICONS).unwrap_or_else(|why| panic!("{why}"))
    }

    /// The folder of [`IconSet::for_tests`], or none on a machine that the
    /// program was not built on.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn tests_folder() -> Option<PathBuf> {
        let folder = PathBuf::from(TESTS_ICONS);
        folder.join("index.toml").is_file().then_some(folder)
    }

    /// The set in `directory`, from its `index.toml`.
    ///
    /// # Errors
    ///
    /// When the index is missing or cannot be read.
    pub fn open(directory: impl Into<PathBuf>) -> Result<IconSet, IconError> {
        let directory = directory.into();
        let index = directory.join("index.toml");
        let text = std::fs::read_to_string(&index)
            .map_err(|source| IconError::Read { path: index.clone(), source })?;
        let mut icons = BTreeMap::new();
        for entry in read_index(&text, &index)? {
            let file = directory.join(format!("{}.svg", entry.name));
            let icon = Icon {
                name: entry.name.clone(),
                size: entry.size,
                mirrors: entry.mirrors,
                file,
                drawing: OnceLock::new(),
            };
            icons.insert(entry.name, icon);
        }
        Ok(IconSet { directory, icons })
    }

    /// A set with no icons, for a machine that has none installed. It
    /// remembers `directory` so a message about a missing icon can say
    /// where the set should be.
    #[must_use]
    pub fn empty(directory: impl Into<PathBuf>) -> IconSet {
        IconSet { directory: directory.into(), icons: BTreeMap::new() }
    }

    /// The icon called `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Icon> {
        self.icons.get(name)
    }

    /// The folder the set is read from.
    #[must_use]
    pub fn directory(&self) -> &FilePath {
        &self.directory
    }

    /// The icons, in the order of their names.
    pub fn icons(&self) -> impl Iterator<Item = &Icon> {
        self.icons.values()
    }
}

/// One icon: its name, the size it is drawn for, and its drawing.
#[derive(Debug)]
pub struct Icon {
    name: String,
    size: u32,
    mirrors: bool,
    file: PathBuf,
    drawing: OnceLock<Result<Drawing, IconError>>,
}

impl Icon {
    /// The name in the index.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The side in pixels of the square the icon is drawn in, and the size
    /// it is drawn for. It is drawn smaller or larger by scaling.
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// Whether the icon points, and so is drawn flipped from left to right
    /// in a right-to-left window.
    #[must_use]
    pub const fn mirrors(&self) -> bool {
        self.mirrors
    }

    /// Reads and parses the icon's file now, if it has not been, and says
    /// whether it can be drawn.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, is not an SVG, uses what this reader
    /// does not draw, or is drawn for another size than the index says.
    pub fn check(&self) -> Result<(), &IconError> {
        self.drawing().map(|_| ())
    }

    fn drawing(&self) -> Result<&Drawing, &IconError> {
        self.drawing.get_or_init(|| self.read()).as_ref()
    }

    fn read(&self) -> Result<Drawing, IconError> {
        let bytes = std::fs::read(&self.file)
            .map_err(|source| IconError::Read { path: self.file.clone(), source })?;
        let refused = |reason: String| IconError::Drawing { name: self.name.clone(), reason };
        let tree = usvg::Tree::from_data(&bytes, &usvg::Options::default())
            .map_err(|why| refused(why.to_string()))?;
        let size = f64::from(self.size);
        let drawn = tree.size();
        if f64::from(drawn.width()) != size || f64::from(drawn.height()) != size {
            return Err(refused(format!(
                "is {} by {}, and the index says {} by {}",
                drawn.width(),
                drawn.height(),
                self.size,
                self.size
            )));
        }
        Ok(Drawing { size, root: Group::read(tree.root()).map_err(refused)? })
    }
}

impl Painter<'_> {
    /// Draws `icon` as large as fits `rect`, in the middle of it.
    pub fn icon(&mut self, icon: &Icon, rect: crate::geometry::Rect) {
        self.draw_icon(icon, rect, false, None);
    }

    /// Draws `icon` as [`Painter::icon`] does, flipped from left to right
    /// about the middle of `rect`, for an icon that points in a right-to-left
    /// window ([`Icon::mirrors`]).
    pub fn icon_mirrored(&mut self, icon: &Icon, rect: crate::geometry::Rect) {
        self.draw_icon(icon, rect, true, None);
    }

    /// Draws `icon` as [`Painter::icon`] does, or `mirrored` as
    /// [`Painter::icon_mirrored`] does, with every shape in `ink`, as a
    /// symbol in a color of the person's data is drawn.
    pub fn icon_in(
        &mut self,
        icon: &Icon,
        rect: crate::geometry::Rect,
        ink: Color,
        mirrored: bool,
    ) {
        self.draw_icon(icon, rect, mirrored, Some(ink));
    }

    fn draw_icon(
        &mut self,
        icon: &Icon,
        rect: crate::geometry::Rect,
        mirrored: bool,
        ink: Option<Color>,
    ) {
        let Ok(drawing) = icon.drawing() else { return };
        let side = rect.width().min(rect.height());
        if !(side > 0.0 && side.is_finite()) {
            return;
        }
        let corner = Vector::new(
            rect.left() + (rect.width() - side) / 2.0,
            rect.top() + (rect.height() - side) / 2.0,
        );
        let flip = if mirrored {
            Transform::new(-1.0, 0.0, 0.0, 1.0, drawing.size, 0.0)
        } else {
            Transform::identity()
        };
        let place =
            flip.then(&Transform::scale(side / drawing.size)).then(&Transform::translate(corner));
        self.transform(place, |painter| drawing.root.draw(painter, ink));
    }
}

/// An index entry.
struct Entry {
    name: String,
    size: u32,
    mirrors: bool,
}

fn read_index(text: &str, path: &FilePath) -> Result<Vec<Entry>, IconError> {
    let wrong = |line: usize, reason: &str| IconError::Index {
        path: path.to_path_buf(),
        line,
        reason: reason.to_owned(),
    };
    let mut entries = Vec::new();
    // The entry being read, and the line it starts on.
    let mut current: Option<(usize, Option<String>, Option<u32>, bool)> = None;
    let mut finish = |current: Option<(usize, Option<String>, Option<u32>, bool)>| {
        let Some((line, name, size, mirrors)) = current else { return Ok(()) };
        let name = name.ok_or_else(|| wrong(line, "an icon has no name"))?;
        let size = size.ok_or_else(|| wrong(line, "an icon has no size"))?;
        if entries.iter().any(|known: &Entry| known.name == name) {
            return Err(wrong(line, "two icons have one name"));
        }
        entries.push(Entry { name, size, mirrors });
        Ok(())
    };
    for (number, line) in text.lines().enumerate().map(|(at, line)| (at + 1, line.trim())) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[icon]]" {
            finish(current.take())?;
            current = Some((number, None, None, false));
            continue;
        }
        let Some((_, name, size, mirrors)) = current.as_mut() else {
            return Err(wrong(number, "a line comes before the first [[icon]]"));
        };
        let Some((key, value)) = line.split_once('=') else {
            return Err(wrong(number, "a line is not `key = value`"));
        };
        let value = value.trim();
        match key.trim() {
            "name" => {
                let quoted = value.strip_prefix('"').and_then(|rest| rest.strip_suffix('"'));
                *name =
                    Some(quoted.ok_or_else(|| wrong(number, "a name is not in quotes"))?.into());
            }
            "size" => {
                *size = Some(value.parse().map_err(|_| wrong(number, "a size is not a number"))?);
            }
            "mirrors" => {
                *mirrors = value
                    .parse()
                    .map_err(|_| wrong(number, "mirrors is neither true nor false"))?;
            }
            _ => {}
        }
    }
    finish(current.take())?;
    Ok(entries)
}

/// An icon's shapes, in the units of its square.
#[derive(Debug)]
struct Drawing {
    size: f64,
    root: Group,
}

#[derive(Debug)]
struct Group {
    transform: Transform,
    opacity: f32,
    children: Vec<Item>,
}

#[derive(Debug)]
enum Item {
    Group(Group),
    Shape(Box<Shape>),
}

#[derive(Debug)]
struct Shape {
    path: Path,
    fill: Option<Fill>,
    stroke: Option<Stroke>,
    stroke_first: bool,
}

#[derive(Debug)]
enum Fill {
    Solid(Color),
    /// A gradient drawn in its own space: SVG's gradients are laid out
    /// about the shape they paint, and a transform of that space can
    /// stretch a circle into an ellipse, which the painter's gradients
    /// cannot. The shape is drawn in the gradient's space too, mapped there
    /// by the inverse of `space`, so it lands where it was.
    Gradient {
        gradient: Gradient,
        space: Transform,
        shape: Path,
    },
}

#[derive(Debug)]
struct Stroke {
    style: StrokeStyle,
    paint: Paint,
    expanded: Expanded,
}

impl Group {
    fn read(source: &usvg::Group) -> Result<Group, String> {
        if source.clip_path().is_some() || source.mask().is_some() || !source.filters().is_empty() {
            return Err("uses a clip path, a mask or a filter".into());
        }
        if source.blend_mode() != usvg::BlendMode::Normal {
            return Err("uses a blend mode".into());
        }
        let mut children = Vec::new();
        for node in source.children() {
            match node {
                usvg::Node::Group(group) => children.push(Item::Group(Group::read(group)?)),
                usvg::Node::Path(path) => {
                    if let Some(shape) = Shape::read(path)? {
                        children.push(Item::Shape(Box::new(shape)));
                    }
                }
                usvg::Node::Image(_) => return Err("holds an image".into()),
                usvg::Node::Text(_) => return Err("holds text, which is outlined".into()),
            }
        }
        Ok(Group {
            transform: transform(source.transform()),
            opacity: source.opacity().get(),
            children,
        })
    }

    fn draw(&self, painter: &mut Painter<'_>, ink: Option<Color>) {
        painter.transform(self.transform, |painter| {
            painter.opacity(self.opacity, |painter| {
                for item in &self.children {
                    match item {
                        Item::Group(group) => group.draw(painter, ink),
                        Item::Shape(shape) => shape.draw(painter, ink),
                    }
                }
            });
        });
    }
}

impl Shape {
    fn read(source: &usvg::Path) -> Result<Option<Shape>, String> {
        if !source.is_visible() {
            return Ok(None);
        }
        let path = path(source.data(), None);
        let fill = source.fill().map(|fill| Fill::read(fill, source.data())).transpose()?;
        let stroke = source.stroke().map(Stroke::read).transpose()?;
        Ok(Some(Shape {
            path,
            fill,
            stroke,
            stroke_first: source.paint_order() == usvg::PaintOrder::StrokeAndFill,
        }))
    }

    fn draw(&self, painter: &mut Painter<'_>, ink: Option<Color>) {
        if self.stroke_first {
            self.draw_stroke(painter, ink);
            self.draw_fill(painter, ink);
        } else {
            self.draw_fill(painter, ink);
            self.draw_stroke(painter, ink);
        }
    }

    fn draw_fill(&self, painter: &mut Painter<'_>, ink: Option<Color>) {
        if let Some(ink) = ink.filter(|_| self.fill.is_some()) {
            painter.fill(&self.path, ink);
            return;
        }
        match &self.fill {
            Some(Fill::Solid(color)) => painter.fill(&self.path, *color),
            Some(Fill::Gradient { gradient, space, shape }) => {
                painter.transform(*space, |painter| painter.fill(shape, gradient.clone()));
            }
            None => {}
        }
    }

    fn draw_stroke(&self, painter: &mut Painter<'_>, ink: Option<Color>) {
        if let Some(stroke) = &self.stroke {
            let paint = ink.map_or_else(|| stroke.paint.clone(), Paint::from);
            painter.stroke_kept(&self.path, paint, &stroke.style, Some(&stroke.expanded));
        }
    }
}

impl Fill {
    fn read(source: &usvg::Fill, data: &usvg::tiny_skia_path::Path) -> Result<Fill, String> {
        if source.rule() != usvg::FillRule::NonZero {
            return Err("uses the even-odd fill rule".into());
        }
        let opacity = source.opacity().get();
        match source.paint() {
            usvg::Paint::Color(color) => Ok(Fill::Solid(solid(*color, opacity))),
            paint => {
                let parsed = Parsed::read(paint, opacity)?;
                // A transform that flattens the plane has nothing to paint.
                let back =
                    parsed.space.inverse().ok_or("has a gradient that flattens the shape")?;
                Ok(Fill::Gradient {
                    gradient: parsed.in_own_space(),
                    space: parsed.space,
                    shape: path(data, Some(back)),
                })
            }
        }
    }
}

impl Stroke {
    fn read(source: &usvg::Stroke) -> Result<Stroke, String> {
        let opacity = source.opacity().get();
        let paint = match source.paint() {
            usvg::Paint::Color(color) => Paint::Color(solid(*color, opacity)),
            other => Paint::Gradient(Parsed::read(other, opacity)?.in_shape_space()?),
        };
        let cap = match source.linecap() {
            usvg::LineCap::Butt => Cap::Butt,
            usvg::LineCap::Round => Cap::Round,
            usvg::LineCap::Square => Cap::Square,
        };
        // The clipped miter of SVG 2 is drawn as the plain miter.
        let join = match source.linejoin() {
            usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => Join::Miter,
            usvg::LineJoin::Round => Join::Round,
            usvg::LineJoin::Bevel => Join::Bevel,
        };
        let mut style = StrokeStyle::new(f64::from(source.width().get()))
            .cap(cap)
            .join(join)
            .miter_limit(f64::from(source.miterlimit().get()));
        if let Some(dashes) = source.dasharray() {
            let dashes: Vec<f64> = dashes.iter().copied().map(f64::from).collect();
            style = style.dashes(&dashes).dash_offset(f64::from(source.dashoffset()));
        }
        Ok(Stroke { style, paint, expanded: Expanded::default() })
    }
}

fn solid(color: usvg::Color, opacity: f32) -> Color {
    Color::rgb8(color.red, color.green, color.blue).with_alpha(opacity)
}

fn transform(source: usvg::Transform) -> Transform {
    Transform::new(
        f64::from(source.sx),
        f64::from(source.ky),
        f64::from(source.kx),
        f64::from(source.sy),
        f64::from(source.tx),
        f64::from(source.ty),
    )
}

/// A path of usvg's as the painter's, each point moved by `by` if given.
fn path(source: &usvg::tiny_skia_path::Path, by: Option<Transform>) -> Path {
    let point = |p: usvg::tiny_skia_path::Point| {
        let at = Point::new(f64::from(p.x), f64::from(p.y));
        by.map_or(at, |by| by.apply(at))
    };
    let mut out = Path::new();
    for segment in source.segments() {
        match segment {
            PathSegment::MoveTo(to) => out.move_to(point(to)),
            PathSegment::LineTo(to) => out.line_to(point(to)),
            PathSegment::QuadTo(control, to) => out.quad_to(point(control), point(to)),
            PathSegment::CubicTo(one, two, to) => out.cubic_to(point(one), point(two), point(to)),
            PathSegment::Close => out.close(),
        }
    }
    out
}

/// A gradient paint of SVG's, as laid out in the gradient's own space.
struct Parsed {
    from: Point,
    to: Point,
    /// Zero for a linear gradient, the radius for a radial one.
    radius: f64,
    stops: Vec<(f64, Color)>,
    /// The transform from the gradient's space to the shape's.
    space: Transform,
}

impl Parsed {
    fn read(paint: &usvg::Paint, opacity: f32) -> Result<Parsed, String> {
        let stops = |base: &usvg::BaseGradient| -> Vec<(f64, Color)> {
            base.stops()
                .iter()
                .map(|stop| {
                    let alpha = stop.opacity().get() * opacity;
                    (f64::from(stop.offset().get()), solid(stop.color(), alpha))
                })
                .collect()
        };
        let point = |x: f32, y: f32| Point::new(f64::from(x), f64::from(y));
        match paint {
            usvg::Paint::LinearGradient(linear) => Ok(Parsed {
                from: point(linear.x1(), linear.y1()),
                to: point(linear.x2(), linear.y2()),
                radius: 0.0,
                stops: stops(linear),
                space: transform(linear.transform()),
            }),
            usvg::Paint::RadialGradient(radial) => Ok(Parsed {
                from: point(radial.cx(), radial.cy()),
                to: point(radial.cx(), radial.cy()),
                radius: f64::from(radial.r().get()),
                stops: stops(radial),
                space: transform(radial.transform()),
            }),
            usvg::Paint::Pattern(_) => Err("paints with a pattern".into()),
            usvg::Paint::Color(_) => Err("has a color where a gradient is wanted".into()),
        }
    }

    /// The gradient in its own space. The colors blend in sRGB's encoded
    /// values, as SVG's do.
    fn in_own_space(&self) -> Gradient {
        let gradient = if self.radius > 0.0 {
            Gradient::radial(self.from, self.radius, &self.stops)
        } else {
            Gradient::linear(self.from, self.to, &self.stops)
        };
        gradient.interpolate(ColorSpace::Srgb)
    }

    /// The gradient laid out in the shape's space, for a stroke, whose width
    /// a transform of the gradient's space must not stretch.
    ///
    /// A linear gradient keeps its colors along parallel lines under any
    /// transform, so the line it runs along is found exactly: it starts
    /// where the transform puts the start, and ends one color step on in
    /// the direction the colors change in. A radial gradient is the circle
    /// of the same area, which is exact for a transform that scales evenly.
    fn in_shape_space(&self) -> Result<Gradient, String> {
        let flat = || "has a gradient that flattens the stroke".to_owned();
        let back = self.space.inverse().ok_or_else(flat)?;
        let center = self.space.apply(self.from);
        let gradient = if self.radius > 0.0 {
            let [a, b, c, d, ..] = self.space.to_kurbo().as_coeffs();
            Gradient::radial(center, self.radius * (a * d - b * c).abs().sqrt(), &self.stops)
        } else {
            let along = Vector::new(self.to.x - self.from.x, self.to.y - self.from.y);
            let reach = along.x * along.x + along.y * along.y;
            // The rate the colors change at in the shape's space, along
            // each axis: the transpose of the inverse takes `along` there.
            let [a, b, c, d, ..] = back.to_kurbo().as_coeffs();
            let rate = Vector::new(
                (a * along.x + b * along.y) / reach,
                (c * along.x + d * along.y) / reach,
            );
            let steepness = rate.x * rate.x + rate.y * rate.y;
            if !(steepness > 0.0 && steepness.is_finite()) {
                return Err(flat());
            }
            let end = Point::new(center.x + rate.x / steepness, center.y + rate.y / steepness);
            Gradient::linear(center, end, &self.stops)
        };
        Ok(gradient.interpolate(ColorSpace::Srgb))
    }
}

#[cfg(test)]
mod tests;
