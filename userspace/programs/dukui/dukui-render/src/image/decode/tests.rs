// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::borrow::Cow;
use std::time::Duration;

use super::*;
use crate::image::{Frames, Plays};

/// A 16-by-8 JPEG, red on the left and blue on the right, whose Exif says
/// to turn it a quarter clockwise.
const TURNED_JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01,
    0x00, 0x01, 0x00, 0x00, 0xff, 0xe1, 0x00, 0x22, 0x45, 0x78, 0x69, 0x66, 0x00, 0x00, 0x4d, 0x4d,
    0x00, 0x2a, 0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01,
    0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x03, 0x02, 0x02,
    0x03, 0x02, 0x02, 0x03, 0x03, 0x03, 0x03, 0x04, 0x03, 0x03, 0x04, 0x05, 0x08, 0x05, 0x05, 0x04,
    0x04, 0x05, 0x0a, 0x07, 0x07, 0x06, 0x08, 0x0c, 0x0a, 0x0c, 0x0c, 0x0b, 0x0a, 0x0b, 0x0b, 0x0d,
    0x0e, 0x12, 0x10, 0x0d, 0x0e, 0x11, 0x0e, 0x0b, 0x0b, 0x10, 0x16, 0x10, 0x11, 0x13, 0x14, 0x15,
    0x15, 0x15, 0x0c, 0x0f, 0x17, 0x18, 0x16, 0x14, 0x18, 0x12, 0x14, 0x15, 0x14, 0xff, 0xdb, 0x00,
    0x43, 0x01, 0x03, 0x04, 0x04, 0x05, 0x04, 0x05, 0x09, 0x05, 0x05, 0x09, 0x14, 0x0d, 0x0b, 0x0d,
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,
    0x14, 0x14, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x08, 0x00, 0x10, 0x03, 0x01, 0x22, 0x00, 0x02,
    0x11, 0x01, 0x03, 0x11, 0x01, 0xff, 0xc4, 0x00, 0x16, 0x00, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x08, 0xff, 0xc4, 0x00,
    0x14, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0xff, 0xc4, 0x00, 0x15, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x08, 0xff, 0xc4, 0x00, 0x18, 0x11, 0x00,
    0x02, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x08, 0x45, 0x83, 0xc3, 0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00,
    0x3f, 0x00, 0xce, 0x88, 0x10, 0x1c, 0x16, 0x59, 0x8a, 0x36, 0x28, 0xd6, 0x1a, 0x2a, 0xec, 0x8f,
    0xff, 0xd9,
];

/// A PNG of `width` by `height` straight RGBA `pixels`, with an Exif block
/// and a profile where given.
fn png_file(
    width: u32,
    height: u32,
    pixels: &[u8],
    exif: Option<&[u8]>,
    icc: Option<&[u8]>,
) -> Vec<u8> {
    let mut info = png::Info::with_size(width, height);
    info.color_type = png::ColorType::Rgba;
    info.bit_depth = png::BitDepth::Eight;
    info.exif_metadata = exif.map(|block| Cow::Owned(block.to_vec()));
    info.icc_profile = icc.map(|profile| Cow::Owned(profile.to_vec()));
    let mut out = Vec::new();
    let mut writer = png::Encoder::with_info(&mut out, info).unwrap().write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
    out
}

/// The CRC-32 a PNG chunk ends with.
fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// The 30-byte header of a PNG that claims `width` by `height`.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&[8, 6, 0, 0, 0]);
    let crc = crc(&out[12..]);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

/// The PNG `file` with the chunk `kind` of `payload` after its header.
fn with_png_chunk(file: &[u8], kind: [u8; 4], payload: &[u8]) -> Vec<u8> {
    // The signature and the header chunk come first.
    let mut out = file[..33].to_vec();
    out.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
    let start = out.len();
    out.extend_from_slice(&kind);
    out.extend_from_slice(payload);
    let crc = crc(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(&file[33..]);
    out
}

/// A zlib stream of `runs` times 258 zero bytes and one more, in under a
/// thousandth of that: one literal, then copies of it 258 bytes at a time,
/// in deflate's fixed codes.
fn zlib_zeros(runs: usize) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let (mut bits, mut count) = (0u32, 0u32);
    let mut put = |value: u32, width: u32, out: &mut Vec<u8>| {
        bits |= value << count;
        count += width;
        while count >= 8 {
            out.push(bits.to_le_bytes()[0]);
            bits >>= 8;
            count -= 8;
        }
        count
    };
    // Huffman codes go out from their top bit, the rest from their lowest.
    let code = |value: u32, width: u32| value.reverse_bits() >> (32 - width);
    // The last block, in fixed codes.
    put(1, 1, &mut out);
    put(1, 2, &mut out);
    // A literal 0, then runs of 258 at a distance of 1, then the block's end.
    put(code(0x30, 8), 8, &mut out);
    for _ in 0..runs {
        put(code(0xc5, 8), 8, &mut out);
        put(0, 5, &mut out);
    }
    let left = put(0, 7, &mut out);
    put(0, (8 - left % 8) % 8, &mut out);
    // Adler-32 of that many zeros.
    let length = u32::try_from((1 + 258 * runs) % 65_521).unwrap();
    out.extend_from_slice(&(length << 16 | 1).to_be_bytes());
    out
}

/// A little-endian TIFF block whose IFD0 holds orientation `value`.
fn exif_orientation(value: u16) -> Vec<u8> {
    let mut out = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    out.extend_from_slice(&value.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    out
}

fn pixel(image: &Image, x: usize, y: usize) -> [u8; 4] {
    let at = (y * usize::from(image.width()) + x) * 4;
    image.pixels[at..at + 4].try_into().unwrap()
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 12)
}

