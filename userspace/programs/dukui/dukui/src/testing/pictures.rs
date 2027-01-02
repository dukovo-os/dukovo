// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of a test app's window and of its elements (section 23.3
//! of the design), through `dukui_render::golden`.
//!
//! An image is the window's last frame, drawn again on the scalar path on
//! one thread and on two, so it is the same on every machine and with
//! any number of workers, and compared byte for byte with the PNG file in
//! the app's `tests/golden/`. One that differs is left in `target/dukovo/`
//! (`left.rs`), from where `dukovo test --accept` takes it.
//! `DUKUI_BLESS=1` writes the files instead.
//! A variant is taken by setting the look a person would set, letting the
//! window settle, and setting the test's own look back afterward. The
//! popups open over the window are drawn over it where the window server
//! put them, on a picture as large as all of them.

use std::ops::BitOr;
use std::path::PathBuf;
use std::sync::Arc;

use accesskit::NodeId;
use dukui_platform::Event;
use dukui_platform::capture::Reason;
use dukui_render::geometry::Rect;
use dukui_render::golden::{self, Golden, Picture};
use dukui_render::kept;
use dukui_render::scene::Scene;
use dukui_render::tiles::{CallingThread, Renderer, TileWorkers};
use screen_colors::filter::{Filter, Kind};

use super::{Direction, Found, TestApp, left};
use crate::style::{Color, Scheme};

/// The thread counts each image is drawn with beside one thread, which
/// must draw the same bytes.
pub(super) const THREADS: &[usize] = &[2];

/// The window's widths for the size classes, in points: compact, regular
/// and expanded (section 11.7).
const SIZE_CLASS_WIDTHS: [(&str, u32); 3] =
    [("compact", 400), ("regular", 800), ("expanded", 1280)];

/// The schemes in a variant's number, in order.
const SCHEMES: [(Scheme, &str); 3] =
    [(Scheme::Dark, "dark"), (Scheme::Light, "light"), (Scheme::HighContrast, "high-contrast")];

/// The text sizes in a variant's number, in percent, in order.
const TEXT_SIZES: [u32; 2] = [100, 200];

/// The color filters in a variant's number, in order, with the word that
/// ends the image's name. Each is taken at strength 100.
const COLOR_FILTERS: [(Kind, &str); 4] = [
    (Kind::Grayscale, "grayscale"),
    (Kind::RedGreen, "red-green"),
    (Kind::RedGreenWeakRed, "red-green-weak-red"),
    (Kind::BlueYellow, "blue-yellow"),
];

/// The directions in a variant's number, in order.
const DIRECTIONS: [(Direction, &str); 2] =
    [(Direction::LeftToRight, "ltr"), (Direction::RightToLeft, "rtl")];

/// Names the looks a golden image is taken in: the three schemes crossed with
/// 100 and 200 percent text and both directions, and the window at each
/// size class, and the window through each of the screen's color filters,
/// in any subset.
///
/// Each is kept as a picture, or, after [`Variants::as_checksums`], as a
/// line of text that is another as soon as one pixel is.
///
/// The English pseudo-locale `en-XA` is not among them: it waits on the
/// pseudo-locale (`docs/deferred.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variants {
    /// Those that are kept as pictures, a bit each.
    pictures: u32,
    /// Those that are kept as checksums. None is in both.
    checksums: u32,
}

impl Variants {
    /// The default: dark, 100 percent text, left to right.
    pub const DEFAULT: Variants = Variants::pictures(1);
    /// The three schemes crossed with 100 and 200 percent text and both
    /// directions: twelve images.
    pub const ALL: Variants = Variants::pictures(0x0fff);
    /// Dark, light and high contrast, at 100 percent text, left to right:
    /// three images.
    pub const SCHEMES: Variants = Variants::pictures(0x0111);
    /// The window at a compact, a regular and an expanded width, in the
    /// default look.
    pub const SIZE_CLASSES: Variants = Variants::pictures(0x7000);
    /// The window in the default look through the window server's
    /// grayscale, red-green, red-green-weak-red and blue-yellow filters,
    /// each at strength 100, as people who turn them on see it: four
    /// images.
    pub const COLOR_FILTERS: Variants = Variants::pictures(0x78000);

