// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picture behind the windows: which picture and which cut of it goes
//! on each screen ([`assign`]), a screen's pixels ([`Painter`]), and how
//! light they are where a taskbar lies ([`behind`]).
//!
//! The system's pictures are the SVG drawings in [`DIR`], each drawn at the
//! screen's size. A picture that does not read gives way to `twilight`, and
//! that one to a plain color, with the reason said once. A screen's pixels
//! that took long to make are kept in `~/.cache/desktopd/`; removing that
//! folder only costs the time to make them again.

pub mod behind;
mod draw;
pub mod slides;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dukui::style::Scheme;
use dukui_render::image::{Format, Header, Image, probe};
use settings_file::desktop::{Fit, Picture, Wallpaper};

use crate::store;

pub use draw::draw;

/// Where the system's pictures are.
pub const DIR: &str = "/system/resources/wallpapers";

/// The copies' folder below the home folder.
pub const CACHE: &str = ".cache/desktopd";

/// The picture when none other can be shown, and the one the light theme
/// has for it.
const DEFAULT: &str = "twilight";
const DEFAULT_LIGHT: &str = "daybreak";

/// The plain colors behind a picture that leaves a part of the screen
/// free, or instead of one: red, green and blue.
const DARK_GROUND: [u8; 3] = [0x0c, 0x1a, 0x30];
const LIGHT_GROUND: [u8; 3] = [0xc8, 0xdc, 0xf0];

/// What every screen shows in high contrast, where a picture would take
/// from what lies on it.
const CONTRAST_GROUND: [u8; 3] = [0, 0, 0];

/// The most bytes of a picture's file.
const FILE_MOST: u64 = 64 * 1024 * 1024;

/// The longest side of a screen, and the most pixels: past any screen there
/// is, and a bound on what one copy takes.
const SIDE_MOST: u32 = 16384;
const PIXELS_MOST: u64 = 64 * 1024 * 1024;

/// The most copies kept, and how long making one takes before it is worth
/// keeping.
const COPIES_MOST: usize = 12;
const SLOW: Duration = Duration::from_millis(40);

/// The most reasons remembered as said.
const SAID_MOST: usize = 64;

/// A screen, as the window server has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Its key in the settings files.
    pub key: String,
    /// Its place in the whole layout, in points.
    pub x: i32,
    /// As `x`, down.
    pub y: i32,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Pixels to a point.
    pub scale: f64,
}

/// The area a picture is laid over, in one screen's pixels from its top
/// left: the screen itself, or all screens for a picture that spans them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Canvas {
    /// Its left edge.
    pub left: i64,
    /// Its top edge.
    pub top: i64,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
}

/// What goes on one screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The screen.
    pub screen: Screen,
    /// The picture.
    pub picture: Picture,
    /// How it is laid on the canvas.
    pub fit: Fit,
    /// What it is laid over.
    pub canvas: Canvas,
    /// Whether the picture has the theme's side.
    pub match_theme: bool,
    /// Whether it is a slide show's, which is soon another: its pixels are
    /// then not worth a copy on the disk.
    pub passing: bool,
}

/// Where the whole of a picture lies, in a screen's pixels; what reaches
/// past the screen is cut away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    /// Its left edge.
    pub left: i64,
    /// Its top edge.
    pub top: i64,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// Whether it is repeated from there in both directions.
    pub tile: bool,
}

/// `value` rounded to a whole number within an `i64`.
fn whole(value: f64) -> i64 {
    // A float past the range saturates, and no screen is near it.
    #[expect(clippy::cast_possible_truncation, reason = "see above")]
    let whole = value.round() as i64;
    whole
}

/// `value` rounded to a length of at least 1.
fn length(value: f64) -> u32 {
    u32::try_from(whole(value).max(1)).unwrap_or(u32::MAX)
}

/// The most desktops of one screen that are given pictures of their own.
/// Each is a screen's pixels held twice, here for a moment and in the window
/// server, and past this many that is memory better left to the apps.
const OWN_MOST: usize = 16;

/// The pictures of those desktops of `shown`'s screen that have their own,
/// each with its number from 0, as the window server counts them. A picture
/// that spans the screens leaves them none.
#[must_use]
pub fn desktops(settings: &Wallpaper, shown: &Shown) -> Vec<(u32, Shown)> {
    let own = settings.screens.get(&shown.screen.key).filter(|_| !settings.span);
    let of = |(&number, picture): (&u32, &Picture)| {
        let its = Shown { picture: picture.clone(), passing: false, ..shown.clone() };
        (number.saturating_sub(1), its)
    };
    own.into_iter().flat_map(|own| own.desktops.iter()).take(OWN_MOST).map(of).collect()
}

