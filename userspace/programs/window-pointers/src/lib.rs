// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of the desktop's pointer (ADR 0877).
//!
//! A set of pointers is a folder: a drawing for each shape, as an SVG
//! file, and `pointers.toml`, which says which drawing is which shape
//! and where it points (windowd-pointers(5)). The set `dukovo` is built
//! in. A set of a person's own is laid over it shape by shape, so that
//! a set with three drawings changes three pointers, and a drawing that
//! cannot be used costs its own shape alone.
//!
//! A drawing is drawn anew at each size asked for, never magnified, in
//! the colour the person chose for the pointer: what a drawing marks as
//! its body and its edge takes that colour, and the rest keeps its own.

#![forbid(unsafe_code)]

use std::fmt;
use std::fs;
use std::io::Read as _;
use std::path::Path;

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Tree};
use serde::Deserialize;

/// The side of a drawing's view box: a drawing is 32 by 32 of its own
/// units, whatever the size it is drawn at.
pub const VIEW: u32 = 32;

/// The smallest and the largest side of a picture, in pixels.
pub const SIDES: std::ops::RangeInclusive<u32> = 8..=256;

/// How many pictures a turning shape has in one turn.
pub const TURNS: u32 = 24;

/// How long one turn takes, in milliseconds.
pub const TURN_MS: u32 = 1100;

/// The name of the set that is built in.
pub const BUILT_IN: &str = "dukovo";

/// The file of a set's folder that names its shapes.
pub const TABLE: &str = "pointers.toml";

/// The most bytes of a drawing or of a set's table that are read.
const FILE_MOST: u64 = 256 * 1024;

/// What the pointer shows it would do, by the names of the CSS
/// `cursor` property, which `wp_cursor_shape_v1` takes too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// The arrow.
    Default,
    /// A hand whose finger points: what is under it is followed.
    Pointer,
    /// The beam between letters.
    Text,
    /// The program is busy and takes nothing.
    Wait,
    /// The program is busy and still takes the pointer.
    Progress,
    /// Help is to be had here.
    Help,
    /// What is under it moves with it.
    Move,
    /// An edge is dragged to the left and the right.
    EwResize,
    /// An edge is dragged up and down.
    NsResize,
    /// A corner is dragged up to the left and down to the right.
    NwseResize,
    /// A corner is dragged up to the right and down to the left.
    NeswResize,
    /// What is asked for cannot be done here.
    NotAllowed,
    /// A cross for a point that must be exact.
    Crosshair,
    /// An open hand: what is under it can be taken hold of.
    Grab,
}

impl Shape {
    /// Every shape, in the order of a set's table.
    pub const ALL: [Shape; 14] = [
        Shape::Default,
        Shape::Pointer,
        Shape::Text,
        Shape::Wait,
        Shape::Progress,
        Shape::Help,
        Shape::Move,
        Shape::EwResize,
        Shape::NsResize,
        Shape::NwseResize,
        Shape::NeswResize,
        Shape::NotAllowed,
        Shape::Crosshair,
        Shape::Grab,
    ];

