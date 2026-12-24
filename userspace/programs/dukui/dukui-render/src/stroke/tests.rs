// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The stroker against kurbo's. kurbo is built with `std` in the programs'
//! graph, so it takes `atan2`, `hypot` and the like from the C library while
//! the stroker takes them from `libm`: the outputs must have the same elements
//! with points within `CLOSE` of each other, which last-bit differences meet
//! and any porting error breaks. A source scan keeps `std`'s float methods
//! that reach the C library out of these files.

use std::{fs, path::Path};

use kurbo::{BezPath, PathEl, Point, Shape, StrokeOpts};

use super::{Cap, Join, Outlines, StrokeStyle, stroke};

/// A small seeded generator (SplitMix64), so every run draws the same paths.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value in `[low, high)`.
    fn between(&mut self, low: f64, high: f64) -> f64 {
        // The top 53 bits fill a double's mantissa exactly.
        let unit = (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64;
        low + (high - low) * unit
    }

    /// A value in `0..count`.
    fn below(&mut self, count: usize) -> usize {
        usize::try_from(self.next_u64() % u64::try_from(count).unwrap()).unwrap()
    }

    fn chance(&mut self, probability: f64) -> bool {
        self.between(0.0, 1.0) < probability
    }
}

/// Which segments a random path is made of.
#[derive(Clone, Copy, PartialEq)]
enum Shapes {
    /// Lines, quadratics and cubics over the whole box.
    Plain,
    /// Short segments, hairpin turns and cubics with cusps, loops and
    /// control points on the chord.
    Tight,
}

fn random_point(rng: &mut Rng) -> Point {
    Point::new(rng.between(-50.0, 50.0), rng.between(-50.0, 50.0))
}

fn random_path(rng: &mut Rng, shapes: Shapes) -> BezPath {
    let mut path = BezPath::new();
    for _ in 0..=rng.below(3) {
        let start = random_point(rng);
        path.move_to(start);
        let mut here = start;
        let segments = 1 + rng.below(4);
        for _ in 0..segments {
            let there = match shapes {
                Shapes::Plain => random_point(rng),
                Shapes::Tight if rng.chance(0.25) => start,
                Shapes::Tight => {
                    let reach = rng.between(0.05, 3.0);
                    Point::new(
                        here.x + rng.between(-reach, reach),
                        here.y + rng.between(-reach, reach),
                    )
                }
            };
            match rng.below(if shapes == Shapes::Tight { 6 } else { 3 }) {
                0 => path.line_to(there),
                1 => path.quad_to(random_between(rng, here, there), there),
                2 => path.curve_to(
                    random_between(rng, here, there),
                    random_between(rng, here, there),
                    there,
                ),
                3 => {
                    // Control points that cross each other make a cusp or a loop.
                    let first = there + (there - here) * rng.between(0.0, 0.8);
                    let second = here + (here - there) * rng.between(0.0, 0.8);
                    path.curve_to(first, second, there);
                }
                4 => {
                    // Control points on the chord make a cubic that is a line.
                    let first = here.lerp(there, rng.between(-0.5, 1.5));
                    let second = here.lerp(there, rng.between(-0.5, 1.5));
                    path.curve_to(first, second, there);
                }
                _ => path.curve_to(here, there, there),
            }
            here = there;
        }
        if rng.chance(0.4) {
            path.close_path();
        }
    }
    path
}

/// A point near the segment from `from` to `to`, to place a control point.
fn random_between(rng: &mut Rng, from: Point, to: Point) -> Point {
    let middle = from.midpoint(to);
    let spread = 10.0 + from.distance(to);
    Point::new(middle.x + rng.between(-spread, spread), middle.y + rng.between(-spread, spread))
}

fn random_style(rng: &mut Rng, index: usize, dashed: bool) -> StrokeStyle {
    let joins = [Join::Miter, Join::Round, Join::Bevel];
    let caps = [Cap::Butt, Cap::Round, Cap::Square];
    let mut style = StrokeStyle::new(rng.between(0.5, 40.0))
        .join(joins[index % 3])
        .cap(caps[(index / 3) % 3])
        .miter_limit(rng.between(1.0, 8.0));
    if dashed {
        let pattern: Vec<f64> = (0..=rng.below(4)).map(|_| rng.between(0.5, 12.0)).collect();
        style = style.dashes(&pattern).dash_offset(rng.between(-20.0, 40.0));
    }
    style
}

