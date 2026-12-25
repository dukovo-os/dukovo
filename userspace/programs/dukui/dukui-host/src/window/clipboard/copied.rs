// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is copied, as the system's clipboard holds it and as an app does.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use arboard::{Error, ImageData};
use dukui_platform::{Content, Offer};
use dukui_render::image::{Alpha, Image, ImageKind};

use super::files;

/// The longest text read, in bytes: as much as DukUI reads of one kind.
const TEXT_MOST: usize = 64 * 1024 * 1024;

/// The largest picture read or written, in bytes of its pixels: one of 6,000
/// by 5,000, more than a screenshot of any screen.
const PICTURE_MOST: usize = 128 * 1024 * 1024;

/// The most files read: more than a person picks, and a list of them that
/// is made in a moment.
const FILES_MOST: usize = 10_000;

const PLAIN: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];
const HTML: &str = "text/html";
const PNG: &str = "image/png";
const FILES: &str = "text/uri-list";

/// What is copied, in the kinds DukUI and the system both know.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Copied {
    pub files: Vec<PathBuf>,
    pub html: Option<String>,
    pub text: Option<String>,
    pub picture: Option<Picture>,
}

/// A copied picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Picture {
    pub width: usize,
    pub height: usize,
    /// RGBA, 8 bits each, rows from the top.
    pub pixels: Vec<u8>,
}

/// What was read of a kind: nothing where the system has no such, and where
/// reading it `failed`.
fn there<T>(read: Result<T, Error>, failed: &mut Option<Error>) -> Option<T> {
    match read {
        Ok(read) => return Some(read),
        Err(Error::ContentNotAvailable | Error::ConversionFailure) => {}
        Err(error) => *failed = Some(error),
    }
    None
}

impl Copied {
    /// What there is of each kind. A picture is large and slow to read, and
    /// none where there is text of it or a file. One kind that the program
    /// it comes from gives wrongly, as `xclip` does, takes none of the
    /// others away. Marked-up text that fails is none: arboard says no more
    /// of it where Windows has none.
    pub fn found<'a>(
        text: Result<String, Error>,
        html: Result<String, Error>,
        files: Result<Vec<PathBuf>, Error>,
        picture: impl FnOnce() -> Result<ImageData<'a>, Error>,
    ) -> Result<Copied, Error> {
        let mut failed = None;
        let fits = |text: &String| !text.is_empty() && text.len() <= TEXT_MOST;
        let mut copied = Copied {
            text: there(text, &mut failed).filter(fits),
            html: html.ok().filter(fits),
            files: there(files, &mut failed).unwrap_or_default(),
            picture: None,
        };
        copied.files.truncate(FILES_MOST);
        if cfg!(windows) {
            // Lines end there as they do in no field of DukUI's.
            copied.text = copied.text.map(|text| text.replace("\r\n", "\n"));
        }
        if copied == Copied::default() {
            let picture = there(picture(), &mut failed);
            copied.picture =
                picture.filter(|image| image.bytes.len() <= PICTURE_MOST).map(|image| Picture {
                    width: image.width,
                    height: image.height,
                    pixels: image.bytes.into_owned(),
                });
        }
        match failed {
            Some(error) if copied == Copied::default() => Err(error),
            _ => Ok(copied),
        }
    }

    /// What of an app's offer the system can be given.
    pub fn of(offer: &Offer) -> Copied {
        let text = |mime: &str| String::from_utf8(offer.bytes(mime)?.get().to_vec()).ok();
        Copied {
            files: text(FILES).map_or_else(Vec::new, |list| files::files_of(&list)),
            html: text(HTML),
            text: PLAIN.iter().find_map(|mime| text(mime)),
            picture: offer.bytes(PNG).and_then(|bytes| Picture::from_png(&bytes.get())),
        }
    }

    /// What the app is told.
    pub fn offer(&self) -> Offer {
        let mut contents = Vec::new();
        let mut add = |mime: &str, bytes: Vec<u8>| {
            contents.push(Content { mime: mime.to_owned(), bytes: bytes.into() });
        };
        if !self.files.is_empty() {
            add(FILES, files::listed(&self.files).into_bytes());
        }
        if let Some(html) = &self.html {
            add(HTML, html.clone().into_bytes());
        }
        if let Some(text) = &self.text {
            PLAIN.iter().for_each(|mime| add(mime, text.clone().into_bytes()));
        }
        if let Some(png) = self.picture.as_ref().and_then(Picture::png) {
            add(PNG, png);
        }
        Offer { contents, sensitive: false }
    }

    /// A number that is another for anything else that is copied.
    pub fn in_short(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }
}

impl Picture {
    fn from_png(png: &[u8]) -> Option<Picture> {
        let image = Image::decode(png).ok()?;
        let mut pixels = image.drawn_pixels().to_vec();
        for [colors @ .., cover] in pixels.as_chunks_mut::<4>().0 {
            let cover = u16::from(*cover);
            for color in colors {
                // The renderer's colors are multiplied by what they cover.
                let straight = (u16::from(*color) * 255 + cover / 2).checked_div(cover);
                *color = straight.map_or(0, |color| u8::try_from(color).unwrap_or(u8::MAX));
            }
        }
        let fits = pixels.len() <= PICTURE_MOST;
        let (width, height) = (image.width().into(), image.height().into());
        fits.then_some(Picture { width, height, pixels })
    }

