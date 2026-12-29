// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! PDF files, written from the scenes a print job draws (section 20.8 of
//! the DukUI design).
//!
//! A page is a [`Scene`] made with [`Scene::for_paper`], in points, 72 to
//! an inch. What it draws stays what it is: outlines are outlines, and
//! text is text in the font it was laid out with, cut down to the glyphs
//! the document uses at the variation it uses them in, with the letters
//! they stand for, so that the file can be searched and copied from. Only a
//! shadow and a blur, which PDF has no word for, are pictures.
//!
//! The parts a job told what they are ([`dukui_render::paper::Tag`]) make
//! the document's tree of headings, paragraphs, lists and tables, which a
//! screen reader goes by. Text that nobody told of is a paragraph, and
//! anything else that nobody told of decorates the page and is not read.
//!
//! The same pages give the same bytes, on every computer: the file says a
//! time only when it is given one.
//!
//! Neighbors: `dukui::print` draws the pages and `dukui::pdf` is the way an
//! app asks for a file. The tests read what was written with [`read`].

#![forbid(unsafe_code)]

mod draw;
mod font;
mod ink;
#[cfg(feature = "testing")]
pub mod read;
mod tags;
#[cfg(test)]
mod tests;

use std::fmt;
use std::panic::{self, AssertUnwindSafe};

use dukui_render::geometry::{Point, Size};
use dukui_render::scene::Scene;
use krilla::SerializeSettings;
use krilla::configure::Configuration;
use krilla::error::KrillaError;
use krilla::metadata::{DateTime, Metadata, TextDirection};
use krilla::page::PageSettings;

use crate::font::Fonts;
use crate::ink::Pictures;
use crate::tags::Tags;

/// The device pixels a point is in the scenes of pages: 300 an inch, which
/// what a job rounds to whole pixels comes out sharp at.
pub const SCALE: f64 = 300.0 / 72.0;

/// The pixels an inch of what a page holds as a picture: its shadows and
/// its blurs, whose edges are soft.
const SOFT: f64 = 150.0;

/// The page of the most units a side that PDF readers take, in points: 200
/// inches.
const LARGEST_PAGE: f64 = 14_400.0;

/// The gray of a page in gray that stands for the sRGB `color`: how light it
/// looks by the luma of video, whose weights printers' own drivers use. A
/// preview of such a page shows the same.
#[must_use]
pub fn gray([red, green, blue]: [u8; 3]) -> u8 {
    let sum = 299 * u32::from(red) + 587 * u32::from(green) + 114 * u32::from(blue);
    // Of three bytes weighted to 1000 in all, so a byte again.
    ((sum + 500) / 1000) as u8
}

/// What a document says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// Its title, which a reader shows on its window.
    pub title: String,
    /// The language it is in, as a BCP 47 tag, by which it is read aloud.
    pub language: String,
    /// Whether it is read from right to left.
    pub right_to_left: bool,
    /// When it was made, in UTC.
    pub made_at: Option<MadeAt>,
}

/// A moment, in UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MadeAt {
    /// The year.
    pub year: u16,
    /// The month, 1 to 12.
    pub month: u8,
    /// The day, 1 to 31.
    pub day: u8,
    /// The hour, 0 to 23.
    pub hour: u8,
    /// The minute.
    pub minute: u8,
    /// The second.
    pub second: u8,
}

/// A sheet of paper and what is on it.
#[derive(Clone, Debug)]
pub struct Page<'a> {
    /// How large it is, in points.
    pub size: Size,
    /// Whether every color comes out as a gray.
    pub gray: bool,
    /// The scenes on it, the first undermost.
    pub scenes: &'a [Placed<'a>],
}

/// A scene and where on a sheet it goes.
#[derive(Clone, Copy, Debug)]
pub struct Placed<'a> {
    /// The scene, of [`Scene::for_paper`].
    pub scene: &'a Scene,
    /// How large its page is, in its own points: nothing shows beyond.
    pub size: Size,
    /// Where its top left corner is on the sheet.
    pub at: Point,
    /// How large it shows: 1.0 is as it was drawn.
    pub scale: f64,
}

