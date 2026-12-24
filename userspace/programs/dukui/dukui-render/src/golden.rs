// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden-image harness (section 40.2 of the DukUI design): a scene
//! drawn on the scalar path by one thread and by several, compared byte
//! for byte with the PNG file kept beside a test.
//!
//! `DUKUI_BLESS=1` in the environment writes the files again; a changed
//! image is reviewed as any other change is. A scene that does not match
//! is written to the test's temporary folder, and the failure names both
//! files. [`Golden::finish`] reports every failure of a test at once.
//!
//! The harness is for DukUI's tests and for apps' own: it needs the
//! `testing` feature, which draws at the scalar SIMD level.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use vello_common::fearless_simd::Level;

use crate::scene::Scene;
use crate::tiles::{CallingThread, Pixels, Renderer, TileWorkers};

/// `count` threads taking tiles in turn.
#[derive(Clone, Copy, Debug)]
pub struct Threads(pub usize);

impl TileWorkers for Threads {
    fn run(&self, pieces: usize, piece: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        let work = || {
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                if at >= pieces {
                    break;
                }
                piece(at);
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..self.0 {
                scope.spawn(work);
            }
            work();
        });
    }
}

/// A scene's pixels: RGBA, 8 bits a channel, row after row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its width in device pixels.
    pub width: u16,
    /// Its height in device pixels.
    pub height: u16,
    /// Its pixels.
    pub data: Vec<u8>,
}

impl Picture {
    /// The pictures `panels` in rows of `columns`, with a gray line around
    /// each. A column is as wide as its widest panel and a row as tall as
    /// its tallest; a smaller panel sits at the top left of its cell.
    ///
    /// # Panics
    ///
    /// If `panels` is empty or the sheet is larger than a picture can be.
    #[must_use]
    pub fn sheet(panels: &[Picture], columns: usize) -> Picture {
        const GAP: usize = 4;
        assert!(!panels.is_empty(), "a sheet has panels");
        let rows = panels.len().div_ceil(columns);
        let widest = |column: usize| {
            panels.iter().skip(column).step_by(columns).map(|p| usize::from(p.width)).max()
        };
        let tallest = |row: usize| {
            panels.iter().skip(row * columns).take(columns).map(|p| usize::from(p.height)).max()
        };
        let lefts: Vec<usize> = (0..columns)
            .scan(GAP, |at, column| {
                let left = *at;
                *at += widest(column).unwrap_or(0) + GAP;
                Some(left)
            })
            .collect();
        let tops: Vec<usize> = (0..rows)
            .scan(GAP, |at, row| {
                let top = *at;
                *at += tallest(row).unwrap_or(0) + GAP;
                Some(top)
            })
            .collect();
        let across = lefts[columns - 1] + widest(columns - 1).unwrap_or(0) + GAP;
        let down = tops[rows - 1] + tallest(rows - 1).unwrap_or(0) + GAP;
        let mut data = [0x80, 0x80, 0x80, 0xFF].repeat(across * down);
        for (number, panel) in panels.iter().enumerate() {
            let (left, top) = (lefts[number % columns], tops[number / columns]);
            let width = usize::from(panel.width);
            for row in 0..usize::from(panel.height) {
                let to = ((top + row) * across + left) * 4;
                data[to..to + width * 4]
                    .copy_from_slice(&panel.data[row * width * 4..][..width * 4]);
            }
        }
        Picture {
            width: u16::try_from(across).expect("a sheet no wider than a picture can be"),
            height: u16::try_from(down).expect("a sheet no taller than a picture can be"),
            data,
        }
    }
}

/// The pixels of `scene` for a window of `width` by `height` logical
/// pixels, drawn by `renderer` on `workers`.
///
/// # Panics
///
/// If the window is larger than a picture can be, 65535 pixels a side.
#[must_use]
pub fn draw(
    scene: &Scene,
    width: f64,
    height: f64,
    renderer: &Renderer,
    workers: &dyn TileWorkers,
) -> Picture {
    let scale = scene.scale();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a window's size in pixels, which `Pixels` checks to fit"
    )]
    let (width, height) = ((width * scale).ceil() as u16, (height * scale).ceil() as u16);
    let mut data = vec![0; usize::from(width) * usize::from(height) * 4];
    let mut pixels =
        Pixels::new(&mut data, width, height, usize::from(width) * 4).expect("room for the pixels");
    renderer.draw(scene, &mut pixels, None, workers);
    Picture { width, height, data }
}

/// A renderer on the scalar path, whose pixels are the same on every
/// processor and every host.
#[must_use]
pub fn scalar_renderer() -> Renderer {
    Renderer::with_level(Level::fallback())
}

/// A test's golden images: a folder of PNG files, and what has failed to
/// match so far.
#[derive(Debug)]
pub struct Golden {
    folder: PathBuf,
    kept: PathBuf,
    bless: bool,
    renderer: Renderer,
    failures: Vec<String>,
}

