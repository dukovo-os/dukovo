// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picture of a window as pixels and as a PNG file, and what differs
//! between two pictures of the same thing (section 23.3 of the design).
//!
//! The tests compare what they draw with these, and `dukovo` and the preview
//! window what the tests left, so that all of them count alike.

mod differs;

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter};
use std::path::Path;

pub use differs::{Differs, Place};

/// A picture's pixels: RGBA, 8 bits a channel, row after row.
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
    /// Reads the PNG file `path`. One that a tool made smaller, with fewer
    /// colors or without its alpha, is read as the same pixels.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or is no picture.
    pub fn read(path: &Path) -> io::Result<Picture> {
        let wrong = |why: png::DecodingError| match why {
            png::DecodingError::IoError(why) => why,
            why => io::Error::new(io::ErrorKind::InvalidData, why),
        };
        let mut decoder = png::Decoder::new(BufReader::new(File::open(path)?));
        decoder.set_transformations(
            png::Transformations::EXPAND
                | png::Transformations::ALPHA
                | png::Transformations::STRIP_16,
        );
        let mut reader = decoder.read_info().map_err(wrong)?;
        let size = reader.output_buffer_size().ok_or(io::ErrorKind::FileTooLarge)?;
        let mut data = vec![0; size];
        let info = reader.next_frame(&mut data).map_err(wrong)?;
        data.truncate(info.buffer_size());
        if info.color_type == png::ColorType::GrayscaleAlpha {
            let pixels = data.as_chunks().0.iter();
            data = pixels.flat_map(|&[gray, alpha]| [gray, gray, gray, alpha]).collect();
        }
        let side = |side: u32| u16::try_from(side).map_err(|_| io::ErrorKind::FileTooLarge);
        Ok(Picture { width: side(info.width)?, height: side(info.height)?, data })
    }

    /// Writes the picture to the PNG file `path`, as small as it gets, and
    /// makes the folder it is in. One that nothing shows through is written
    /// without its alpha, which `read` puts back.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let size = (self.width.into(), self.height.into());
        let pixels = self.data.as_chunks::<4>().0;
        if pixels.iter().all(|&[_, _, _, alpha]| alpha == u8::MAX) {
            let opaque: Vec<u8> = pixels.iter().flat_map(|&[r, g, b, _]| [r, g, b]).collect();
            return write(path, size, &opaque, png::ColorType::Rgb, png::Compression::High);
        }
        write(path, size, &self.data, png::ColorType::Rgba, png::Compression::High)
    }

    /// The color of the pixel at `x` and `y`, which is in the picture.
    fn pixel(&mut self, x: u16, y: u16) -> &mut [u8] {
        let at = (usize::from(y) * usize::from(self.width) + usize::from(x)) * 4;
        &mut self.data[at..at + 4]
    }
}

/// Writes `pixels`, rows of `width` pixels of red, green, blue and alpha,
/// to the PNG file `path`, quickly rather than small.
///
/// # Errors
///
/// When the file cannot be written.
pub fn save(path: &Path, (width, height): (u32, u32), pixels: &[u8]) -> io::Result<()> {
    write(path, (width, height), pixels, png::ColorType::Rgba, png::Compression::Fast)
}

fn write(
    path: &Path,
    (width, height): (u32, u32),
    pixels: &[u8],
    color: png::ColorType,
    compression: png::Compression,
) -> io::Result<()> {
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(compression);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    Ok(writer.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_of(color: png::ColorType, data: &[u8]) -> Picture {
        let name = format!("dukui-picture-{color:?}-{}.png", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut encoder = png::Encoder::new(File::create(&path).unwrap(), 2, 1);
        encoder.set_color(color);
        if color == png::ColorType::Indexed {
            encoder.set_palette([9, 9, 9, 200, 100, 0].as_slice());
        }
        encoder.write_header().unwrap().write_image_data(data).unwrap();
        let read = Picture::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        read
    }

    #[test]
    fn a_picture_reads_as_it_was_written_with_its_alpha_only_where_it_has_one() {
        let path = std::env::temp_dir().join(format!("dukui-opaque-{}.png", std::process::id()));
        for (alpha, color) in [(255, png::ColorType::Rgb), (254, png::ColorType::Rgba)] {
            let picture = Picture { width: 2, height: 1, data: vec![1, 2, 3, alpha, 4, 5, 6, 255] };
            picture.write(&path).unwrap();
            assert_eq!(Picture::read(&path).unwrap(), picture);
            let reader = png::Decoder::new(BufReader::new(File::open(&path).unwrap()));
            assert_eq!(reader.read_info().unwrap().info().color_type, color);
        }
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_file_that_a_tool_made_smaller_reads_as_the_same_pixels() {
        let whole = Picture { width: 2, height: 1, data: vec![200, 100, 0, 255, 9, 9, 9, 255] };
        assert_eq!(read_of(png::ColorType::Rgba, &whole.data), whole);
        assert_eq!(read_of(png::ColorType::Rgb, &[200, 100, 0, 9, 9, 9]), whole);
        assert_eq!(read_of(png::ColorType::Indexed, &[1, 0]), whole);
        let gray = read_of(png::ColorType::Grayscale, &[7, 9]);
        assert_eq!(gray.data, [7, 7, 7, 255, 9, 9, 9, 255]);
    }

    #[test]
    fn a_picture_is_written_with_its_folder_and_reads_as_it_was() {
        let folder = std::env::temp_dir().join(format!("dukui-picture-{}", std::process::id()));
        let path = folder.join("below/one.png");
        let picture = Picture { width: 1, height: 2, data: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        picture.write(&path).unwrap();
        assert_eq!(Picture::read(&path).unwrap(), picture);
        fs::write(&path, "no picture").unwrap();
        assert_eq!(Picture::read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::remove_dir_all(&folder).unwrap();
    }
}