/// Which picture each screen shows and over what. A picture that spans the
/// screens is every screen's, and its canvas is the box around them all.
#[must_use]
pub fn assign(settings: &Wallpaper, screens: &[Screen]) -> Vec<Shown> {
    let points = |s: &Screen| {
        let (x, y) = (f64::from(s.x), f64::from(s.y));
        (x, y, x + f64::from(s.width) / s.scale, y + f64::from(s.height) / s.scale)
    };
    let around = screens
        .iter()
        .map(points)
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
    screens
        .iter()
        .map(|screen| {
            let own = settings.screens.get(&screen.key).filter(|_| !settings.span);
            let canvas = match around.filter(|_| settings.span) {
                Some((left, top, right, bottom)) => Canvas {
                    left: whole((left - f64::from(screen.x)) * screen.scale),
                    top: whole((top - f64::from(screen.y)) * screen.scale),
                    width: length((right - left) * screen.scale),
                    height: length((bottom - top) * screen.scale),
                },
                None => Canvas { left: 0, top: 0, width: screen.width, height: screen.height },
            };
            Shown {
                screen: screen.clone(),
                picture: own
                    .and_then(|o| o.picture.clone())
                    .unwrap_or_else(|| settings.picture.clone()),
                fit: own.and_then(|o| o.fit).unwrap_or(settings.fit),
                canvas,
                match_theme: settings.match_theme,
                passing: false,
            }
        })
        .collect()
}

/// Where a picture of `width` by `height` lies when `fit` lays it over
/// `canvas`.
#[must_use]
pub fn cut(fit: Fit, canvas: Canvas, (width, height): (u32, u32)) -> Cut {
    let (width, height) = (width.max(1), height.max(1));
    let across = f64::from(canvas.width) / f64::from(width);
    let down = f64::from(canvas.height) / f64::from(height);
    let scaled = |by: f64| (length(f64::from(width) * by), length(f64::from(height) * by));
    let (w, h) = match fit {
        Fit::Fill => scaled(across.max(down)),
        Fit::Fit => scaled(across.min(down)),
        Fit::Stretch => (canvas.width, canvas.height),
        Fit::Center | Fit::Tile => (width, height),
    };
    let tile = fit == Fit::Tile;
    let middle = |from: i64, of: u32, size: u32| {
        if tile { from } else { from + (i64::from(of) - i64::from(size)).div_euclid(2) }
    };
    Cut {
        left: middle(canvas.left, canvas.width, w),
        top: middle(canvas.top, canvas.height, h),
        width: w,
        height: h,
        tile,
    }
}

/// A screen's pixels, XRGB8888 (blue first), and what to say of pictures
/// that were not shown.
#[derive(Debug)]
pub struct Drawn {
    /// Four bytes a pixel, rows from the top.
    pub pixels: Vec<u8>,
    /// Why a picture was passed over, each reason once in a painter's life.
    pub said: Vec<String>,
    /// Whether the picture that was asked for is not the one made.
    pub failed: bool,
}

/// Makes screens' pixels.
#[derive(Debug)]
pub struct Painter {
    pictures: PathBuf,
    cache: Option<PathBuf>,
    said: BTreeSet<String>,
    slow: Duration,
}

impl Painter {
    /// A painter of the system's pictures in `pictures`, which is [`DIR`]
    /// but in tests, that keeps its copies in `cache`.
    #[must_use]
    pub fn new(pictures: PathBuf, cache: Option<PathBuf>) -> Painter {
        Painter { pictures, cache, said: BTreeSet::new(), slow: SLOW }
    }

    /// The file of the system's picture `name` for the theme.
    fn named(&self, name: &str, light: bool) -> io::Result<PathBuf> {
        if name.is_empty() || name.contains(['/', '.']) {
            return Err(io::Error::other(format!("{name} is not a picture's name")));
        }
        let file = |name: &str| self.pictures.join(format!("{name}.svg"));
        if light {
            let side = self.pictures.join(format!("{name}.light.svg"));
            if side.is_file() {
                return Ok(side);
            }
            if name == DEFAULT {
                return Ok(file(DEFAULT_LIGHT));
            }
        }
        Ok(file(name))
    }

