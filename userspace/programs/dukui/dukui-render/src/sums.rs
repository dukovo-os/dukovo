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
//! form, so a checksum lets nothing pass that a picture would not.
//!
//! The tests compare and write the lines (`golden`), and so does whoever takes
//! an image as it is drawn now.

use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};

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

/// What the name of such a file ends in.
pub const SUMS: &str = ".sums";

/// The line of `picture`, named `name`.
fn line(name: &str, picture: &Picture) -> String {
    format!("{name} {}x{} {:032x}", picture.width, picture.height, picture.checksum())
}

/// The file `file` of the folder of images `folder`: its name there without the
/// ending.
#[must_use]
pub fn at(folder: &Path, file: &str) -> PathBuf {
    folder.join(format!("{file}{SUMS}"))
}

/// Whether `line` is that of the image `name`.
fn is_of(line: &str, name: &str) -> bool {
    line.split(' ').next() == Some(name)
}

/// Writes the line of `picture`, named `name`, into the file `path`, in place
/// of the one it had. The other lines stay, also those that tests beside this
/// one write at the same time.
///
/// # Errors
///
/// When the file cannot be read or written.
pub fn write(path: &Path, name: &str, picture: &Picture) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file =
        File::options().read(true).write(true).create(true).truncate(false).open(path)?;
    match file.lock() {
        // Where files have no locks, whoever runs the tests is alone at it.
        Err(why) if why.kind() != io::ErrorKind::Unsupported => return Err(why),
        _ => {}
    }
    let mut before = String::new();
    file.read_to_string(&mut before)?;
    let mut lines: Vec<String> =
        before.lines().filter(|line| !is_of(line, name)).map(str::to_owned).collect();
    lines.push(line(name, picture));
    lines.sort_unstable();
    let now = lines.join("\n") + "\n";
    file.rewind()?;
    file.write_all(now.as_bytes())?;
    file.set_len(now.len() as u64)
}

/// How many images the file `path` has a line for.
///
/// # Errors
///
/// When it cannot be read.
pub fn count(path: &Path) -> io::Result<usize> {
    Ok(fs::read_to_string(path)?.lines().count())
}

/// What is wrong with an image of which a checksum is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// There is no line of it.
    New,
    /// The file with its line cannot be read, for this reason.
    Unread(String),
    /// It is another, as these words say.
    Other(String),
}

/// Compares `drawn` with the line `name` of the file `path`, and says what is
/// wrong if it is not that one.
#[must_use]
pub fn compared(path: &Path, name: &str, drawn: &Picture) -> Option<Wrong> {
    let sums = match fs::read_to_string(path) {
        Ok(sums) => sums,
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Some(Wrong::New),
        Err(why) => return Some(Wrong::Unread(why.to_string())),
    };
    let Some(before) = sums.lines().find(|line| is_of(line, name)) else {
        return Some(Wrong::New);
    };
    if before == line(name, drawn) {
        return None;
    }
    let size = format!("{}x{}", drawn.width, drawn.height);
    Some(Wrong::Other(match before.split(' ').nth(1) {
        Some(was) if was != size => format!("it was {was} pixels and is {size}"),
        _ => format!("some of its {} by {} pixels are others", drawn.width, drawn.height),
    }))
}

#[cfg(test)]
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

    /// A folder of a test's own.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("dukui-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_file_has_a_line_for_each_picture_in_the_order_of_their_names() {
        let folder = folder("sums");
        let path = at(&folder, "views/row");
        assert_eq!(path, folder.join("views/row.sums"));
        assert_eq!(compared(&path, "row@2x", &picture(2, 1, 3)), Some(Wrong::New));
        for (name, shade) in [("row@2x", 1), ("row@1.5x", 2), ("row@2x", 3)] {
            write(&path, name, &picture(2, 1, shade)).unwrap();
        }
        let kept = fs::read_to_string(&path).unwrap();
        let expected = [line("row@1.5x", &picture(2, 1, 2)), line("row@2x", &picture(2, 1, 3))];
        assert_eq!(kept.lines().collect::<Vec<_>>(), expected);
        assert_eq!(count(&path).unwrap(), 2);

        assert_eq!(compared(&path, "row@2x", &picture(2, 1, 3)), None);
        let other = |words: &str| Some(Wrong::Other(words.to_owned()));
        let wider = compared(&path, "row@2x", &picture(4, 1, 3));
        assert_eq!(wider, other("it was 2x1 pixels and is 4x1"));
        let lighter = compared(&path, "row@2x", &picture(2, 1, 4));
        assert_eq!(lighter, other("some of its 2 by 1 pixels are others"));
        // A name is the whole word, not its beginning.
        assert_eq!(compared(&path, "row", &picture(2, 1, 3)), Some(Wrong::New));
        fs::write(&path, [0xff]).unwrap();
        assert!(matches!(compared(&path, "row", &picture(2, 1, 3)), Some(Wrong::Unread(_))));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn tests_that_run_side_by_side_keep_each_others_lines() {
        let folder = folder("sums-beside");
        let path = at(&folder, "home");
        std::thread::scope(|scope| {
            for name in 0..8 {
                let path = &path;
                scope.spawn(move || {
                    for shade in 0..20 {
                        write(path, &format!("home-{name}"), &picture(1, 1, shade)).unwrap();
                    }
                });
            }
        });
        assert_eq!(count(&path).unwrap(), 8);
        for name in 0..8 {
            assert_eq!(compared(&path, &format!("home-{name}"), &picture(1, 1, 19)), None);
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