fn kurbo_style(style: &StrokeStyle) -> kurbo::Stroke {
    let join = match style.join {
        Join::Miter => kurbo::Join::Miter,
        Join::Round => kurbo::Join::Round,
        Join::Bevel => kurbo::Join::Bevel,
    };
    let cap = match style.cap {
        Cap::Butt => kurbo::Cap::Butt,
        Cap::Round => kurbo::Cap::Round,
        Cap::Square => kurbo::Cap::Square,
    };
    kurbo::Stroke::new(style.width)
        .with_join(join)
        .with_miter_limit(style.miter_limit)
        .with_caps(cap)
        .with_dashes(style.dash_offset, &style.dash_pattern)
}

/// How far a point of the stroker's output may lie from kurbo's, in pixels.
/// The two math libraries differ in last bits, which corners near a cusp
/// grow to a few millionths of a pixel.
const CLOSE: f64 = 1e-5;

/// The points of an element, or `None` for a close.
fn points(element: PathEl) -> Option<Vec<Point>> {
    match element {
        PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(vec![p]),
        PathEl::QuadTo(p1, p2) => Some(vec![p1, p2]),
        PathEl::CurveTo(p1, p2, p3) => Some(vec![p1, p2, p3]),
        PathEl::ClosePath => None,
    }
}

/// Whether two elements are of the same kind with their points within
/// `CLOSE`.
fn close(ours: PathEl, theirs: PathEl) -> bool {
    std::mem::discriminant(&ours) == std::mem::discriminant(&theirs)
        && points(ours)
            .into_iter()
            .flatten()
            .zip(points(theirs).into_iter().flatten())
            .all(|(a, b)| (a.x - b.x).abs() <= CLOSE && (a.y - b.y).abs() <= CLOSE)
}

/// Strokes `count` seeded paths both ways and compares them element by
/// element.
fn assert_equals_kurbo(seed: u64, count: usize, shapes: Shapes, dashed: bool) {
    let mut rng = Rng(seed);
    for index in 0..count {
        let path = random_path(&mut rng, shapes);
        let style = random_style(&mut rng, index, dashed);
        let tolerance = [0.25, 0.1, 0.02][index % 3];
        let ours = stroke(&path, &style, tolerance);
        let theirs =
            kurbo::stroke(path.iter(), &kurbo_style(&style), &StrokeOpts::default(), tolerance);
        let same = ours.elements().len() == theirs.elements().len()
            && ours.elements().iter().zip(theirs.elements()).all(|(a, b)| close(*a, *b));
        assert!(
            same,
            "path {index} of seed {seed}: {path:?} with {style:?} at tolerance {tolerance}\n\
             ours {:?}\ntheirs {:?}",
            ours.elements(),
            theirs.elements()
        );
    }
}

#[test]
fn solid_strokes_equal_kurbos_on_every_cap_and_join() {
    assert_equals_kurbo(1, 120, Shapes::Plain, false);
}

#[test]
fn dashed_strokes_equal_kurbos() {
    assert_equals_kurbo(2, 80, Shapes::Plain, true);
}

#[test]
fn tight_corners_and_cusps_equal_kurbos() {
    assert_equals_kurbo(3, 80, Shapes::Tight, false);
}

#[test]
fn dashed_tight_corners_and_cusps_equal_kurbos() {
    assert_equals_kurbo(4, 40, Shapes::Tight, true);
}

#[test]
fn the_defaults_are_those_of_kurbos_stroke() {
    let style = StrokeStyle::new(3.0);
    assert_eq!(kurbo_style(&style), kurbo::Stroke::new(3.0));
}