    /// Those whose bits are in `pictures`, each kept as a picture.
    const fn pictures(pictures: u32) -> Variants {
        Variants { pictures, checksums: 0 }
    }

    /// The one variant of `scheme`, `text_size` percent text and
    /// `direction`.
    ///
    /// # Panics
    ///
    /// When `text_size` is not 100 or 200, the sizes the variants take.
    #[must_use]
    pub const fn one(scheme: Scheme, text_size: u32, direction: Direction) -> Variants {
        let scheme = match scheme {
            Scheme::Dark => 0,
            Scheme::Light => 1,
            Scheme::HighContrast => 2,
        };
        let text = match text_size {
            100 => 0,
            200 => 1,
            _ => panic!("a variant's text size is 100 or 200 percent"),
        };
        let direction = match direction {
            Direction::LeftToRight => 0,
            Direction::RightToLeft => 1,
        };
        Variants::pictures(1 << (scheme * 4 + text * 2 + direction))
    }

    /// The same variants, each kept as a checksum of its size and its pixels
    /// in `tests/golden/<name>.sums` instead of as a picture of its own.
    ///
    /// It finds the same: one pixel of another color fails the test, which
    /// leaves the picture as it is drawn now to look at. What it can't show is
    /// the picture before. In return it costs the project a line of text,
    /// where a project's history keeps every picture it ever had. Good for
    /// the further looks of a window whose usual look is a picture:
    ///
    /// ```
    /// use dukui::testing::Variants;
    ///
    /// // For `app.snapshot_in("editor", LOOKS)`.
    /// const LOOKS: Variants = Variants::DEFAULT.union(Variants::ALL.as_checksums());
    /// assert_eq!(LOOKS.count(), 12);
    /// ```
    #[must_use]
    pub const fn as_checksums(self) -> Variants {
        Variants { pictures: 0, checksums: self.pictures | self.checksums }
    }

    /// These variants and `other`'s. One that is a picture in either stays a
    /// picture.
    #[must_use]
    pub const fn union(self, other: Variants) -> Variants {
        let pictures = self.pictures | other.pictures;
        Variants { pictures, checksums: (self.checksums | other.checksums) & !pictures }
    }

    /// How many images these variants take.
    #[must_use]
    pub const fn count(self) -> u32 {
        (self.pictures | self.checksums).count_ones()
    }

    /// Each variant, in order.
    fn each(self) -> impl Iterator<Item = Variant> {
        let all = self.pictures | self.checksums;
        (0..VARIANTS).filter(move |bit| all & (1 << bit) != 0).map(Variant)
    }

    /// Whether `variant` is one of these that are kept as a checksum.
    fn is_checksum(self, variant: Variant) -> bool {
        self.checksums & (1 << variant.0) != 0
    }
}

impl BitOr for Variants {
    type Output = Variants;

    fn bitor(self, other: Variants) -> Variants {
        self.union(other)
    }
}

/// How many looks the variants take: three schemes, two text sizes and
/// two directions.
const LOOKS: u16 = 12;
/// The number of the first variant of a color filter, after the size
/// classes.
const FIRST_FILTER: u16 = LOOKS + SIZE_CLASS_WIDTHS.len() as u16;
/// How many variants there are.
const VARIANTS: u16 = FIRST_FILTER + COLOR_FILTERS.len() as u16;

/// One variant, by its number in [`Variants`]: the looks first, then the
/// size classes, then the color filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Variant(u16);

impl Variant {
    /// Its scheme, text size and direction.
    fn look(self) -> (Scheme, u32, Direction) {
        let look = usize::from(if self.0 < LOOKS { self.0 } else { 0 });
        (SCHEMES[look / 4].0, TEXT_SIZES[look / 2 % 2], DIRECTIONS[look % 2].0)
    }

