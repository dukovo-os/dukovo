// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An account's picture as the screens draw it (ADR 1127): decoded,
//! cropped to its middle square and scaled to the side it is drawn at.
//!
//! sessiond(8) calls [`decode`] only in its decoding child, `sessiond
//! --decode`, which holds nothing but the picture and a pipe back, so a
//! decoder that crashes or runs out of memory ends the child and nothing
//! else. The decoders are `png` and `zune-jpeg`, both memory safe. The
//! header's rules are checked again here, as authd(8) checked them, before
//! any decoder is given the bytes.

use std::io::Cursor;

use accounts::picture::{self, MAX_SIDE};
use png::{ColorType, Transformations};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The most pixels a side of a drawn picture has: a tile's, at the largest
/// zoom, is far below it.
const SIDE_MOST: u32 = 1024;

/// A picture decoded: B, G, R and A bytes, the colors not multiplied by
/// the alpha, a row after row of `width` pixels.
struct Decoded {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

/// The picture in `bytes` (a PNG or a JPEG), cropped to its middle square
/// and scaled to `side` by `side` pixels by averaging the area each pixel
/// covers: B, G, R and A bytes, the colors not multiplied by the alpha,
/// `side * 4` bytes a row. A transparent pixel stays transparent: the
/// screen draws it over the picture's ground.
///
/// # Errors
///
/// The words that say why the picture is refused or does not decode.
pub fn decode(bytes: &[u8], side: u32) -> Result<Vec<u8>, String> {
    if side == 0 || side > SIDE_MOST {
        return Err(format!("a picture is drawn at 1 to {SIDE_MOST} pixels, not {side}"));
    }
    let (width, height) = picture::size_of(bytes).map_err(String::from)?;
    let decoded = if bytes.starts_with(&[0xff, 0xd8]) { jpeg(bytes)? } else { png(bytes)? };
    if decoded.width != width as usize || decoded.height != height as usize {
        return Err("the picture is not the size its header says".into());
    }
    Ok(scaled(&decoded, side as usize))
}

fn png(bytes: &[u8]) -> Result<Decoded, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // Palettes, small depths and a transparent color become 8-bit
    // channels, and 16-bit ones lose their low byte.
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|err| format!("a bad PNG: {err}"))?;
    let size = reader.output_buffer_size().ok_or("a PNG too large to decode")?;
    let mut raw = vec![0; size];
    let frame = reader.next_frame(&mut raw).map_err(|err| format!("a bad PNG: {err}"))?;
    let (width, height) = (frame.width as usize, frame.height as usize);
    let raw = &raw[..frame.buffer_size()];
    let mut pixels = Vec::with_capacity(width * height * 4);
    match frame.color_type {
        ColorType::Grayscale => {
            pixels.extend(raw.iter().flat_map(|&gray| [gray, gray, gray, 255]));
        }
        ColorType::GrayscaleAlpha => {
            pixels.extend(
                raw.as_chunks::<2>().0.iter().flat_map(|&[gray, alpha]| [gray, gray, gray, alpha]),
            );
        }
        ColorType::Rgb => {
            pixels.extend(
                raw.as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|&[red, green, blue]| [blue, green, red, 255]),
            );
        }
        ColorType::Rgba => {
            pixels.extend(
                raw.as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|&[red, green, blue, alpha]| [blue, green, red, alpha]),
            );
        }
        ColorType::Indexed => return Err("a PNG whose palette was not expanded".into()),
    }
    Ok(Decoded { width, height, pixels })
}

fn jpeg(bytes: &[u8]) -> Result<Decoded, String> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::BGRA)
        .set_max_width(MAX_SIDE as usize)
        .set_max_height(MAX_SIDE as usize);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let pixels = decoder.decode().map_err(|err| format!("a bad JPEG: {err}"))?;
    let info = decoder.info().ok_or("a JPEG with no size")?;
    let (width, height) = (usize::from(info.width), usize::from(info.height));
    if pixels.len() != width * height * 4 {
        return Err("a JPEG that did not decode to four bytes a pixel".into());
    }
    Ok(Decoded { width, height, pixels })
}