#[test]
fn dashes_too_small_to_see_and_ones_that_are_no_lengths_draw_a_solid_line() {
    let mut line = BezPath::new();
    line.move_to((0.0, 0.0));
    line.line_to((1000.0, 0.0));
    let style = StrokeStyle::new(2.0).cap(Cap::Butt);
    let solid = stroke(&line, &style, 0.1);
    for pattern in [[1e-9, 1e-9], [f64::NAN, 1.0], [f64::INFINITY, 1.0], [-1.0, 0.5]] {
        assert_eq!(stroke(&line, &style.clone().dashes(&pattern), 0.1), solid, "{pattern:?}");
    }
    let dashed = style.dashes(&[5.0, 5.0]);
    let dashes = stroke(&line, &dashed, 0.1);
    assert_ne!(dashes, solid);
    assert_eq!(stroke(&line, &dashed.dash_offset(f64::NAN), 0.1), dashes);
}

#[test]
fn a_butt_capped_line_strokes_to_its_rectangle() {
    let mut path = BezPath::new();
    path.move_to((0.0, 0.0));
    path.line_to((10.0, 0.0));
    let outline = stroke(&path, &StrokeStyle::new(2.0).cap(Cap::Butt), 0.1);
    let bounds = outline.bounding_box();
    assert_eq!((bounds.x0, bounds.y0, bounds.x1, bounds.y1), (0.0, -1.0, 10.0, 1.0));
    assert!(matches!(outline.elements().last(), Some(PathEl::ClosePath)));
}

/// The float methods that `std` implements through the platform's C library
/// or a fused instruction, which differ between hosts.
const FORBIDDEN: [&str; 14] = [
    "sin", "cos", "tan", "atan2", "hypot", "powf", "powi", "mul_add", "exp", "ln", "log2", "cbrt",
    "acos", "sin_cos",
];

/// The lines of `source` that call a forbidden method, as `line: text`.
fn forbidden_calls(source: &str) -> Vec<String> {
    let calls: Vec<String> = FORBIDDEN.iter().map(|name| format!(".{name}(")).collect();
    // `Vec2::hypot()` takes no argument and is `sqrt` of a sum of squares; only
    // `f64::hypot(other)` reaches the C library.
    let vector_length = format!(".{}()", FORBIDDEN[4]);
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let line = line.replace(&vector_length, "");
            calls.iter().any(|call| line.contains(call.as_str()))
        })
        .map(|(number, line)| format!("{}: {}", number + 1, line.trim()))
        .collect()
}

fn rust_files(path: &Path, files: &mut Vec<std::path::PathBuf>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            rust_files(&entry.unwrap().path(), files);
        }
    } else if path.extension().is_some_and(|extension| extension == "rs") {
        files.push(path.to_path_buf());
    }
}

#[test]
fn the_scan_finds_a_forbidden_call() {
    let call = format!("a.{}(2.0)", FORBIDDEN[4]);
    let found = forbidden_calls(&format!("let a = 1.0;\nlet b = {call};\n"));
    assert_eq!(found, [format!("2: let b = {call};")]);
}

#[test]
fn no_stroke_source_calls_a_float_method_of_std() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    for entry in fs::read_dir(&source).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with("stroke") {
            rust_files(&path, &mut files);
        }
    }
    assert!(files.len() >= 7, "found only {files:?}");
    for file in files {
        let found = forbidden_calls(&fs::read_to_string(&file).unwrap());
        assert!(found.is_empty(), "{}: {found:?}", file.display());
    }
}

#[test]
fn the_last_outlines_of_a_stroke_are_kept() {
    let circle = kurbo::Circle::new((10.0, 10.0), 8.0).to_path(0.01);
    let style = StrokeStyle::new(2.0);
    let outlines = Outlines::default();
    // Whether the outline had to be found.
    let finds = |tolerance: f64| {
        let mut found = false;
        let path = || {
            found = true;
            circle.clone()
        };
        let outline = outlines.within(tolerance, path, &style);
        assert_eq!(*outline, stroke(&circle, &style, tolerance));
        found
    };
    let sizes = [0.5, 0.25, 0.1, 0.05, 0.01, 0.001];
    assert!(sizes.map(finds).iter().all(|found| *found));
    assert!(!sizes.map(finds).iter().any(|found| *found));
    // One more takes the place of the first.
    assert!(finds(0.3));
    assert!(!finds(0.25));
    assert!(finds(0.5));
}