#[test]
fn formats_are_known_by_their_signatures() {
    assert_eq!(sniff(&png_header(1, 1)), Ok(Format::Png));
    assert_eq!(sniff(TURNED_JPEG), Ok(Format::Jpeg));
    assert_eq!(sniff(b"GIF89a"), Ok(Format::Gif));
    assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Ok(Format::WebP));
    assert_eq!(sniff(b"\xef\xbb\xbf  <?xml version=\"1.0\"?><svg/>"), Ok(Format::Svg));
    assert_eq!(sniff(b"\0\0\0\x1cftypavif"), Err(ImageError::ExtraCodecs));
    assert_eq!(sniff(b"\0\0\0\x18ftypheic"), Err(ImageError::ExtraCodecs));
    assert_eq!(sniff(b"\xff\x0a"), Err(ImageError::ExtraCodecs));
    assert_eq!(sniff(b"hello"), Err(ImageError::Unknown));
    assert_eq!(sniff(b"<html></html>"), Err(ImageError::Unknown));
}

#[test]
fn a_png_reads_with_its_profile_and_orientation() {
    let pixels = [[255, 0, 0, 255], [0, 255, 0, 128]].concat();
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let file = png_file(2, 1, &pixels, Some(&exif_orientation(8)), Some(&profile));
    let header = probe(&file).unwrap();
    assert_eq!((header.format(), header.width(), header.height()), (Format::Png, 1, 2));
    assert!(!header.animated());
    let image = Image::decode(&file).unwrap();
    assert_eq!((image.width(), image.height()), (1, 2));
    // Turned a quarter counterclockwise, the right pixel is on top.
    assert_eq!(pixel(&image, 0, 0), [0, 255, 0, 128]);
    assert_eq!(pixel(&image, 0, 1), [255, 0, 0, 255]);
    assert!(matches!(image.profile_used(), Profile::Icc(_)));
}

#[test]
fn an_unreadable_profile_draws_as_srgb() {
    let file = png_file(1, 1, &[1, 2, 3, 255], None, Some(b"not a profile"));
    let image = Image::decode(&file).unwrap();
    assert_eq!(image.profile_used(), Profile::Srgb);
}

#[test]
fn a_jpeg_turns_upright_from_its_exif() {
    let header = probe(TURNED_JPEG).unwrap();
    assert_eq!((header.width(), header.height()), (8, 16));
    let image = Image::decode(TURNED_JPEG).unwrap();
    assert_eq!((image.width(), image.height()), (8, 16));
    assert!(near(pixel(&image, 4, 2), [255, 0, 0, 255]), "{:?}", pixel(&image, 4, 2));
    assert!(near(pixel(&image, 4, 13), [0, 0, 255, 255]), "{:?}", pixel(&image, 4, 13));
}

#[test]
fn pictures_decode_at_the_size_shown() {
    let image = Image::decode_within(TURNED_JPEG, 100, 4).unwrap();
    assert_eq!((image.width(), image.height()), (2, 4));
    assert!(near(pixel(&image, 1, 0), [255, 0, 0, 255]));
    assert!(near(pixel(&image, 1, 3), [0, 0, 255, 255]));
    // Never enlarged.
    let image = Image::decode_within(TURNED_JPEG, 1000, 1000).unwrap();
    assert_eq!((image.width(), image.height()), (8, 16));
}

#[test]
fn headers_past_the_limits_are_refused_before_decoding() {
    assert_eq!(probe(&png_header(70_000, 1)), Err(ImageError::TooLarge));
    assert_eq!(probe(&png_header(10_000, 10_000)), Err(ImageError::TooLarge));
    assert_eq!(Image::decode(&png_header(10_000, 10_000)).unwrap_err(), ImageError::TooLarge);
    // Within the limits, the file is read further, and found cut short.
    assert_eq!(probe(&png_header(8_000, 8_000)), Err(ImageError::Damaged));
}

#[test]
fn a_damaged_file_says_so() {
    let file = png_file(2, 2, &[7; 16], None, None);
    assert_eq!(Image::decode(&file[..file.len() - 20]).unwrap_err(), ImageError::Damaged);
    assert_eq!(Image::decode(&TURNED_JPEG[..40]).unwrap_err(), ImageError::Damaged);
    assert_eq!(Image::decode(b"<svg").unwrap_err(), ImageError::Damaged);
}

#[test]
fn an_svg_draws_at_the_size_shown_without_outside_files() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="2">
        <rect width="2" height="2" fill="#ff0000"/>
        <image x="2" width="2" height="2" xlink:href="/etc/passwd"/>
    </svg>"##;
    let header = probe(svg).unwrap();
    assert_eq!((header.format(), header.width(), header.height()), (Format::Svg, 4, 2));
    let image = Image::decode_within(svg, 40, 40).unwrap();
    assert_eq!((image.width(), image.height()), (40, 20));
    assert_eq!(pixel(&image, 5, 10), [255, 0, 0, 255]);
    assert_eq!(pixel(&image, 30, 10), [0, 0, 0, 0]);
}

#[test]
fn a_large_svg_is_drawn_within_the_limits() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="60000" height="60000"/>"#;
    let header = probe(svg).unwrap();
    let pixels = u64::from(header.width()) * u64::from(header.height());
    assert!(pixels <= Limits::PIXELS && header.width() == header.height(), "{header:?}");
}

