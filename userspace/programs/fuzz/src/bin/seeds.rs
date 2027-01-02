// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Writes the seed corpus of each fuzz target into `corpus/<target>/`
//! from the fixtures of the crates' unit tests: `cargo run --bin seeds`
//! in this folder. The corpus is kept in git, and `ob test fuzz` copies
//! it into the cache the targets grow it in.
//!
//! Most seeds of `file-worker` are none of these: they are the files that
//! the tests of its crate make, up to 1.6 KB each, as they were when the
//! target was new. So is `varied` of `dukui-pdf-font`: it is the font with
//! two axes that the tests of dukui-pdf make.
//!
//! The seeds of `authenticode-parse` are signed with the test keys of
//! `tools/test-keys/secure-boot/`; RSA PKCS #1 v1.5 signatures are the
//! same each time, so a run writes the bytes the last one did.
//!
//! The FAT volume of `fatmap-locate` is made the way fatmap's tests make
//! one, with `mkfs.fat` and `mcopy` (dosfstools and mtools), and its
//! directory entries are given a fixed date, so that a run writes the
//! bytes the last one did.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use authenticode::esl::{self, CERT_SHA256, CERT_X509, Entry as ListEntry, Guid};
use authenticode::key::KeyFile;
use authenticode::{pe as signed_pe, pkcs7};
use docd::versions::index::{Identity, Index as Versions, Row};
use dukui_render::image::{Alpha, Image, ImageKind as PictureKind, Profile};
use file_work::ask::{Answered, Asked};
use file_work::lines;
use file_work::plan::{Moment, Plan};
use file_work::versions::{Keeper, Kept};
use font_index::{Face, Index, Style};
use launchers::openers::{self, Opener, Openers, Step};
use moxcms::ColorProfile;
use radix_bpf::seccomp::AUDIT_ARCH_X86_64;
use serde::de::DeserializeOwned;
use serde_json::json;
use slots::state::{Slot, State};
use slots::trial::Trial;
use startup_image::about::{self, About, Kind as ImageKind};
use startup_image::cmdline::{self, SlotStart};
use startup_image::modules::{self, FileRef, Module, Modules};
use startup_image::pe;
use startup_image::request;
use system_release::list::{Entry, FORMAT, Kind, Release};
use update_fuzz::{
    canary_report, card, code, phone, root, root_of_version, snapshot, targets, timestamp, value,
};

/// The test keys of `tools/test-keys/secure-boot/`, which `ob` signs
/// test builds with.
const TEST_KEYS: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tools/test-keys/secure-boot");

/// The levels of Rubble Rebound, walls as `rubble-wall` reads them.
const RUBBLE_LEVELS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../games/rubble/levels");

/// The example advisory the tests of system-release read.
const ADVISORY: &str = include_str!("../../../system-release/tests/fixtures/DKSA-2026-0001.json");

/// The allow list radix-bpf's tests run, as libseccomp compiled it.
const ALLOW_LIST: &[u8] =
    include_bytes!("../../../../../kernel/lib/bpf/src/fixtures/allow-list.bpf");

/// The fonts dukui-text's tests set text in, each with the path an index
/// gives it.
const TEST_FONTS: [(&str, &[u8]); 5] = [
    (
        "noto-sans/NotoSans-Ascii.ttf",
        include_bytes!("../../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf"),
    ),
    (
        "noto-sans-arabic/NotoSansArabic-Subset.ttf",
        include_bytes!("../../../dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf"),
    ),
    (
        "jetbrains-mono/JetBrainsMono-Subset.ttf",
        include_bytes!("../../../dukui/dukui-text/testdata/JetBrainsMono-Subset.ttf"),
    ),
    ("noto-color-emoji/NotoColorEmoji-Subset.ttf", EMOJI_FONT),
    ("noto-sans-math/NotoSansMath-Subset.ttf", SIGNS_FONT),
];

/// A font whose glyphs are painted in colors of their own.
const COLOR_FONT: &[u8] =
    include_bytes!("../../../dukui/dukui-render/testdata/ColrV1-TestGlyphs.ttf");

/// A font whose glyphs are painted in colors.
const EMOJI_FONT: &[u8] =
    include_bytes!("../../../dukui/dukui-text/testdata/NotoColorEmoji-Subset.ttf");

/// A font of arrows and signs of mathematics.
const SIGNS_FONT: &[u8] =
    include_bytes!("../../../dukui/dukui-text/testdata/NotoSansMath-Subset.ttf");

/// A 16-by-8 JPEG, red on the left and blue on the right, whose Exif says
/// to turn it a quarter clockwise, as dukui-render's tests have it.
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

/// The seeds of `rich-text`: each kind of block, the styles of words, and
/// signs that only look like Markdown.
const RICH_TEXTS: [(&str, &str); 4] = [
    (
        "blocks",
        "# Trip\n\n1. Pack\n   - socks\n\n     > Warm ones.\n2. Go\n\n- [x] Tickets\n\n\
         > [!TIP]\n> Leave early.\n\n```sh\nls -l\n```\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n\n---\n\n\
         ![A lake](lake.png \"By me\")\n",
    ),
    (
        "words",
        "**strong *both*** ~~struck~~ `code` <kbd>Tab</kbd> <u>under</u> \
         <span class=\"bad\">Full</span> [a](#trip \"t\") <https://a.example/>\\\nnext &amp; last",
    ),
    ("html", "<script>alert(1)</script>\n\n<b onclick=\"x\">no</b> [run](javascript:alert(1))\n"),
    ("signs", "1986\\. A year\n\\# no heading\n\n**open _ and `ticks\n\n[^1]: a | b\n===\n"),
];

/// A RIFF chunk of `kind` holding `payload`, padded to an even length.
fn riff_chunk(kind: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend_from_slice(&u32::try_from(payload.len()).expect("a small chunk").to_le_bytes());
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
    out.extend_from_slice(&u32::try_from(body.len() + 4).expect("a small file").to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&body);
    out
}

/// Three little-endian bytes of `value`.
fn u24(value: u32) -> [u8; 3] {
    let [a, b, c, _] = value.to_le_bytes();
    [a, b, c]
}

/// The extended WebP header of a canvas of `width` by `height`.
fn vp8x(flags: u8, width: u32, height: u32) -> Vec<u8> {
    let mut payload = vec![flags, 0, 0, 0];
    payload.extend_from_slice(&u24(width - 1));
    payload.extend_from_slice(&u24(height - 1));
    riff_chunk(*b"VP8X", &payload)
}

/// The lossless image chunk of `width` by `height` RGBA `pixels`, as
/// dukui-render writes it.
fn vp8l(width: u16, height: u16, pixels: &[u8]) -> Vec<u8> {
    let image = Image::new(width, height, pixels.to_vec(), Alpha::Straight).expect("pixels");
    let file = image.encode(PictureKind::WebP).expect("the picture is written");
    file[12..].to_vec()
}

/// An animation frame of `image` at `x`, `y`, `width` by `height`.
fn anmf(x: u32, y: u32, width: u32, height: u32, milliseconds: u32, image: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    for value in [x / 2, y / 2, width - 1, height - 1, milliseconds] {
        payload.extend_from_slice(&u24(value));
    }
    payload.push(0);
    payload.extend_from_slice(image);
    riff_chunk(*b"ANMF", &payload)
}

/// A little-endian TIFF block whose first directory holds orientation 6.
const TURNED_EXIF: &[u8] = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";

