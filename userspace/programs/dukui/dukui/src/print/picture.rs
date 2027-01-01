// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `print::Picture`: one picture on one page.
//!
//! The file is read and decoded where the page is drawn, on the CPU pool:
//! at the resolution of a printer for a PDF, and only as finely as it shows
//! for a preview, which a photograph's page is drawn for first.

use std::cell::RefCell;
use std::f64::consts::FRAC_PI_2;
use std::fmt;

use dukui_render::geometry::{Point, Rect, Size, Transform, Vector};
use dukui_render::image::{Header, Image, probe};
use dukui_render::paper::Tag;
use dukui_render::stroke::StrokeStyle;
use dukui_text::TextStyle;
use dukui_tokens::Token;

use super::PrintJob;
use super::kit::Kit;
use super::paper::Paper;
use crate::controls::Fit;
use crate::image::pictures::{Reader, asset_reader};
use crate::image::{Failure, ImageFailure, ImageSource, Source};
use crate::render::Painter;
use crate::text::{Reason, Text};

/// The resolution a picture is printed at, in pixels an inch.
const PRINTED: f64 = 300.0;

/// Prints a picture, as large as the page has room for inside its margins.
/// A wide picture on an upright page is turned on its side when it comes out
/// larger that way.
///
/// ```no_run
/// use dukui::prelude::*;
/// use dukui::print;
///
/// # enum ViewerCommand { Printed(print::PrintOutcome) }
/// # fn job(file: &FileRef) -> print::Picture {
/// print::Picture::new(ImageSource::file(file)).name(Text::data("Lake"))
/// # }
/// ```
pub struct Picture {
    name: Text,
    description: Option<Text>,
    fit: Fit,
    held: RefCell<Held>,
}

/// The picture as far as it was read.
enum Held {
    /// Nothing was read.
    Unread(Reader),
    /// The file, with the picture last decoded from it and the size it was
    /// decoded for.
    File { bytes: Vec<u8>, header: Header, decoded: Option<((u16, u16), Image)> },
    /// Pixels the app holds.
    Pixels(Image),
    /// It cannot be shown.
    Failed(Failure),
}

impl Picture {
    /// Prints the picture of `source`: a file, one of the app's own, or an
    /// [`Image`] it holds. Nothing is read until a page is drawn.
    #[must_use]
    pub fn new(source: impl Into<ImageSource>) -> Picture {
        let held = match source.into().source() {
            Source::Held(image) => Held::Pixels(image.clone()),
            Source::Asset(name) => {
                Held::Unread(asset_reader(Kit::current().look().bundle.clone(), name.clone()))
            }
            Source::Loaded(load) => Held::Unread(load.reader()),
            Source::Drawn(_) | Source::Web(_) => {
                Held::Unread(Box::new(|| Err(Failure::Unreadable)))
            }
        };
        Picture {
            name: Text::data(""),
            description: None,
            fit: Fit::default(),
            held: RefCell::new(held),
        }
    }

    /// The name the PDF has as its title, in place of the window's title.
    #[must_use]
    pub fn name(mut self, name: impl Into<Text>) -> Picture {
        self.name = name.into();
        self
    }

    /// What the picture shows, in words, for a person who has the PDF read
    /// aloud. Without it the job's name is read, and without a name the title
    /// of the PDF.
    #[must_use]
    pub fn description(mut self, description: impl Into<Text>) -> Picture {
        self.description = Some(description.into());
        self
    }

    /// How the picture fills the page: [`Fit::Cover`] leaves none of the
    /// printable area free and cuts off what does not fit.
    #[must_use]
    pub fn fit(mut self, fit: Fit) -> Picture {
        self.fit = fit;
        self
    }
}

impl Held {
    /// The picture's own size, in its pixels, once its file is read.
    fn size(&mut self) -> Result<Size, Failure> {
        if let Held::Unread(_) = self {
            let Held::Unread(read) = std::mem::replace(self, Held::Failed(Failure::Unreadable))
            else {
                return Err(Failure::Unreadable);
            };
            *self = Held::read(read);
        }
        match self {
            Held::File { header, .. } => {
                Ok(Size::new(f64::from(header.width()), f64::from(header.height())))
            }
            Held::Pixels(image) => {
                Ok(Size::new(f64::from(image.width()), f64::from(image.height())))
            }
            Held::Failed(failure) => Err(*failure),
            Held::Unread(_) => Err(Failure::Unreadable),
        }
    }

    fn read(read: Reader) -> Held {
        let header = |bytes: Vec<u8>| match probe(&bytes) {
            Ok(header) => Held::File { bytes, header, decoded: None },
            Err(error) => Held::Failed(Failure::Image(error)),
        };
        read().map_or_else(Held::Failed, header)
    }

    /// The picture at no more than `pixels`, as far as its file has them.
    fn image(&mut self, pixels: (u16, u16)) -> Result<Image, Failure> {
        match self {
            Held::File { bytes, decoded, .. } => {
                if let Some((of, image)) = decoded
                    && *of == pixels
                {
                    return Ok(image.clone());
                }
                let image =
                    Image::decode_within(bytes, pixels.0, pixels.1).map_err(Failure::Image)?;
                *decoded = Some((pixels, image.clone()));
                Ok(image)
            }
            Held::Pixels(image) => Ok(image.clone()),
            Held::Failed(failure) => Err(*failure),
            Held::Unread(_) => Err(Failure::Unreadable),
        }
    }
}

