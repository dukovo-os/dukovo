// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of a test app's window and of its elements (section 23.3
//! of the design), through `dukui_render::golden`.
//!
//! An image is the window's last frame, drawn again on the scalar path on
//! one thread and on two, so it is the same on every machine and with
//! any number of workers, and compared byte for byte with the PNG file in
//! the app's `tests/golden/`. `DUKUI_BLESS=1` writes the files instead.
//! A variant is taken by setting the look a person would set, letting the
//! window settle, and setting the test's own look back afterward.

use std::ops::BitOr;
use std::path::PathBuf;
use std::sync::Arc;

use dukui_render::golden::{self, Golden, Picture};
use dukui_render::scene::Scene;

use super::{Direction, Found, TestApp};
use crate::style::Scheme;

/// The thread counts each image is drawn with beside one thread, which
/// must draw the same bytes.
const THREADS: &[usize] = &[2];

/// The window's widths for the size classes, in points: compact, regular
/// and expanded (section 11.7).
const SIZE_CLASS_WIDTHS: [(&str, u32); 3] =
    [("compact", 400), ("regular", 800), ("expanded", 1280)];

/// The schemes in a variant's number, in order.
const SCHEMES: [(Scheme, &str); 3] =
    [(Scheme::Dark, "dark"), (Scheme::Light, "light"), (Scheme::HighContrast, "high-contrast")];

/// The text sizes in a variant's number, in percent, in order.
const TEXT_SIZES: [u32; 2] = [100, 200];

/// The directions in a variant's number, in order.
const DIRECTIONS: [(Direction, &str); 2] =
    [(Direction::LeftToRight, "ltr"), (Direction::RightToLeft, "rtl")];

/// The looks a golden image is taken in: the three schemes crossed with
/// 100 and 200 percent text and both directions, and the window at each
/// size class, in any subset.
///
/// The English pseudo-locale `en-XA` and windowd's color filters are not
/// among them: the first waits on the pseudo-locale, and the second on
/// windowd's filter matrices (`docs/deferred.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variants(u16);

impl Variants {
    /// The default: dark, 100 percent text, left to right.
    pub const DEFAULT: Variants = Variants(1);
    /// The three schemes crossed with 100 and 200 percent text and both
    /// directions: twelve images.
    pub const ALL: Variants = Variants(0x0fff);
    /// The window at a compact, a regular and an expanded width, in the
    /// default look.
    pub const SIZE_CLASSES: Variants = Variants(0x7000);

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
        Variants(1 << (scheme * 4 + text * 2 + direction))
    }

    /// These variants and `other`'s.
    #[must_use]
    pub const fn union(self, other: Variants) -> Variants {
        Variants(self.0 | other.0)
    }

    /// How many images these variants take.
    #[must_use]
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// Each variant, in order.
    fn each(self) -> impl Iterator<Item = Variant> {
        (0..15).filter(move |bit| self.0 & (1 << bit) != 0).map(Variant)
    }
}

impl BitOr for Variants {
    type Output = Variants;

    fn bitor(self, other: Variants) -> Variants {
        self.union(other)
    }
}

/// One variant, by its number in [`Variants`]: the looks first, then the
/// size classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Variant(u16);

impl Variant {
    /// Its scheme, text size and direction.
    fn look(self) -> (Scheme, u32, Direction) {
        let look = usize::from(if self.0 < 12 { self.0 } else { 0 });
        (SCHEMES[look / 4].0, TEXT_SIZES[look / 2 % 2], DIRECTIONS[look % 2].0)
    }

    /// The window's width it takes, for a size class.
    fn width(self) -> Option<u32> {
        let class = usize::from(self.0.checked_sub(12)?);
        Some(SIZE_CLASS_WIDTHS[class].1)
    }