/// The middle square of `picture` scaled to `side` pixels across.
fn scaled(picture: &Decoded, side: usize) -> Vec<u8> {
    let square = picture.width.min(picture.height);
    let (left, top) = ((picture.width - square) / 2, (picture.height - square) / 2);
    let spans = spans(square, side);
    // Across each row of the square first: `side` columns, with the colors
    // multiplied by the alpha so that a transparent pixel adds no color to
    // what it is averaged with.
    let mut across = vec![[0f32; 4]; square * side];
    for row in 0..square {
        let from = ((top + row) * picture.width + left) * 4;
        let line = &picture.pixels[from..from + square * 4];
        for (column, span) in spans.iter().enumerate() {
            let mut sum = [0f32; 4];
            for &(at, weight) in span {
                let [blue, green, red, alpha] = [0, 1, 2, 3].map(|c| f32::from(line[at * 4 + c]));
                let cover = alpha / 255.0;
                for (total, own) in
                    sum.iter_mut().zip([blue * cover, green * cover, red * cover, alpha])
                {
                    *total += own * weight;
                }
            }
            across[row * side + column] = sum;
        }
    }
    let mut out = Vec::with_capacity(side * side * 4);
    for span in &spans {
        for column in 0..side {
            let mut sum = [0f32; 4];
            for &(row, weight) in span {
                for (total, own) in sum.iter_mut().zip(across[row * side + column]) {
                    *total += own * weight;
                }
            }
            let [blue, green, red, alpha] = sum;
            let unmultiply = if alpha > 0.0 { 255.0 / alpha } else { 0.0 };
            out.extend([blue, green, red].map(|c| to_byte(c * unmultiply)));
            out.push(to_byte(alpha));
        }
    }
    out
}

/// For each of `side` output pixels, the source pixels of a row of `from`
/// that it covers and the share of the output pixel each one is.
fn spans(from: usize, side: usize) -> Vec<Vec<(usize, f32)>> {
    let step = from as f32 / side as f32;
    (0..side)
        .map(|at| {
            let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
            let first = start as usize;
            let last = (end.ceil() as usize).min(from);
            (first..last)
                .map(|source| {
                    let covered = end.min(source as f32 + 1.0) - start.max(source as f32);
                    (source, covered.max(0.0) / step)
                })
                .collect()
        })
        .collect()
}