/// The seeds of `dukui-image`: a whole file of each format and each kind
/// of animation, and the files that once made a decoder allocate what
/// their header did not allow, which now fail at once.
fn picture_seeds(profile: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    let (red, blue) = ([255u8, 0, 0, 255], [0u8, 0, 255, 128]);
    let pixels = [red, blue, blue, red].concat();
    let still = Image::new(2, 2, pixels.clone(), Alpha::Straight).expect("pixels");
    let with_profile = still.clone().with_profile(Profile::Icc(profile.into()));
    let mut seeds = vec![
        ("png", with_profile.encode(PictureKind::Png).expect("the picture is written")),
        ("webp-lossless", still.encode(PictureKind::WebP).expect("the picture is written")),
        ("jpeg", TURNED_JPEG.to_vec()),
    ];
    // A TIFF page of 2 by 1 pixels of gray, turned a quarter clockwise, and
    // a BMP, an ICO and a QOI file.
    let page = |entries: &[(u16, u16)]| {
        let mut tiff = b"II*\0\x0a\0\0\0\x07\x09".to_vec();
        tiff.extend(u16::try_from(entries.len()).unwrap().to_le_bytes());
        for &(tag, value) in entries {
            let entry: [u16; 6] = [tag, 3, 1, 0, value, 0];
            tiff.extend(entry.iter().flat_map(|number| number.to_le_bytes()));
        }
        tiff.extend([0; 4]);
        tiff
    };
    let gray = [(256, 2), (257, 1), (258, 8), (262, 1), (273, 8), (274, 6), (278, 1), (279, 2)];
    seeds.push(("tiff", page(&gray)));
    // A page whose pixels say they have 32,769 samples each: 1 GiB in all.
    let samples = [
        (256, 16_400),
        (257, 16),
        (258, 1),
        (262, 1),
        (273, 8),
        (277, 32_769),
        (278, 16),
        (279, 2),
    ];
    seeds.push(("tiff-samples", page(&samples)));
    // An info header for 2 by `height` pixels of 24 bits.
    let dib = |height: u8| {
        let mut dib = vec![40, 0, 0, 0, 2, 0, 0, 0, height, 0, 0, 0, 1, 0, 24, 0];
        dib.resize(40, 0);
        dib
    };
    let rows = [0, 0, 255, 255, 0, 0, 0, 0].repeat(2);
    let mut bmp = b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0".to_vec();
    bmp.extend([dib(2), rows.clone()].concat());
    seeds.push(("bmp", bmp));
    // One picture of 2 by 2 with its mask.
    let mut ico = vec![0, 0, 1, 0, 1, 0, 2, 2, 0, 0, 1, 0, 24, 0, 64, 0, 0, 0, 22, 0, 0, 0];
    ico.extend([dib(4), rows, vec![0x80, 0, 0, 0, 0, 0, 0, 0]].concat());
    seeds.push(("ico", ico));
    let mut qoi = b"qoif\0\0\0\x04\0\0\0\x01\x04\0".to_vec();
    qoi.extend([0xfe, 10, 20, 30, 0xc0, 0x7f, 0xff, 1, 2, 3, 4, 0, 0, 0, 0, 0, 0, 0, 1]);
    seeds.push(("qoi", qoi));
    // An extended WebP with its profile and Exif.
    seeds.push((
        "webp-extended",
        webp_file(&[
            vp8x(0x20 | 0x10 | 0x08, 2, 2),
            riff_chunk(*b"ICCP", profile),
            vp8l(2, 2, &pixels),
            riff_chunk(*b"EXIF", TURNED_EXIF),
        ]),
    ));
    // An animated WebP whose second frame covers part of the canvas.
    seeds.push((
        "webp-animated",
        webp_file(&[
            vp8x(0x10 | 0x02, 4, 4),
            riff_chunk(*b"ANIM", &[0, 0, 0, 0, 0, 0]),
            anmf(0, 0, 4, 4, 50, &vp8l(4, 4, &[red; 16].concat())),
            anmf(2, 2, 2, 2, 70, &vp8l(2, 2, &pixels)),
        ]),
    ));
    // Its frame's faintest pixels stay as they are over a clear canvas.
    seeds.push((
        "webp-faint",
        webp_file(&[
            vp8x(0x10 | 0x02, 2, 2),
            riff_chunk(*b"ANIM", &[0, 0, 0, 0, 0, 0]),
            anmf(0, 0, 2, 2, 50, &vp8l(2, 2, &[[255, 255, 255, 1]; 4].concat())),
        ]),
    ));
    // An animated GIF with each disposal, a frame reaching past the canvas.
    let mut gif = Vec::new();
    let mut encoder =
        gif::Encoder::new(&mut gif, 4, 4, &[255, 0, 0, 0, 255, 0, 0, 0, 255]).expect("a GIF");
    encoder.set_repeat(gif::Repeat::Finite(2)).expect("a GIF");
    for (index, dispose) in
        [gif::DisposalMethod::Keep, gif::DisposalMethod::Background, gif::DisposalMethod::Previous]
            .into_iter()
            .enumerate()
    {
        let side = 2 + u16::try_from(index).expect("three frames");
        let frame = gif::Frame {
            left: 1,
            top: 1,
            width: side,
            height: side,
            delay: 5,
            dispose,
            buffer: std::borrow::Cow::Owned(vec![
                u8::try_from(index).expect("three");
                usize::from(side * side)
            ]),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).expect("a GIF");
    }
    drop(encoder);
    seeds.push(("gif-animated", gif));
    // A GIF whose second frame claims 65,533 by 63,741 pixels in its own
    // header, which the decoder reserves room for before it reads it.
    let mut claims = Vec::new();
    let encoder = gif::Encoder::new(&mut claims, 4, 4, &[0, 0, 0, 255, 255, 255]);
    let mut encoder = encoder.expect("a GIF");
    let frame =
        gif::Frame { width: 4, height: 4, buffer: vec![0; 16].into(), ..gif::Frame::default() };
    encoder.write_frame(&frame).expect("a GIF");
    drop(encoder);
    claims.pop();
    let (width, height) = (65_533_u16.to_le_bytes(), 63_741_u16.to_le_bytes());
    claims.extend_from_slice(&[0x2c, 0, 0, 0, 0, width[0], width[1], height[0], height[1], 0]);
    claims.extend_from_slice(&[2, 2, 0x44, 0x01, 0, 0x3b]);
    seeds.push(("gif-frame-claims", claims));
    // An APNG of two frames, the second blended over the first.
    let mut apng = Vec::new();
    let mut encoder = png::Encoder::new(&mut apng, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(2, 0).expect("an APNG");
    let mut writer = encoder.write_header().expect("an APNG");
    writer.write_image_data(&pixels).expect("an APNG");
    writer.set_frame_dimension(1, 2).expect("an APNG");
    writer.set_frame_position(1, 0).expect("an APNG");
    writer.set_blend_op(png::BlendOp::Over).expect("an APNG");
    writer.set_dispose_op(png::DisposeOp::Previous).expect("an APNG");
    writer.write_image_data(&[red, blue].concat()).expect("an APNG");
    writer.finish().expect("an APNG");
    seeds.push(("apng", apng));
    // Exif that claims four gigabytes in a file of a few dozen bytes.
    let mut exif = b"EXIF".to_vec();
    exif.extend_from_slice(&0xffff_fff0u32.to_le_bytes());
    seeds.push(("webp-exif-claims", webp_file(&[vp8x(0x10 | 0x08, 1, 1), vp8l(1, 1, &red), exif])));
    // A one-pixel canvas whose lossy frame claims 16,383 pixels a side.
    let mut lossy = vec![0, 0, 0, 0x9d, 0x01, 0x2a, 0xff, 0x3f, 0xff, 0x3f];
    lossy.extend_from_slice(&[0; 16]);
    seeds.push(("webp-frame-claims", webp_file(&[vp8x(0, 1, 1), riff_chunk(*b"VP8 ", &lossy)])));
    // Entities that expand a few kilobytes to megabytes.
    let entity = "x".repeat(3000);
    let references = "&a;".repeat(250);
    let svg = format!(
        r#"<!DOCTYPE svg [<!ENTITY a "{entity}"><!ENTITY b "{references}">]><svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><title>&b;&b;&b;</title></svg>"#
    );
    seeds.push(("svg-entities", svg.into_bytes()));
    // Groups nested deeper than a pool thread's stack draws.
    let nested = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2">{}<rect width="2" height="2"/>{}</svg>"#,
        r#"<g opacity="0.9">"#.repeat(1000),
        "</g>".repeat(1000)
    );
    seeds.push(("svg-nested", nested.into_bytes()));
    seeds
}

fn put(target: &str, name: &str, bytes: &[u8]) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus").join(target);
    std::fs::create_dir_all(&dir).expect("the corpus folder is made");
    std::fs::write(dir.join(name), bytes).expect("the seed is written");
}

/// Writes `text` for `file-work`, a line that says a `T`.
fn line<T: DeserializeOwned>(name: &str, text: &str) {
    let line = format!("{text}\n");
    lines::read::<T>(&mut line.as_bytes()).expect("a line that is understood");
    put("file-work", name, line.as_bytes());
}

/// The seeds of the lists of a document's versions, and of the fonts of the
/// text that a PDF has.
fn documents() {
    let by_app = Row {
        number: 3,
        moment: Moment(1_790_000_000, 250_000_000),
        since: Some(1_790_000_000),
        size: 4_096,
        why: Some(Kept::Opened),
        by: Keeper::App("org.example.notes".into()),
    };
    let later = Row { number: 4, moment: Moment(1_790_000_600, 0), ..by_app.clone() };
    let found = Row { number: 7, since: None, why: None, by: Keeper::Found, ..later.clone() };
    let identity = Identity { number: 7_340, made: Moment(1_700_000_000, 1) };
    let mut list = Versions::new("Documents/plan.md".into(), Some(identity));
    (list.last, list.changed) = (9, Some(Moment(1_790_000_500, 0)));
    list.rows = vec![by_app, later, found];
    let none = Versions::new("/home/dana/plan.md".into(), None);
    for (name, list) in [("three", &list), ("none", &none)] {
        put("document-versions", name, &serde_json::to_vec(list).expect("a list writes"));
    }
    // The glyph that the text begins with, and where the axes stand.
    for (name, about, (_, font)) in
        [("plain", [20, 0, 0, 0], TEST_FONTS[0]), ("in-colors", [8, 0, 0, 0], ("", COLOR_FONT))]
    {
        put("dukui-pdf-font", name, &[&about, font].concat());
    }
}

