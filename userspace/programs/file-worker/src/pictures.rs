// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures, by DukUI's readers (ADR 1054), and JPEG XL by
//! [`jpeg_xl`](crate::jpeg_xl): each checks a file's size before it takes
//! memory for the pixels.

use std::borrow::Cow;
use std::io::BufReader;
use std::time::{Duration, Instant};

use dukui_render::image::{Format, Frames, Header, Image, ImageError, probe, probe_tiff};
use file_inside::words::MEMORY;
use file_inside::{Look, Pixels};
use file_work::inside::{Fact, Nothing, PIXELS_MAX, Picture, Preview};

use crate::given::Given;
use crate::jpeg_xl;
use crate::photo::Exif;

/// The largest file of a picture that is read, in bytes. It is held whole
/// beside its pixels.
const FILE_MAX: u64 = 128 << 20;

/// What else needs memory beside a picture's file and its pixels: this
/// program, the smaller picture and a decoder's tables.
const BESIDE: u64 = 48 << 20;

/// What the pixels of a TIFF file and the part of it that is being read may
/// take: the rest is this program, the smaller picture and that picture's
/// copy.
const TIFF_ROOM: u64 = MEMORY - BESIDE - PIXELS_MAX as u64;

/// How many frames of an animation are shown.
pub(crate) const FRAMES_MAX: usize = 2000;

/// How long an animation's frames are read for, of the processor's time
/// that this process has: what is not read by then is not shown.
pub(crate) const READING: Duration =
    if cfg!(test) { Duration::from_secs(60) } else { Duration::from_millis(2500) };

/// Whether a file that begins with `start` is a picture, though maybe a
/// broken one.
#[must_use]
pub fn is_one(start: &[u8]) -> bool {
    jpeg_xl::is_one(start)
        || !matches!(probe(start), Err(ImageError::Unknown | ImageError::ExtraCodecs))
}

/// A picture of the file.
///
/// # Errors
///
/// Why there is none.
pub fn picture(mut given: Given, side: u32) -> Result<Pixels, Nothing> {
    if is_tiff(&given.start) {
        return tiff(&mut given, side);
    }
    let file = given.whole(FILE_MAX)?;
    if jpeg_xl::is_one(&file) {
        return Ok(jpeg_xl::decode(&file, side)?.pixels);
    }
    let header = header(&file)?;
    small_one(&file, header, side).map_or_else(|| decoded(&file, side), Ok)
}

/// The picture whose file `file` is, as a cover within another file.
///
/// # Errors
///
/// Why there is none.
pub fn of(file: &[u8], side: u32) -> Result<Pixels, Nothing> {
    if jpeg_xl::is_one(file) {
        return Ok(jpeg_xl::decode(file, side)?.pixels);
    }
    header(file)?;
    decoded(file, side)
}

/// The picture, moving if it does, and what is known of it.
///
/// # Errors
///
/// Why there is none.
pub fn preview(mut given: Given, side: u32) -> Result<Look, Nothing> {
    if is_tiff(&given.start) {
        return tiff_preview(given, side);
    }
    let file = given.whole(FILE_MAX)?;
    if jpeg_xl::is_one(&file) {
        let jpeg_xl::Decoded { width, height, pixels } = jpeg_xl::decode(&file, side)?;
        let mut facts = vec![Fact::Size { width, height }];
        facts.extend(Exif::find(&file).map_or_else(Vec::new, |exif| exif.facts()));
        let pixels = jpeg_xl::animation(&file, side).unwrap_or(pixels);
        let preview = Preview { facts, picture: Some(pixels.picture), ..Preview::default() };
        return Ok(Look { preview, pixels: pixels.bytes, names: Vec::new() });
    }
    let header = header(&file)?;
    let mut facts = Vec::new();
    // One that is drawn from lines is of any size.
    if header.format() != Format::Svg {
        facts.push(Fact::Size { width: header.width().into(), height: header.height().into() });
    }
    facts.extend(Exif::find(&file).map_or_else(Vec::new, |exif| exif.facts()));
    let moving = if header.animated() { frames(&file, header, side) } else { None };
    let Pixels { picture, bytes } = moving.map_or_else(|| decoded(&file, side), Ok)?;
    let preview = Preview { facts, picture: Some(picture), ..Preview::default() };
    Ok(Look { preview, pixels: bytes, names: Vec::new() })
}