#[test]
fn a_webp_reads() {
    let pixels = [[10, 20, 30, 255], [40, 50, 60, 0]].concat();
    let mut file = Vec::new();
    image_webp::WebPEncoder::new(&mut file)
        .encode(&pixels, 2, 1, image_webp::ColorType::Rgba8)
        .unwrap();
    let header = probe(&file).unwrap();
    assert_eq!((header.format(), header.width(), header.height()), (Format::WebP, 2, 1));
    let image = Image::decode(&file).unwrap();
    assert_eq!(pixel(&image, 0, 0), [10, 20, 30, 255]);
    assert_eq!(pixel(&image, 1, 0)[3], 0);
}

/// A 2-by-2 GIF of two frames: red over the whole canvas, cleared after;
/// then green in the bottom right only.
fn two_frame_gif(repeat: gif::Repeat) -> Vec<u8> {
    let mut out = Vec::new();
    let palette = [255, 0, 0, 0, 255, 0];
    let mut encoder = gif::Encoder::new(&mut out, 2, 2, &palette).unwrap();
    encoder.set_repeat(repeat).unwrap();
    let first = gif::Frame {
        width: 2,
        height: 2,
        delay: 5,
        dispose: gif::DisposalMethod::Background,
        buffer: Cow::Owned(vec![0; 4]),
        ..gif::Frame::default()
    };
    encoder.write_frame(&first).unwrap();
    let second = gif::Frame {
        left: 1,
        top: 1,
        width: 1,
        height: 1,
        delay: 1,
        buffer: Cow::Owned(vec![1]),
        ..gif::Frame::default()
    };
    encoder.write_frame(&second).unwrap();
    drop(encoder);
    out
}

#[test]
fn gif_frames_follow_their_disposal() {
    let file = two_frame_gif(gif::Repeat::Finite(2));
    assert!(probe(&file).unwrap().animated());
    let mut frames = Frames::new(file.into(), None).unwrap();
    assert_eq!(frames.plays(), Plays::Times(3.try_into().unwrap()));
    let first = frames.next().unwrap().unwrap();
    assert_eq!(first.delay(), Duration::from_millis(50));
    assert_eq!(pixel(first.image(), 0, 0), [255, 0, 0, 255]);
    let second = frames.next().unwrap().unwrap();
    // Short delays play at 100 ms, as browsers play them.
    assert_eq!(second.delay(), Duration::from_millis(100));
    assert_eq!(pixel(second.image(), 0, 0), [0, 0, 0, 0]);
    assert_eq!(pixel(second.image(), 1, 1), [0, 255, 0, 255]);
    assert!(frames.next().is_none());
    frames.rewind().unwrap();
    let again = frames.next().unwrap().unwrap();
    assert_eq!(pixel(again.image(), 1, 1), [255, 0, 0, 255]);
}

#[test]
fn the_first_gif_frame_is_the_still() {
    let image = Image::decode(&two_frame_gif(gif::Repeat::Infinite)).unwrap();
    assert_eq!(pixel(&image, 1, 1), [255, 0, 0, 255]);
}

#[test]
fn apng_frames_blend_and_scale() {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(2, 0).unwrap();
    encoder.set_frame_delay(1, 4).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[[0, 0, 255, 255]; 4].concat()).unwrap();
    writer.set_frame_dimension(1, 2).unwrap();
    writer.set_frame_position(1, 0).unwrap();
    writer.set_blend_op(png::BlendOp::Over).unwrap();
    writer.write_image_data(&[[255, 0, 0, 255], [255, 0, 0, 0]].concat()).unwrap();
    writer.finish().unwrap();
    let header = probe(&out).unwrap();
    assert!(header.animated());
    let mut frames = Frames::new(out.into(), Some((1, 1))).unwrap();
    assert_eq!(frames.plays(), Plays::Forever);
    let first = frames.next().unwrap().unwrap();
    assert_eq!(first.delay(), Duration::from_millis(250));
    assert_eq!((first.image().width(), first.image().height()), (1, 1));
    assert_eq!(pixel(first.image(), 0, 0), [0, 0, 255, 255]);
    let second = frames.next().unwrap().unwrap();
    // A quarter red over blue: the red pixel is the right column's top.
    assert_eq!(pixel(second.image(), 0, 0), [64, 0, 191, 255]);
    assert!(frames.next().is_none());
}

#[test]
fn a_still_picture_is_one_frame() {
    let file = png_file(1, 1, &[1, 2, 3, 255], None, None);
    let mut frames = Frames::new(file.into(), None).unwrap();
    assert_eq!(pixel(frames.next().unwrap().unwrap().image(), 0, 0), [1, 2, 3, 255]);
    assert!(frames.next().is_none());
    assert_eq!(Frames::new(TURNED_JPEG.into(), None).unwrap_err(), ImageError::Unknown);
}

/// A RIFF chunk of `kind` holding `payload`, padded to an even length.
fn riff_chunk(kind: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
    out.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// A WebP file of `chunks`.
fn webp_file(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body = chunks.concat();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&u32::try_from(body.len() + 4).unwrap().to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&body);
    out
}

fn u24(value: u32) -> [u8; 3] {
    let [a, b, c, _] = value.to_le_bytes();
    [a, b, c]
}

/// The extended header of a canvas of `width` by `height`, with `flags`:
/// 0x20 a profile, 0x10 alpha, 0x08 Exif, 0x02 animation.
fn vp8x(flags: u8, width: u32, height: u32) -> Vec<u8> {
    let mut payload = vec![flags, 0, 0, 0];
    payload.extend_from_slice(&u24(width - 1));
    payload.extend_from_slice(&u24(height - 1));
    riff_chunk(*b"VP8X", &payload)
}