/// `value`, rounded and held to a byte.
fn to_byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_of(color: ColorType, depth: png::BitDepth, size: (u32, u32), data: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, size.0, size.1);
        encoder.set_color(color);
        encoder.set_depth(depth);
        encoder.write_header().unwrap().write_image_data(data).unwrap();
        bytes
    }

    fn rgb_png(size: (u32, u32), color: [u8; 3]) -> Vec<u8> {
        let data: Vec<u8> = (0..size.0 * size.1).flat_map(|_| color).collect();
        png_of(ColorType::Rgb, png::BitDepth::Eight, size, &data)
    }

    fn pixel(pixels: &[u8], side: usize, x: usize, y: usize) -> [u8; 4] {
        let at = (y * side + x) * 4;
        pixels[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn a_picture_comes_out_the_side_asked_in_b_g_r_and_a() {
        let pixels = decode(&rgb_png((10, 10), [200, 100, 50]), 4).unwrap();
        assert_eq!(pixels.len(), 4 * 4 * 4);
        assert!(pixels.as_chunks::<4>().0.iter().all(|p| *p == [50, 100, 200, 255]));
    }

    #[test]
    fn the_middle_square_is_kept() {
        // 6 wide and 2 high: red, green, blue, blue, green, red pairs of
        // columns; the middle square is columns 2 and 3, both blue.
        let row = [[255, 0, 0], [255, 0, 0], [0, 0, 255], [0, 0, 255], [0, 255, 0], [0, 255, 0]];
        let data: Vec<u8> = (0..2).flat_map(|_| row.iter().flatten().copied()).collect();
        let bytes = png_of(ColorType::Rgb, png::BitDepth::Eight, (6, 2), &data);
        let pixels = decode(&bytes, 2).unwrap();
        assert!(pixels.as_chunks::<4>().0.iter().all(|p| *p == [255, 0, 0, 255]));
    }

    #[test]
    fn scaling_down_averages_the_area() {
        // A checkerboard of black and white pixels averages to gray, which
        // dropping pixels would not.
        let data: Vec<u8> =
            (0..16).map(|at| if (at / 4 + at % 4) % 2 == 0 { 255 } else { 0 }).collect();
        let bytes = png_of(ColorType::Grayscale, png::BitDepth::Eight, (4, 4), &data);
        let pixels = decode(&bytes, 2).unwrap();
        assert!(pixels.as_chunks::<4>().0.iter().all(|p| *p == [128, 128, 128, 255]));
    }

    #[test]
    fn scaling_by_a_part_of_a_pixel_weighs_the_edges() {
        // Three pixels, black, white and black, into two: each output
        // pixel is a half of the white one and a half of a black one.
        let bytes =
            png_of(ColorType::Grayscale, png::BitDepth::Eight, (3, 3), &[0, 255, 0].repeat(3));
        let pixels = decode(&bytes, 2).unwrap();
        let first = pixel(&pixels, 2, 0, 0);
        assert_eq!(first, [85, 85, 85, 255]);
        assert_eq!(pixel(&pixels, 2, 1, 1), first);
    }

    #[test]
    fn grayscale_with_alpha_16_bit_and_palette_pictures_decode() {
        let gray_alpha =
            png_of(ColorType::GrayscaleAlpha, png::BitDepth::Eight, (1, 1), &[90, 255]);
        assert_eq!(decode(&gray_alpha, 1).unwrap(), [90, 90, 90, 255]);
        // 16-bit samples keep their high byte.
        let deep =
            png_of(ColorType::Rgb, png::BitDepth::Sixteen, (1, 1), &[0x80, 0, 0x40, 0, 0xff, 0xff]);
        assert_eq!(decode(&deep, 1).unwrap(), [255, 0x40, 0x80, 255]);
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
        encoder.set_color(ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Two);
        encoder.set_palette(vec![255, 0, 0, 0, 255, 0]);
        encoder.set_trns(vec![255, 0]);
        // A row is a byte: index 0 then index 1, in its high bits.
        encoder.write_header().unwrap().write_image_data(&[0b0001_0000; 2]).unwrap();
        let pixels = decode(&bytes, 2).unwrap();
        assert_eq!(pixel(&pixels, 2, 0, 0), [0, 0, 255, 255]);
        assert_eq!(pixel(&pixels, 2, 1, 0)[3], 0);
    }

    #[test]
    fn a_transparent_pixel_keeps_the_colors_of_those_it_is_averaged_with() {
        // An opaque white pixel next to a clear black one: the half that
        // shows is white at half cover, not gray.
        let bytes = png_of(
            ColorType::Rgba,
            png::BitDepth::Eight,
            (2, 2),
            &[255, 255, 255, 255, 0, 0, 0, 0].repeat(2),
        );
        let pixels = decode(&bytes, 1).unwrap();
        assert_eq!(pixels, [255, 255, 255, 128]);
    }

    #[test]
    fn a_jpeg_decodes() {
        let bytes = include_bytes!("../tests/picture.jpg");
        let pixels = decode(bytes, 4).unwrap();
        assert_eq!(pixels.len(), 64);
        let [blue, _, red, alpha] = pixel(&pixels, 4, 0, 0);
        assert!(red > 150 && blue < 80 && alpha == 255, "left is red: {red} {blue}");
        let [blue, _, red, _] = pixel(&pixels, 4, 3, 3);
        assert!(blue > 150 && red < 80, "right is blue: {red} {blue}");
    }

    #[test]
    fn a_picture_the_rules_refuse_is_refused_before_it_is_decoded() {
        assert_eq!(decode(b"GIF89a", 4), Err(picture::WRONG_KIND.into()));
        let mut long = rgb_png((2, 2), [0; 3]);
        long.resize(picture::MAX_BYTES + 1, 0);
        assert_eq!(decode(&long, 4), Err(picture::TOO_LONG.into()));
        let wide = rgb_png((4097, 1), [0; 3]);
        assert_eq!(decode(&wide, 4), Err(picture::TOO_LARGE.into()));
    }

    #[test]
    fn a_cut_picture_does_not_decode() {
        let bytes = rgb_png((8, 8), [1, 2, 3]);
        assert!(decode(&bytes[..bytes.len() - 20], 4).is_err());
        let jpeg = include_bytes!("../tests/picture.jpg");
        assert!(decode(&jpeg[..jpeg.len() / 2], 4).is_err());
    }

    #[test]
    fn a_side_that_is_not_drawable_is_refused() {
        let bytes = rgb_png((2, 2), [0; 3]);
        assert!(decode(&bytes, 0).is_err());
        assert!(decode(&bytes, SIDE_MOST + 1).is_err());
    }
}