    /// The window's width it takes, for a size class.
    fn width(self) -> Option<u32> {
        let class = usize::from(self.0.checked_sub(LOOKS)?);
        SIZE_CLASS_WIDTHS.get(class).map(|(_, width)| *width)
    }

    /// The window's size it takes, where the test's own is `own`.
    fn size(self, own: (u32, u32)) -> (u32, u32) {
        (self.width().unwrap_or(own.0), own.1)
    }

    /// The color filter it takes the picture through, if it is one of
    /// the color filters.
    fn filter(self) -> Option<(Kind, &'static str)> {
        COLOR_FILTERS.get(usize::from(self.0.checked_sub(FIRST_FILTER)?)).copied()
    }

    /// The image's name for the test's `name`: `name` itself in the
    /// default variant, and otherwise `name-light-200-rtl`,
    /// `name-compact` or `name-grayscale`.
    fn name(self, name: &str) -> String {
        if let Some((_, word)) = self.filter() {
            return format!("{name}-{word}");
        }
        if let Some(class) = self.0.checked_sub(LOOKS) {
            return format!("{name}-{}", SIZE_CLASS_WIDTHS[usize::from(class)].0);
        }
        if self.0 == 0 {
            return name.to_owned();
        }
        let look = usize::from(self.0);
        format!(
            "{name}-{}-{}-{}",
            SCHEMES[look / 4].1,
            TEXT_SIZES[look / 2 % 2],
            DIRECTIONS[look % 2].1
        )
    }
}

/// The folder of the app's golden images of `kind`: `tests/golden/` or
/// `tests/pictures/` beside the `Cargo.toml` of the crate whose test runs, as
/// Cargo names it.
pub(super) fn folder(kind: kept::Kind) -> PathBuf {
    let project = std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(PathBuf::new, PathBuf::from);
    project.join("tests").join(kind.name())
}

/// The app's golden images of `kind`, to compare with.
pub(super) fn golden(kind: kept::Kind) -> Golden {
    Golden::of_app(folder(kind), left::folder(kind))
}

impl TestApp {
    /// Compares the window with `tests/golden/<name>.png` in the default
    /// variant: dark, 100 percent text, left to right.
    ///
    /// # Panics
    ///
    /// When the window draws other pixels than the image, naming both
    /// files; `DUKUI_BLESS=1` writes the image instead. And after
    /// [`TestApp::set_text_size`] or [`TestApp::set_direction`] turned the
    /// window from the default look, which the picture would not show:
    /// [`TestApp::snapshot_in`] takes the look it is told.
    pub fn snapshot(&mut self, name: &str) {
        self.expect_default_look(name);
        self.snapshot_in(name, Variants::DEFAULT);
    }

    /// Compares the window with an image for each of `variants`:
    /// `<name>.png` for the default, `<name>-light-200-rtl.png` and the
    /// like for the others, `<name>-compact.png` and the like for the
    /// size classes, and `<name>-grayscale.png` and the like for the
    /// color filters. Those of [`Variants::as_checksums`] are lines of
    /// `<name>.sums`, each with the name that its picture would have.
    ///
    /// # Panics
    ///
    /// As [`TestApp::snapshot`], once for every variant that differs.
    pub fn snapshot_in(&mut self, name: &str, variants: Variants) {
        let mut golden = golden(kept::Kind::Golden);
        self.take(&mut golden, name, variants, None);
        golden.finish();
    }

    /// Stops a picture of the default look from standing for another look
    /// that the test set, which a `snapshot` would silently not be of.
    fn expect_default_look(&self, name: &str) {
        let text = self.look.text_size;
        let turned = matches!(self.direction, Some(Direction::RightToLeft));
        assert!(
            text == 100 && !turned,
            "`snapshot(\"{name}\")` draws 100 percent text from left to right, not the {text} \
             percent{} that this test set: say the look with `snapshot_in(\"{name}\", \
             Variants::one(..))`",
            if turned { " right to left" } else { "" }
        );
    }