/// The lossless image chunk of `width` by `height` RGBA `pixels`.
fn vp8l(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    image_webp::WebPEncoder::new(&mut file)
        .encode(pixels, width, height, image_webp::ColorType::Rgba8)
        .unwrap();
    assert_eq!(&file[12..16], b"VP8L");
    file[12..].to_vec()
}

/// A lossy image chunk whose header claims `width` by `height`, with no
/// picture after it.
fn vp8_claiming(width: u16, height: u16) -> Vec<u8> {
    let mut payload = vec![0, 0, 0, 0x9d, 0x01, 0x2a];
    payload.extend_from_slice(&width.to_le_bytes());
    payload.extend_from_slice(&height.to_le_bytes());
    payload.extend_from_slice(&[0; 16]);
    riff_chunk(*b"VP8 ", &payload)
}

/// An animation frame of `image` at `x`, `y` (even), `width` by `height`,
/// shown `milliseconds`, drawn over the canvas and kept.
fn anmf(x: u32, y: u32, width: u32, height: u32, milliseconds: u32, image: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    for value in [x / 2, y / 2, width - 1, height - 1, milliseconds] {
        payload.extend_from_slice(&u24(value));
    }
    payload.push(0);
    payload.extend_from_slice(image);
    riff_chunk(*b"ANMF", &payload)
}

/// The animation chunk: a clear background, played `plays` times or
/// forever where 0.
fn anim(plays: u16) -> Vec<u8> {
    let mut payload = vec![0; 4];
    payload.extend_from_slice(&plays.to_le_bytes());
    riff_chunk(*b"ANIM", &payload)
}

/// A chunk header that claims `length` bytes, with none after it.
fn claimed(kind: [u8; 4], length: u32) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend_from_slice(&length.to_le_bytes());
    out
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn the_faintest_pixels_of_a_webp_frame_stay_over_a_clear_canvas() {
    let faint = [255, 255, 255, 1];
    let picture = vp8l(2, 2, &[faint; 4].concat());
    let file = webp_file(&[vp8x(0x10 | 0x02, 2, 2), anim(0), anmf(0, 0, 2, 2, 50, &picture)]);
    let mut frames = Frames::new(file.into(), None).unwrap();
    assert_eq!(pixel(frames.next().unwrap().unwrap().image(), 1, 1), faint);
}

#[test]
fn a_webp_reads_its_exif_and_profile() {
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let file = webp_file(&[
        vp8x(0x20 | 0x10 | 0x08, 2, 1),
        riff_chunk(*b"ICCP", &profile),
        vp8l(2, 1, &[RED, BLUE].concat()),
        riff_chunk(*b"EXIF", &exif_orientation(6)),
    ]);
    let header = probe(&file).unwrap();
    assert_eq!((header.format(), header.width(), header.height()), (Format::WebP, 1, 2));
    let image = Image::decode(&file).unwrap();
    // Turned a quarter clockwise, the left pixel is on top.
    assert_eq!((image.width(), image.height()), (1, 2));
    assert_eq!(pixel(&image, 0, 0), RED);
    assert!(matches!(image.profile_used(), Profile::Icc(_)));
}

#[test]
fn webp_metadata_is_read_only_within_the_file_and_its_caps() {
    // The Exif chunk claims four gigabytes; the file is a few dozen bytes.
    let file =
        webp_file(&[vp8x(0x10 | 0x08, 1, 1), vp8l(1, 1, &RED), claimed(*b"EXIF", 0xffff_fff0)]);
    let mut decoder = webp::decoder(Cursor::new(&file[..])).unwrap();
    assert_eq!(webp::exif(&mut decoder, file.len()), None);
    let header = probe(&file).unwrap();
    assert_eq!((header.width(), header.height()), (1, 1));
    assert_eq!(pixel(&Image::decode(&file).unwrap(), 0, 0), RED);
    // A profile past the limit is dropped, and so is one the file cuts off.
    let large = vec![7; Limits::PROFILE_BYTES + 1];
    for profile in [riff_chunk(*b"ICCP", &large), claimed(*b"ICCP", 0xffff_fff0)] {
        // Last, so the profile that claims more than the file leaves the
        // picture whole.
        let file = webp_file(&[vp8x(0x20 | 0x10, 1, 1), vp8l(1, 1, &RED), profile]);
        let mut decoder = webp::decoder(Cursor::new(&file[..])).unwrap();
        assert_eq!(webp::icc(&mut decoder, file.len()), None);
        let image = Image::decode(&file).unwrap();
        assert_eq!(image.profile_used(), Profile::Srgb);
        // No other read of metadata is left uncapped.
        let mut decoder = webp::decoder(Cursor::new(&file[..])).unwrap();
        assert!(decoder.icc_profile().is_err());
    }
}

