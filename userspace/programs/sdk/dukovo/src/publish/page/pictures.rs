// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of an app's page: those of its previews marked `page`,
//! which `dukovo pack` leaves beside the package. A job of CI that
//! publishes gets both from another one, so they are looked at as what a
//! stranger wrote.

use std::fmt::Write as _;
use std::path::Path;

use app_build::{Error, Result};
use serde::{Deserialize, Serialize};

use super::{escaped, held};
use crate::outside;
use crate::say::size_in_words;

/// The folder of the pictures, beside the package.
pub const PICTURES: &str = "page";
/// The file there that lists them.
const LIST: &str = "pictures.json";
const LIST_MOST: u64 = 64 << 10;
/// How many a page shows, and the biggest it takes: they are in the page
/// itself, which people wait for.
const SHOWN_MOST: usize = 4;
const PICTURE_MOST: u64 = 2 << 20;
/// Pixels to a point: a page is read on screens that have two.
pub const SCALE: f64 = 2.0;
/// The widest and the highest one.
const SIDE_MOST: u32 = 8192;

/// A picture of the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// Its file, a PNG, in the folder.
    pub file: String,
    /// What it shows: the preview's name.
    pub name: String,
}

/// The width and height a PNG says it has.
pub(crate) fn size_of(png: &[u8]) -> Option<(u32, u32)> {
    let rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    let number = |at: usize| Some(u32::from_be_bytes(rest.get(at..at + 4)?.try_into().ok()?));
    let (width, height) = (number(0)?, number(4)?);
    let fits = |side: u32| (1..=SIDE_MOST).contains(&side);
    (fits(width) && fits(height)).then_some((width, height))
}

/// The picture `path` with its width and height, if it is one that a page
/// takes.
fn read(path: &Path) -> Result<(Vec<u8>, (u32, u32))> {
    let bytes = outside::read_bytes(path, PICTURE_MOST)?;
    let size = size_of(&bytes)
        .ok_or_else(|| Error::new(format!("{} is no PNG picture", path.display())))?;
    Ok((bytes, size))
}

/// Checks that a page takes each of `pictures` that it shows, which are in
/// `folder`.
///
/// # Errors
///
/// If one is no picture, or bigger than a page takes.
pub fn check(folder: &Path, pictures: &[Picture]) -> Result<()> {
    for picture in pictures.iter().take(SHOWN_MOST) {
        read(&folder.join(&picture.file)).map_err(|why| {
            let error =
                format!("the app's page cannot show the preview \"{}\": {why}", picture.name);
            Error::new(error).hint(format!(
                "A page takes a picture of {} at most, and {SIDE_MOST} pixels a side. Make the\n\
                 preview smaller, or mark another one: #[dukui::preview(page)]",
                size_in_words(PICTURE_MOST)
            ))
        })?;
    }
    Ok(())
}

/// The pictures of the folder `folder` for the page of the app `app`; none
/// when it has none.
///
/// # Errors
///
/// If the list names what is no picture.
pub fn html(folder: &Path, app: &str) -> Result<String> {
    let list = folder.join(LIST);
    let Some(text) = outside::read_if_there(&list, LIST_MOST)? else { return Ok(String::new()) };
    let listed: Vec<Picture> = serde_json::from_str(&text)
        .map_err(|why| Error::new(format!("{}: {why}", list.display())))?;
    if listed.is_empty() {
        return Ok(String::new());
    }
    let mut out = String::from("<div class=\"pictures\">\n");
    for picture in listed.iter().take(SHOWN_MOST) {
        let is_name = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
        if !picture.file.bytes().all(is_name) || picture.file.starts_with('.') {
            return Err(Error::new(format!(
                "{}: {:?} is no file's name",
                list.display(),
                picture.file
            )));
        }
        let (bytes, (width, height)) = read(&folder.join(&picture.file))?;
        let shows = format!("{app}: {}", picture.name);
        // A page shows it as big as the app is, and no higher than a screen.
        let points = f64::from(width) / SCALE;
        let shape = f64::from(width) / f64::from(height);
        // Writing to a string does not fail.
        let _ = writeln!(
            out,
            "<img src=\"{}\" width=\"{width}\" height=\"{height}\" \
             style=\"--width:{points:.0}px;--shape:{shape:.3}\" alt=\"{}\">",
            held("image/png", &bytes),
            escaped(&shows)
        );
    }
    out.push_str("</div>");
    Ok(out)
}

/// Writes the list of `pictures` into `folder`, beside them.
///
/// # Errors
///
/// If it cannot be written.
pub fn list(folder: &Path, pictures: &[Picture]) -> Result<()> {
    let text = serde_json::to_string_pretty(pictures).map_err(|why| Error::new(why.to_string()))?;
    outside::replace(&folder.join(LIST), text.as_bytes())
}