/// Where a picture of the size `own` lies in `area` as `fit` says.
fn placed(own: Size, area: Rect, fit: Fit) -> Rect {
    let (across, down) = (area.width() / own.width, area.height() / own.height);
    let size = match fit {
        Fit::Fill => area.size,
        Fit::Cover => scaled(own, across.max(down)),
        _ => scaled(own, across.min(down)),
    };
    let corner =
        Point::new(area.center().x - size.width / 2.0, area.center().y - size.height / 2.0);
    Rect::new(corner, size)
}

fn scaled(size: Size, scale: f64) -> Size {
    Size::new(size.width * scale, size.height * scale)
}

/// The pixels that `points` take at `resolution` pixels a point.
fn pixels(points: f64, resolution: f64) -> u16 {
    // A cast of a float saturates, so a side past the limit is the limit.
    (points * resolution).ceil().max(1.0) as u16
}

impl PrintJob for Picture {
    fn name(&self) -> Text {
        self.name.clone()
    }

    fn pages(&self, _paper: &Paper) -> usize {
        1
    }

    fn draw(&self, _page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        let area = paper.printable();
        let mut held = self.held.borrow_mut();
        let own = match held.size() {
            Ok(own) if own.width > 0.0 && own.height > 0.0 => own,
            Ok(_) => return,
            Err(failure) => return draw_failure(failure, painter, paper),
        };
        // On its side, the page is as wide as it was high.
        let turned = (own.width > own.height) != (area.width() > area.height())
            && own.width != own.height
            && self.fit != Fit::Fill;
        let on_page = if turned {
            let center = area.center();
            let size = Size::new(area.height(), area.width());
            let corner = Point::new(center.x - size.width / 2.0, center.y - size.height / 2.0);
            Rect::new(corner, size)
        } else {
            area
        };
        let place = placed(own, on_page, self.fit);
        let resolution = if painter.for_paper() {
            PRINTED / super::paper::INCH * paper.scale()
        } else {
            painter.scale()
        };
        let wanted = (pixels(place.width(), resolution), pixels(place.height(), resolution));
        let image = match held.image(wanted) {
            Ok(image) => image,
            Err(failure) => return draw_failure(failure, painter, paper),
        };
        let words = self.description.as_ref().unwrap_or(&self.name);
        let draw = |painter: &mut Painter<'_>| painter.image(&image, place);
        let mut words = paper.words(words);
        if words.is_empty() {
            paper.title().clone_into(&mut words);
        }
        painter.tagged(Tag::Figure(words.into()), Some(0), |painter| {
            painter.clip(&area, |painter| {
                if turned {
                    let center = area.center();
                    let turn = Transform::translate(Vector::new(-center.x, -center.y))
                        .then(&Transform::rotate(FRAC_PI_2))
                        .then(&Transform::translate(Vector::new(center.x, center.y)));
                    painter.transform(turn, draw);
                } else {
                    draw(painter);
                }
            });
        });
    }
}

/// Draws in the picture's place why it is missing, which a page left empty
/// would not say.
fn draw_failure(failure: Failure, painter: &mut Painter<'_>, paper: &Paper) {
    let area = paper.printable();
    let reason = ImageFailure::new(ImageSource::asset(""), failure).reason();
    let width = area.width() / 2.0;
    let words = paper.layout_text(&paper.words(&reason), &TextStyle::body(), Some(width));
    let frame = Rect::new(area.origin, Size::new(area.width(), words.height() * 3.0));
    painter.stroke(&frame, paper.ink(Token::Muted), &StrokeStyle::new(0.5));
    painter.tagged(Tag::Paragraph, None, |painter| {
        let at = Point::new(area.left() + words.height(), area.top() + words.height());
        words.draw(painter, at, paper.ink(Token::Text));
    });
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Picture").field("name", &self.name).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use dukui_pdf::read::Pdf;
    use dukui_render::image::Alpha;

    use super::*;
    use crate::print::{Next, Printing};

    #[test]
    fn a_picture_without_words_of_its_own_is_read_as_the_document_is_called() {
        let image = Image::new(1, 1, vec![255; 4], Alpha::Premultiplied).expect("one pixel");
        let printing = Printing::whole(Paper::LETTER.supplied());
        let job = Picture::new(image);
        let file = printing.write(&job, "Lake trip".to_owned(), |_, _| Next::Sheet);
        let tree = Pdf::read(&file.expect("it is written").expect("it is whole")).tree();
        assert!(tree.contains("[Lake trip]"), "{tree}");
    }

    #[test]
    fn a_picture_is_as_large_as_its_page_lets_it_be() {
        let area = Rect::new(Point::new(10.0, 10.0), Size::new(100.0, 200.0));
        let wide = Size::new(400.0, 200.0);
        assert_eq!(placed(wide, area, Fit::Contain).size, Size::new(100.0, 50.0));
        assert_eq!(placed(wide, area, Fit::Cover).size, Size::new(400.0, 200.0));
        assert_eq!(placed(wide, area, Fit::Fill), area);
        assert_eq!(placed(wide, area, Fit::Cover).center(), area.center());
    }
}