#[test]
fn a_webp_frame_must_claim_the_size_of_its_place() {
    // A one-pixel canvas whose lossy picture claims 16,383 pixels a side.
    let still = webp_file(&[vp8x(0, 1, 1), vp8_claiming(0x3fff, 0x3fff)]);
    assert_eq!(probe(&still), Err(ImageError::Damaged));
    assert_eq!(Image::decode(&still).unwrap_err(), ImageError::Damaged);
    let lossless = webp_file(&[vp8x(0x10, 1, 1), vp8l(2, 2, &[RED; 4].concat())]);
    assert_eq!(probe(&lossless), Err(ImageError::Damaged));
    // The same in an animation's frame, alone or after its alpha.
    let alpha = riff_chunk(*b"ALPH", &[0]);
    for image in [vp8_claiming(0x3fff, 0x3fff), [alpha, vp8_claiming(0x3fff, 1)].concat()] {
        let file = webp_file(&[
            vp8x(0x10 | 0x02, 2, 2),
            anim(0),
            anmf(0, 0, 2, 2, 100, &vp8l(2, 2, &[RED; 4].concat())),
            anmf(0, 0, 1, 1, 100, &image),
        ]);
        assert_eq!(probe(&file), Err(ImageError::Damaged));
        assert_eq!(Frames::new(file.into(), None).unwrap_err(), ImageError::Damaged);
    }
    // A frame outside its canvas is refused as well.
    let outside =
        webp_file(&[vp8x(0x10 | 0x02, 2, 2), anim(0), anmf(2, 0, 1, 1, 100, &vp8l(1, 1, &RED))]);
    assert_eq!(probe(&outside), Err(ImageError::Damaged));
}

#[test]
fn an_animated_webp_plays_its_frames() {
    let file = webp_file(&[
        vp8x(0x10 | 0x02, 2, 1),
        anim(2),
        anmf(0, 0, 2, 1, 50, &vp8l(2, 1, &[RED, BLUE].concat())),
        anmf(0, 0, 1, 1, 70, &vp8l(1, 1, &GREEN)),
    ]);
    let header = probe(&file).unwrap();
    assert!(header.animated());
    let mut frames = Frames::new(file.clone().into(), None).unwrap();
    assert_eq!(frames.plays(), Plays::Times(2.try_into().unwrap()));
    let first = frames.next().unwrap().unwrap();
    assert_eq!(first.delay(), Duration::from_millis(50));
    assert_eq!((pixel(first.image(), 0, 0), pixel(first.image(), 1, 0)), (RED, BLUE));
    let second = frames.next().unwrap().unwrap();
    assert_eq!(second.delay(), Duration::from_millis(70));
    assert_eq!((pixel(second.image(), 0, 0), pixel(second.image(), 1, 0)), (GREEN, BLUE));
    assert!(frames.next().is_none());
    // As a still picture, its first frame.
    assert_eq!(pixel(&Image::decode(&file).unwrap(), 0, 0), RED);
}

#[test]
fn an_svg_whose_entities_expand_past_the_bound_is_refused() {
    // An entity of 3,000 bytes, referenced 250 times by another,
    // referenced twice: 1.5 MB from a file of 4 KB.
    let inner = "x".repeat(3000);
    let outer = "&a;".repeat(250);
    let svg = format!(
        r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY a "{inner}"><!ENTITY b "{outer}">]><svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><title>&b;&b;</title></svg>"#
    );
    assert!(svg.len() < 4000);
    assert_eq!(probe(svg.as_bytes()), Err(ImageError::TooLarge));
    assert_eq!(Image::decode(svg.as_bytes()).unwrap_err(), ImageError::TooLarge);
    // Entities that refer to each other in a loop are refused too.
    let looped = br#"<!DOCTYPE svg [<!ENTITY a "&b;"><!ENTITY b "&a;">]><svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><title>&a;</title></svg>"#;
    assert!(Image::decode(looped).is_err());
    // Namespaces declared as entities, as some editors write them, draw.
    let named = br##"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
        <!ENTITY ns_svg "http://www.w3.org/2000/svg">
        <!ENTITY fill "#ff0000">
    ]><svg xmlns="&ns_svg;" width="2" height="2"><rect width="2" height="2" fill="&fill;"/></svg>"##;
    assert_eq!(pixel(&Image::decode(named).unwrap(), 1, 1), RED);
}

#[test]
fn an_svg_of_more_entities_than_editors_declare_is_refused() {
    let with = |count: usize| {
        let declared = (0..count).map(|at| format!("<!ENTITY e{at} 'x'>"));
        let used = format!("<title>{}</title>", "&e0;".repeat(1000));
        let declared = declared.collect::<Vec<_>>().concat();
        let start = format!("<!DOCTYPE svg [{declared}]>");
        svg_tree(&[start.into_bytes(), small(&used)].concat()).map(|_| ())
    };
    assert_eq!(with(256), Ok(()));
    assert_eq!(with(257), Err(ImageError::TooLarge));
}