impl Golden {
    /// The images in `folder`; a picture that fails to match is kept in
    /// `kept`, which is made when it is needed. An integration test's
    /// place for it is Cargo's `CARGO_TARGET_TMPDIR`.
    #[must_use]
    pub fn new(folder: impl Into<PathBuf>, kept: impl Into<PathBuf>) -> Golden {
        Golden {
            folder: folder.into(),
            kept: kept.into(),
            bless: std::env::var_os("DUKUI_BLESS").is_some_and(|value| value == "1"),
            renderer: scalar_renderer(),
            failures: Vec::new(),
        }
    }

    /// Draws `scene` for a window of `width` by `height` logical pixels on
    /// the calling thread and on each of `thread_counts` threads, and
    /// compares the pixels with the image named `name`. Every count must
    /// draw the same bytes as the first.
    pub fn check(
        &mut self,
        name: &str,
        scene: &Scene,
        (width, height): (f64, f64),
        thread_counts: &[usize],
    ) {
        self.check_with(name, thread_counts, |renderer, workers| {
            draw(scene, width, height, renderer, workers)
        });
    }

    /// As [`Golden::check`] for an image that `render` makes with the
    /// renderer and the workers it is given: several scenes drawn into
    /// one sheet, say.
    pub fn check_with(
        &mut self,
        name: &str,
        thread_counts: &[usize],
        render: impl Fn(&Renderer, &dyn TileWorkers) -> Picture,
    ) {
        let one = render(&self.renderer, &CallingThread);
        for &count in thread_counts {
            if render(&self.renderer, &Threads(count)) != one {
                self.failures.push(format!("{name}: {count} threads drew other bytes than one"));
            }
        }
        let path = self.folder.join(format!("{name}.png"));
        if self.bless {
            write_png(&path, &one);
        } else if read_png(&path).as_ref() != Some(&one) {
            let kept = self.kept.join(format!("{name}.png"));
            write_png(&kept, &one);
            self.failures.push(format!(
                "{name}: drawn as {}, not as {}",
                kept.display(),
                path.display()
            ));
        }
    }

    /// Ends the test.
    ///
    /// # Panics
    ///
    /// If any image failed to match, naming each.
    pub fn finish(self) {
        assert!(
            self.failures.is_empty(),
            "{}\nDUKUI_BLESS=1 writes the images again",
            self.failures.join("\n")
        );
    }
}

fn write_png(path: &Path, picture: &Picture) {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).unwrap_or_else(|why| panic!("{}: {why}", folder.display()));
    }
    let size = (picture.width.into(), picture.height.into());
    write(path, size, &picture.data, png::Compression::High)
        .unwrap_or_else(|why| panic!("{}: {why}", path.display()));
}

/// Writes `pixels`, rows of `width` pixels of red, green, blue and alpha,
/// to the PNG file `path`, quickly rather than small.
///
/// # Errors
///
/// When the file cannot be written.
pub fn save(path: &Path, (width, height): (u32, u32), pixels: &[u8]) -> std::io::Result<()> {
    write(path, (width, height), pixels, png::Compression::Fast)
}

fn write(
    path: &Path,
    (width, height): (u32, u32),
    pixels: &[u8],
    compression: png::Compression,
) -> std::io::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(compression);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    Ok(writer.finish()?)
}

fn read_png(path: &Path) -> Option<Picture> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    assert_eq!((info.color_type, info.bit_depth), (png::ColorType::Rgba, png::BitDepth::Eight));
    data.truncate(info.buffer_size());
    Some(Picture {
        width: u16::try_from(info.width).ok()?,
        height: u16::try_from(info.height).ok()?,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::Picture;

    fn panel(shade: u8) -> Picture {
        Picture { width: 2, height: 1, data: [shade, shade, shade, 255].repeat(2) }
    }

    #[test]
    fn a_sheet_sets_its_panels_in_rows_with_a_line_between() {
        let sheet = Picture::sheet(&[panel(1), panel(2), panel(3)], 2);
        assert_eq!((sheet.width, sheet.height), (2 * 2 + 3 * 4, 2 + 3 * 4));
        let at = |x: usize, y: usize| sheet.data[(y * usize::from(sheet.width) + x) * 4];
        assert_eq!((at(4, 4), at(10, 4), at(4, 9)), (1, 2, 3));
        assert_eq!(at(0, 0), 0x80);
        assert_eq!(at(6, 4), 0x80, "the line between two panels");
    }

    #[test]
    fn a_smaller_panel_sits_at_the_top_left_of_its_cell() {
        let big = Picture { width: 4, height: 2, data: [9, 9, 9, 255].repeat(8) };
        let sheet = Picture::sheet(&[big, panel(1)], 2);
        assert_eq!((sheet.width, sheet.height), (4 + 2 + 3 * 4, 2 + 2 * 4));
        let at = |x: usize, y: usize| sheet.data[(y * usize::from(sheet.width) + x) * 4];
        assert_eq!((at(4, 4), at(12, 4)), (9, 1));
        assert_eq!(at(12, 5), 0x80, "under the smaller panel");
    }
}