    /// The shape's name in a set's table.
    pub fn name(self) -> &'static str {
        match self {
            Shape::Default => "default",
            Shape::Pointer => "pointer",
            Shape::Text => "text",
            Shape::Wait => "wait",
            Shape::Progress => "progress",
            Shape::Help => "help",
            Shape::Move => "move",
            Shape::EwResize => "ew-resize",
            Shape::NsResize => "ns-resize",
            Shape::NwseResize => "nwse-resize",
            Shape::NeswResize => "nesw-resize",
            Shape::NotAllowed => "not-allowed",
            Shape::Crosshair => "crosshair",
            Shape::Grab => "grab",
        }
    }

    /// The shape a program gets that asks for `name`, one of the names
    /// of the CSS `cursor` property. A name with no drawing of its own
    /// gets the nearest in meaning, and one that is not known the
    /// arrow.
    pub fn asked(name: &str) -> Shape {
        match name {
            "pointer" => Shape::Pointer,
            "text" | "vertical-text" => Shape::Text,
            "wait" => Shape::Wait,
            "progress" => Shape::Progress,
            "help" => Shape::Help,
            "move" | "all-scroll" | "all-resize" => Shape::Move,
            "ew-resize" | "e-resize" | "w-resize" | "col-resize" => Shape::EwResize,
            "ns-resize" | "n-resize" | "s-resize" | "row-resize" => Shape::NsResize,
            "nwse-resize" | "nw-resize" | "se-resize" => Shape::NwseResize,
            "nesw-resize" | "ne-resize" | "sw-resize" => Shape::NeswResize,
            "not-allowed" | "no-drop" => Shape::NotAllowed,
            "crosshair" | "cell" => Shape::Crosshair,
            "grab" | "grabbing" => Shape::Grab,
            _ => Shape::Default,
        }
    }

    /// The shape's place in [`Shape::ALL`].
    fn index(self) -> usize {
        self as usize
    }
}

/// The colour of the pointer: of what its drawings mark as their body,
/// with an edge that shows on a dark ground and on a light one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Colour {
    /// White with a black edge.
    #[default]
    White,
    /// Black with a white edge.
    Black,
    /// Yellow with a black edge, the easiest to find.
    Yellow,
}

impl Colour {
    /// The colour a setting names, if it names one.
    pub fn named(name: &str) -> Option<Colour> {
        match name {
            "white" => Some(Colour::White),
            "black" => Some(Colour::Black),
            "yellow" => Some(Colour::Yellow),
            _ => None,
        }
    }

    /// The colour of a body, and the colour of its edge.
    fn inks(self) -> (&'static str, &'static str) {
        match self {
            Colour::White => ("#FFFFFF", "#000000"),
            Colour::Black => ("#14181D", "#FFFFFF"),
            Colour::Yellow => ("#FFE14D", "#000000"),
        }
    }

    /// The style sheet that gives a drawing's marked parts this colour.
    fn sheet(self) -> String {
        let (body, edge) = self.inks();
        format!(
            ".body {{ fill: {body}; stroke: {edge} }} .edge {{ stroke: {edge} }} \
             .core {{ stroke: {body} }} .dot {{ fill: {body} }}"
        )
    }
}

/// A picture of the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its width and its height in pixels.
    pub side: u32,
    /// Its pixels, a row after a row from the top, each four bytes:
    /// blue, green, red and cover, with the colours already weighed by
    /// the cover (ARGB8888 as the display layer names it).
    pub pixels: Vec<u8>,
    /// The pixel that points, from the picture's top left corner.
    pub hot: (u32, u32),
}

/// Why a shape of a set, or the set, cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The shape's name, or nothing for the table as a whole.
    pub shape: Option<String>,
    /// What is wrong with it.
    pub why: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.shape {
            Some(shape) => write!(out, "`{shape}` is refused: {}", self.why),
            None => write!(out, "{}", self.why),
        }
    }
}

/// The part of a shape that turns.
#[derive(Clone, Debug, PartialEq)]
struct Turning {
    drawing: String,
    /// The point it turns about, in the drawing's units.
    about: (f32, f32),
}

/// A shape of a set: its drawing and how the drawing is shown.
#[derive(Clone, Debug, PartialEq)]
struct Drawing {
    /// The text of the SVG file.
    drawing: String,
    /// The point that points, in the drawing's units, as shown.
    hot: (f32, f32),
    /// Whether left and right are exchanged.
    mirrored: bool,
    turning: Option<Turning>,
}

/// A shape's table in `pointers.toml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    file: String,
    hot: [f32; 2],
    #[serde(default)]
    mirrored: bool,
    turning: Option<TurningEntry>,
}

