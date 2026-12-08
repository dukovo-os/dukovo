// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Alpha masks, run-length coded: how the mark and the boot menu's letters
//! are kept (ADR 0964).
//!
//! A mask is a little-endian header, its width (`u16`), height (`u16`)
//! and the length of its runs in bytes (`u32`), then the runs, row after
//! row; no run crosses the end of a row. A run starts with a byte `c`:
//!
//! | `c`          | Pixels                                       |
//! | ------------ | -------------------------------------------- |
//! | `0x00..0x40` | `c + 1` clear (alpha 0)                       |
//! | `0x40..0x80` | `c - 0x3f` solid (alpha 255)                  |
//! | `0x80..`     | `c - 0x7f`, each with its alpha in a byte after |
//!
//! The edges of a shape are the only pixels between clear and solid, so a
//! mask is a few bytes a row. [`Mask::parse`] checks every row's runs once,
//! so drawing never meets a short row. The file [`mark`] reads, `marks.bin`
//! beside this file, is "DKMK", a version byte (1), the count of masks and
//! the masks one after another; `ob` writes it from `image/boot/mark.svg`
//! with resvg and checks in `ob lint` that it still matches.

/// The mark at each height the screens draw it: 44 pixels on a menu and 64
/// on the startup screen, at each [`crate::Scale`].
static MARKS: &[u8] = include_bytes!("marks.bin");

/// The first bytes of the marks' file.
const MARKS_MAGIC: &[u8; 4] = b"DKMK";
/// The version of the marks' file.
const MARKS_VERSION: u8 = 1;
/// The bytes of a mask's header.
const HEADER: usize = 8;

/// Why a mask cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskError {
    /// The bytes end before the header or the runs do.
    Short,
    /// A row's runs do not make exactly its width, or runs are left over.
    Rows,
}

/// A run-length coded alpha mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mask<'a> {
    width: usize,
    height: usize,
    runs: &'a [u8],
}

/// One run of a row.
enum Run<'a> {
    Clear(usize),
    Solid(usize),
    Alphas(&'a [u8]),
}

/// Reads the run at the start of `runs`: the run and the bytes it takes.
fn run(runs: &[u8]) -> Result<(Run<'_>, usize), MaskError> {
    let (&code, rest) = runs.split_first().ok_or(MaskError::Short)?;
    Ok(match code {
        0x00..0x40 => (Run::Clear(usize::from(code) + 1), 1),
        0x40..0x80 => (Run::Solid(usize::from(code) - 0x3f), 1),
        _ => {
            let count = usize::from(code) - 0x7f;
            let alphas = rest.get(..count).ok_or(MaskError::Short)?;
            (Run::Alphas(alphas), 1 + count)
        }
    })
}

impl Run<'_> {
    fn pixels(&self) -> usize {
        match *self {
            Run::Clear(count) | Run::Solid(count) => count,
            Run::Alphas(alphas) => alphas.len(),
        }
    }
}

impl<'a> Mask<'a> {
    /// The mask at the start of `bytes`, which may go on past it.
    ///
    /// # Errors
    ///
    /// [`MaskError`] when the header or the runs are short or a row's
    /// runs do not make its width.
    pub fn parse(bytes: &'a [u8]) -> Result<Mask<'a>, MaskError> {
        let header = bytes.get(..HEADER).ok_or(MaskError::Short)?;
        let width = usize::from(u16::from_le_bytes([header[0], header[1]]));
        let height = usize::from(u16::from_le_bytes([header[2], header[3]]));
        let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let runs = bytes.get(HEADER..HEADER + length).ok_or(MaskError::Short)?;
        let mask = Mask { width, height, runs };
        let mut at = 0;
        for _ in 0..height {
            at += mask.row_length(&runs[at..])?;
        }
        if at != runs.len() {
            return Err(MaskError::Rows);
        }
        Ok(mask)
    }

    /// The bytes of the row at the start of `runs`.
    fn row_length(&self, runs: &[u8]) -> Result<usize, MaskError> {
        let (mut pixels, mut at) = (0, 0);
        while pixels < self.width {
            let (run, length) = run(&runs[at..])?;
            pixels += run.pixels();
            at += length;
        }
        if pixels == self.width { Ok(at) } else { Err(MaskError::Rows) }
    }

    /// Its width in pixels.
    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    /// Its height in pixels.
    #[must_use]
    pub fn height(&self) -> usize {
        self.height
    }

    /// The bytes it takes, header and runs, which is where the next one
    /// starts in a file of several.
    #[must_use]
    pub fn encoded_len(&self) -> usize {
        HEADER + self.runs.len()
    }

    /// Calls `pixel` with the column and alpha of each pixel of row `y`
    /// that is not clear, left to right; nothing for a row it does not
    /// have.
    pub fn row(&self, y: usize, mut pixel: impl FnMut(usize, u8)) {
        if y >= self.height {
            return;
        }
        let mut at = 0;
        for _ in 0..y {
            // `parse` checked every row.
            at += self.row_length(&self.runs[at..]).unwrap_or(self.runs.len() - at);
        }
        let mut x = 0;
        while x < self.width {
            let Ok((run, length)) = run(&self.runs[at..]) else { return };
            match run {
                Run::Clear(count) => x += count,
                Run::Solid(count) => {
                    for _ in 0..count {
                        pixel(x, 255);
                        x += 1;
                    }
                }
                Run::Alphas(alphas) => {
                    for &alpha in alphas {
                        if alpha != 0 {
                            pixel(x, alpha);
                        }
                        x += 1;
                    }
                }
            }
            at += length;
        }
    }

    /// Every pixel's alpha, row after row: what the mask was made from.
    #[cfg(any(test, feature = "make"))]
    #[must_use]
    pub fn alphas(&self) -> alloc::vec::Vec<u8> {
        let mut alphas = alloc::vec![0; self.width * self.height];
        for y in 0..self.height {
            self.row(y, |x, alpha| alphas[y * self.width + x] = alpha);
        }
        alphas
    }
}

/// The mark `height` pixels high, from the marks `ob` drew: 44, 66 and 88
/// for a menu, 64, 96 and 128 for the startup screen.
#[must_use]
pub fn mark(height: usize) -> Option<Mask<'static>> {
    marks(MARKS).find(|mark| mark.height == height)
}

