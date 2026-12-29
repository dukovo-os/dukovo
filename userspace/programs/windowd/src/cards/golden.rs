// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cards, and what else windowd draws by itself, held to their pictures in
//! `tests/golden`. Run the tests with
//! `DUKUI_BLESS=1` to take the pictures as the cards are drawn, and look at
//! each one.
//!
//! The words are in the toolkit's test font, so that a picture is the same on
//! every machine.

use std::path::Path;
use std::{fs, io};

use window_frame::theme::Scheme;

use super::{Sheet, pictured};
use crate::look::{Dress, Places};
use crate::settings::Looks;

/// What lies behind the card, as blue, green, red and what it covers: a dark
/// blue such as the desktop's.
const GROUND: [u8; 4] = [96, 48, 16, 255];

/// The desktop's look in `scheme`.
pub fn dress(scheme: Scheme) -> Dress {
    dress_of(&Looks { scheme, ..Looks::default() })
}

/// The desktop's look by the settings `looks`, with letters of the test's own.
pub fn dress_of(looks: &Looks) -> Dress {
    let folder = std::env::temp_dir().join(format!(
        "card-fonts-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir_all(&folder).unwrap();
    let font = include_bytes!("../../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
    fs::write(folder.join("latin.ttf"), font).unwrap();
    let places = Places { fonts: vec![folder.clone()], ..Places::default() };
    let (dress, wrong) = Dress::default().as_set(looks, &places);
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(wrong, [""; 0]);
    dress
}

/// The width, the height and the red, green and blue of the PNG `bytes`.
fn decoded(bytes: &[u8]) -> ((i32, i32), Vec<u8>) {
    let mut reader = png::Decoder::new(io::Cursor::new(bytes)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    ((info.width as i32, info.height as i32), pixels)
}

fn encoded((width, height): (i32, i32), pixels: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::High);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    bytes
}

/// Whether `pixels` of `size`, each blue, green, red and what it covers, are
/// as the picture of the name `picture`: what is wrong if not.
fn wrong_with(picture: &str, size: (i32, i32), pixels: &[u8]) -> Option<String> {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let drawn: Vec<u8> =
        pixels.as_chunks::<4>().0.iter().flat_map(|&[b, g, r, _]| [r, g, b]).collect();
    let file = golden.join(format!("{picture}.png"));
    if std::env::var_os("DUKUI_BLESS").is_some() {
        fs::create_dir_all(&golden).unwrap();
        fs::write(&file, encoded(size, &drawn)).unwrap();
        return None;
    }
    if fs::read(&file).is_ok_and(|bytes| decoded(&bytes) == (size, drawn.clone())) {
        return None;
    }
    let kept = std::env::temp_dir().join(format!("{picture}.png"));
    fs::write(&kept, encoded(size, &drawn)).unwrap();
    Some(format!("{} is not {}", kept.display(), file.display()))
}

/// Fails unless `pixels` of `size` are as the picture of the name `picture`.
#[track_caller]
pub fn is_as_its_picture(picture: &str, size: (i32, i32), pixels: &[u8]) {
    let wrong = wrong_with(picture, size, pixels);
    assert!(wrong.is_none(), "{}", wrong.unwrap_or_default());
}

/// Fails unless each of `sheets` is drawn as the picture of its name.
pub fn are_as_their_pictures(sheets: &[(&str, Sheet)]) {
    are_as_their_pictures_in(&dress(Scheme::Dark), sheets);
}

/// Fails unless each of `sheets` is drawn in the look `dress` as the picture
/// of its name.
pub fn are_as_their_pictures_in(dress: &Dress, sheets: &[(&str, Sheet)]) {
    let wrong: Vec<String> = sheets
        .iter()
        .filter_map(|(picture, sheet)| {
            let (size, pixels) = pictured(dress, sheet, GROUND);
            wrong_with(picture, size, &pixels)
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