/// `turning` of a shape's table.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TurningEntry {
    file: String,
    about: [f32; 2],
}

/// A set of pointers: a drawing for every shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    shapes: Vec<Drawing>,
}

/// The files of the set that is built in, by their names.
const FILES: [(&str, &str); 16] = [
    (TABLE, include_str!("../pointers/dukovo/pointers.toml")),
    ("crosshair.svg", include_str!("../pointers/dukovo/crosshair.svg")),
    ("default.svg", include_str!("../pointers/dukovo/default.svg")),
    ("ew-resize.svg", include_str!("../pointers/dukovo/ew-resize.svg")),
    ("grab.svg", include_str!("../pointers/dukovo/grab.svg")),
    ("help.svg", include_str!("../pointers/dukovo/help.svg")),
    ("move.svg", include_str!("../pointers/dukovo/move.svg")),
    ("not-allowed.svg", include_str!("../pointers/dukovo/not-allowed.svg")),
    ("ns-resize.svg", include_str!("../pointers/dukovo/ns-resize.svg")),
    ("nwse-resize.svg", include_str!("../pointers/dukovo/nwse-resize.svg")),
    ("pointer.svg", include_str!("../pointers/dukovo/pointer.svg")),
    ("progress-arc.svg", include_str!("../pointers/dukovo/progress-arc.svg")),
    ("progress.svg", include_str!("../pointers/dukovo/progress.svg")),
    ("text.svg", include_str!("../pointers/dukovo/text.svg")),
    ("wait-arc.svg", include_str!("../pointers/dukovo/wait-arc.svg")),
    ("wait.svg", include_str!("../pointers/dukovo/wait.svg")),
];

/// The files of the built-in set, to install where a person can read
/// them and copy from them: each one's name and its text.
pub fn built_in_files() -> &'static [(&'static str, &'static str)] {
    &FILES
}

/// How a drawing is read: nothing outside its own text is fetched, so
/// a drawing cannot name a file of the person's to be read.
fn options(sheet: Option<String>) -> Options<'static> {
    Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        style_sheet: sheet,
        ..Options::default()
    }
}

/// The drawing whose text is `text`, with its marked parts in
/// `colour`, or why it is none a pointer can be drawn from.
fn tree(text: &str, colour: Colour) -> Result<Tree, String> {
    let tree = Tree::from_str(text, &options(Some(colour.sheet())))
        .map_err(|wrong| format!("it is not a drawing: {wrong}"))?;
    let (wide, high) = (tree.size().width(), tree.size().height());
    if (wide, high) != (VIEW as f32, VIEW as f32) {
        return Err(format!("it is {wide} by {high}, and a pointer's drawing is {VIEW} by {VIEW}"));
    }
    Ok(tree)
}

/// `point` of a shape's table if it is inside a drawing, or why not.
fn inside(key: &str, point: [f32; 2]) -> Result<(f32, f32), String> {
    let most = VIEW as f32;
    if point.iter().all(|at| (0.0..most).contains(at)) {
        Ok((point[0], point[1]))
    } else {
        Err(format!("`{key}` is ({}, {}), outside the drawing", point[0], point[1]))
    }
}

impl Set {
    /// The set that is built in.
    pub fn built_in() -> Set {
        let file = |name: &str| {
            let found = FILES.iter().find(|(file, _)| *file == name);
            found.map(|(_, text)| (*text).to_owned()).ok_or_else(|| format!("there is no {name}"))
        };
        let table = FILES[0].1;
        let (set, refused) = Set { shapes: Vec::new() }.with(table, file);
        // The crate's tests hold the built-in set whole; a build that
        // lost a drawing would say so here and nowhere else.
        debug_assert!(refused.is_empty(), "the built-in pointers: {refused:?}");
        set
    }