/// The seeds of the file manager's targets.
fn file_manager() {
    line::<Asked>(
        "copy",
        r#"{"id": 1, "ask": {"do": {"do": "copy", "check": true, "items": [
            {"path": "/home/dana/a.txt", "to": "/volumes/STICK/a.txt", "free": true}]}}}"#
            .replace('\n', " ")
            .as_str(),
    );
    line::<Asked>("undo", r#"{"id": 2, "ask": {"undo": {"act": 7}}}"#);
    line::<Asked>("empty", r#"{"id": 3, "ask": {"empty": {"drive": "/volumes/STICK"}}}"#);
    line::<Answered>("job", r#"{"id": 1, "answer": {"job": 12}}"#);
    line::<Answered>("nothing-back", r#"{"id": 2, "answer": {"back": {}}}"#);
    line::<Plan>(
        "plan",
        r#"{"version": 1, "do": {"point": "../b"}, "person": {"uid": 1000, "home": "/home/dana"}, "mark": 9}"#,
    );
    for (name, text) in [
        (
            "note",
            "[Trash Info]\nPath=/home/dana/R%C3%A9sum%C3%A9%202.txt\nDeletionDate=2026-12-23T17:04:09\n",
        ),
        ("note-of-a-drive", "[Trash Info]\nPath=photos/a.jpg\nDeletionDate=yesterday\nKey=1\n"),
        ("note-that-leads-out", "[Trash Info]\nPath=../../system/settings\n[Other]\nPath=b\n"),
        ("name", "report (2).tar.gz"),
        ("name-with-the-last-number", "report (4294967295).txt"),
        ("name-of-a-device", "con.txt"),
        ("name-windows-refuses", "a:b?. "),
    ] {
        put("file-work", name, text.as_bytes());
    }

    for (name, text) in [
        (
            "every-key",
            r#"{"open_at": "/home/dana/work", "new_in": "window", "tab_row": true,
                "view": {"default": "tiles", "same": true}, "folders_first": false, "hidden": true,
                "endings": false, "check_boxes": "always", "folder_sizes": "never",
                "pictures": "always", "branches": "never", "units": 1024, "ask_trash": true,
                "sidebar": {"join": false, "order": ["/home/dana/music"],
                    "favorites": ["/volumes/a", {"path": "/shared/b", "name": "Ours"}],
                    "hidden": ["/home/dana/videos"]},
                "trash": {"days": 7}, "drives": {"everyone": ["1A2B-3C4D"]},
                "search": {"files": false, "add": ["/shared/b"], "skip": ["/home/dana/old"],
                    "kept": [{"name": "Bills", "looks_for": "bill", "in": "/home/dana",
                        "names_alone": true}]},
                "fixed": ["hidden", "trash.days", "search.files"]}"#,
        ),
        (
            "mistakes",
            r#"{"open_at": "work", "view": {"default": 1}, "units": 10, "trash": {"days": 0},
                "sidebar": {"favorites": ["a", {"path": "/b", "name": "\u001b"}], "order": 1},
                "search": {"kept": [{"name": ""}]}, "fixed": ["later"], "later": null}"#,
        ),
    ] {
        put("files-json", name, text.as_bytes());
    }

    for name in ["green.jpg", "locked.7z", "things.tar.gz", "things.zip"] {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../file-worker/tests/files");
        let bytes = std::fs::read(Path::new(folder).join(name)).expect("a file of the tests");
        // The first byte says what is asked of the file: a picture, or all
        // that is in it, with a password.
        let ask = if name.ends_with("jpg") { b"0" } else { b"7" };
        put("file-worker", name, &[ask, name.as_bytes(), b"\0", &bytes].concat());
    }
    // What a worker says, in place of a file.
    for (name, text) in [
        ("says-picture", "8a\0{\"inside\":{\"picture\":{\"width\":1,\"height\":1}}}\nabcd"),
        ("says-preview", "9a\0{\"inside\":{\"preview\":{\"text\":{\"text\":\"a\"}}}}\n"),
        ("says-words", ":a\0{\"words\":{\"bytes\":2}}\nab"),
        (
            "says-things",
            ";a\0{\"thing\":{\"path\":\"a\",\"what\":\"file\"}}\n{\"bytes\":{\"count\":1,\"taken\":0}}\na{\"end\":null}\n{\"over\":null}\n",
        ),
    ] {
        put("file-worker", name, text.as_bytes());
    }
}

fn entry(path: &str, kind: Kind, mode: &str) -> Entry {
    Entry {
        path: path.into(),
        kind,
        mode: mode.into(),
        size: (kind == Kind::File).then_some(9),
        sha256: (kind == Kind::File).then(|| "ab".repeat(32)),
        target: (kind == Kind::Link).then(|| "bin/dukovo".into()),
    }
}

/// A netlink request datagram: the header of `kind` and `payload`.
fn netlink_request(kind: u16, flags: u16, seq: u32, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(16 + payload.len()).expect("the request is short");
    let mut bytes = length.to_ne_bytes().to_vec();
    bytes.extend_from_slice(&kind.to_ne_bytes());
    bytes.extend_from_slice(&flags.to_ne_bytes());
    bytes.extend_from_slice(&seq.to_ne_bytes());
    bytes.extend_from_slice(&0u32.to_ne_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// The input of `bpf-filter`: call `nr` with `args`, as `struct
/// seccomp_data` lays it out, and the program.
fn bpf_filter(nr: i32, args: [u64; 6], program: &[u8]) -> Vec<u8> {
    let mut bytes = nr.to_ne_bytes().to_vec();
    bytes.extend_from_slice(&AUDIT_ARCH_X86_64.to_ne_bytes());
    bytes.extend_from_slice(&0x40_1000u64.to_ne_bytes());
    for arg in args {
        bytes.extend_from_slice(&arg.to_ne_bytes());
    }
    bytes.extend_from_slice(program);
    bytes
}

/// The bytes of a classic BPF instruction.
fn instruction(code: u16, jt: u8, jf: u8, k: u32) -> Vec<u8> {
    [&code.to_ne_bytes()[..], &[jt, jf], &k.to_ne_bytes()].concat()
}

fn release(version: &str, files: Vec<Entry>) -> Release {
    Release {
        format: FORMAT,
        version: version.into(),
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
        toolchain: "nightly-2026-10-15".into(),
        built: "2026-11-06T00:00:00Z".into(),
        updates_from: "0.14.0".into(),
        files,
    }
}

/// The 512-byte sector of every volume here.
const SECTOR: usize = 512;

/// `FAT date 2026-01-01`, which the volume's entries are given: 46 years
/// after 1980, month 1, day 1.
const FAT_DATE: u16 = (46 << 9) | (1 << 5) | 1;

/// A tool of dosfstools or mtools. dosfstools put theirs in the sbin
/// directories, which a user's `PATH` may lack.
fn tool(name: &str) -> Command {
    let path = ["/usr/sbin", "/sbin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from(name));
    let mut command = Command::new(path);
    // mtools otherwise compares an image's size with a disk's geometry.
    command.env("MTOOLS_SKIP_CHECK", "1");
    command
}

fn run(command: &mut Command) {
    let output = command.output().unwrap_or_else(|error| {
        panic!("{command:?}: {error}; the FAT seed needs dosfstools and mtools")
    });
    assert!(output.status.success(), "{command:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A GRUB environment block as the slot state keeps them: 1024 bytes,
/// padded with `#`.
fn env_block(name: &str) -> Vec<u8> {
    let mut block =
        format!("# GRUB Environment Block\nname={name}\nsaved_entry=dukovo\n").into_bytes();
    block.resize(1024, b'#');
    block
}

/// A FAT12 volume of 64 KiB with the three files the boot manager looks
/// for in `boot/grub`.
fn fat_volume() -> Vec<u8> {
    let scratch = std::env::temp_dir().join(format!("update-fuzz-seeds-{}", std::process::id()));
    // A folder of this name is only there if a run of the same process id
    // died part way; it is usually not there at all.
    let _ = std::fs::remove_dir_all(&scratch);
    let folder = scratch.join("stage/boot/grub");
    std::fs::create_dir_all(&folder).expect("the staging folder is made");
    for name in ["grubenv", "state", "once"] {
        std::fs::write(folder.join(name), env_block(name)).expect("the file is staged");
    }
    // `mcopy -m` keeps these times, in the files and the folders.
    let fixed = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_767_225_600);
    let stage = scratch.join("stage/boot");
    let files = ["grubenv", "state", "once"].map(|name| folder.join(name));
    for path in [&stage, &folder].into_iter().chain(&files) {
        std::fs::File::open(path).and_then(|file| file.set_modified(fixed)).expect("a time is set");
    }
    let image = scratch.join("volume.img");
    std::fs::File::create(&image)
        .and_then(|file| file.set_len(64 << 10))
        .expect("the image is made");
    run(tool("mkfs.fat").args(["-F", "12", "-S", "512", "-s", "1", "-i", "44554B4F"]).arg(&image));
    run(tool("mcopy")
        .args(["-s", "-m", "-n", "-i"])
        .arg(&image)
        .arg(scratch.join("stage/boot"))
        .arg("::"));
    let mut bytes = std::fs::read(&image).expect("the image is read");
    // The seed is read; a folder left in the temporary directory harms
    // nothing.
    let _ = std::fs::remove_dir_all(&scratch);
    fix_root_dates(&mut bytes);
    bytes
}

/// Gives the entries of the root directory the date every other entry has:
/// `mcopy` stamps the folder it makes in the root with the time of the
/// run.
fn fix_root_dates(volume: &mut [u8]) {
    let word = |at: usize| usize::from(u16::from_le_bytes([volume[at], volume[at + 1]]));
    let (reserved, fats, fat_sectors) = (word(14), usize::from(volume[16]), word(22));
    let root = (reserved + fats * fat_sectors) * SECTOR;
    let entries = word(17);
    for entry in volume[root..root + entries * 32].as_chunks_mut::<32>().0 {
        // Not free, not deleted, not a part of a long name.
        if entry[0] == 0 || entry[0] == 0xe5 || entry[11] == 0x0f {
            continue;
        }
        // Creation time, creation date, last access, write time, write date.
        for (at, value) in
            [(0x0e, 0), (0x10, FAT_DATE), (0x12, FAT_DATE), (0x16, 0), (0x18, FAT_DATE)]
        {
            entry[at..at + 2].copy_from_slice(&u16::to_le_bytes(value));
        }
    }
}

/// The `.sbat` section of a startup image as `ob` writes it.
const SBAT: &str = "sbat,1,SBAT Version,sbat,1,https://github.com/rhboot/shim/blob/main/SBAT.md\n\
                    dukovo-stub,1,Dukovo,dukovo-stub,1.2.0,https://dukovo.org\n";

/// A startup image as `ob` makes one from the stub: `.about`, `.flags`,
/// `.modules` and `.sbat` added.
fn startup_image() -> Vec<u8> {
    let about = About {
        name: Some("Dukovo".into()),
        version: Some("1.2.0".into()),
        date: Some("2026-12-01".into()),
        kind: ImageKind::Slot,
        other: Vec::new(),
    };
    let file = |name: &str| FileRef { sha256: [7; 32], name: name.into() };
    let modules = Modules {
        kernel: file("radix"),
        modules: vec![Module { word: "bootfs".into(), file: file("bootfs.img") }],
    };
    let about = about::write(&about).expect("the about is written");
    let modules = modules::write(&modules).expect("the modules are written");
    let sections: [(&str, &[u8]); 4] = [
        (".about", about.as_bytes()),
        (".flags", b"quiet console=ttyS0"),
        (".modules", modules.as_bytes()),
        (".sbat", SBAT.as_bytes()),
    ];
    pe::with_sections(&pe::test_stub(), &sections).expect("the sections are added")
}

/// The seeds of `rubble-wall`: a level of each place, a wall with lines as
/// Windows ends them and a name in other scripts, and one with everything
/// that can be wrong with a wall.
fn rubble_walls() {
    for level in ["01-first-arch", "08-keystone", "17-skylight", "24-summit-cross"] {
        let file = Path::new(RUBBLE_LEVELS).join(format!("{level}.rubble"));
        put("rubble-wall", level, &std::fs::read(file).expect("the level is read"));
    }
    let head = "rubble 1\r\nname: \u{202e}Mur \u{5e7}\u{5d9}\u{5e8} \u{1f9f1}\r\n";
    let windows = format!("{head}place: Old Town\r\n\r\nccs.........mt..\r\n");
    put("rubble-wall", "windows-lines", windows.as_bytes());
    let faulty = "rubble 1\nname: Faulty\nplace: Summit\n\n\
                  ................\n......iii.......\n......ici.......\n......iii.......\n\
                  ................\n..cc............\n";
    put("rubble-wall", "faulty", faulty.as_bytes());
}

/// A file of the test keys.
fn test_key(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(TEST_KEYS).join(name)).expect("the test key is read")
}

/// The startup image signed with the test signing key, as `ob` signs a
/// test build.
fn signed_startup_image() -> Vec<u8> {
    let key = KeyFile::new(&test_key("signing-key.pk8"), test_key("signing.der"))
        .expect("the test key matches its certificate");
    let image = startup_image();
    let hash = signed_pe::image_hash(&image).expect("the image hashes");
    let signature = pkcs7::authenticode(&hash, &key, &[]).expect("the image is signed");
    signed_pe::add_signature(&image, &signature).expect("the signature is added")
}

/// A db with the test CA in it and a dbx with two hashes, as their
/// variables hold them.
fn key_variables() -> (Vec<u8>, Vec<u8>) {
    let owner = Guid::from_fields(
        0x96c9_6c7b,
        0xf041,
        0x4575,
        [0x9b, 0x13, 0x5a, 0xb2, 0xe0, 0xf5, 0x28, 0xae],
    );
    let ca = test_key("ca.der");
    let db = esl::write(CERT_X509, &[ListEntry { owner, data: &ca }]).expect("db is written");
    let hashes = [[0x11; 32], [0x22; 32]];
    let entries: Vec<ListEntry<'_>> =
        hashes.iter().map(|hash| ListEntry { owner, data: hash }).collect();
    let dbx = esl::write(CERT_SHA256, &entries).expect("dbx is written");
    (db, dbx)
}

/// An event of the TPM's log: into register `pcr`, of the type `kind`,
/// with the digests `digests` and `data`.
fn measured_event(pcr: u32, kind: u32, digests: &[u8], data: &[u8]) -> Vec<u8> {
    let length = (data.len() as u32).to_le_bytes();
    [&pcr.to_le_bytes()[..], &kind.to_le_bytes(), digests, &length, data].concat()
}

/// A log of the TPM's events with SHA-1 and SHA-256 digests: the firmware's
/// version, and a part of Dukovo's startup image.
fn event_log() -> Vec<u8> {
    /// `EV_NO_ACTION`, which the first event is, and the two others' types.
    const KINDS: [u32; 3] = [3, 8, 0xD];
    let spec = b"Spec ID Event03\0\0\0\0\0\0\x02\0\x02\x02\0\0\0\x04\0\x14\0\x0b\0\x20\0\0";
    let mut digests = b"\x02\0\0\0\x04\0".to_vec();
    digests.extend([0xAA; 20]);
    digests.extend([0x0b, 0]);
    digests.extend([0x55; 32]);
    [
        measured_event(0, KINDS[0], &[0; 20], spec),
        measured_event(0, KINDS[1], &digests, b"version"),
        measured_event(11, KINDS[2], &digests, b".about\0"),
    ]
    .concat()
}

/// The JSON of a LUKS2 header as `luks-header` takes it: a keyslot of each
/// key derivation and the tokens of an encrypted root.
fn luks_header() -> serde_json::Value {
    let salt = format!("{}=", "A".repeat(43));
    let digits = "0".repeat(64);
    let keyslot = |at: u32, kdf: serde_json::Value| {
        json!({
            "type": "luks2",
            "key_size": 64,
            "af": { "type": "luks1", "stripes": 4000, "hash": "sha256" },
            "area": {
                "type": "raw",
                "offset": (32_768 + at * 258_048).to_string(),
                "size": "258048",
                "encryption": "aes-xts-plain64",
                "key_size": 64,
            },
            "kdf": kdf,
        })
    };
    let argon2 = json!({
        "type": "argon2id", "time": 1, "memory": 32, "cpus": 4, "salt": salt,
    });
    let pbkdf2 = json!({ "type": "pbkdf2", "hash": "sha256", "iterations": 2, "salt": salt });
    json!({
        "keyslots": { "0": keyslot(0, argon2), "1": keyslot(1, pbkdf2.clone()),
            "2": keyslot(2, pbkdf2) },
        "tokens": {
            "0": {
                "type": "dukovo-root", "keyslots": [],
                "root": "0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a", "layout": "us",
                "text_size": "", "high_contrast": false, "speech": false,
            },
            "1": { "type": "dukovo-recovery", "keyslots": ["1"] },
            "2": {
                "type": "dukovo-tpm", "keyslots": ["2"], "slot": "a",
                "values": { "4": digits, "7": digits, "11": digits },
                "public": "AQI=", "private": "Aw==", "storage": "BA==",
            },
            "3": {
                "type": "systemd-fido2", "keyslots": ["1"], "fido2-credential": "AQI=",
                "fido2-salt": salt, "fido2-rp": "io.systemd.cryptsetup",
                "fido2-clientPin-required": true, "fido2-up-required": true,
                "fido2-uv-required": false,
            },
        },
        "segments": { "0": {
            "type": "crypt", "offset": "1048576", "size": "dynamic", "iv_tweak": "0",
            "encryption": "aes-xts-plain64", "sector_size": 4096,
        } },
        "digests": { "0": {
            "type": "pbkdf2", "keyslots": ["0", "1", "2"], "segments": ["0"],
            "hash": "sha256", "iterations": 2, "salt": salt, "digest": salt,
        } },
        "config": { "json_size": "12288", "keyslots_size": "774144" },
    })
}

/// A LUKS1 header with one keyslot of two rounds.
fn luks1_header() -> Vec<u8> {
    let mut header = vec![0; 592];
    for (at, text) in [
        (0, &b"LUKS\xba\xbe\0\x01"[..]),
        (8, b"aes"),
        (40, b"xts-plain64"),
        (72, b"sha256"),
        (168, b"0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a"),
    ] {
        header[at..at + text.len()].copy_from_slice(text);
    }
    let mut word = |at: usize, value: u32| {
        header[at..at + 4].copy_from_slice(&value.to_be_bytes());
    };
    // Where the data starts, the key's length and its digest's rounds.
    word(104, 8 + 504 * 8);
    word(108, 64);
    word(164, 2);
    for slot in 0..8 {
        let at = 208 + 48 * slot;
        word(at, if slot == 0 { 0x00ac_71f3 } else { 0xdead });
        word(at + 4, 2);
        word(at + 40, 8 + 504 * slot as u32);
        word(at + 44, 4000);
    }
    header
}

/// The seeds of the Text editor's checks: a byte that picks the kind of
/// file and then its text; for a schema, the schema and a zero byte between.
/// For `text-compare`, a byte that picks what counts as a change, one that
/// picks the answer, and three versions of a file with a zero byte between.
fn text_seeds() {
    put("text-checks", "json", b"\x01{\"a\": [1.0, \"b\\u00e9\"], \"c\": {}, \"a\": null,}\n");
    put("text-checks", "jsonc", b"\x02// c\n{\"a\": /* b */ True \"d\": [1,,]}");
    put("text-checks", "jsonl", b"\x03{\"a\": 1}\n\n[2\n");
    put(
        "text-checks",
        "toml",
        b"\x04# c\n[a.b]\nd = 1979-05-27 07:32:00\nl = [ \"x\", {y=1} ]\n[[t]]\n",
    );
    put("text-checks", "yaml", b"\x05a: &a [no, 012]\nb: *a\nc: |\n  text\n");
    put("text-checks", "ini", b"\x06[s]\nk=1\nk: \"2\"\n[t\n");
    put("text-checks", "text", b"\x00a\xe2\x80\xaeb\xe2\x80\x8d\xc2\xa0c\r\nd\n");
    put(
        "text-compare",
        "words",
        b"\x00\x00let speed = base + 1;\n\x00let speed = base + 2;\n\x00let pace = base + 1;\n",
    );
    put(
        "text-compare",
        "entries",
        b"\x00\x02a\n\x00a\n\n[[x]]\nn = 1\nv = 1\n\x00a\n\n[[x]]\nn = 2\nv = 1\n",
    );
    put("text-compare", "mark", b"\x00\x03a\nb\n\x00\xef\xbb\xbfa\nb\n\x00moon\na\nb\n");
    put(
        "text-compare",
        "spaces",
        b"\x0b\x01if a {\n  b();\n}\n\n\x00if a {\n    b();\n}\n\x00if a {\r\n  c();\r\n}\r\n",
    );
    put(
        "text-compare",
        "lines",
        b"\x00\x02use a;\nuse d;\n\x00use a;\nuse b;\nuse d;\n\x00use a;\nuse c;\nuse d;\n",
    );
    put("text-compare", "moved", b"\x00\x03fn near(a) {\n    sort(a);\n    first(a)\n}\n\nfn main() {\n    run();\n}\n\x00fn main() {\n    run();\n}\n\nfn near(a) {\n    sort(a);\n    first(a)\n}\n\x00fn near(a) {\n    sort(a, 1);\n    first(a)\n}\n\nfn main() {\n    run();\n}\n");
    put("text-compare", "operators", b"\x00\x04ok = a\n\x00ok = a && b\n\x00ok = a || c\n");
    put("text-compare", "no-last-line-end", b"\x00\x05one\ntwo\x00one\ntwo\n\x00one\nthree");
    put("text-compare", "scripts", b"\x05\x00\xe5\x90\x8d\xe5\x89\x8d\xe3\x81\xaf\xe6\xbc\xa2\xe5\xad\x97\xe3\x80\x82\n\xc3\xa9 = e\xcc\x81\n\x00\xe5\x90\x8d\xe5\x89\x8d\xe3\x81\xaf\xe6\x96\x87\xe5\xad\x97\xe3\x80\x82\n\xc3\xa9 = \xc3\xa9\n\x00\xe6\xb0\x8f\xe5\x90\x8d\xe3\x81\xaf\xe6\xbc\xa2\xe5\xad\x97\xe3\x80\x82\n");
    put("text-schema", "json", b"\x00{\"type\":\"object\",\"required\":[\"a\"],\"additionalProperties\":false,\"properties\":{\"a\":{\"$ref\":\"#/$defs/n\"},\"name\":{\"enum\":[\"web\",\"db\"]}},\"$defs\":{\"n\":{\"anyOf\":[{\"type\":\"integer\",\"minimum\":1},{\"type\":\"string\",\"pattern\":\"^x\"}]}}}\x00{\"a\": 0, \"nmae\": \"wbe\"}");
    put("text-schema", "toml", b"\x01{\"type\":\"object\",\"required\":[\"a\"],\"additionalProperties\":false,\"properties\":{\"a\":{\"$ref\":\"#/$defs/n\"},\"name\":{\"enum\":[\"web\",\"db\"]}},\"$defs\":{\"n\":{\"anyOf\":[{\"type\":\"integer\",\"minimum\":1},{\"type\":\"string\",\"pattern\":\"^x\"}]}}}\x00a = \"x\"\nname = 2026-01-01\n");
    put("text-schema", "yaml", b"\x02{\"type\":\"object\",\"required\":[\"a\"],\"additionalProperties\":false,\"properties\":{\"a\":{\"$ref\":\"#/$defs/n\"},\"name\":{\"enum\":[\"web\",\"db\"]}},\"$defs\":{\"n\":{\"anyOf\":[{\"type\":\"integer\",\"minimum\":1},{\"type\":\"string\",\"pattern\":\"^x\"}]}}}\x00a: 1\nname: web\nb: &b [*b]\n");
}

/// For `git-settings`, the files of a person's Git settings, each ended by a
/// zero byte.
fn git_seeds() {
    put("git-settings", "person", b"[user]\n\tname = Ada Example\n\temail = ada@example.org\n\tsigningkey = ~/.ssh/id_ed25519.pub\n[commit]\n\tgpgsign = true\n[gpg]\n\tformat = ssh\n[init]\n\tdefaultBranch = main\n");
    put("git-settings", "by-folder", b"[user]\n\temail = ada@example.org\n[includeIf \"gitdir:~/work/\"]\n\tpath = work\n[includeIf \"hasconfig:remote.*.url:https://example.org/**\"]\n\tpath = other\n\x00[user]\n\temail = ada@work.example\n\x00");
    put("git-settings", "written-oddly", b"# c\n[User]name=\"A \\\"B\\\" \\\n C\" ; d\n[include]\n\tpath = ~/more\n[user \"x\"]\nemail\n[a.b]\nc = \\t\n\x00[user]\r\n\tEMAIL = a b \r\n\x00[user\n");
}

fn main() {
    text_seeds();
    git_seeds();
    for (name, seed) in code::messages() {
        put("code-protocol", name, &seed);
    }
    for (name, seed) in code::texts() {
        put("code-grammars", name, &seed);
    }
    put("release-list", "empty", &release("0.15.0", Vec::new()).to_bytes());
    let files = vec![
        entry("bin", Kind::Directory, "0755"),
        entry("bin/dukovo", Kind::File, "0755"),
        entry("bin/dk", Kind::Link, "0777"),
    ];
    put("release-list", "tree", &release("0.15.1", files).to_bytes());
    put("release-list", "newer-format", br#"{"format": 2, "version": "1.0.0"}"#);

    put("event-log", "log", &event_log());
    put("luks-header", "luks2", luks_header().to_string().as_bytes());
    put("luks-header", "luks1", &luks1_header());

    put("tuf-root", "root", &root());
    put("tuf-root", "next-root", &root_of_version(2));
    put("tuf-timestamp", "timestamp", &timestamp());
    put("tuf-snapshot", "snapshot", &snapshot());
    put("tuf-targets", "targets", &targets());

    let withdrawal = json!({ "release": "0.15.0", "reason": "a flaw", "advice": "stay" });
    put("rollout", "withdrawal", withdrawal.to_string().as_bytes());
    let plans = json!({
        "releases": { "0.15.0": { "released": 1_700_000_000, "open": 1 } },
        "red": ["fixture"],
    });
    put("rollout", "plans", plans.to_string().as_bytes());
    put("rollout", "root", &root());

    put("advisories", "advisory", ADVISORY.as_bytes());
    let index = json!({ "advisories": [{
        "id": "DKSA-2026-0001",
        "modified": "2026-11-15T09:30:00Z",
        "severity": "high",
        "summary": "Example",
        "sha256": "cd".repeat(32),
    }] });
    put("advisories", "index", index.to_string().as_bytes());

    put("canary-report", "report", &canary_report("0.15.0"));

    let installed = State::installed();
    put("slot-state", "installed", &installed.encode());
    let staged = installed.stage(Slot::A).expect("the default stages").next();
    put("slot-state", "staged", &staged.encode());
    let trial = Trial::new(1, Slot::B, "quiet console=ttyS0,115200n8").expect("a try is valid");
    put("slot-state", "trial", &trial.encode());

    put("fatmap-locate", "volume", &fat_volume());

    for (name, input) in card::seeds() {
        put("smart-card", name, &input);
    }

    for (name, input) in phone::seeds() {
        put("phone-device", name, &input);
    }

    rubble_walls();

    put("startup-image", "image", &startup_image());
    put("startup-image", "sbat", SBAT.as_bytes());
    let start = cmdline::slot_start(&SlotStart {
        word: "",
        root: "0b6e5c4e-9bd9-4f0e-8a5c-1f6d2f5b7a11",
        slot: "a",
        quiet: true,
        console: "console=ttyS0",
        machine_flags: "",
    });
    put("startup-image", "request", &request::encode(&start).expect("the request is written"));

    put("authenticode-parse", "signed-image", &signed_startup_image());
    put("authenticode-parse", "certificate", &test_key("ca.der"));
    let (db, dbx) = key_variables();
    put("authenticode-parse", "db", &db);
    put("authenticode-parse", "dbx", &dbx);

    // RTM_GETLINK, RTM_GETADDR and RTM_GETROUTE as the C library's
    // getifaddrs and Go's NetlinkRIB send them, which differ in the
    // padding of the body; then one interface by name and by number, and
    // a request to change an address, which is refused.
    let dump = 0x301;
    let link = netlink_request(18, dump, 1, &[0; 4]);
    let addr = netlink_request(22, dump, 2, &[0; 4]);
    put("linuxd-netlink", "libc-links", &link);
    put("linuxd-netlink", "go-routes", &netlink_request(26, dump, 1, &[2]));
    put("linuxd-netlink", "libc-links-then-addresses", &[link, addr].concat());
    let mut by_name = vec![0; 16];
    by_name.extend_from_slice(&[7, 0, 3, 0, b'n', b'e', b't', 0]);
    put("linuxd-netlink", "link-by-name", &netlink_request(18, 5, 3, &by_name));
    let mut by_number = vec![0; 16];
    by_number[4..8].copy_from_slice(&2i32.to_ne_bytes());
    put("linuxd-netlink", "link-by-number", &netlink_request(18, 1, 4, &by_number));
    put(
        "linuxd-netlink",
        "new-address",
        &netlink_request(20, 0x105, 5, &[2, 24, 0, 0, 2, 0, 0, 0]),
    );

    // The allow list on a call it allows by number and on one it judges by
    // its arguments; and the filter of userspace/posix/linux/seccomp.c
    // that reads both halves of an argument, the record's length and a
    // memory word, and returns the value it computed.
    put("bpf-filter", "allow-list-getppid", &bpf_filter(110, [0; 6], ALLOW_LIST));
    put("bpf-filter", "allow-list-ioctl", &bpf_filter(16, [1, 0x5401, 0, 0, 0, 0], ALLOW_LIST));
    let arguments = [
        instruction(0x20, 0, 0, 4),
        instruction(0x15, 1, 0, AUDIT_ARCH_X86_64),
        instruction(0x06, 0, 0, 0x8000_0000),
        instruction(0x20, 0, 0, 0),
        instruction(0x15, 1, 0, 110),
        instruction(0x06, 0, 0, 0x7fff_0000),
        instruction(0x80, 0, 0, 0),
        instruction(0x15, 1, 0, 64),
        instruction(0x06, 0, 0, 0x0005_0001),
        instruction(0x20, 0, 0, 20),
        instruction(0x15, 1, 0, 0x1234),
        instruction(0x06, 0, 0, 0x7fff_0000),
        instruction(0x20, 0, 0, 16),
        instruction(0x02, 0, 0, 3),
        instruction(0x60, 0, 0, 3),
        instruction(0x44, 0, 0, 0x0005_0000),
        instruction(0x16, 0, 0, 0),
    ]
    .concat();
    put("bpf-filter", "arguments", &bpf_filter(110, [0x1234_0000_0007, 0, 0, 0, 0, 0], &arguments));

    // Profiles as JSON, which a target reads when its input starts with a
    // brace: the example of the runtime specification, one that tests
    // arguments at the edges of their halves, and one that Dukovo refuses.
    let example = json!({
        "defaultAction": "SCMP_ACT_ALLOW",
        "architectures": ["SCMP_ARCH_X86", "SCMP_ARCH_X32"],
        "syscalls": [{ "names": ["getcwd", "chmod"], "action": "SCMP_ACT_ERRNO" }],
    });
    put("seccomp-profile", "specification-example", example.to_string().as_bytes());
    let edges = json!({
        "defaultAction": "SCMP_ACT_ERRNO",
        "defaultErrnoRet": 38,
        "flags": ["SECCOMP_FILTER_FLAG_LOG", "SECCOMP_FILTER_FLAG_TSYNC"],
        "syscalls": [
            { "names": ["read", "write", "open"], "action": "SCMP_ACT_ALLOW" },
            { "names": ["socket"], "action": "SCMP_ACT_ERRNO", "errnoRet": 97, "args": [
                { "index": 0, "value": 4_294_967_296u64, "op": "SCMP_CMP_GT" },
                { "index": 2, "value": 4_294_967_295u64, "op": "SCMP_CMP_LE" },
            ] },
            { "names": ["clone"], "action": "SCMP_ACT_ALLOW", "args": [
                { "index": 0, "value": 0x7e02_0000u64, "valueTwo": 0, "op": "SCMP_CMP_MASKED_EQ" },
            ] },
        ],
    });
    put("seccomp-profile", "argument-edges", edges.to_string().as_bytes());
    let notify = json!({ "defaultAction": "SCMP_ACT_NOTIFY", "listenerPath": "/run/agent.sock" });
    put("seccomp-profile", "user-notification", notify.to_string().as_bytes());

    // Any other bytes make a profile: its default action, its arches and
    // its rules, each choosing from a list by a byte.
    put(
        "seccomp-profile",
        "bytes-a-few-rules",
        &[3, 1, 6, 0, 0, 3, 1, 5, 1, 2, 0, 0, 3, 0, 1, 4, 9],
    );
    put(
        "seccomp-profile",
        "bytes-wide-rules",
        &[5, 3, 40, 3, 1, 2, 3, 5, 0, 7, 3, 4, 2, 255, 5, 6, 3],
    );

    let p3 = ColorProfile::new_display_p3().encode().expect("the profile encodes");
    put("color-profile", "srgb", &ColorProfile::new_srgb().encode().expect("the profile encodes"));
    put("color-profile", "display-p3", &p3);
    put(
        "color-profile",
        "adobe-rgb",
        &ColorProfile::new_adobe_rgb().encode().expect("the profile encodes"),
    );
    put("color-profile", "header-only", &p3[..128]);

    put(
        "dukui-image",
        "svg",
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="4" height="4" fill="#f00"/></svg>"##,
    );
    put(
        "dukui-image",
        "gif-header",
        b"GIF89a\x02\x00\x02\x00\x80\x00\x00\xff\x00\x00\x00\xff\x00;",
    );
    put("dukui-image", "png-signature", b"\x89PNG\r\n\x1a\n");
    put("dukui-image", "jpeg-start", &[0xff, 0xd8, 0xff, 0xe0]);
    for (name, seed) in picture_seeds(&p3) {
        put("dukui-image", name, &seed);
    }

    // dukui-clipboard: a byte that picks the MIME type, then the bytes read
    // as that type (see the target).
    for (name, seed) in [
        ("text", &b"\x00hello, world"[..]),
        ("html", &b"\x03<p>a <b>b</b></p>"[..]),
        ("png-signature", &b"\x04\x89PNG\r\n\x1a\n"[..]),
        ("files", &b"\x05# a list\nfile:///home/a%20b.txt\nfile:///tmp/%FF%00x\n"[..]),
        ("files-torn-escape", &b"\x05file:///tmp/%4"[..]),
        ("not-utf8", &b"\x00\xff\xfe\xfd"[..]),
        ("unknown-type", &b"\x09anything"[..]),
    ] {
        put("dukui-clipboard", name, seed);
    }

    // dukui-value: a byte that picks the command, then its arguments.
    for (first, command) in (0_u8..).zip(value::seeds()) {
        let name = command.id().trim_start_matches("fuzz.").to_owned();
        put("dukui-value", &name, &[&[first], command.args()].concat());
    }
    // A tag to skip before the value of a field no reader knows, one that
    // names the version it needs, and a list that says it is longer.
    put("dukui-value", "skipped-tag", b"\x00\xa1\x61x\xda\x54\x74\x00\x01\x07");
    put("dukui-value", "needed-tag", b"\x00\xa1\x61x\xda\x54\x75\x01\x04\x07");
    put("dukui-value", "long-list", b"\x01\xa1\x65value\x9b\xff\xff\xff\xff\xff\xff\xff\xff\x01");

    put("font-file", "emoji", EMOJI_FONT);
    put("font-file", "signs", SIGNS_FONT);

    put("font-index", "empty", &Index::default().write());
    let faces = TEST_FONTS
        .iter()
        .flat_map(|(path, bytes)| {
            font_index::describe(bytes, Path::new(path)).expect("the test font reads")
        })
        .collect();
    put("font-index", "test-fonts", &Index::new(faces).write());
    let face = |style, weight, file: &str, index| Face {
        family: "Noto Sans CJK JP".into(),
        style,
        weight,
        width: 5,
        scripts: vec![*b"Hani", *b"Hira", *b"Kana", *b"Latn"],
        file: PathBuf::from(file),
        index,
        monospace: false,
    };
    let collection = Index::new(vec![
        face(Style::Normal, 400, "noto-cjk/NotoSansCJK-Regular.ttc", 0),
        face(Style::Normal, 700, "noto-cjk/NotoSansCJK-Bold.ttc", 0),
        face(Style::Italic, 400, "noto-cjk/NotoSansCJK-Regular.ttc", 1),
    ]);
    put("font-index", "collection", &collection.write());

    // Each seed is a Fluent file, then the arguments of `m`, divided by
    // the byte 0x1e.
    let seed = |parts: &[&str]| parts.join("\x1e").into_bytes();
    let plural = "m = { $count ->\n    [one] { $count } file by { $name }\n   *[other] { $count } files by { $name }\n}\n    .a = { NUMBER($n, minimumFractionDigits: 2) } of { $user }\n";
    put("fluent-args", "plural", &seed(&[plural, "count=i1", "name=tAda", "n=f1.5", "user=tLin"]));
    put("fluent-args", "plural-many", &seed(&[plural, "count=i2", "name=tAda", "n=fNaN"]));
    put(
        "fluent-args",
        "isolation",
        &seed(&[
            "m = Saved { $name } to { $user }\n",
            "name=t\u{5e9}\u{5dc}\u{5d5}\u{5dd}",
            "user=t",
        ]),
    );
    let functions = "-app = Notes\nm = { -app } has { DATETIME($n) } and { $missing } { NUMBER($count) }\n    .a = { m }\n";
    put(
        "fluent-args",
        "terms-and-functions",
        &seed(&[functions, "n=i9223372036854775807", "count=finf"]),
    );
    put("fluent-args", "broken-file", &seed(&["m = { $count -> [one] x\n  .a = {", "count=i2"]));
    // An escape cut off by a letter of two bytes, and one of three.
    let cut = "m = { \"\\u00é\" }\n    .a = { \"\\U01F€\" }\n";
    put("fluent-args", "cut-escape", cut.as_bytes());
    // Plural forms of numbers with more digits than fit in 64 bits.
    let digits = "m = { NUMBER($n, minimumFractionDigits: 60) ->\n    [one] one\n   *[other] other\n}\n    .a = { 1.0000000000000000000000000 ->\n    [one] one\n   *[other] other\n}\n";
    put("fluent-args", "many-digits", &seed(&[digits, "n=f0.5"]));
    // More placeables than are written, in a choice by a literal.
    let parts = "{ $n }".repeat(101);
    let choice = format!("m = {{ 1 ->\n   *[other] {parts}\n}}\n");
    put("fluent-args", "many-parts", &seed(&[&choice, "n=i1"]));
    let endless = "m = { NUMBER($n, minimumFractionDigits: 99999999999999999999) }\n    .a = { NUMBER($n, minimumFractionDigits: 99999999999999999999, minimumSignificantDigits: 1) }\n";
    put("fluent-args", "endless-digits", &seed(&[endless, "n=i1"]));
    put("fluent-args", "no-arguments", b"m = Hello\n");

    for (name, written) in [
        ("chord", "Ctrl+Shift+Z"),
        ("plus-key", "Ctrl++"),
        ("sequence", "Ctrl+K Ctrl+C"),
        ("spaced-sequence", "Ctrl + K Ctrl + C"),
        ("function-key", "Alt+F24"),
        ("three-chords", "Ctrl+A Ctrl+B Ctrl+C"),
        ("unknown-modifier", "Hyper+Up"),
        ("twice", "Ctrl+Ctrl+X"),
        ("empty-between-plus", "Ctrl++X"),
        ("cyrillic", "Ctrl+\u{44f}"),
    ] {
        put("shortcut-parse", name, written.as_bytes());
    }

    for (name, text) in [
        (
            "every-key",
            r#"{
  "taskbar": { "pinned": ["terminal", "org.dukovo.mosaic/main"] },
  "main_screen": "DEL U2720Q",
  "super_menu": { "pinned": ["help"], "show_pinned": true, "show_recent": false,
    "show_all": true, "power_button": "sleep" },
  "wallpaper": { "picture": "/home/me/hills.png", "fit": "fill", "span": true,
    "match_theme": false, "screens": { "DEL U2720Q": { "picture": "twilight", "fit": "tile" } } },
  "fixed": ["wallpaper.picture", "main_screen"]
}
"#,
        ),
        ("one-line", r#"{"wallpaper": {"fit": "center"}, "main_screen": "virtio0/0"}"#),
        ("no-keys", "{ }"),
        (
            "mistakes",
            r#"{"taskbar": {"pinned": ["a b", 3], "edge": "top"}, "super_menu": 1, "wallpaper": {"screens": {"": {}, "x": {"fit": 2, "zoom": 1}}}, "fixed": "all", "later": null}"#,
        ),
        (
            "twice",
            r#"{"wallpaper": {"fit": "fit"}, "main_screen": "a", "wallpaper": {"screens": {"\u0044EL U2720Q": {}}}, "\u006dain_screen": ["]", "}\""]}"#,
        ),
        ("no-object", r#"[{"wallpaper": {}}]"#),
        ("cut", r#"{"wallpaper": {"fit": "ti"#),
    ] {
        put("desktop-json", name, text.as_bytes());
    }

    // file-opens: a name, the two marks and the first bytes of a file with a
    // zero between them, an answer of bundled's, or what an app opens.
    for (name, text) in [
        (
            "script",
            "backup.sh\0https://dana:secret@example.org:8080/backup.sh\0\
             [ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://example.org/\r\n\0#!/bin/sh\n",
        ),
        ("saved", "tool\0\0ZoneId=3\r\nLastWriterPackageFamilyName=org.example.app\0\u{7f}ELF"),
        ("link", "site.url\0\0\0[InternetShortcut]\r\nURL=https://example.org/a\r\n"),
        ("launcher", "app.desktop\0about:internet\0ZoneId=2\0[Desktop Entry]\nExec=app\n"),
        ("bundle", "chess.dkv\0\0ZoneId=9\0PK\u{3}\u{4}"),
        (
            "manifest",
            r#""opens": [{"types": ["text/markdown", "image/*"], "role": "edit",
  "related": ["NAME.srt", "."]}, {"schemes": ["mailto"]}],
 "types": [{"type": "application/x-sketch", "words": "Sketch", "endings": ["sketch"],
  "parent": "application/zip"}]"#,
        ),
        (
            "round",
            r#""types": [{"type": "application/x-a", "words": "A", "endings": ["a1"],
  "parent": "application/x-b"}, {"type": "application/x-b", "words": "B", "endings": ["b1"],
  "parent": "application/x-a"}]"#,
        ),
    ] {
        put("file-opens", name, text.as_bytes());
    }
    let opener = Opener {
        launcher: "org.example.notes/main".into(),
        key: Some("0123abcd".into()),
        name: "Notes".into(),
        change: true,
        terminal: false,
        step: Some(Step::Person),
        related: vec!["NAME.srt".into()],
    };
    let answer = Openers {
        kind: "text/markdown".into(),
        words: "Markdown document".into(),
        apps: [opener.clone()].into(),
    };
    let same = Openers { kind: "text/plain".into(), words: "Text".into(), ..answer.clone() };
    let other = Opener { name: "Other".into(), ..opener };
    let again = Openers { apps: [other].into(), ..answer.clone() };
    let third = Openers { apps: again.apps.clone(), ..same.clone() };
    // Each is written by itself, for the third's apps to be said in full.
    let mut twice = Vec::new();
    for kind in [answer.clone(), again, third] {
        twice.extend(openers::write(&[kind]));
        twice.truncate(twice.len() - "end\n".len());
    }
    twice.extend(b"end\n");
    put("file-opens", "answer-twice", &twice);
    put("file-opens", "answer", &openers::write(&[answer, same]));

    file_manager();
    documents();

    for (name, text) in [
        (
            "every-key",
            r#"{"name": "Backup photos", "summary": "Copies them", "command": ["./b.sh", "a b"],
                "folder": "/users/ana", "icon": "backup", "keywords": ["pictures"], "terminal": true}"#,
        ),
        ("least", r#"{"name": "A", "command": ["a"]}"#),
        (
            "mistakes",
            r#"{"name": "A", "command": ["a"], "icon": "../a", "terminal": 1, "keywords": [2], "x": {}}"#,
        ),
        ("no-command", r#"{"name": "A", "command": []}"#),
        ("folder", r#"{"name": "A", "command": ["a"], "folder": "here"}"#),
        ("no-object", r#"["a"]"#),
        ("cut", r#"{"name": "A", "comm"#),
        ("command", "/users/ana\0./b.sh\0a b\0"),
        ("home", "\0network\0show\0"),
    ] {
        put("own-launcher", name, text.as_bytes());
    }

    for (name, text) in [
        (
            "list",
            "launcher\torg.dukovo.mosaic/main\tme\tlisted\twindow\tupdate\t1.0.0\tDukovo catalog\t\
             icons/mosaic.svg\tMine Mosaic\tClear the board without a guess\nkeyword\tmines\n\
             task\tdaily\tToday's board\nend\nend\n",
        ),
        ("refused", "error not yours to ask\n"),
        (
            "manifest",
            r#"[{"id": "main", "name": "Mine Mosaic", "summary": "Clear the board",
  "program": "app", "arguments": ["--window"], "icon": "icons/mosaic.svg",
  "keywords": ["mines", "puzzle"],
  "tasks": [{"id": "daily", "name": "Today's board", "arguments": ["--daily"]}]},
 {"id": "log", "program": "app", "terminal": true}]"#,
        ),
        ("made", "[]"),
        (
            "hidden",
            "[{\"id\": \"a\", \"name\": \"Set\u{202e}tings\u{200b}\", \"program\": \"app\"}]",
        ),
    ] {
        put("launchers", name, text.as_bytes());
    }

    // notification-lines: how many bytes come at a time, then lines, one of
    // them with a picture after it.
    for (name, lines) in [
        (
            "send",
            &b"\x07{\"ask\":\"send\",\"title\":\"Build done\",\"body\":\"In 4 minutes\",\"key\":\"build\",\
               \"actions\":[{\"id\":\"log\",\"label\":\"Show the log\"}],\"progress\":{\"percent\":40}}\n"[..],
        ),
        (
            "picture",
            b"\x20{\"ask\":\"send\",\"title\":\"A picture\",\"picture\":{\"kind\":\"png\",\"bytes\":8}}\n\
              \x89PNG\r\n\x1a\n{\"ask\":\"withdraw\",\"key\":\"build\"}\n",
        ),
        ("list", b"\xff{\"ask\":\"list\"}\n{\"ask\":\"answers\"}\n"),
    ] {
        put("notification-lines", name, lines);
    }

    // ws-discovery: a ProbeMatches answering the target's probe, and a
    // computer's description.
    for (name, text) in [
        (
            "probe-matches",
            "<s:Envelope><s:Header><a:RelatesTo>urn:uuid:11111111-2222-4333-8444-555555555555\
             </a:RelatesTo></s:Header><s:Body><d:ProbeMatches><d:ProbeMatch>\
             <a:EndpointReference><a:Address>urn:uuid:1234</a:Address></a:EndpointReference>\
             <d:Types>wsdp:Device pub:Computer</d:Types>\
             <d:XAddrs>http://192.168.1.5:5357/1234</d:XAddrs></d:ProbeMatch>\
             </d:ProbeMatches></s:Body></s:Envelope>",
        ),
        (
            "description",
            "HTTP/1.1 200 OK\r\nContent-Type: application/soap+xml\r\n\r\n<s:Envelope><s:Body>\
             <wsdp:Host><wsdp:Types>pub:Computer</wsdp:Types>\
             <pub:Computer>DESKTOP-4F/Workgroup:WORKGROUP</pub:Computer></wsdp:Host>\
             </s:Body></s:Envelope>",
        ),
    ] {
        put("ws-discovery", name, text.as_bytes());
    }

    // dukui-text-edit: a flags byte, a text of pieces, then intents, each
    // a byte naming it and the bytes of its arguments (see the target).
    for (name, seed) in [
        ("typing", &[0, 6, 0, 1, 2, 3, 4, 13, 10, 0, 2, 0, 1, 10, 1, 2, 1, 5, 0][..]),
        (
            "bidi-wrapped",
            &[3, 40, 8, 6, 7, 8, 9, 10, 11, 12, 10, 11, 1, 0, 10, 12, 0, 0, 10, 11, 2, 1][..],
        ),
        // A mark, a space and a mark in one cluster, which a line's end parts.
        (
            "space-between-marks",
            &[
                3, 40, 8, 6, 247, 12, 2, 109, 111, 114, 116, 1, 255, 255, 255, 5, 0, 0, 0, 10, 11,
                2, 109, 111, 114, 116, 1,
            ][..],
        ),
        ("emoji-backspace", &[0, 5, 13, 14, 15, 16, 16, 0, 5, 0, 0, 5, 0, 0, 6, 1][..]),
        ("composing", &[4, 2, 0, 0, 0, 4, 2, 21, 21, 0, 0, 3, 1, 21, 0, 4, 0, 0, 0][..]),
        (
            "selecting",
            &[0, 8, 0, 2, 1, 17, 0, 18, 23, 22, 0, 13, 1, 3, 0, 14, 40, 5, 1, 0, 15, 1, 90, 30][..],
        ),
    ] {
        put("dukui-text-edit", name, seed);
    }

    for (name, text) in RICH_TEXTS {
        put("rich-text", name, text.as_bytes());
    }

    // mcp-messages: a byte that picks how the server answers, then what a
    // client sends, a message a line.
    for (name, pick, lines) in [
        (
            "legacy",
            2_u8,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{}}}"#,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"t","arguments":{},"_meta":{"progressToken":1}}}"#,
                r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2}}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"resources/subscribe","params":{"uri":"a:1"}}"#,
            ][..],
        ),
        (
            "stateless",
            1_u8,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{"elicitation":{},"extensions":{"io.modelcontextprotocol/tasks":{}}}}}}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"subscriptions/listen","params":{"notifications":{"toolsListChanged":true,"resourceSubscriptions":["a:1"]},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{"elicitation":{},"extensions":{"io.modelcontextprotocol/tasks":{}}}}}}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"t","_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{"elicitation":{},"extensions":{"io.modelcontextprotocol/tasks":{}}}}}}"#,
                r#"{"jsonrpc":"2.0","id":4,"method":"prompts/get","params":{"name":"p","arguments":{"a":"x"},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{"elicitation":{},"extensions":{"io.modelcontextprotocol/tasks":{}}}}}}"#,
                r#"{"jsonrpc":"2.0","id":5,"method":"completion/complete","params":{"ref":{"type":"ref/prompt","name":"p"},"argument":{"name":"a","value":""},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{"elicitation":{},"extensions":{"io.modelcontextprotocol/tasks":{}}}}}}"#,
                r#"{"jsonrpc":"2.0","id":6,"method":"tasks/get","params":{"taskId":"x","_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{"elicitation":{},"extensions":{"io.modelcontextprotocol/tasks":{}}}}}}"#,
            ][..],
        ),
        (
            "batch",
            7_u8,
            &[
                r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{"cursor":"AAAA"}},7]"#,
            ][..],
        ),
    ] {
        let mut seed = vec![pick];
        for line in lines {
            seed.extend_from_slice(line.as_bytes());
            seed.push(b'\n');
        }
        put("mcp-messages", name, &seed);
    }

    // What fills or passes a bound: how the first byte picks the ways of
    // the server and the client is in the target, which tries the costly
    // ones where the rest is a multiple of 64 bytes. Empty lines make it
    // one, and say nothing.
    let list = |id: usize| format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/list"}}"#);
    let lists = |count: usize| (0..count).map(list).collect::<Vec<_>>();
    let call = r#"{"jsonrpc":"2.0","id":99,"method":"tools/call","params":{"name":"t"}}"#;
    let subscribe =
        r#"{"jsonrpc":"2.0","id":2,"method":"resources/subscribe","params":{"uri":"a:1"}}"#;
    let unsubscribe =
        r#"{"jsonrpc":"2.0","id":3,"method":"resources/unsubscribe","params":{"uri":"a:1"}}"#;
    let meta = r#"{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{},"io.modelcontextprotocol/clientInfo":{"name":"c","version":"1"}}"#;
    let listen = format!(
        r#"{{"jsonrpc":"2.0","id":98,"method":"subscriptions/listen","params":{{"notifications":{{"toolsListChanged":true}},"_meta":{meta}}}}}"#
    );
    let templates = r#"{"jsonrpc":"2.0","id":4,"method":"resources/templates/list"}"#;
    let long = format!(
        r#"{{"method":"tools/call","params":{{"name":"t","arguments":{{"a":"{}"}}}},"jsonrpc":"2.0","id":5}}"#,
        "x".repeat(300)
    );
    for (name, pick, lines) in [
        ("unread-refusals", 3_u8, vec!["x".to_string(); 1600]),
        ("unread-lists", 19, lists(12)),
        ("unread-batch", 19, vec![format!("[{}]", lists(16).join(","))]),
        ("unread-batches", 91, vec![format!("[{call},{}]", list(1)); 4]),
        ("unread-subscription", 19, [vec![listen], lists(6)].concat()),
        ("subscribe-end", 2, vec![subscribe.to_string(), unsubscribe.to_string()]),
        ("subscribe-withdrawn", 26, vec![subscribe.to_string(), unsubscribe.to_string()]),
        ("subscribe-untaken", 32, vec![subscribe.to_string(), unsubscribe.to_string()]),
        ("too-long", 64, vec![long]),
        ("one-page", 2, vec![templates.to_string()]),
        ("small-pieces", 0, vec!["x".repeat(600)]),
    ] {
        let mut seed = vec![pick];
        for line in lines {
            seed.extend_from_slice(line.as_bytes());
            seed.push(b'\n');
        }
        seed.resize((seed.len() - 1).next_multiple_of(64) + 1, b'\n');
        put("mcp-messages", name, &seed);
    }
}