/// Whether a file that begins with `start` is TIFF, which is read a part at
/// a time and so may be larger than [`FILE_MAX`].
fn is_tiff(start: &[u8]) -> bool {
    matches!(start.get(..4), Some(b"II*\0" | b"MM\0*" | b"II+\0" | b"MM\0+"))
}

fn tiff(given: &mut Given, side: u32) -> Result<Pixels, Nothing> {
    let side = within(side);
    let file = BufReader::new(given.from_the_start()?);
    let room = usize::try_from(TIFF_ROOM).map_err(|_| Nothing::TooLarge)?;
    Image::decode_tiff_within(file, side, side, room).map(|image| pixels(&image)).map_err(why)
}

fn tiff_preview(mut given: Given, side: u32) -> Result<Look, Nothing> {
    let header = probe_tiff(BufReader::new(given.from_the_start()?)).map_err(why)?;
    let size = Fact::Size { width: header.width().into(), height: header.height().into() };
    let mut facts = vec![size];
    // What a camera wrote is all over the file, so a large one goes without.
    if given.length <= FILE_MAX {
        let file = given.whole(FILE_MAX)?;
        facts.extend(Exif::find(&file).map_or_else(Vec::new, |exif| exif.facts()));
    }
    let Pixels { picture, bytes } = tiff(&mut given, side)?;
    let preview = Preview { facts, picture: Some(picture), ..Preview::default() };
    Ok(Look { preview, pixels: bytes, names: Vec::new() })
}

fn why(error: ImageError) -> Nothing {
    match error {
        ImageError::TooLarge => Nothing::TooLarge,
        ImageError::Unknown | ImageError::ExtraCodecs => Nothing::Unknown,
        _ => Nothing::Damaged,
    }
}

/// What the file says of its picture, if there is room for it.
fn header(file: &[u8]) -> Result<Header, Nothing> {
    let header = probe(file).map_err(why)?;
    let pixels = u64::from(header.width()) * u64::from(header.height());
    let drawn = pixels * bytes_a_pixel(file, header.format());
    if file.len() as u64 + drawn + BESIDE > MEMORY { Err(Nothing::TooLarge) } else { Ok(header) }
}

/// What a pixel takes while the picture is decoded, its 4 bytes of RGBA
/// included, rounded up from what was measured at 60 megapixels. A
/// progressive JPEG file is built from numbers of 2 bytes for each color of
/// each pixel, and a WebP file has planes or a second picture beside the
/// pixels.
fn bytes_a_pixel(file: &[u8], format: Format) -> u64 {
    match format {
        // One that is drawn from lines is drawn at the size asked for.
        Format::Svg => 0,
        Format::Jpeg if is_progressive(file) => 10,
        Format::WebP if file.windows(4).take(4096).any(|four| four == b"VP8L") => 8,
        Format::WebP => 5,
        _ => 4,
    }
}

/// Whether the frame of the JPEG file `file` is progressive, as the mark
/// that begins it says.
fn is_progressive(file: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[0xff, mark, high, low]) = file.get(at..at + 4) {
        match mark {
            0xc2 | 0xc6 | 0xca | 0xce => return true,
            0xc0 | 0xc1 | 0xc3 | 0xda => return false,
            _ => at += 2 + usize::from(u16::from_be_bytes([high, low])),
        }
    }
    false
}

fn within(side: u32) -> u16 {
    u16::try_from(side).unwrap_or(u16::MAX)
}

fn decoded(file: &[u8], side: u32) -> Result<Pixels, Nothing> {
    let side = within(side);
    Image::decode_within(file, side, side).map(|image| pixels(&image)).map_err(why)
}

fn pixels(image: &Image) -> Pixels {
    let (width, height) = (image.width().into(), image.height().into());
    let picture = Picture { width, height, frames: Vec::new() };
    Pixels { picture, bytes: image.drawn_pixels().to_vec() }
}