/// Why a file could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// A page has no size, or one no reader takes.
    Size,
    /// The file could not be put together, and why.
    File(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size => f.write_str("a page of this size cannot be written to a PDF"),
            Self::File(why) => write!(f, "the PDF could not be put together: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A PDF being written, page by page.
///
/// ```
/// use dukui_pdf::{About, Document, Page, Placed, SCALE};
/// use dukui_render::color::Color;
/// use dukui_render::geometry::{Point, Rect, Size};
/// use dukui_render::painter::Painter;
/// use dukui_render::scene::Scene;
///
/// let size = Size::new(612.0, 792.0);
/// let page = Rect::new(Point::new(0.0, 0.0), size);
/// let mut scene = Scene::for_paper(SCALE);
/// Painter::new(&mut scene, page).fill(&page.inset(72.0), Color::hex("#336699"));
///
/// let mut document = Document::new(About { title: "A blue page".into(), ..About::default() });
/// let placed = Placed { scene: &scene, size, at: Point::new(0.0, 0.0), scale: 1.0 };
/// document.page(&Page { size, gray: false, scenes: &[placed] })?;
/// assert!(document.finish()?.starts_with(b"%PDF-"));
/// # Ok::<(), dukui_pdf::Error>(())
/// ```
pub struct Document {
    inner: krilla::Document,
    language: String,
    fonts: Fonts,
    pictures: Pictures,
    tags: Tags,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document").field("language", &self.language).finish_non_exhaustive()
    }
}

impl Document {
    /// A document with no pages.
    #[must_use]
    pub fn new(about: About) -> Document {
        Document::configured(about, Configuration::default())
    }

    /// As [`new`](Self::new), held to the rules of `configuration`, which the
    /// tests hold it to.
    pub(crate) fn configured(about: About, configuration: Configuration) -> Document {
        let settings = SerializeSettings { configuration, ..SerializeSettings::default() };
        let mut inner = krilla::Document::new_with(settings);
        let direction = if about.right_to_left {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        };
        let mut metadata = Metadata::new()
            .title(about.title)
            .creator("DukUI".to_owned())
            .text_direction(direction);
        if !about.language.is_empty() {
            metadata = metadata.language(about.language.clone());
        }
        if let Some(at) = about.made_at {
            let made_at = DateTime::new(at.year).month(at.month).day(at.day);
            let made_at = made_at.hour(at.hour).minute(at.minute).second(at.second);
            metadata = metadata.creation_date(made_at.utc_offset_hour(0).utc_offset_minute(0));
        }
        inner.set_metadata(metadata);
        Document {
            inner,
            language: about.language,
            fonts: Fonts::default(),
            pictures: Pictures::default(),
            tags: Tags::default(),
        }
    }

    /// Adds `page` after the pages it has.
    ///
    /// # Errors
    ///
    /// [`Error::Size`] for a page of no size, or of more than 200 inches a
    /// side, and [`Error::File`] for one with a broken font. The document is
    /// of no use then.
    pub fn page(&mut self, page: &Page<'_>) -> Result<(), Error> {
        let sides = [page.size.width, page.size.height];
        if !sides.iter().all(|side| *side > 0.0 && *side <= LARGEST_PAGE) {
            return Err(Error::Size);
        }
        let settings =
            PageSettings::from_wh(sides[0] as f32, sides[1] as f32).ok_or(Error::Size)?;
        unless_it_panics(|| {
            let mut sheet = self.inner.start_page_with(settings);
            let mut surface = sheet.surface();
            self.pictures.set_gray(page.gray);
            for placed in page.scenes {
                draw::scene(
                    &mut surface,
                    &mut draw::Kept {
                        fonts: &mut self.fonts,
                        pictures: &mut self.pictures,
                        tags: &mut self.tags,
                    },
                    placed,
                    page.gray,
                );
            }
            surface.finish();
            sheet.finish();
            self.tags.next_page();
            Ok(())
        })
    }

    /// The file's bytes.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a font cannot be cut down, or a font or a
    /// picture is broken.
    pub fn finish(mut self) -> Result<Vec<u8>, Error> {
        if let Some(outline) = self.tags.outline() {
            self.inner.set_outline(outline);
        }
        let language = (!self.language.is_empty()).then_some(self.language);
        self.inner.set_tag_tree(self.tags.tree(language));
        unless_it_panics(|| {
            self.inner.finish().map_err(|error| {
                Error::File(match error {
                    KrillaError::Validation(broken) => format!("it breaks the rules {broken:?}"),
                    error => error.to_string(),
                })
            })
        })
    }
}

/// What `work` gives, or an error where krilla panics in it, as it does for
/// some fonts whose tables make no sense: a glyph scaled to nothing, for one.
fn unless_it_panics<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    let damaged = |_| Err(Error::File("a font or a picture in it is damaged".to_owned()));
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(damaged)
}