    /// Takes the images of `variants` named for `name` into `golden`: of
    /// the window, or of the screen reader's node `element` alone.
    pub(super) fn take(
        &mut self,
        golden: &mut Golden,
        name: &str,
        variants: Variants,
        element: Option<u32>,
    ) {
        self.start();
        // A list's rows are in the picture, where the render thread would
        // composite them from layers of their own.
        self.engine_mut().host.draw_flat(true);
        let kept = (self.look.scheme, self.look.text_size, self.direction, self.size);
        for variant in variants.each() {
            let (scheme, text_size, direction) = variant.look();
            self.look.scheme = scheme;
            self.look.text_size = text_size;
            self.direction = Some(direction);
            // Every setting from the variant and the test's own, so that
            // none carries from one variant into the next.
            self.size = variant.size(kept.3);
            self.apply_look();
            let filter = variant.filter().and_then(|(kind, _)| Filter::of(kind, 100));
            let (scene, size) = self.scene();
            let surfaces = self.engine().host.shown().hung_scenes();
            let crop = element.map(|id| self.pixels_of(id, &scene));
            let draw = |renderer: &Renderer, workers: &dyn TileWorkers| {
                let picture = golden::draw(&scene, size.0, size.1, renderer, workers);
                let (picture, corner) = composed(picture, &surfaces, renderer, workers);
                let mut picture = match crop {
                    Some(rect) => cropped(&picture, corner, rect),
                    None => picture,
                };
                if let Some(filter) = &filter {
                    filter.rgba(&mut picture.data);
                }
                picture
            };
            let picture = variant.name(name);
            if variants.is_checksum(variant) {
                golden.check_sum_with(name, &picture, THREADS, draw);
            } else {
                golden.check_with(&picture, THREADS, draw);
            }
        }
        (self.look.scheme, self.look.text_size, self.direction, self.size) = kept;
        self.engine_mut().host.draw_flat(false);
        self.apply_look();
    }

    /// Picks the color at `(x, y)`, in the window's points, as the person does
    /// with the eyedropper of a color well, after "Pick from Screen" was
    /// pressed. The screen of a test is the window with what is open over it.
    ///
    /// # Panics
    ///
    /// When nothing in the app asked for a color from the screen, or the point
    /// is off the picture.
    #[track_caller]
    pub fn pick_color_at(&mut self, (x, y): (f64, f64)) {
        let (scene, size) = self.scene();
        let surfaces = self.engine().host.shown().hung_scenes();
        let (renderer, scale) = (Renderer::new(), scene.scale() / self.text_size());
        let picture = golden::draw(&scene, size.0, size.1, &renderer, &CallingThread);
        let (picture, corner) = composed(picture, &surfaces, &renderer, &CallingThread);
        #[expect(clippy::cast_possible_truncation, reason = "a place in a picture")]
        let [left, top] = [x, y].map(|place| (place * scale).floor() as i64);
        let pixel = cropped(&picture, corner, [left, top, 1, 1]).data;
        let [red, green, blue, _] = pixel[..] else {
            panic!("the point {x}, {y} is off the screen");
        };
        self.answer_color(Some(Color::rgb8(red, green, blue)));
    }