    /// The set in `folder`, laid over this one shape by shape, and what
    /// of it was refused. A folder with no table is refused whole.
    pub fn laid_over(&self, folder: &Path) -> (Set, Vec<Refusal>) {
        let table = match read(&folder.join(TABLE)) {
            Ok(table) => table,
            Err(why) => return (self.clone(), vec![Refusal { shape: None, why }]),
        };
        self.with(&table, |name| {
            // A drawing is a file of the set's own folder.
            if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
                return Err(format!("`{name}` is not the name of a file of the set's folder"));
            }
            read(&folder.join(name))
        })
    }

    /// This set with the shapes of `table`, whose drawings `file` gives
    /// by their names, and what was refused.
    fn with(
        &self,
        table: &str,
        file: impl Fn(&str) -> Result<String, String>,
    ) -> (Set, Vec<Refusal>) {
        let mut refused = Vec::new();
        let table: toml::Table = match table.parse() {
            Ok(table) => table,
            Err(wrong) => {
                let why = format!("{TABLE} is not TOML: {}", wrong.message());
                return (self.clone(), vec![Refusal { shape: None, why }]);
            }
        };
        let mut shapes: Vec<Option<Drawing>> = self.shapes.iter().cloned().map(Some).collect();
        shapes.resize(Shape::ALL.len(), None);
        for (name, entry) in table {
            let refuse = |why: String| Refusal { shape: Some(name.clone()), why };
            let Some(shape) = Shape::ALL.into_iter().find(|shape| shape.name() == name) else {
                refused
                    .push(refuse("a set has no shape of that name (windowd-pointers(5))".into()));
                continue;
            };
            match drawing(entry, &file) {
                Ok(drawing) => shapes[shape.index()] = Some(drawing),
                Err(why) => refused.push(refuse(why)),
            }
        }
        // Only the built-in set starts from nothing, and it has every
        // shape; a shape it lacked would be the arrow's.
        let arrow = shapes[Shape::Default.index()].clone();
        let shapes = shapes.into_iter().filter_map(|shape| shape.or_else(|| arrow.clone()));
        (Set { shapes: shapes.collect() }, refused)
    }

    /// Whether `shape` has a part that turns.
    pub fn turns(&self, shape: Shape) -> bool {
        self.shapes.get(shape.index()).is_some_and(|drawing| drawing.turning.is_some())
    }

    /// The picture of `shape`, `side` pixels wide and high, in
    /// `colour`. `turn` is which of the [`TURNS`] pictures of a turning
    /// shape it is; a shape that does not turn is the same at each.
    pub fn drawn(&self, shape: Shape, side: u32, colour: Colour, turn: u32) -> Picture {
        let side = side.clamp(*SIDES.start(), *SIDES.end());
        let empty = Picture { side, pixels: vec![0; (side * side * 4) as usize], hot: (0, 0) };
        let (Some(drawing), Some(mut pixmap)) =
            (self.shapes.get(shape.index()), Pixmap::new(side, side))
        else {
            return empty;
        };
        let zoom = side as f32 / VIEW as f32;
        let shown = if drawing.mirrored {
            Transform::from_row(-zoom, 0.0, 0.0, zoom, side as f32, 0.0)
        } else {
            Transform::from_scale(zoom, zoom)
        };
        // A drawing was read once when the set was; it reads again.
        let Ok(still) = tree(&drawing.drawing, colour) else { return empty };
        resvg::render(&still, shown, &mut pixmap.as_mut());
        if let Some(turning) = &drawing.turning
            && let Ok(part) = tree(&turning.drawing, colour)
        {
            let degrees = 360.0 * (turn % TURNS) as f32 / TURNS as f32;
            let turned = Transform::from_rotate_at(degrees, turning.about.0, turning.about.1);
            resvg::render(&part, shown.pre_concat(turned), &mut pixmap.as_mut());
        }
        let mut pixels = pixmap.take();
        // tiny-skia's bytes are red, green, blue and cover.
        pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
        let spot = |at: f32| ((at * zoom) as u32).min(side - 1);
        Picture { side, pixels, hot: (spot(drawing.hot.0), spot(drawing.hot.1)) }
    }
}

