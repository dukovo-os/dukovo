// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images kept as the checksums of their pixels: a file `NAME.sums`
//! beside the pictures, with one line for each image, in the order of their
//! names:
//!
//! ```text
//! button@1.5x 1510x2023 5ad0a0c5b1f0e4d6c0f7a7f1f3a1e2b4
//! ```
//!
//! That is its name, its width and height in pixels and the checksum of
//! [`Picture::checksum`]. The pixels are compared to the last bit in either
//! form, so a checksum lets nothing pass that a picture would not. A test
//! reads the files (`golden`) and `dukovo test --accept` writes them.

use std::path::{Path, PathBuf};
use std::{fs, io};

#[cfg(feature = "testing")]
use crate::kept::{ALL, PICTURES};
use crate::picture::Picture;

impl Picture {
    /// A checksum of the width, the height and the pixels, whatever file
    /// they were read from: FNV-1a with 128 bits, which is more than enough
    /// for changes that nobody makes to deceive.
    #[must_use]
    pub fn checksum(&self) -> u128 {
        let size = self.width.to_le_bytes().into_iter().chain(self.height.to_le_bytes());
        fnv(size.chain(self.data.iter().copied()))
    }
}

/// FNV-1a of `bytes`, with 128 bits.
fn fnv(bytes: impl Iterator<Item = u8>) -> u128 {
    const START: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    bytes.fold(START, |sum, byte| (sum ^ u128::from(byte)).wrapping_mul(PRIME))
}

/// The line of `picture`, named `name`.
fn line(name: &str, picture: &Picture) -> String {
    format!("{name} {}x{} {:032x}", picture.width, picture.height, picture.checksum())
}

/// The file of `folder` that `file` names without its ending.
fn path(folder: &Path, file: &str) -> PathBuf {
    folder.join(format!("{file}.sums"))
}

/// Whether `line` is that of the image `name`.
fn is_of(line: &str, name: &str) -> bool {
    line.split(' ').next() == Some(name)
}

/// Whether `line` is that of some image, and not what a merge left between
/// two sides that differ.
fn is_sum(line: &str) -> bool {
    let words: Vec<&str> = line.split(' ').collect();
    matches!(words[..], [_, size, sum] if size.contains('x') && sum.len() == 32)
}

/// Whether the file `file` (without its ending) of `folder` has a line for
/// the image `name`.
#[must_use]
pub fn is_kept(folder: &Path, file: &str, name: &str) -> bool {
    let sums = fs::read_to_string(path(folder, file)).unwrap_or_default();
    sums.lines().any(|line| is_sum(line) && is_of(line, name))
}

/// How many images `text`, a file of checksums, holds.
#[must_use]
pub fn count(text: &str) -> usize {
    text.lines().filter(|line| is_sum(line)).count()
}

/// Writes the line of `picture`, named `name`, into the file `file` (without
/// its ending) of `folder`, in place of the one it had. The other lines stay,
/// but for those of no image.
///
/// # Errors
///
/// When the file cannot be read or written.
pub fn write_sum(folder: &Path, file: &str, name: &str, picture: &Picture) -> io::Result<()> {
    let path = path(folder, file);
    let before = match fs::read_to_string(&path) {
        Ok(before) => before,
        Err(why) if why.kind() == io::ErrorKind::NotFound => String::new(),
        Err(why) => return Err(why),
    };
    let mut lines: Vec<String> = before
        .lines()
        .filter(|line| is_sum(line) && !is_of(line, name))
        .map(str::to_owned)
        .collect();
    lines.push(line(name, picture));
    lines.sort_unstable();
    fs::create_dir_all(folder)?;
    fs::write(&path, lines.join("\n") + "\n")
}

