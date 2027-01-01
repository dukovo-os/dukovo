// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::Path;

use super::*;

const SANS: &[u8] = include_bytes!("../../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
const ARABIC: &[u8] =
    include_bytes!("../../../dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf");
const EMOJI: &[u8] = include_bytes!("../../../dukui/dukui-text/testdata/NotoColorEmoji-Subset.ttf");
/// Has glyphs that are painted with themselves, for programs to be tried with.
const COLORS: &[u8] = include_bytes!("../../../dukui/dukui-render/testdata/ColrV1-TestGlyphs.ttf");

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// Where in `font` the record of the table `tag` is, and the table.
fn table(font: &[u8], tag: [u8; 4]) -> (usize, usize) {
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let record = (0..count).map(|n| 12 + 16 * n).find(|&at| font[at..at + 4] == tag);
    let record = record.expect("the test font has the table");
    (record, u32_at(font, record + 8))
}

/// `font` with the byte pairs `value` at `at` of its table `tag`.
fn changed(font: &[u8], tag: [u8; 4], at: usize, value: u16) -> Vec<u8> {
    let mut font = font.to_vec();
    let start = table(&font, tag).1 + at;
    font[start..start + 2].copy_from_slice(&value.to_be_bytes());
    font
}

/// `font` without its table `tag`.
fn without(font: &[u8], tag: [u8; 4]) -> Vec<u8> {
    let mut font = font.to_vec();
    let record = table(&font, tag).0;
    font[record..record + 4].copy_from_slice(b"zzzz");
    font
}

/// A collection that lists `font` `faces` times.
fn collection(font: &[u8], faces: u32) -> Vec<u8> {
    let head = 12 + 4 * faces as usize;
    let mut bytes = [b"ttcf", &[0, 1, 0, 0][..], &faces.to_be_bytes()].concat();
    for _ in 0..faces {
        bytes.extend_from_slice(&u32::try_from(head).unwrap().to_be_bytes());
    }
    let mut font = font.to_vec();
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    for record in (0..count).map(|n| 12 + 16 * n) {
        let moved = u32::try_from(u32_at(&font, record + 8) + head).unwrap();
        font[record + 8..record + 12].copy_from_slice(&moved.to_be_bytes());
    }
    bytes.extend_from_slice(&font);
    bytes
}

fn refusal(bytes: &[u8]) -> String {
    let mut gathering = Gathering::default();
    let error = gathering.add(Path::new("a/One.ttf"), bytes).unwrap_err().to_string();
    assert!(gathering.index().faces().is_empty(), "{error}");
    error.strip_prefix("a/One.ttf: ").expect("the file is named").to_string()
}

#[test]
fn what_is_no_font_is_refused_and_named() {
    for bytes in [&b""[..], b"not a font", b"wOF2 of the web", b"%!PS-AdobeFont-1.0", b"ttcf"] {
        assert!(refusal(bytes).contains("no font"), "{bytes:?}");
    }
}

#[test]
fn a_font_cut_at_any_place_is_refused_or_read_and_never_panics() {
    let step = SANS.len() / 97;
    for length in (0..SANS.len()).step_by(step) {
        let _ = Gathering::default().add(Path::new("cut.ttf"), &SANS[..length]);
    }
    assert!(!refusal(&SANS[..64]).is_empty());
}

#[test]
fn a_font_with_any_byte_changed_never_panics() {
    // The tables' directory and the head of each table, where the counts and
    // the offsets are.
    let count = usize::from(u16::from_be_bytes([SANS[4], SANS[5]]));
    let starts = (0..count).map(|n| u32_at(SANS, 12 + 16 * n + 8));
    let places = (0..12 + 16 * count).chain(starts.flat_map(|start| start..start + 24));
    for at in places {
        for value in [0x00, 0x7F, 0xFF] {
            let mut font = SANS.to_vec();
            font[at] = value;
            let _ = Gathering::default().add(Path::new("changed.ttf"), &font);
        }
    }
}

#[test]
fn a_face_that_text_cannot_be_measured_or_drawn_with_is_refused() {
    assert!(refusal(&changed(SANS, *b"head", 18, 0)).contains("0 units"));
    assert!(refusal(&changed(SANS, *b"head", 18, 65535)).contains("65535 units"));
    assert!(refusal(&changed(SANS, *b"maxp", 4, 0)).contains("no glyphs"));
    assert!(refusal(&without(SANS, *b"glyf")).contains("no outlines"));
    assert!(refusal(&without(SANS, *b"cmap")).contains("no Unicode character map"));
    for tag in [b"head", b"maxp", b"hhea", b"hmtx"] {
        assert!(refusal(&without(SANS, *tag)).contains("does not read"), "{tag:?}");
    }
    assert!(refusal(&without(SANS, *b"name")).contains("no family name"));
}

#[test]
fn a_collection_that_lists_more_faces_than_any_is_refused_before_they_are_read() {
    let most = u32::try_from(FACES_IN_FILE_MAX).unwrap();
    assert!(refusal(&collection(SANS, most + 1)).contains("at most 128"));
    let mut gathering = Gathering::default();
    gathering.add(Path::new("Two.ttc"), &collection(SANS, 2)).unwrap();
    let index = gathering.index();
    assert_eq!(index.faces().iter().map(|face| face.index).collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn a_bundle_has_only_so_many_faces_files_and_bytes() {
    let mut gathering = Gathering::default();
    let full = collection(SANS, 128);
    for number in 0..FACES_MAX / 128 {
        // Read once, and counted as often as there are files.
        if number == 0 {
            gathering.add(Path::new("0.ttc"), &full).unwrap();
        } else {
            let faces: Vec<Face> = gathering.faces[..128].to_vec();
            gathering.faces.extend(faces);
        }
    }
    let error = gathering.add(Path::new("one-more.ttf"), SANS).unwrap_err().to_string();
    assert!(error.contains("more than 4096 faces"), "{error}");
    assert_eq!(gathering.faces.len(), FACES_MAX);

    assert!(room_for(0, 0, FILE_BYTES_MAX).is_ok());
    assert!(room_for(0, 0, FILE_BYTES_MAX + 1).unwrap_err().contains("64 MiB"));
    assert!(room_for(FILES_MAX, 0, 1).unwrap_err().contains("2048 font files"));
    assert!(room_for(9, BYTES_MAX, 1).unwrap_err().contains("512 MiB"));
    assert!(room_for(9, u64::MAX, 1).is_err());
}

#[test]
fn a_family_is_called_what_a_list_can_show() {
    // The names of the test font are UTF-16, so one letter is two bytes.
    let name = "Noto Sans".encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
    let renamed = |first: char| {
        let mut font = SANS.to_vec();
        let mut at = 0;
        while let Some(found) = font[at..].windows(name.len()).position(|part| part == name) {
            at += found;
            font[at..at + 2]
                .copy_from_slice(&u16::try_from(u32::from(first)).unwrap().to_be_bytes());
            at += name.len();
        }
        font
    };
    Gathering::default().add(Path::new("a.ttf"), &renamed('L')).unwrap();
    for first in ['\u{7}', '\u{1B}', '\u{202E}', '\u{2067}'] {
        assert!(refusal(&renamed(first)).contains("control character"), "{first:?}");
    }
}

#[test]
fn the_index_is_the_same_whatever_the_order_of_the_files() {
    let index = |files: &[(&str, &[u8])]| {
        let mut gathering = Gathering::default();
        for (file, bytes) in files {
            gathering.add(Path::new(file), bytes).unwrap();
        }
        gathering.index().write()
    };
    let (sans, arabic) = (("Sans.ttf", SANS), ("arabic/Arabic.ttf", ARABIC));
    assert_eq!(index(&[sans, arabic]), index(&[arabic, sans]));
}

/// `font` with `bytes` as its table `tag`, which takes the record of `was`.
fn with(font: &[u8], (was, tag): ([u8; 4], [u8; 4]), bytes: &[u8]) -> Vec<u8> {
    let (mut font, record) = (font.to_vec(), table(font, was).0);
    font.resize(font.len().next_multiple_of(4), 0);
    let start = u32::try_from(font.len()).unwrap().to_be_bytes();
    let length = u32::try_from(bytes.len()).unwrap().to_be_bytes();
    font[record..record + 4].copy_from_slice(&tag);
    font[record + 8..record + 16].copy_from_slice(&[start, length].concat());
    font.extend_from_slice(bytes);
    font
}

/// The test font with `outlines` as those of its first glyphs, and none for
/// the others.
fn outlined(outlines: &[Vec<u8>]) -> Vec<u8> {
    let count = usize::from(SANS[table(SANS, *b"maxp").1 + 5]);
    let mut places = vec![0_u32];
    for number in 0..count {
        let length = outlines.get(number).map_or(0, Vec::len);
        places.push(places[number] + u32::try_from(length).unwrap());
    }
    let places: Vec<u8> = places.iter().flat_map(|place| place.to_be_bytes()).collect();
    // `head` says that the places are of four bytes.
    let font = changed(SANS, *b"head", 50, 1);
    let font = with(&font, (*b"loca", *b"loca"), &places);
    with(&font, (*b"glyf", *b"glyf"), &outlines.concat())
}

/// An outline made of `parts`: each a glyph and how far it is moved.
fn made_of(parts: &[(u16, i16)]) -> Vec<u8> {
    let mut outline = [&(-1_i16).to_be_bytes()[..], &[0; 8]].concat();
    for (number, (glyph, moved)) in parts.iter().enumerate() {
        let more = if number + 1 < parts.len() { 0x20 } else { 0 };
        // Its two numbers are of two bytes, and say how far it is moved.
        outline.extend([0x3_u16 | more, *glyph].map(u16::to_be_bytes).concat());
        outline.extend([*moved, 0].map(i16::to_be_bytes).concat());
    }
    outline
}

/// An outline of one point.
fn point() -> Vec<u8> {
    vec![0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x31, 0]
}

#[test]
fn a_letter_made_of_letters_that_never_end_or_come_to_too_much_is_refused() {
    Gathering::default().add(Path::new("a.ttf"), &outlined(&[point()])).unwrap();
    let twice = [made_of(&[(1, 0), (1, 0)]), point()];
    Gathering::default().add(Path::new("a.ttf"), &outlined(&twice)).unwrap();
    assert!(refusal(&outlined(&[made_of(&[(0, 0)])])).contains("the glyph 0, which is made of"));
    // Each is ten times the next: the first has ten thousand million points.
    let tenfold = (1..=10).map(|next| made_of(&[(next, 0); 10])).chain([point()]);
    let why = refusal(&outlined(&tenfold.collect::<Vec<_>>()));
    assert!(why.contains("more than 65535 points"), "{why}");
}

#[test]
fn a_letter_as_large_as_a_wall_is_refused() {
    // 32 ems of the test font's units, and two of these.
    let far = |parts: usize| {
        let steps = (1..=parts).map(|next| made_of(&[(u16::try_from(next).unwrap(), 32_000)]));
        outlined(&steps.chain([point()]).collect::<Vec<_>>())
    };
    Gathering::default().add(Path::new("a.ttf"), &far(1)).unwrap();
    let why = refusal(&far(3));
    assert!(why.contains("reaches more than 64 ems"), "{why}");
    let small = changed(&far(1), *b"head", 18, 16);
    assert!(refusal(&small).contains("reaches more than 64 ems"));
}

#[test]
fn a_color_glyph_that_is_painted_with_itself_without_end_is_refused() {
    Gathering::default().add(Path::new("Emoji.ttf"), EMOJI).unwrap();
    assert!(refusal(COLORS).contains("made of more than 16384 paints"));
    // One glyph, painted with 255 layers, each of which is those layers.
    let layers = |first: u32| [&[1, 255][..], &first.to_be_bytes()].concat();
    let mut colr = [&[0, 1][..], &[0; 12], &34_u32.to_be_bytes()].concat();
    colr.extend(50_u32.to_be_bytes());
    colr.extend([0; 12]);
    colr.extend([&1_u32.to_be_bytes()[..], &[0, 1], &10_u32.to_be_bytes()].concat());
    colr.extend(layers(0));
    colr.extend(255_u32.to_be_bytes());
    colr.extend((0..255).flat_map(|_| (4_u32 + 255 * 4).to_be_bytes()));
    colr.extend(layers(0));
    let why = refusal(&with(SANS, (*b"OS/2", *b"COLR"), &colr));
    assert!(why.contains("the color glyph 1"), "{why}");
    for tag in [*b"CBDT", *b"sbix"] {
        let why = refusal(&with(SANS, (*b"OS/2", tag), &[0; 8]));
        assert!(why.contains("pictures of glyphs"), "{why}");
    }
}