    /// Answers the eyedropper of a color well after "Pick from Screen" was
    /// pressed: the person points at `color`, which may be anywhere on their
    /// screen, or leaves with Escape for `None`.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # use dukui::testing::{Role, TestApp};
    /// # fn test(app: &mut TestApp) {
    /// app.click(Role::Button, "Ink");
    /// app.click(Role::Button, "Pick from Screen");
    /// app.answer_color(Some(Color::rgb8(46, 139, 87)));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// When nothing in the app asked for a color from the screen.
    #[track_caller]
    pub fn answer_color(&mut self, color: Option<Color>) {
        self.start();
        let platform = self.engine_mut().host.platform_mut();
        let asked = platform.colors().iter().rev().find(|asked| !asked.end.is_stopped());
        let id = asked
            .map(|asked| asked.id)
            .expect("nothing asked for a color from the screen: press \"Pick from Screen\" first");
        let color = color.map(|color| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a channel is from 0 to 1"
            )]
            color.srgb_channels().map(|channel| (channel * 255.0).round() as u8)
        });
        platform.push(Event::ColorPicked { id, color: color.ok_or(Reason::Canceled) });
        self.show();
    }

    /// The window's last frame, and its size in logical pixels.
    pub(crate) fn scene(&mut self) -> (Arc<Scene>, (f64, f64)) {
        self.show();
        let engine = self.engine_mut();
        let scene = engine.host.shown().scene().cloned().expect("the window has drawn a frame");
        let text_size = engine.host.shown().tree().env().text_size;
        let size = engine.host.shown().size();
        (scene, (f64::from(size.width) / text_size, f64::from(size.height) / text_size))
    }

    /// The pixels of the screen reader's node `id` in `scene`, as the picture
    /// has them: left, top, width and height. The reader's places are in the
    /// window's points, and the scene has the screen's pixels a point times
    /// the text size a logical pixel.
    fn pixels_of(&self, id: u32, scene: &Scene) -> [i64; 4] {
        let node = self.tree().node(id).expect("the element is in the window");
        let Some(at) = node.at else {
            panic!("{} has no place on screen to take", super::found::described(node));
        };
        let shown = self.engine().host.shown();
        let text_size = shown.tree().env().text_size;
        let path = shown.tree().path_of(NodeId(id.into()));
        let hangs = path.map_or_default(|path| shown.hangs(&path)) * text_size;
        let [left, top, width, height] = at.map(f64::from);
        #[expect(clippy::cast_possible_truncation, reason = "a place in a picture")]
        let pixel = |points: f64| (points * scene.scale() / text_size).round() as i64;
        [left + hangs.x, top + hangs.y, width, height].map(pixel)
    }
}

/// `window` with the `surfaces` over it drawn where they are, on a picture
/// as large as all of them, as the screen shows them together, and the
/// picture's corner in the window's pixels; what none of them covers is
/// clear. Each surface is in the window's logical pixels.
fn composed(
    window: Picture,
    surfaces: &[(Scene, Rect)],
    renderer: &Renderer,
    workers: &dyn TileWorkers,
) -> (Picture, (i64, i64)) {
    let Some(scale) = surfaces.first().map(|(scene, _)| scene.scale()) else {
        return (window, (0, 0));
    };
    #[expect(clippy::cast_possible_truncation, reason = "a place in a picture")]
    let pixel = |logical: f64| (logical * scale).round() as i64;
    let drawn: Vec<(Picture, (i64, i64))> = surfaces
        .iter()
        .map(|(scene, place)| {
            let picture = golden::draw(scene, place.width(), place.height(), renderer, workers);
            (picture, (pixel(place.left()), pixel(place.top())))
        })
        .collect();
    let all = std::iter::once((&window, (0, 0))).chain(drawn.iter().map(|(p, at)| (p, *at)));
    let (mut left, mut top, mut right, mut bottom) = (0, 0, 0, 0);
    for (picture, (x, y)) in all.clone() {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + i64::from(picture.width));
        bottom = bottom.max(y + i64::from(picture.height));
    }
    let width = u16::try_from(right - left).expect("a window and its popups fit a picture");
    let height = u16::try_from(bottom - top).expect("a window and its popups fit a picture");
    let mut data = vec![0; usize::from(width) * usize::from(height) * 4];
    for (picture, (x, y)) in all {
        #[expect(clippy::cast_sign_loss, clippy::cast_possible_truncation, reason = "inside")]
        let (x, y) = ((x - left) as usize, (y - top) as usize);
        let across = usize::from(picture.width);
        for row in 0..usize::from(picture.height) {
            let from = &picture.data[row * across * 4..][..across * 4];
            let to = &mut data[((y + row) * usize::from(width) + x) * 4..][..across * 4];
            // The pixels are premultiplied, so one goes over another as
            // itself and what its alpha leaves of the other.
            for (to, from) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
                let left_of = 255 - u16::from(from[3]);
                for (to, from) in to.iter_mut().zip(from) {
                    let under = (u16::from(*to) * left_of + 127) / 255;
                    *to = u8::try_from(u16::from(*from) + under).unwrap_or(u8::MAX);
                }
            }
        }
    }
    (Picture { width, height, data }, (left, top))
}