    /// The pixels of what `shown` says in `scheme`, which in high contrast
    /// is no picture. A screen of no size or past any there is gets none.
    pub fn paint(&mut self, shown: &Shown, scheme: Scheme) -> Drawn {
        let (width, height) = (shown.screen.width, shown.screen.height);
        let mut said = Vec::new();
        let possible = (1..=SIDE_MOST).contains(&width)
            && (1..=SIDE_MOST).contains(&height)
            && u64::from(width) * u64::from(height) <= PIXELS_MOST;
        if !possible {
            return Drawn { pixels: Vec::new(), said, failed: false };
        }
        let plain = |[r, g, b]: [u8; 3]| [b, g, r, 0xff].repeat(width as usize * height as usize);
        let mut failed = false;
        let light = match scheme {
            Scheme::HighContrast => {
                return Drawn { pixels: plain(CONTRAST_GROUND), said, failed };
            }
            scheme => scheme == Scheme::Light,
        };
        let ground = if light { LIGHT_GROUND } else { DARK_GROUND };
        let side = light && shown.match_theme;
        let chosen = match &shown.picture {
            Picture::Named(name) => self.named(name, side),
            Picture::File(path) => Ok(path.clone()),
            Picture::Color(color) => {
                let [_, r, g, b] = color.to_be_bytes();
                return Drawn { pixels: plain([r, g, b]), said, failed };
            }
        };
        let mut tried = None;
        for chosen in [chosen, self.named(DEFAULT, side)] {
            let made = chosen.and_then(|path| {
                if tried.as_ref() == Some(&path) {
                    return Ok(None);
                }
                tried = Some(path.clone());
                self.pixels_of(&path, shown, ground)
                    .map(Some)
                    .map_err(|why| io::Error::other(format!("{}: {why}", path.display())))
            });
            match made {
                Ok(Some(pixels)) => return Drawn { pixels, said, failed },
                Ok(None) => {}
                Err(why) => {
                    failed = true;
                    let why = why.to_string();
                    if self.said.len() < SAID_MOST && self.said.insert(why.clone()) {
                        said.push(why);
                    }
                }
            }
        }
        Drawn { pixels: plain(ground), said, failed }
    }

    /// The pixels made of the picture at `path`, or a kept copy of them.
    fn pixels_of(&self, path: &Path, shown: &Shown, ground: [u8; 3]) -> io::Result<Vec<u8>> {
        let (width, height) = (shown.screen.width, shown.screen.height);
        let found = fs::metadata(path)?;
        let changed = found.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
        // What the pixels are made from: a change of any of it makes others.
        let made_of = format!(
            "{path:?} {} {} {:?} {:?} {width}x{height} {} {ground:?}",
            changed.as_nanos(),
            found.len(),
            shown.fit,
            shown.canvas,
            shown.screen.scale,
        );
        let copy = self.cache.as_ref().map(|folder| {
            folder.join(format!("{:016x}-{width}x{height}.xrgb", hash(made_of.as_bytes())))
        });
        let size = u64::from(width) * u64::from(height) * 4;
        if let Some(copy) = &copy
            && let Some(pixels) = kept(copy, size)
        {
            return Ok(pixels);
        }
        let start = Instant::now();
        let bytes = store::read(path, FILE_MOST)?;
        let (image, cut) = decoded(&bytes, shown)?;
        let pixels = draw(&image, cut, width, height, ground);
        if let Some(copy) = &copy
            && !shown.passing
            && start.elapsed() >= self.slow
        {
            // Without a copy the next start makes the pixels again.
            if store::replace(copy, &pixels).is_ok() {
                drop_oldest(copy.parent().unwrap_or(Path::new(".")));
            }
        }
        Ok(pixels)
    }
}

/// The picture in `bytes`, decoded no larger than `shown` needs, and where
/// it goes.
fn decoded(bytes: &[u8], shown: &Shown) -> io::Result<(Image, Cut)> {
    let failed = |why| io::Error::other(format!("{why}"));
    let header: Header = probe(bytes).map_err(failed)?;
    let drawing = header.format() == Format::Svg;
    let at_own_size = matches!(shown.fit, Fit::Center | Fit::Tile);
    let mut own = (u32::from(header.width()), u32::from(header.height()));
    // A drawing has a size in points, a raster picture one in pixels.
    if drawing && at_own_size {
        let scale = shown.screen.scale;
        own = (length(f64::from(own.0) * scale), length(f64::from(own.1) * scale));
    }
    let cut = cut(shown.fit, shown.canvas, own);
    let side = |length: u32| u16::try_from(length).unwrap_or(u16::MAX);
    let image = if at_own_size && !drawing {
        Image::decode(bytes)
    } else {
        // The smallest box of the picture's shape that covers the cut.
        let by =
            (f64::from(cut.width) / f64::from(own.0)).max(f64::from(cut.height) / f64::from(own.1));
        let wide = side(length((f64::from(own.0) * by).ceil()));
        let high = side(length((f64::from(own.1) * by).ceil()));
        Image::decode_within(bytes, wide, high)
    };
    Ok((image.map_err(failed)?, cut))
}

/// FNV-1a, which names a copy the same in every build.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The copy at `path` if it has exactly `size` bytes, marked as used.
fn kept(path: &Path, size: u64) -> Option<Vec<u8>> {
    if fs::metadata(path).ok()?.len() != size {
        return None;
    }
    let pixels = store::read(path, size).ok().filter(|p| p.len() as u64 == size)?;
    // A copy that cannot be marked is only dropped sooner.
    let _ = File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()));
    Some(pixels)
}

/// Removes the copies in `folder` used longest ago, past [`COPIES_MOST`].
fn drop_oldest(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut copies: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "xrgb"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    copies.sort();
    let past = copies.len().saturating_sub(COPIES_MOST);
    for (_, path) in &copies[..past] {
        // One that stays is tried again after the next write.
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests;