/// The shape `entry` of a set's table describes, with its drawings
/// from `file`, or why it cannot be used.
fn drawing(
    entry: toml::Value,
    file: &impl Fn(&str) -> Result<String, String>,
) -> Result<Drawing, String> {
    let entry: Entry =
        entry.try_into().map_err(|wrong: toml::de::Error| wrong.message().to_owned())?;
    let read = |name: &str| -> Result<String, String> {
        let text = file(name)?;
        tree(&text, Colour::default()).map_err(|why| format!("{name}: {why}"))?;
        Ok(text)
    };
    let turning = match entry.turning {
        Some(turning) => Some(Turning {
            drawing: read(&turning.file)?,
            about: inside("turning.about", turning.about)?,
        }),
        None => None,
    };
    Ok(Drawing {
        drawing: read(&entry.file)?,
        hot: inside("hot", entry.hot)?,
        mirrored: entry.mirrored,
        turning,
    })
}

/// The text of the file at `path`, or why it cannot be read.
fn read(path: &Path) -> Result<String, String> {
    let wrong = |why: &dyn fmt::Display| format!("{}: {why}", path.display());
    let file = fs::File::open(path).map_err(|error| wrong(&error))?;
    let mut text = String::new();
    file.take(FILE_MOST + 1).read_to_string(&mut text).map_err(|error| wrong(&error))?;
    if text.len() as u64 > FILE_MOST {
        return Err(wrong(&format_args!("it is larger than {FILE_MOST} bytes")));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cover of the pixel of `picture` at (`x`, `y`), or none
    /// outside it.
    fn cover(picture: &Picture, x: i64, y: i64) -> u8 {
        let side = i64::from(picture.side);
        if !(0..side).contains(&x) || !(0..side).contains(&y) {
            return 0;
        }
        picture.pixels[((y * side + x) * 4 + 3) as usize]
    }

    /// The red, green and blue of the pixel of `picture` at (`x`, `y`).
    fn colour(picture: &Picture, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * picture.side + x) * 4) as usize;
        [picture.pixels[at + 2], picture.pixels[at + 1], picture.pixels[at]]
    }

    /// A folder of this test's own, empty.
    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("pointers-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
        <rect class="body" x="8" y="8" width="16" height="16" fill="#00FF00" stroke="#00FF00"/>
    </svg>"##;

    #[test]
    fn the_built_in_set_has_a_drawing_for_every_shape_and_nothing_is_refused() {
        let table = FILES[0].1;
        let file = |name: &str| {
            let found = FILES.iter().find(|(file, _)| *file == name);
            found.map(|(_, text)| (*text).to_owned()).ok_or_else(|| name.to_owned())
        };
        let (set, refused) = Set { shapes: Vec::new() }.with(table, file);
        assert_eq!(refused, vec![]);
        assert_eq!(set, Set::built_in());
        assert_eq!(set.shapes.len(), Shape::ALL.len());
        for (at, shape) in Shape::ALL.into_iter().enumerate() {
            assert_eq!(shape.index(), at);
            let named = table.contains(&format!("\n[{}]\n", shape.name()));
            assert!(named, "{} is not in the table", shape.name());
        }
        // Every file of the folder is one the table names.
        for (name, _) in &FILES[1..] {
            assert!(table.contains(&format!("\"{name}\"")), "{name} is not used");
        }
    }

    #[test]
    fn every_shape_at_every_size_points_with_ink_and_is_whole_inside_its_picture() {
        let set = Set::built_in();
        for shape in Shape::ALL {
            for side in [24, 32, 40, 48, 64, 96, 128] {
                let picture = set.drawn(shape, side, Colour::White, 0);
                assert_eq!(picture.pixels.len(), (side * side * 4) as usize);
                let (x, y) = (i64::from(picture.hot.0), i64::from(picture.hot.1));
                // The point that points has ink at it or beside it. A
                // ring and a cross point with their middles, which are
                // clear.
                if matches!(shape, Shape::Wait | Shape::Crosshair) {
                    assert_eq!(picture.hot, (side / 2, side / 2));
                } else {
                    let near = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)));
                    let inked =
                        near.into_iter().any(|(dx, dy)| cover(&picture, x + dx, y + dy) > 0);
                    assert!(inked, "{} at {side} points at nothing", shape.name());
                }
                // Nothing is cut off: the outermost pixels are clear.
                let last = i64::from(side) - 1;
                let rim = (0..=last).flat_map(|at| [(at, 0), (at, last), (0, at), (last, at)]);
                let cut = rim.filter(|(x, y)| cover(&picture, *x, *y) > 0x40).count();
                assert_eq!(cut, 0, "{} at {side} is cut off", shape.name());
            }
        }
    }

    #[test]
    fn a_picture_is_drawn_at_its_size_and_not_magnified() {
        let set = Set::built_in();
        let (small, large) = (
            set.drawn(Shape::Default, 32, Colour::White, 0),
            set.drawn(Shape::Default, 64, Colour::White, 0),
        );
        assert_eq!((small.hot, large.hot), ((4, 2), (8, 4)));
        // The arrow's edge is 1.3 of 32: at 64 it is under three pixels
        // wide, where the small picture doubled would have it four or
        // more. Count the dark pixels of the row through the shaft.
        let dark = |picture: &Picture, y: u32| {
            (0..picture.side)
                .filter(|x| cover(picture, i64::from(*x), i64::from(y)) == 0xff)
                .filter(|x| colour(picture, *x, y) == [0, 0, 0])
                .count()
        };
        assert!(dark(&large, 30) <= 4, "{} dark pixels", dark(&large, 30));
        // A size outside what a picture can be is the nearest inside.
        assert_eq!(set.drawn(Shape::Default, 4, Colour::White, 0).side, *SIDES.start());
        assert_eq!(set.drawn(Shape::Default, 4096, Colour::White, 0).side, *SIDES.end());
    }

    #[test]
    fn the_pointers_colour_is_its_bodys_and_what_is_not_marked_keeps_its_own() {
        let set = Set::built_in();
        // Inside the arrow's shaft, at 64.
        let inside = |colour| self::colour(&set.drawn(Shape::Default, 64, colour, 0), 14, 30);
        assert_eq!(inside(Colour::White), [0xff, 0xff, 0xff]);
        assert_eq!(inside(Colour::Black), [0x14, 0x18, 0x1d]);
        assert_eq!(inside(Colour::Yellow), [0xff, 0xe1, 0x4d]);
        // The edge of a black pointer is white: some pixel of it is.
        let black = set.drawn(Shape::Default, 64, Colour::Black, 0);
        let white = (0..64 * 64).filter(|at| colour(&black, at % 64, at / 64) == [0xff; 3]);
        assert!(white.count() > 60);
        // The red of what is not allowed is red in every colour.
        for colour in [Colour::White, Colour::Black, Colour::Yellow] {
            let picture = set.drawn(Shape::NotAllowed, 64, colour, 0);
            assert_eq!(self::colour(&picture, 32, 32), [0xd3, 0x3a, 0x2c]);
        }
        assert_eq!(Colour::named("yellow"), Some(Colour::Yellow));
        assert_eq!(Colour::named("red"), None);
    }

    #[test]
    fn a_turning_shape_has_as_many_pictures_as_a_turn_and_then_begins_again() {
        let set = Set::built_in();
        for shape in [Shape::Wait, Shape::Progress] {
            assert!(set.turns(shape));
            let pictures: Vec<Picture> =
                (0..TURNS).map(|turn| set.drawn(shape, 48, Colour::White, turn)).collect();
            for (at, picture) in pictures.iter().enumerate() {
                assert!(!pictures[..at].contains(picture), "{} repeats at {at}", shape.name());
                assert_eq!(picture.hot, pictures[0].hot);
            }
            assert_eq!(set.drawn(shape, 48, Colour::White, TURNS), pictures[0]);
        }
        assert!(!set.turns(Shape::Default));
        let arrow = set.drawn(Shape::Default, 48, Colour::White, 0);
        assert_eq!(set.drawn(Shape::Default, 48, Colour::White, 7), arrow);
    }

    #[test]
    fn the_corner_dragged_the_other_way_is_the_same_drawing_mirrored() {
        let set = Set::built_in();
        let (falling, rising) = (
            set.drawn(Shape::NwseResize, 48, Colour::White, 0),
            set.drawn(Shape::NeswResize, 48, Colour::White, 0),
        );
        assert_ne!(falling, rising);
        // The top left corner of one has ink where the top right of the
        // other has, and the other corners are clear.
        assert!(cover(&falling, 12, 12) > 0 && cover(&falling, 35, 12) == 0);
        assert!(cover(&rising, 35, 12) > 0 && cover(&rising, 12, 12) == 0);
        assert_eq!((falling.hot, rising.hot), ((24, 24), (24, 24)));
    }

    #[test]
    fn a_program_gets_the_shape_it_names_or_the_nearest_in_meaning() {
        for shape in Shape::ALL {
            assert_eq!(Shape::asked(shape.name()), shape);
        }
        assert_eq!(Shape::asked("grabbing"), Shape::Grab);
        assert_eq!(Shape::asked("se-resize"), Shape::NwseResize);
        assert_eq!(Shape::asked("sw-resize"), Shape::NeswResize);
        assert_eq!(Shape::asked("col-resize"), Shape::EwResize);
        assert_eq!(Shape::asked("vertical-text"), Shape::Text);
        assert_eq!(Shape::asked("no-drop"), Shape::NotAllowed);
        assert_eq!(Shape::asked("context-menu"), Shape::Default);
        assert_eq!(Shape::asked("a name of next year"), Shape::Default);
    }

    #[test]
    fn a_set_of_a_persons_own_changes_the_shapes_it_names_and_no_other() {
        let folder = folder("own");
        fs::write(folder.join("square.svg"), SQUARE).unwrap();
        let table = "[text]\nfile = \"square.svg\"\nhot = [16, 16]\n";
        fs::write(folder.join(TABLE), table).unwrap();
        let built_in = Set::built_in();
        let (set, refused) = built_in.laid_over(&folder);
        assert_eq!(refused, vec![]);
        let text = set.drawn(Shape::Text, 32, Colour::Yellow, 0);
        // Its body takes the pointer's colour, whatever the file says.
        assert_eq!((colour(&text, 16, 16), text.hot), ([0xff, 0xe1, 0x4d], (16, 16)));
        for shape in Shape::ALL.into_iter().filter(|shape| *shape != Shape::Text) {
            let (own, built) = (
                set.drawn(shape, 32, Colour::White, 0),
                built_in.drawn(shape, 32, Colour::White, 0),
            );
            assert_eq!(own, built, "{} changed", shape.name());
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn what_is_wrong_in_a_set_is_said_by_its_shape_and_costs_that_shape_alone() {
        let folder = folder("wrong");
        fs::write(folder.join("square.svg"), SQUARE).unwrap();
        fs::write(folder.join("wide.svg"), SQUARE.replace("0 0 32 32", "0 0 64 32")).unwrap();
        fs::write(folder.join("words.svg"), "an arrow, pointing up and to the left").unwrap();
        let table = r#"
            [default]
            file = "wide.svg"
            hot = [1, 1]
            [text]
            file = "words.svg"
            hot = [1, 1]
            [wait]
            file = "square.svg"
            hot = [40, 1]
            [help]
            file = "../square.svg"
            hot = [1, 1]
            [move]
            file = "missing.svg"
            hot = [1, 1]
            [sparkle]
            file = "square.svg"
            hot = [1, 1]
            [grab]
            file = "square.svg"
            hot = [1, 1]
            glow = true
            [crosshair]
            file = "square.svg"
            hot = [9, 9]
        "#;
        fs::write(folder.join(TABLE), table).unwrap();
        let built_in = Set::built_in();
        let (set, refused) = built_in.laid_over(&folder);
        let said: Vec<String> = refused.iter().map(Refusal::to_string).collect();
        let missing = folder.join("missing.svg");
        assert_eq!(said.len(), 7, "{said:#?}");
        assert!(said.contains(
            &"`default` is refused: wide.svg: it is 64 by 32, and a pointer's drawing is 32 by 32"
                .to_owned()
        ));
        assert!(said.iter().any(|said| said.starts_with("`text` is refused: words.svg: it is not a drawing: ")));
        assert!(
            said.contains(&"`wait` is refused: `hot` is (40, 1), outside the drawing".to_owned())
        );
        assert!(
            said.contains(
                &"`help` is refused: `../square.svg` is not the name of a file of the set's folder"
                    .to_owned()
            )
        );
        assert!(said.iter().any(|said| {
            said.starts_with(&format!("`move` is refused: {}: ", missing.display()))
        }));
        assert!(
            said.contains(
                &"`sparkle` is refused: a set has no shape of that name (windowd-pointers(5))"
                    .to_owned()
            )
        );
        assert!(
            said.iter().any(|said| said.starts_with("`grab` is refused: unknown field `glow`"))
        );
        // The one shape that is right is the set's, and the rest are
        // the built-in ones.
        assert_eq!(set.drawn(Shape::Crosshair, 32, Colour::White, 0).hot, (9, 9));
        for shape in
            [Shape::Default, Shape::Text, Shape::Wait, Shape::Help, Shape::Move, Shape::Grab]
        {
            assert_eq!(
                set.drawn(shape, 32, Colour::White, 0),
                built_in.drawn(shape, 32, Colour::White, 0),
                "{}",
                shape.name()
            );
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_folder_with_no_table_or_one_that_is_not_toml_is_refused_whole() {
        let folder = folder("none");
        let built_in = Set::built_in();
        let (set, refused) = built_in.laid_over(&folder);
        assert_eq!(set, built_in);
        let table = folder.join(TABLE);
        assert_eq!(refused.len(), 1);
        assert!(refused[0].to_string().starts_with(&format!("{}: ", table.display())));
        fs::write(&table, "[default\nfile = 3").unwrap();
        let (set, refused) = built_in.laid_over(&folder);
        assert_eq!(set, built_in);
        assert!(refused[0].to_string().starts_with("pointers.toml is not TOML: "), "{refused:?}");
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_drawing_cannot_have_a_file_of_the_persons_read() {
        let folder = folder("fetch");
        let secret = folder.join("secret.svg");
        fs::write(&secret, SQUARE).unwrap();
        let fetching = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
                viewBox="0 0 32 32"><image x="0" y="0" width="32" height="32"
                xlink:href="{}"/></svg>"#,
            secret.display()
        );
        fs::write(folder.join("fetching.svg"), fetching).unwrap();
        fs::write(folder.join(TABLE), "[default]\nfile = \"fetching.svg\"\nhot = [1, 1]\n")
            .unwrap();
        let (set, refused) = Set::built_in().laid_over(&folder);
        assert_eq!(refused, vec![]);
        // The drawing is taken, and what it names is not in it.
        let picture = set.drawn(Shape::Default, 32, Colour::White, 0);
        assert!(picture.pixels.iter().all(|byte| *byte == 0));
        let _ = fs::remove_dir_all(folder);
    }
}