/// The small picture that a camera put into the file, if it shows as much
/// as is asked for: it is there in a hundredth of the time.
fn small_one(file: &[u8], header: Header, side: u32) -> Option<Pixels> {
    let exif = Exif::find(file)?;
    let small = exif.small_picture()?;
    let its = probe(small).ok().filter(|its| its.format() == Format::Jpeg)?;
    let upright = |width: u16, height: u16| (u32::from(width), u32::from(height));
    let (width, height) = upright(its.width(), its.height());
    // The file's own header says its size as it is turned, the small one's
    // does not know that it is.
    let (width, height) = if exif.orientation() > 4 { (height, width) } else { (width, height) };
    let whole = upright(header.width(), header.height());
    let is_enough = width.max(height) >= side.min(whole.0.max(whole.1));
    // Some cameras put a black edge around it, for a shape of its own.
    let (across, along) = (width * whole.1, height * whole.0);
    let is_alike = across.abs_diff(along) * 50 <= across.max(along);
    if !is_enough || !is_alike {
        return None;
    }
    decoded(&turned(small, exif.orientation()), side).ok()
}

/// The JPEG file `file` with the way it is turned written into it.
fn turned(file: &[u8], orientation: u16) -> Cow<'_, [u8]> {
    let Some(rest) = file.strip_prefix(&[0xff, 0xd8]).filter(|_| orientation != 1) else {
        return Cow::Borrowed(file);
    };
    let mut turned =
        b"\xff\xd8\xff\xe1\0\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    turned.extend(orientation.to_be_bytes());
    // The rest of the value, and that no other directory follows.
    turned.extend([0; 6]);
    turned.extend(rest);
    Cow::Owned(turned)
}

/// The frames of an animation, all of one size: so large that they fit what
/// an answer may have. None where they cannot be read, or where there is
/// but one.
fn frames(file: &[u8], header: Header, side: u32) -> Option<Pixels> {
    let began = Instant::now();
    let count = count(file, header.format())?.min(FRAMES_MAX);
    let (width, height) = header.size_within(within(side), within(side));
    let side = side_of_frames((width, height), within(side).into(), count) as u16;
    let mut picture = Picture { width: 0, height: 0, frames: Vec::new() };
    let mut bytes = Vec::new();
    for frame in Frames::new(file.into(), Some((side, side))).ok()?.take(count) {
        // Of one that is cut short, what is there moves.
        let Ok(frame) = frame else { break };
        let image = frame.image();
        (picture.width, picture.height) = (image.width().into(), image.height().into());
        picture.frames.push(u32::try_from(frame.delay().as_millis()).unwrap_or(u32::MAX));
        bytes.extend_from_slice(image.drawn_pixels());
        if began.elapsed() > READING {
            break;
        }
    }
    let is_whole = picture.frames.len() > 1 && picture.bytes() == Some(bytes.len());
    is_whole.then_some(Pixels { picture, bytes })
}

/// The longest side that `count` frames of the shape of `size` may have, at
/// most `side`, so that all of them fit what an answer may have.
pub(crate) fn side_of_frames(size: (u16, u16), side: u32, count: usize) -> u32 {
    let longest = u32::from(size.0.max(size.1)).min(side);
    let shortest = f64::from(size.0.min(size.1)) / f64::from(size.0.max(size.1));
    let all = f64::from(longest) * f64::from(longest) * shortest * 4.0 * count as f64;
    let over = all / PIXELS_MAX as f64;
    // A pixel less than the root says, for what is rounded up.
    let fits = f64::from(longest) / over.max(1.0).sqrt() - f64::from(u8::from(over > 1.0));
    // At least 1, so the cast keeps the whole part of a small number.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
    let fits = fits.max(1.0) as u32;
    fits
}

/// How many frames the file says it has, by its parts alone. A cut one has
/// those whose parts begin before its end.
fn count(file: &[u8], format: Format) -> Option<usize> {
    match format {
        // The chunk that tells it comes before the first picture.
        Format::Png => {
            let at = file.windows(4).position(|four| four == b"acTL")?;
            let count = file.get(at + 4..at + 8)?.try_into().ok()?;
            usize::try_from(u32::from_be_bytes(count)).ok()
        }
        Format::WebP => {
            let mut parts = 0;
            let mut at = 12;
            while let Some(head) = file.get(at..at + 8) {
                parts += usize::from(head.starts_with(b"ANMF"));
                let length = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
                at = at.checked_add(8 + length)?.checked_add(length % 2)?;
            }
            Some(parts)
        }
        Format::Gif => Some(count_gif(file)),
        _ => None,
    }
}