/// The rectangle `[left, top, width, height]` of the window whose `picture`
/// begins at `corner`, inside it.
fn cropped(picture: &Picture, corner: (i64, i64), place: [i64; 4]) -> Picture {
    let (across, down) = (usize::from(picture.width), usize::from(picture.height));
    let inside = |at: i64, room: usize| usize::try_from(at).map_or(0, |at| at.min(room));
    let left = inside(place[0] - corner.0, across);
    let top = inside(place[1] - corner.1, down);
    let width = inside(place[2], across - left);
    let height = inside(place[3], down - top);
    let mut data = Vec::with_capacity(width * height * 4);
    for row in top..top + height {
        let start = (row * across + left) * 4;
        data.extend_from_slice(&picture.data[start..start + width * 4]);
    }
    Picture {
        width: u16::try_from(width).expect("a part of a picture fits a picture"),
        height: u16::try_from(height).expect("a part of a picture fits a picture"),
        data,
    }
}

impl Found<'_> {
    /// Compares this element alone with `tests/golden/<name>.png`, in the
    /// default variant, so a change elsewhere in the window does not
    /// touch its image.
    ///
    /// # Panics
    ///
    /// As [`TestApp::snapshot`], and when the element has no place on
    /// screen.
    pub fn snapshot(&mut self, name: &str) {
        self.app().expect_default_look(name);
        self.snapshot_in(name, Variants::DEFAULT);
    }

    /// Compares this element alone with an image for each of `variants`,
    /// which are named as [`TestApp::snapshot_in`] names them.
    ///
    /// # Panics
    ///
    /// As [`Found::snapshot`], once for every variant that differs.
    pub fn snapshot_in(&mut self, name: &str, variants: Variants) {
        let mut golden = golden(kept::Kind::Golden);
        let id = self.id();
        self.app().take(&mut golden, name, variants, Some(id));
        golden.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(variants: Variants) -> Vec<String> {
        variants.each().map(|variant| variant.name("row")).collect()
    }

    #[test]
    fn the_default_variant_is_named_for_the_test() {
        assert_eq!(names(Variants::DEFAULT), ["row"]);
        assert_eq!(Variant(0).look(), (Scheme::Dark, 100, Direction::LeftToRight));
        assert_eq!(Variant(0).width(), None);
    }

    #[test]
    fn all_is_the_twelve_looks() {
        let all = names(Variants::ALL);
        assert_eq!(Variants::ALL.count(), 12);
        assert_eq!(all[..4], ["row", "row-dark-100-rtl", "row-dark-200-ltr", "row-dark-200-rtl"]);
        assert_eq!(all[11], "row-high-contrast-200-rtl");
        let looks: Vec<_> = Variants::ALL.each().map(Variant::look).collect();
        assert_eq!(looks[5], (Scheme::Light, 100, Direction::RightToLeft));
    }

    #[test]
    fn the_schemes_are_the_usual_look_in_each() {
        let names = names(Variants::SCHEMES);
        assert_eq!(names, ["row", "row-light-100-ltr", "row-high-contrast-100-ltr"]);
    }

    #[test]
    fn size_classes_take_the_default_look_at_three_widths() {
        assert_eq!(names(Variants::SIZE_CLASSES), ["row-compact", "row-regular", "row-expanded"]);
        let widths: Vec<_> = Variants::SIZE_CLASSES.each().map(Variant::width).collect();
        assert_eq!(widths, [Some(400), Some(800), Some(1280)]);
        assert!(Variants::SIZE_CLASSES.each().all(|variant| variant.look() == Variant(0).look()));
    }

    #[test]
    fn color_filters_take_the_default_look_through_four_filters() {
        assert_eq!(
            names(Variants::COLOR_FILTERS),
            ["row-grayscale", "row-red-green", "row-red-green-weak-red", "row-blue-yellow"]
        );
        assert_eq!(Variants::COLOR_FILTERS.count(), 4);
        let kinds: Vec<_> = Variants::COLOR_FILTERS.each().filter_map(Variant::filter).collect();
        let kinds: Vec<_> = kinds.into_iter().map(|(kind, _)| kind).collect();
        assert_eq!(
            kinds,
            [Kind::Grayscale, Kind::RedGreen, Kind::RedGreenWeakRed, Kind::BlueYellow]
        );
        assert!(Variants::COLOR_FILTERS.each().all(|variant| variant.look() == Variant(0).look()));
        assert!(Variants::COLOR_FILTERS.each().all(|variant| variant.width().is_none()));
        // The others take no filter and nothing else takes a width.
        let others = Variants::ALL | Variants::SIZE_CLASSES;
        assert!(others.each().all(|variant| variant.filter().is_none()));
        assert_eq!(
            Variants::ALL.union(Variants::SIZE_CLASSES).union(Variants::COLOR_FILTERS).count(),
            u32::from(VARIANTS)
        );
    }

    #[test]
    fn whoever_shows_a_kept_picture_knows_the_name_of_each_variant() {
        let every = Variants::ALL | Variants::SIZE_CLASSES | Variants::COLOR_FILTERS;
        assert_eq!(names(every)[1..], kept::VARIANTS.map(|variant| format!("row-{variant}")));
    }

    #[test]
    fn a_variant_is_a_picture_or_a_checksum_and_never_both() {
        let schemes = Variants::SCHEMES.as_checksums();
        assert_eq!(names(schemes), names(Variants::SCHEMES));
        assert!(schemes.each().all(|variant| schemes.is_checksum(variant)));
        for looks in [Variants::DEFAULT | schemes, schemes | Variants::DEFAULT] {
            assert_eq!(looks.count(), 3);
            assert!(!looks.is_checksum(Variant(0)));
            assert_eq!(looks.each().filter(|&variant| looks.is_checksum(variant)).count(), 2);
        }
        assert_eq!((Variants::DEFAULT | schemes).as_checksums(), schemes);
    }

    #[test]
    fn variants_name_any_subset() {
        let two = Variants::DEFAULT | Variants::one(Scheme::Light, 200, Direction::RightToLeft);
        assert_eq!(names(two), ["row", "row-light-200-rtl"]);
        let union = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight)
            .union(Variants::SIZE_CLASSES);
        assert_eq!(union.count(), 4);
        let both = Variants::DEFAULT | Variants::COLOR_FILTERS;
        assert_eq!(names(both)[..2], ["row", "row-grayscale"]);
        assert_eq!(Variants::one(Scheme::Dark, 100, Direction::LeftToRight), Variants::DEFAULT);
    }

    #[test]
    #[should_panic(expected = "a variant's text size is 100 or 200 percent")]
    fn a_variant_takes_100_or_200_percent_text() {
        let _ = Variants::one(Scheme::Dark, 150, Direction::LeftToRight);
    }

    #[test]
    fn a_crop_keeps_the_rectangle_inside_the_picture() {
        // Each pixel's red is its column and its green its row.
        let data =
            (0..3_u8).flat_map(|row| (0..4_u8).flat_map(move |column| [column, row, 0, 255]));
        let picture = Picture { width: 4, height: 3, data: data.collect() };
        let part = cropped(&picture, (0, 0), [1, 1, 2, 5]);
        assert_eq!((part.width, part.height), (2, 2));
        assert_eq!(part.data, [1, 1, 0, 255, 2, 1, 0, 255, 1, 2, 0, 255, 2, 2, 0, 255]);
        let outside = cropped(&picture, (0, 0), [9, 0, 2, 2]);
        assert_eq!((outside.width, outside.height), (0, 2));
    }
}