#[test]
fn deeply_nested_svg_groups_are_refused_before_they_reach_the_stack() {
    let nested = |depth: usize| {
        let mut svg =
            String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2">"#);
        svg.push_str(&r#"<g opacity="0.9">"#.repeat(depth));
        svg.push_str(r#"<rect width="2" height="2"/>"#);
        svg.push_str(&"</g>".repeat(depth));
        svg.push_str("</svg>");
        svg
    };
    // Drawn on a thread with a pool thread's stack.
    let decode = |svg: String| {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || Image::decode(svg.as_bytes()).map(|image| image.width()))
            .unwrap()
            .join()
            .unwrap()
    };
    assert_eq!(decode(nested(1000)), Err(ImageError::TooLarge));
    assert_eq!(decode(nested(100)), Ok(2));
}

/// `content` in an SVG of 2 by 2 units.
fn small(content: &str) -> Vec<u8> {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2">{content}</svg>"#)
        .into_bytes()
}

#[test]
fn a_style_sheet_takes_time_by_its_length_alone() {
    let red = r#"<rect width="2" height="2" fill="red"/>"#;
    // Tried in every way there is to match it, a selector whose first part
    // matches nothing would take longer than the world has stood.
    let nested = format!("{}{red}{}", "<g>".repeat(50), "</g>".repeat(50));
    let selector = format!("z{}", " *".repeat(40));
    let picture = small(&format!("<style>{selector}{{fill:blue}}</style>{nested}"));
    assert_eq!(pixel(&Image::decode(&picture).unwrap(), 1, 1), RED);
    // The rules of a list of selectors share their declarations.
    let list = format!("{}g", "a,".repeat(20_000));
    let declared = "fill:blue;".repeat(1000);
    let picture = small(&format!("<style>{list}{{{declared}}}</style>{red}"));
    assert_eq!(pixel(&Image::decode(&picture).unwrap(), 1, 1), RED);
    // A selector takes room though it matches nothing.
    let selectors = |count: usize| {
        let picture = small(&format!("<style>{}*{{}}</style>{red}", "*,".repeat(count)));
        Image::decode(&picture).map(|image| image.width())
    };
    assert_eq!(selectors(100_000), Ok(2));
    assert_eq!(selectors(1_000_000), Err(ImageError::TooLarge));
}

#[test]
fn a_map_with_a_class_for_each_kind_of_place_draws() {
    let kinds = (0..300).map(|at| format!(".k{at}{{fill:red}}")).collect::<Vec<_>>().concat();
    let places = (0..5_000).map(|at| format!(r#"<path class="k{}" d="M0 0H2V2H0"/>"#, at % 300));
    let places = places.collect::<Vec<_>>().concat();
    let image = Image::decode(&small(&format!("<style>{kinds}</style>{places}"))).unwrap();
    assert_eq!(pixel(&image, 1, 1), RED);
}

#[test]
fn an_svg_of_extreme_sizes_is_drawn_or_damaged_and_ends_nothing() {
    let decode = |height: usize, content: &str| {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="512" height="{height}">{content}</svg>"#
        );
        Image::decode(svg.as_bytes()).map(|image| image.width())
    };
    let tall = r#"<rect y="-78e7" width="200" height="85e7" rx="9"/>"#;
    assert_eq!(decode(512, tall), Ok(512));
    let wide = r#"<rect transform="scale(1e9 1)" x="277" width="232" height="572" stroke="red"
        stroke-width="1e4" stroke-dasharray="1 170"/>"#;
    assert_eq!(decode(8000, wide), Ok(512));
    let flooded = r#"<filter id="f" filterUnits="userSpaceOnUse" width="64" height="64">
        <feFlood x="2e9" width="2e9"/></filter><rect width="64" height="64" filter="url(#f)"/>"#;
    assert_eq!(decode(512, flooded), Err(ImageError::Damaged));
    // Shapes a slide's drawing counts in units of a few millionths of a
    // millimeter.
    let slide = r#"<svg width="512" height="512" viewBox="0 0 9144000 9144000"><g opacity=".5">
        <circle cx="4e6" cy="4e6" r="1e6" fill="none" stroke="red" stroke-width="12700"/></g></svg>"#;
    assert_eq!(decode(512, slide), Ok(512));
}

/// An SVG with a chain of `count` definitions of the element `kind`, where
/// `times` shapes in each have the next one as their `by`.
fn chain(kind: &str, by: &str, count: usize, times: usize) -> String {
    let shape = |at: usize| format!(r#"<path d="M0 0L2 2H0" stroke="red" {by}="url(#n{at})"/>"#);
    let sized = r#"patternUnits="userSpaceOnUse" width="2" height="2""#;
    let define = |at: usize| {
        format!(r#"<{kind} id="n{at}" {sized}>{}</{kind}>"#, shape(at + 1).repeat(times))
    };
    let definitions = (0..count).map(define).collect::<Vec<_>>().concat();
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><defs>{definitions}</defs>{}</svg>"#,
        shape(0)
    )
}

const CHAINED: [(&str, &str); 4] =
    [("clipPath", "clip-path"), ("mask", "mask"), ("pattern", "fill"), ("marker", "marker-start")];

#[test]
fn an_svg_whose_definitions_each_use_the_next_twice_is_refused() {
    for (kind, by) in CHAINED {
        let svg = chain(kind, by, 60, 2);
        assert!(svg.len() < 12_000);
        assert_eq!(Image::decode(svg.as_bytes()).unwrap_err(), ImageError::TooLarge, "{kind}");
    }
}

#[test]
fn an_svg_whose_definitions_nest_deeper_than_elements_may_is_refused() {
    let decode = |svg: String| {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || Image::decode(svg.as_bytes()).map(|image| image.width()))
            .unwrap()
            .join()
            .unwrap()
    };
    for (kind, by) in CHAINED {
        assert_eq!(decode(chain(kind, by, 5000, 1)), Err(ImageError::TooLarge), "{kind}");
        assert_eq!(decode(chain(kind, by, 60, 1)), Ok(2), "{kind}");
    }
}

#[test]
fn what_use_draws_again_counts_with_all_that_is_read_again() {
    // `shape`, drawn 10,000 times by `use`, after `head`.
    let drawn = |head: &str, shape: &str| {
        let uses = |of: &str| format!(r##"<use href="#{of}"/>"##).repeat(10);
        let groups = [("b", "a"), ("c", "b"), ("d", "c"), ("e", "d")];
        let groups = groups.map(|(id, of)| format!(r#"<g id="{id}">{}</g>"#, uses(of))).concat();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2">{head}<defs>
            <g id="a">{shape}</g>{groups}</defs><use href="#e"/></svg>"##
        );
        svg_tree(svg.as_bytes()).map(|_| ())
    };
    let red = r#"<rect width="2" height="2" fill="red"/>"#;
    assert_eq!(drawn("", red), Ok(()));
    let gradient = |stops: usize| {
        let stop = |at: usize| format!(r#"<stop offset="{at}e-3"/>"#);
        let stops = (0..stops).map(stop).collect::<Vec<_>>().concat();
        format!(r#"<linearGradient id="g">{stops}</linearGradient>"#)
    };
    let filled = r#"<rect width="2" height="2" fill="url(#g)"/>"#;
    assert_eq!(drawn(&gradient(10), filled), Ok(()));
    let refused = Err(ImageError::TooLarge);
    assert_eq!(drawn(&gradient(1000), filled), refused);
    let text = format!("<text>{}</text>", "long ".repeat(2000));
    assert_eq!(drawn("", &text), Ok(()), "no text is drawn, so none is copied");
    // An empty value takes room too.
    let empty = " alignment-baseline='' clip-path='' mask-size='' unicode-bidi=''
        font-variant-numeric='' clip-rule='' font-stretch='' mask-border-slice=''
        fill-rule='' image-rendering='' mix-blend-mode='' mask-border-repeat=''
        text-orientation='' line-height='' transform-origin='' shape-subtract=''
        stroke-miterlimit='' text-decoration-color='' white-space=''
        text-decoration-stroke='' font-size='' shape-image-threshold='' mask-image=''
        unicode-range='' baseline-shift='' text-anchor='' mask-border-mode=''
        color-rendering='' mask-border-width='' stroke-linecap='' paint-order=''
        lighting-color='' shape-padding='' font-optical-sizing='' vector-effect=''
        mask-composite='' stroke-width='' font-variation-settings='' mask-border-outset=''
        stroke-linejoin=''";
    assert_eq!(drawn("", &"<g/>".repeat(20)), Ok(()));
    assert_eq!(drawn("", &format!("<g {empty}/>").repeat(20)), refused);
    assert_eq!(drawn("", &format!(r#"<path d="{}"/>"#, "M0 0".repeat(2000))), refused);
    let rules = format!("a{}{{fill:red}}", ".b".repeat(60)).repeat(1000);
    assert_eq!(drawn(&format!("<style>{rules}</style>"), red), refused);
    let dashed = format!(r#"<g stroke="red" stroke-dasharray="{}">{red}</g>"#, "1 ".repeat(1000));
    assert_eq!(drawn("", &dashed), refused);
    // A longer value is not read at all.
    let dashed = format!(r#"<g stroke="red" stroke-dasharray="{}">{red}</g>"#, "1 ".repeat(4000));
    assert_eq!(drawn("", &dashed), Ok(()));
}

#[test]
fn a_png_profile_is_inflated_only_within_its_budget() {
    let plain = png_file(1, 1, &RED, None, None);
    // A chunk of a few hundred kilobytes that inflates past 64 MiB, the
    // decoder's own budget: the picture draws, in sRGB.
    let bomb = [b"bomb\0\0".as_slice(), &zlib_zeros((65 << 20) / 258)].concat();
    let file = with_png_chunk(&plain, *b"iCCP", &bomb);
    assert!(file.len() < 600 << 10);
    let image = Image::decode(&file).unwrap();
    assert_eq!((pixel(&image, 0, 0), image.profile_used()), (RED, Profile::Srgb));
    assert!(probe(&file).is_ok());
    // A profile within the limit is kept, and one past it dropped.
    let profile = |runs: usize| {
        let chunk = [b"zeros\0\0".as_slice(), &zlib_zeros(runs)].concat();
        let file = with_png_chunk(&plain, *b"iCCP", &chunk);
        let reader = png_reader(Cursor::new(&file[..])).unwrap();
        match png_profile(&file, reader.info()) {
            Profile::Icc(bytes) => Some(bytes.len()),
            _ => None,
        }
    };
    assert_eq!(profile(100), Some(25_801));
    assert_eq!(profile(Limits::PROFILE_BYTES / 258), Some(Limits::PROFILE_BYTES / 258 * 258 + 1));
    assert_eq!(profile(Limits::PROFILE_BYTES / 258 + 1), None);
}

#[test]
fn rows_become_rgba_in_their_own_buffer() {
    // Gray, rows of 3 bytes for 2 pixels.
    let rgba = into_rgba(vec![10, 20, 99, 30, 40, 99], 1, 2, 2, 3).unwrap();
    assert_eq!(rgba, [[10; 3], [20; 3], [30; 3], [40; 3]].map(|[v, ..]| [v, v, v, 255]).concat());
    let rgba = into_rgba(vec![1, 2, 3, 4, 5, 6], 3, 2, 1, 6).unwrap();
    assert_eq!(rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
    let rgba = into_rgba(vec![9, 128], 2, 1, 1, 2).unwrap();
    assert_eq!(rgba, [9, 9, 9, 128]);
    assert_eq!(into_rgba(vec![0; 3], 3, 2, 1, 6), Err(ImageError::Damaged));
    assert_eq!(into_rgba(vec![0; 6], 3, 2, 1, 3), Err(ImageError::Damaged));
}

/// A GIF canvas of `width` by `height` whose one frame is a 1-by-1 pixel
/// of `color` at its top left.
fn one_pixel_gif(width: u16, height: u16, frames: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = gif::Encoder::new(&mut out, width, height, &[0, 0, 255, 0, 0, 0]).unwrap();
    for _ in 0..frames {
        let frame = gif::Frame {
            width: 1,
            height: 1,
            buffer: Cow::Owned(vec![0]),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    out
}

#[test]
fn a_still_gif_has_the_still_picture_limit_and_a_large_animation_shows_as_a_still() {
    // 20 megapixels: past an animation's canvas, within a still picture's.
    let still = one_pixel_gif(5000, 4000, 1);
    let header = probe(&still).unwrap();
    assert_eq!((header.width(), header.height(), header.animated()), (5000, 4000, false));
    let image = Image::decode_within(&still, 50, 40).unwrap();
    assert_eq!((image.width(), image.height()), (50, 40));
    let animation = one_pixel_gif(5000, 4000, 2);
    assert!(!probe(&animation).unwrap().animated());
    assert_eq!(Frames::new(animation.into(), None).unwrap_err(), ImageError::TooLarge);
    assert_eq!(probe(&one_pixel_gif(9000, 8000, 1)), Err(ImageError::TooLarge));
}

#[test]
fn an_apng_past_the_animation_limit_shows_its_first_frame_as_a_still() {
    // 17 megapixels of one-bit gray, so the file stays small.
    let (width, height) = (65_535, 260);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::One);
    encoder.set_animated(2, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    let row = usize::try_from(width.div_ceil(8)).unwrap();
    let rows = usize::try_from(height).unwrap();
    writer.write_image_data(&vec![0xff; row * rows]).unwrap();
    writer.write_image_data(&vec![0; row * rows]).unwrap();
    writer.finish().unwrap();
    let header = probe(&out).unwrap();
    assert_eq!((header.width(), header.height(), header.animated()), (65_535, 260, false));
    assert_eq!(Frames::new(out.clone().into(), None).unwrap_err(), ImageError::TooLarge);
    let image = Image::decode_within(&out, 100, 100).unwrap();
    assert_eq!(pixel(&image, 0, 0), [255; 4]);
}

#[test]
fn gif_frames_are_clipped_to_the_canvas_and_restore_what_they_covered() {
    let mut out = Vec::new();
    let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255];
    let mut encoder = gif::Encoder::new(&mut out, 2, 2, &palette).unwrap();
    let frames = [
        // Red over the canvas.
        gif::Frame { width: 2, height: 2, buffer: Cow::Owned(vec![0; 4]), ..gif::Frame::default() },
        // Green at the bottom right, reaching past the canvas, then put back.
        gif::Frame {
            left: 1,
            top: 1,
            width: 3,
            height: 3,
            dispose: gif::DisposalMethod::Previous,
            buffer: Cow::Owned(vec![1; 9]),
            ..gif::Frame::default()
        },
        // Blue at the top left only.
        gif::Frame { width: 1, height: 1, buffer: Cow::Owned(vec![2]), ..gif::Frame::default() },
    ];
    for frame in &frames {
        encoder.write_frame(frame).unwrap();
    }
    drop(encoder);
    let mut frames = Frames::new(out.into(), None).unwrap();
    let all: Vec<Image> = frames.by_ref().map(|frame| frame.unwrap().image().clone()).collect();
    assert_eq!(all.len(), 3);
    assert_eq!((all[1].width(), all[1].height()), (2, 2));
    assert_eq!((pixel(&all[1], 0, 0), pixel(&all[1], 1, 1)), (RED, GREEN));
    // The green frame's area is red again under the blue pixel's frame.
    assert_eq!((pixel(&all[2], 0, 0), pixel(&all[2], 1, 1)), (BLUE, RED));
}

#[test]
fn a_gif_frame_claiming_more_than_a_picture_is_refused_from_its_header() {
    // A 4 by 4 picture whose second frame claims 65,533 by 63,741 pixels:
    // the decoder would reserve about a gigabyte for it before reading it.
    let mut out = Vec::new();
    let mut encoder = gif::Encoder::new(&mut out, 4, 4, &[0, 0, 0, 255, 255, 255]).unwrap();
    let first = gif::Frame {
        width: 4,
        height: 4,
        buffer: Cow::Owned(vec![0; 16]),
        ..gif::Frame::default()
    };
    encoder.write_frame(&first).unwrap();
    drop(encoder);
    assert_eq!(out.pop(), Some(0x3b), "the trailer");
    let (width, height) = (65_533_u16.to_le_bytes(), 63_741_u16.to_le_bytes());
    out.extend_from_slice(&[0x2c, 0, 0, 0, 0, width[0], width[1], height[0], height[1], 0]);
    out.extend_from_slice(&[2, 2, 0x44, 0x01, 0, 0x3b]);
    assert_eq!(probe(&out).map(|header| (header.width, header.height)), Err(ImageError::TooLarge));
}

#[test]
fn an_svg_that_costs_too_much_to_draw_is_refused_and_not_drawn() {
    let nested = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512">{}{}</svg>"#,
        r#"<g opacity="0.9"><rect x="-2000" y="-2000" width="5000" height="5000"/>"#.repeat(100),
        "</g>".repeat(100),
    );
    assert_eq!(Image::decode(nested.as_bytes()).err(), Some(ImageError::TooLarge));
    let noisy = br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
        <filter id="f"><feTurbulence baseFrequency="0.1" numOctaves="20000"/></filter>
        <rect width="64" height="64" filter="url(#f)"/></svg>"#;
    assert_eq!(Image::decode(noisy).err(), Some(ImageError::TooLarge));
}