/// How many pictures there are in a GIF file.
fn count_gif(file: &[u8]) -> usize {
    // How many bytes a table of colors has, by the byte that says so.
    let colors = |flags: u8| if flags & 0x80 == 0 { 0 } else { 6 << (flags & 7) };
    let mut count = 0;
    let mut at = 13 + file.get(10).map_or(0, |&flags| colors(flags));
    loop {
        at += match file.get(at) {
            // Something said about what follows, by its label.
            Some(0x21) => 2,
            Some(0x2c) => {
                count += 1;
                11 + file.get(at + 9).map_or(0, |&flags| colors(flags))
            }
            _ => return count,
        };
        // Blocks that each say how long they are, to an empty one.
        while let Some(&length) = file.get(at) {
            at += 1 + usize::from(length);
            if length == 0 {
                break;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use dukui_render::image::{ImageKind, PixelFormat, Profile};
    use file_inside::Pixels;
    use file_work::inside::{Fact, Nothing};

    use super::{Format, Image, bytes_a_pixel, count, count_gif, is_progressive};
    use super::{picture, preview, turned};
    use crate::given::tests::given;
    use crate::photo::tests::block;

    /// A PNG file whose pixels are `color`, but the first, which is white.
    pub(crate) fn png(width: u16, height: u16, color: [u8; 3]) -> Vec<u8> {
        let mut pixels = color.repeat(usize::from(width) * usize::from(height));
        pixels[..3].fill(255);
        let format = PixelFormat::Rgb8;
        let image = Image::from_pixels(width, height, format, Profile::Srgb, pixels).unwrap();
        image.encode(ImageKind::Png).unwrap()
    }

    /// The GIF file of an animation: one pixel goes over `frames` frames.
    fn gif(width: u16, height: u16, frames: u16) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder =
            gif::Encoder::new(&mut out, width, height, &[0, 0, 0, 255, 0, 0]).unwrap();
        let count = usize::from(width) * usize::from(height);
        for frame in 0..frames {
            let mut pixels = vec![0; count];
            pixels[usize::from(frame) % count] = 1;
            let mut frame = gif::Frame::from_indexed_pixels(width, height, pixels, None);
            frame.delay = 4;
            encoder.write_frame(&frame).unwrap();
        }
        drop(encoder);
        out
    }

    #[test]
    fn a_picture_is_made_small_and_never_larger() {
        let Pixels { picture: shown, bytes } =
            picture(given("a.png", &png(300, 100, [9, 8, 7])), 30).unwrap();
        assert_eq!((shown.width, shown.height, shown.frames), (30, 10, vec![]));
        assert_eq!(bytes[bytes.len() - 4..], [9, 8, 7, 255]);
        let small = picture(given("a", &png(4, 2, [0; 3])), 256).unwrap();
        assert_eq!((small.picture.width, small.picture.height), (4, 2));
        assert_eq!(small.bytes[..4], [255; 4]);
    }

    /// A QOI file of 2 by 1 pixels, both of the color (9, 8, 7).
    const QOI: &[u8] = b"qoif\0\0\0\x02\0\0\0\x01\x04\0\xfe\x09\x08\x07\xc0";

    /// A gray TIFF file of 1 by 1 pixel that names its camera.
    fn tiff() -> Vec<u8> {
        let tags: &[(u16, u16, u32, u32)] = &[
            (256, 3, 1, 1),
            (257, 3, 1, 1),
            (258, 3, 1, 8),
            (262, 3, 1, 1),
            (272, 2, 4, u32::from_le_bytes(*b"Cam\0")),
            (273, 4, 1, 8),
            (279, 4, 1, 1),
        ];
        // The one pixel, then the directory.
        let mut out = b"II*\0\x0a\0\0\0\x09\0".to_vec();
        out.extend(u16::try_from(tags.len()).unwrap().to_le_bytes());
        for &(tag, kind, count, value) in tags {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        out.extend([0; 4]);
        out
    }

    /// A BMP and an ICO file of one red pixel.
    fn bitmaps() -> [Vec<u8>; 2] {
        // An info header of 24 bits, then the row.
        let dib = |height: u8| {
            let mut dib = vec![40, 0, 0, 0, 1, 0, 0, 0, height, 0, 0, 0, 1, 0, 24, 0];
            dib.resize(40, 0);
            dib.extend([0, 0, 255, 0]);
            dib
        };
        let mut bmp = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0".to_vec();
        bmp.extend(dib(1));
        let mut ico = vec![0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 24, 0, 48, 0, 0, 0, 22, 0, 0, 0];
        // Twice the height, for the mask that follows the pixels.
        ico.extend(dib(2));
        ico.extend([0; 4]);
        [bmp, ico]
    }

    #[test]
    fn tiff_bmp_ico_and_qoi_files_are_pictures() {
        let [bmp, ico] = bitmaps();
        for (file, first) in
            [(bmp, [255, 0, 0, 255]), (ico, [255, 0, 0, 255]), (QOI.into(), [9, 8, 7, 255])]
        {
            assert!(super::is_one(&file));
            assert_eq!(picture(given("a", &file), 8).unwrap().bytes[..4], first);
        }
        assert!(super::is_one(&tiff()));
        let look = preview(given("a.tif", &tiff()), 8).unwrap();
        assert_eq!(look.pixels, [9, 9, 9, 255]);
        let size = Fact::Size { width: 1, height: 1 };
        assert_eq!(look.preview.facts, [size, Fact::Camera("Cam".into())]);
        // Texts that begin as a bitmap or an icon might.
        assert!(!super::is_one(b"BMX bikes of the year, and where to ride them"));
        assert!(!super::is_one(b"\0\0\x01\0\0\0"));
    }

    #[test]
    fn jpeg_xl_files_are_pictures() {
        let file = crate::jpeg_xl::tests::file(30, 10, 9, false);
        assert!(super::is_one(&file));
        assert_eq!(picture(given("a.jxl", &file), 15).unwrap().picture.width, 15);
        assert_eq!(super::of(&file, 15).unwrap().picture.height, 5);
        let look = preview(given("a.jxl", &file), 64).unwrap();
        assert_eq!(look.preview.facts, [Fact::Size { width: 30, height: 10 }]);
        assert_eq!(look.preview.picture.unwrap().width, 30);
    }

    #[test]
    fn what_is_no_picture_or_a_broken_one_is_said_to_be_so() {
        let mut cut = png(300, 100, [9, 8, 7]);
        cut.truncate(100);
        assert_eq!(picture(given("a.png", &cut), 30), Err(Nothing::Damaged));
        assert_eq!(picture(given("a.png", b"hello"), 30), Err(Nothing::Unknown));
        assert_eq!(picture(given("a.png", b""), 30), Err(Nothing::Unknown));
        // 65,535 pixels each way, in a file of a few bytes.
        let mut vast = png(1, 1, [0; 3]);
        vast[16..24].copy_from_slice(&[0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff]);
        assert_eq!(picture(given("a.png", &vast), 30), Err(Nothing::TooLarge));
    }

    #[test]
    fn a_pixel_takes_more_of_some_files_than_of_others() {
        let jpeg = |mark| [&[0xff, 0xd8, 0xff, 0xe0, 0, 3, 9, 0xff, mark, 0, 2][..]].concat();
        assert_eq!(bytes_a_pixel(&jpeg(0xc0), Format::Jpeg), 4);
        assert_eq!(bytes_a_pixel(&jpeg(0xc2), Format::Jpeg), 10);
        assert_eq!(bytes_a_pixel(b"RIFF\0\0\0\0WEBPVP8L", Format::WebP), 8);
        assert_eq!(bytes_a_pixel(b"RIFF\0\0\0\0WEBPVP8 ", Format::WebP), 5);
        for cut in 0..11 {
            assert!(!is_progressive(&jpeg(0xc2)[..cut]));
        }
    }

    #[test]
    fn an_animation_keeps_its_frames_and_fits_an_answer() {
        let look = preview(given("a.gif", &gif(40, 20, 3)), 100).unwrap();
        let shown = look.preview.picture.unwrap();
        assert_eq!((shown.width, shown.height, shown.frames), (40, 20, vec![40; 3]));
        assert_eq!(look.pixels[..8], [255, 0, 0, 255, 0, 0, 0, 255]);
        assert_eq!(look.pixels[3200..3208], [0, 0, 0, 255, 255, 0, 0, 255]);
        assert_eq!(look.preview.facts, [Fact::Size { width: 40, height: 20 }]);

        let look = preview(given("a.gif", &gif(1500, 1500, 8)), 1500).unwrap();
        let shown = look.preview.picture.unwrap();
        assert_eq!(shown.frames.len(), 8);
        assert!((1400..1500).contains(&shown.width), "{shown:?}");
        // A picture in a list does not move.
        assert!(picture(given("a.gif", &gif(40, 20, 3)), 100).unwrap().picture.frames.is_empty());
    }

    #[test]
    fn frames_are_counted_without_reading_them() {
        assert_eq!(count_gif(&gif(5, 5, 7)), 7);
        assert_eq!(count_gif(b"GIF89a"), 0);
        let moving = gif(5, 5, 7);
        for cut in 0..moving.len() {
            assert!(count_gif(&moving[..cut]) <= 7);
        }
        let webp = b"RIFF\0\0\0\0WEBPVP8X\x03\0\0\0abc\0ANMF\x02\0\0\0abANMF\0\0\0\0";
        assert_eq!(count(webp, Format::WebP), Some(2));
        assert_eq!(count(b"....acTL\0\0\0\x05", Format::Png), Some(5));
    }

    /// A photo of 96 by 48 pixels, all green but white at the start, that
    /// was taken with the camera held on its side, and a red one of 48 by
    /// 24 in it.
    fn photo(small: &[u8]) -> Vec<u8> {
        let length = u32::try_from(small.len()).unwrap().to_le_bytes();
        let block = block(
            &[(0x0112, 3, 1, &[6, 0]), (0x0110, 2, 8, b"Pixel 9\0")],
            &[],
            &[(0x0202, 4, 1, &length)],
            small,
        );
        let mut out = b"\xff\xd8\xff\xe1".to_vec();
        out.extend(u16::try_from(block.len() + 2).unwrap().to_be_bytes());
        out.extend(block);
        out.extend(&include_bytes!("../tests/files/green.jpg")[2..]);
        out
    }

    #[test]
    fn a_photo_s_own_small_picture_is_taken_when_it_is_large_enough() {
        let red = include_bytes!("../tests/files/red.jpg");
        let is_red = |pixels: &Pixels| pixels.bytes[pixels.bytes.len() - 4] > 200;
        let small = picture(given("a.jpg", &photo(red)), 40).unwrap();
        assert!(is_red(&small));
        assert_eq!((small.picture.width, small.picture.height), (20, 40), "it stands upright");
        let large = picture(given("a.jpg", &photo(red)), 49).unwrap();
        assert!(!is_red(&large));
        assert_eq!((large.picture.width, large.picture.height), (25, 49));
        // One of another shape has an edge around it.
        let square = include_bytes!("../tests/files/square.jpg");
        assert!(!is_red(&picture(given("a.jpg", &photo(square)), 40).unwrap()));
        assert!(!is_red(&picture(given("a.jpg", &photo(b"nothing")), 40).unwrap()));
    }

    #[test]
    fn a_photo_s_facts_begin_with_its_size_as_it_stands() {
        let look = preview(given("a.jpg", &photo(b"")), 40).unwrap();
        let size = Fact::Size { width: 48, height: 96 };
        assert_eq!(look.preview.facts, [size, Fact::Camera("Pixel 9".into())]);
    }

    #[test]
    fn a_picture_that_stands_upright_is_left_as_it_is() {
        assert!(matches!(turned(b"\xff\xd8x", 1), std::borrow::Cow::Borrowed(_)));
    }
}