/// Compares `drawn` with the line `name` of the file `file` of `folder`, and
/// says what is wrong if it is not that one.
#[cfg(feature = "testing")]
pub(crate) fn compared(folder: &Path, file: &str, name: &str, drawn: &Picture) -> Option<String> {
    let path = path(folder, file);
    let sums = match fs::read_to_string(&path) {
        Ok(sums) => sums,
        Err(why) if why.kind() == io::ErrorKind::NotFound => String::new(),
        Err(why) => return Some(format!("{} does not read: {why}", path.display())),
    };
    if let Some(line) = sums.lines().find(|line| !is_sum(line)) {
        return Some(format!("{} has a line that is no checksum: {line:?}", path.display()));
    }
    let Some(before) = sums.lines().find(|line| is_of(line, name)) else {
        return Some("there is no checksum of it yet".to_owned());
    };
    if before == line(name, drawn) {
        return None;
    }
    let size = format!("{}x{}", drawn.width, drawn.height);
    let what = match before.split(' ').nth(1) {
        Some(was) if was != size => format!("it was {was} pixels and is {size}"),
        _ => format!("some of its {} by {} pixels are others", drawn.width, drawn.height),
    };
    Some(format!(
        "{what}\n  before   only its checksum is kept, in {}. For the picture, run this test \
         with {PICTURES}={ALL} on the commit before the change: it is left where this one is.",
        path.display()
    ))
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    fn picture(width: u16, height: u16, shade: u8) -> Picture {
        let pixels = usize::from(width) * usize::from(height);
        Picture { width, height, data: [shade, shade, shade, 255].repeat(pixels) }
    }

    #[test]
    fn the_checksum_is_the_published_one() {
        // From the test vectors of draft-eastlake-fnv.
        assert_eq!(fnv(b"a".iter().copied()), 0xd228_cb69_6f1a_8caf_7891_2b70_4e4a_8964);
        assert_eq!(fnv(b"foobar".iter().copied()), 0x343e_1662_793c_64bf_6f0d_3597_ba44_6f18);
    }

    #[test]
    fn a_pixel_and_the_shape_change_the_checksum() {
        let sum = picture(2, 3, 7).checksum();
        assert_eq!(picture(2, 3, 7).checksum(), sum);
        assert_ne!(picture(3, 2, 7).checksum(), sum, "the same bytes in another shape");
        let mut one_bit = picture(2, 3, 7);
        *one_bit.data.last_mut().unwrap() ^= 1;
        assert_ne!(one_bit.checksum(), sum);
    }

    #[test]
    fn a_file_has_a_line_for_each_picture_in_the_order_of_their_names() {
        let folder = std::env::temp_dir().join(format!("dukui-sums-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for (name, shade) in [("row@2x", 1), ("row@1.5x", 2), ("row@2x", 3)] {
            write_sum(&folder, "row", name, &picture(2, 1, shade)).unwrap();
        }
        let kept = fs::read_to_string(folder.join("row.sums")).unwrap();
        let expected = [line("row@1.5x", &picture(2, 1, 2)), line("row@2x", &picture(2, 1, 3))];
        assert_eq!(kept.lines().collect::<Vec<_>>(), expected);
        assert_eq!(compared(&folder, "row", "row@2x", &picture(2, 1, 3)), None);
        let said = compared(&folder, "row", "row@2x", &picture(4, 1, 3)).unwrap();
        assert!(said.starts_with("it was 2x1 pixels and is 4x1\n"), "{said}");
        // A name is the whole word, not its beginning.
        let said = compared(&folder, "row", "row", &picture(2, 1, 3)).unwrap();
        assert_eq!(said, "there is no checksum of it yet");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_a_merge_left_fails_until_the_file_is_written_again() {
        let folder = std::env::temp_dir().join(format!("dukui-merged-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let [ours, theirs] = [1, 2].map(|shade| picture(2, 1, shade));
        let sides = [
            "<<<<<<< HEAD",
            &line("row@2x", &ours),
            "=======",
            &line("row@2x", &theirs),
            ">>>>>>> other",
        ]
        .join("\n");
        fs::write(folder.join("row.sums"), sides + "\n").unwrap();
        let said = compared(&folder, "row", "row@2x", &ours).unwrap();
        assert!(said.ends_with("has a line that is no checksum: \"<<<<<<< HEAD\""), "{said}");
        write_sum(&folder, "row", "row@2x", &theirs).unwrap();
        let kept = fs::read_to_string(folder.join("row.sums")).unwrap();
        assert_eq!(kept, line("row@2x", &theirs) + "\n");
        fs::remove_dir_all(&folder).unwrap();
    }
}