    /// The image's name for the test's `name`: `name` itself in the
    /// default variant, and otherwise `name-light-200-rtl` or
    /// `name-compact`.
    fn name(self, name: &str) -> String {
        if let Some(class) = self.0.checked_sub(12) {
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

/// The folder of the app's golden images: `tests/golden/` beside the
/// `Cargo.toml` of the crate whose test runs, as Cargo names it.
fn golden_folder() -> PathBuf {
    let crate_folder =
        std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(PathBuf::new, PathBuf::from);
    crate_folder.join("tests/golden")
}

/// Where an image that does not match is kept for review.
fn kept_folder() -> PathBuf {
    std::env::temp_dir().join("dukui-golden")
}

impl TestApp {
    /// Compares the window with `tests/golden/<name>.png` in the default
    /// variant: dark, 100 percent text, left to right.
    ///
    /// # Panics
    ///
    /// When the window draws other pixels than the image, naming both
    /// files; `DUKUI_BLESS=1` writes the image instead.
    pub fn snapshot(&mut self, name: &str) {
        self.snapshot_in(name, Variants::DEFAULT);
    }

    /// Compares the window with an image for each of `variants`:
    /// `<name>.png` for the default, `<name>-light-200-rtl.png` and the
    /// like for the others, and `<name>-compact.png` and the like for the
    /// size classes.
    ///
    /// # Panics
    ///
    /// As [`TestApp::snapshot`], once for every variant that differs.
    pub fn snapshot_in(&mut self, name: &str, variants: Variants) {
        let mut golden = Golden::new(golden_folder(), kept_folder());
        self.take(&mut golden, name, variants, None);
        golden.finish();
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
        let kept = (self.look.scheme, self.look.text_size, self.direction, self.size);
        for variant in variants.each() {
            let (scheme, text_size, direction) = variant.look();
            self.look.scheme = scheme;
            self.look.text_size = text_size;
            self.direction = Some(direction);
            if let Some(width) = variant.width() {
                self.size.0 = width;
            }
            self.apply_look();
            let (scene, size) = self.scene();
            let crop = element.map(|id| self.pixels_of(id, &scene));
            golden.check_with(&variant.name(name), THREADS, |renderer, workers| {
                let picture = golden::draw(&scene, size.0, size.1, renderer, workers);
                match crop {
                    Some(rect) => cropped(&picture, rect),
                    None => picture,
                }
            });
        }
        (self.look.scheme, self.look.text_size, self.direction, self.size) = kept;
        self.apply_look();
    }

    /// The window's last frame, and its size in logical pixels.
    pub(super) fn scene(&mut self) -> (Arc<Scene>, (f64, f64)) {
        self.show();
        let engine = self.engine_mut();
        let scene = engine.host.scene().cloned().expect("the window has drawn a frame");
        let text_size = engine.host.tree().env().text_size;
        let size = engine.host.size();
        (scene, (f64::from(size.width) / text_size, f64::from(size.height) / text_size))
    }

    /// The pixels of the screen reader's node `id` in `scene`: left, top,
    /// width and height. The reader's places are in the window's points,
    /// and the scene has the screen's pixels a point times the text size
    /// a logical pixel.
    fn pixels_of(&self, id: u32, scene: &Scene) -> [usize; 4] {
        let node = self.tree().node(id).expect("the element is in the window");
        let Some(at) = node.at else {
            panic!("{} has no place on screen to take", super::found::described(node));
        };
        let scale = scene.scale() / self.engine().host.tree().env().text_size;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a place in a window, which is no larger than a picture"
        )]
        let pixels = at.map(|logical| (f64::from(logical.max(0)) * scale).round() as usize);
        pixels
    }
}

/// The rectangle `[left, top, width, height]` of `picture`, inside it.
fn cropped(picture: &Picture, [left, top, width, height]: [usize; 4]) -> Picture {
    let (across, down) = (usize::from(picture.width), usize::from(picture.height));
    let left = left.min(across);
    let top = top.min(down);
    let width = width.min(across - left);
    let height = height.min(down - top);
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
        let mut golden = Golden::new(golden_folder(), kept_folder());
        let id = self.id();
        self.app().take(&mut golden, name, Variants::DEFAULT, Some(id));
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
    fn size_classes_take_the_default_look_at_three_widths() {
        assert_eq!(names(Variants::SIZE_CLASSES), ["row-compact", "row-regular", "row-expanded"]);
        let widths: Vec<_> = Variants::SIZE_CLASSES.each().map(Variant::width).collect();
        assert_eq!(widths, [Some(400), Some(800), Some(1280)]);
        assert!(Variants::SIZE_CLASSES.each().all(|variant| variant.look() == Variant(0).look()));
    }

    #[test]
    fn variants_name_any_subset() {
        let two = Variants::DEFAULT | Variants::one(Scheme::Light, 200, Direction::RightToLeft);
        assert_eq!(names(two), ["row", "row-light-200-rtl"]);
        let union = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight)
            .union(Variants::SIZE_CLASSES);
        assert_eq!(union.count(), 4);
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
        let part = cropped(&picture, [1, 1, 2, 5]);
        assert_eq!((part.width, part.height), (2, 2));
        assert_eq!(part.data, [1, 1, 0, 255, 2, 1, 0, 255, 1, 2, 0, 255, 2, 2, 0, 255]);
        let outside = cropped(&picture, [9, 0, 2, 2]);
        assert_eq!((outside.width, outside.height), (0, 2));
    }
}