/// The masks of a marks' file; none if it is not one.
fn marks(file: &[u8]) -> impl Iterator<Item = Mask<'_>> {
    let count = match file {
        [m0, m1, m2, m3, MARKS_VERSION, count, ..] if [*m0, *m1, *m2, *m3] == *MARKS_MAGIC => {
            usize::from(*count)
        }
        _ => 0,
    };
    let mut at = 6;
    (0..count).map_while(move |_| {
        let mask = Mask::parse(file.get(at..)?).ok()?;
        at += mask.encoded_len();
        Some(mask)
    })
}

/// The mask of `alphas`, `width` by `height` pixels row after row, coded
/// as [`Mask::parse`] reads it. Clear and solid stretches of two or more
/// pixels are runs of their own; everything else goes in runs of alphas.
///
/// # Panics
///
/// If `alphas` is not `width * height` long, or a side is over 65535.
#[cfg(any(test, feature = "make"))]
#[must_use]
pub fn encode(width: usize, height: usize, alphas: &[u8]) -> alloc::vec::Vec<u8> {
    assert_eq!(alphas.len(), width * height, "a mask's alphas are its width times its height");
    let mut runs = alloc::vec::Vec::new();
    for row in alphas.chunks(width.max(1)).take(height) {
        encode_row(row, &mut runs);
    }
    let mut out = alloc::vec::Vec::with_capacity(HEADER + runs.len());
    out.extend_from_slice(
        &u16::try_from(width).expect("a mask is at most 65535 wide").to_le_bytes(),
    );
    out.extend_from_slice(
        &u16::try_from(height).expect("a mask is at most 65535 high").to_le_bytes(),
    );
    out.extend_from_slice(
        &u32::try_from(runs.len()).expect("a mask's runs fit 4 GiB").to_le_bytes(),
    );
    out.extend_from_slice(&runs);
    out
}

/// Codes one row of [`encode`].
#[cfg(any(test, feature = "make"))]
fn encode_row(row: &[u8], runs: &mut alloc::vec::Vec<u8>) {
    let same = |at: usize| row[at..].iter().take_while(|&&alpha| alpha == row[at]).count();
    let mut at = 0;
    while at < row.len() {
        let alpha = row[at];
        let length = same(at);
        if alpha == 0 || (alpha == 255 && length >= 2) {
            let (base, most) = if alpha == 0 { (0x00, 64) } else { (0x40, 64) };
            let count = length.min(most);
            runs.push(base + u8::try_from(count - 1).expect("at most 64"));
            at += count;
            continue;
        }
        // Alphas, up to the next clear pixel or solid stretch.
        let start = at;
        while at < row.len() && at - start < 128 {
            let alpha = row[at];
            if alpha == 0 || (alpha == 255 && same(at) >= 2) {
                break;
            }
            at += 1;
        }
        runs.push(0x7f + u8::try_from(at - start).expect("at most 128"));
        runs.extend_from_slice(&row[start..at]);
    }
}

/// The marks' file of `masks`, each from [`encode`].
///
/// # Panics
///
/// If there are more than 255 masks.
#[cfg(any(test, feature = "make"))]
#[must_use]
pub fn marks_file(masks: &[alloc::vec::Vec<u8>]) -> alloc::vec::Vec<u8> {
    let mut file = alloc::vec::Vec::from(&MARKS_MAGIC[..]);
    file.push(MARKS_VERSION);
    file.push(u8::try_from(masks.len()).expect("at most 255 marks"));
    for mask in masks {
        file.extend_from_slice(mask);
    }
    file
}