    fn png(&self) -> Option<Vec<u8>> {
        let (width, height) = (u16::try_from(self.width).ok()?, u16::try_from(self.height).ok()?);
        let image = Image::new(width, height, self.pixels.clone(), Alpha::Straight).ok()?;
        image.encode(ImageKind::Png).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(contents: &[(&str, &[u8])]) -> Offer {
        let content = |(mime, bytes): &(&str, &[u8])| Content {
            mime: (*mime).into(),
            bytes: (*bytes).into(),
        };
        Offer { contents: contents.iter().map(content).collect(), sensitive: false }
    }

    #[test]
    fn a_kind_that_cannot_be_read_takes_no_other_away() {
        let wrong = || Error::Unknown { description: "another type came".into() };
        let none = || Err(Error::ContentNotAvailable);
        let text = Copied { text: Some("flour".into()), ..Copied::default() };
        let read = Copied::found(Ok("flour".into()), Err(wrong()), Err(wrong()), none);
        assert_eq!(read.unwrap(), text);
        let nothing = Copied::found(Err(wrong()), Err(wrong()), Ok(vec![]), none);
        assert!(matches!(nothing, Err(Error::Unknown { .. })), "it is read again the next time");
        let empty = Copied::found(Ok(String::new()), Err(wrong()), Ok(vec![]), none);
        assert_eq!(empty.unwrap(), Copied::default(), "Windows fails so where it has no HTML");
    }

    #[test]
    fn a_picture_is_read_only_where_there_is_nothing_else() {
        let image = || Ok(ImageData { width: 1, height: 1, bytes: vec![9; 4].into() });
        let none = || Err(Error::ContentNotAvailable);
        let read = Copied::found(none(), Err(Error::ContentNotAvailable), Ok(vec![]), image);
        assert_eq!(read.unwrap().picture.unwrap().pixels, [9; 4]);
        let read = Copied::found(Ok("flour".into()), none(), Ok(vec![]), || panic!("it is slow"));
        assert_eq!(read.unwrap().picture, None);
    }

    #[test]
    fn what_was_copied_is_offered_in_dukui_s_kinds() {
        // An address names a whole path, and Windows' begin with a drive.
        let (file, address) = if cfg!(windows) {
            (r"C:\a b", &b"file://C%3A%5Ca%20b\r\n"[..])
        } else {
            ("/tmp/a b", &b"file:///tmp/a%20b\r\n"[..])
        };
        let copied = Copied {
            files: vec![file.into()],
            html: Some("<b>a</b>".into()),
            text: Some("a".into()),
            picture: None,
        };
        let told = copied.offer();
        let kinds = ["text/uri-list", "text/html", "text/plain;charset=utf-8", "text/plain"];
        assert_eq!(told.kinds(), kinds);
        assert_eq!(told.bytes(FILES), Some(address.to_vec().into()));
        assert_eq!(Copied::of(&told), copied, "and is the same on its way back");
        assert_eq!(Copied::default().offer(), Offer::default());
    }

    #[test]
    fn a_picture_is_a_png_for_the_app_and_pixels_for_the_system() {
        // A color that covers a part keeps its value.
        let pixels = vec![200, 100, 50, 255, 10, 20, 30, 0, 255, 0, 0, 128, 0, 0, 0, 255];
        let picture = Picture { width: 2, height: 2, pixels };
        let copied = Copied { picture: Some(picture), ..Copied::default() };
        let told = copied.offer();
        assert_eq!(told.kinds(), [PNG]);
        let back = Copied::of(&told).picture.unwrap();
        assert_eq!((back.width, back.height), (2, 2));
        assert_eq!(back.pixels[..4], [200, 100, 50, 255]);
        assert_eq!(back.pixels[4..8], [0; 4], "what covers nothing has no color");
        assert_eq!(back.pixels[8..], [255, 0, 0, 128, 0, 0, 0, 255]);
        assert!(Copied::of(&offer(&[(PNG, b"no picture")])).picture.is_none());
    }

    #[test]
    fn text_that_is_none_is_not_given_to_the_system() {
        let copied = Copied::of(&offer(&[("text/plain", b"\xff"), ("x/y", b"z")]));
        assert_eq!(copied, Copied::default());
        let copied = Copied::of(&offer(&[("text/plain", b"a")]));
        assert_eq!(copied.text.as_deref(), Some("a"));
    }

    #[test]
    fn anything_else_that_is_copied_is_another_in_short() {
        let text = |text: &str| Copied { text: Some(text.into()), ..Copied::default() }.in_short();
        assert_eq!(text("a"), text("a"));
        assert_ne!(text("a"), text("b"));
        assert_ne!(text(""), Copied::default().in_short());
    }

    #[test]
    fn what_is_too_long_or_too_large_is_none() {
        let none = || Err(Error::ContentNotAvailable);
        let long = "a".repeat(TEXT_MOST + 1);
        let read = Copied::found(Ok(long.clone()), Ok(long), Ok(vec![]), none);
        assert_eq!(read.unwrap(), Copied::default());
        let list = vec![PathBuf::from("/a"); FILES_MOST + 1];
        let none = || Err(Error::ContentNotAvailable);
        let read = Copied::found(none(), none(), Ok(list), || panic!("there are files"));
        assert_eq!(read.unwrap().files.len(), FILES_MOST);
        let bytes = vec![0; PICTURE_MOST + 4].into();
        let image = ImageData { width: PICTURE_MOST / 4 + 1, height: 1, bytes };
        let read = Copied::found(none(), none(), Ok(vec![]), || Ok(image));
        assert_eq!(read.unwrap().picture, None);
    }
}
