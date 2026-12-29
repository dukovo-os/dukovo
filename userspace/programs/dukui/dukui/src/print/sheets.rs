// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the pages of a job go onto sheets: which of them, how many on one,
//! and each page's number at its foot. The PDF and the preview in the
//! sheet of Print are made from the same [`Printing`], so they look alike.

use std::ops::{Range, RangeInclusive};

use dukui_pdf::{About, Document, Page, Placed, SCALE};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size, Transform, Vector};
use dukui_render::image::{Alpha, Image};
use dukui_render::paper::Tag;
use dukui_render::scene::Scene;
use dukui_text::{Direction, Options, TextAlign, TextStyle};

use super::paper::Paper;
use super::{PrintJob, view};
use crate::format;
use crate::pdf::Error;
use crate::render::Painter;
use crate::render::picture::drawn;

/// The size of a page's number, in points.
const NUMBER: f32 = 9.0;

/// The gray of a page's number, which stays behind the text.
const NUMBER_INK: Color = Color::rgb8(0x6a, 0x76, 0x86);

/// The narrowest margin that a page's number fits into, in points.
pub(crate) const NUMBER_MARGIN: f64 = 20.0;

/// What is left free around the pages where a sheet has several, in points.
const BETWEEN: f64 = 18.0;

/// What a PDF being written does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// The next sheet.
    Sheet,
    /// It ends with the sheets it has.
    End,
    /// It ends, and nothing comes of it.
    Nothing,
}

/// A job's pages as they go onto sheets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Printing {
    pub(crate) paper: Paper,
    /// The pages printed, counted from 1, in the order they are; none is all.
    pub(crate) pages: Option<Vec<RangeInclusive<usize>>>,
    /// How many pages a sheet has: 1, 2 or 4.
    pub(crate) on_a_sheet: usize,
}

impl Printing {
    /// Every page of a job, one on a sheet of `paper`.
    pub(crate) fn whole(paper: Paper) -> Printing {
        Printing { paper, pages: None, on_a_sheet: 1 }
    }

    /// The pages printed of a job that has `count`, counted from 0.
    fn chosen(&self, count: usize) -> impl Iterator<Item = Range<usize>> + '_ {
        let all = self.pages.is_none().then_some(0..count);
        let some = self.pages.iter().flatten().map(move |pages| {
            let first = pages.start().saturating_sub(1).min(count);
            first..(*pages.end()).clamp(first, count)
        });
        all.into_iter().chain(some)
    }

    /// How many sheets that takes.
    pub(crate) fn sheets(&self, count: usize) -> usize {
        self.chosen(count).map(|pages| pages.len()).sum::<usize>().div_ceil(self.on_a_sheet)
    }

    /// The pages on the sheet `sheet`, counted from 0.
    pub(crate) fn on_sheet(&self, sheet: usize, count: usize) -> Vec<usize> {
        let mut before = sheet * self.on_a_sheet;
        let mut on_it = Vec::with_capacity(self.on_a_sheet);
        for pages in self.chosen(count) {
            if before >= pages.len() {
                before -= pages.len();
                continue;
            }
            let left = self.on_a_sheet - on_it.len();
            on_it.extend(pages.skip(before).take(left));
            before = 0;
        }
        on_it
    }

    /// A sheet's size in points. Two pages lie side by side on a sheet that
    /// is turned.
    pub(crate) fn sheet_size(&self) -> Size {
        let sheet = self.paper.sheet();
        if self.on_a_sheet == 2 { Size::new(sheet.height, sheet.width) } else { sheet }
    }

    /// Where the page `index` of a sheet goes, and how large it is there.
    fn place(&self, index: usize) -> (Point, f64) {
        if self.on_a_sheet == 1 {
            return (Point::new(0.0, 0.0), 1.0);
        }
        let (across, down) = if self.on_a_sheet == 2 { (2, 1) } else { (2, 2) };
        let (page, sheet) = (self.paper.sheet(), self.sheet_size());
        let room =
            |length: f64, count: usize| (length - BETWEEN * (count as f64 + 1.0)) / count as f64;
        let cell = Size::new(room(sheet.width, across), room(sheet.height, down));
        let scale = (cell.width / page.width).min(cell.height / page.height);
        let (mut column, row) = (index % across, index / across);
        if self.paper.kit().direction() == Direction::RightToLeft {
            column = across - 1 - column;
        }
        let at = |number: usize, cell: f64, page: f64| {
            BETWEEN + number as f64 * (cell + BETWEEN) + (cell - page * scale) / 2.0
        };
        let corner =
            Point::new(at(column, cell.width, page.width), at(row, cell.height, page.height));
        (corner, scale)
    }

    /// Draws the sheet that has `pages` into `painter`, in the sheet's
    /// points, as a preview shows it.
    pub(crate) fn preview(
        &self,
        job: &(impl PrintJob + ?Sized),
        pages: &[usize],
        painter: &mut Painter<'_>,
    ) {
        self.paper.kit().enter();
        let whole = Rect::new(Point::new(0.0, 0.0), self.paper.size());
        view::keeping(|| {
            for (index, page) in pages.iter().copied().enumerate() {
                let (at, scale) = self.place(index);
                let scale = scale * self.paper.scale();
                let to_place = Transform::translate(Vector::new(at.x, at.y));
                let onto = Transform::scale(scale).then(&to_place);
                painter.transform(onto, |painter| {
                    painter.clip(&whole, |painter| draw_page(job, page, painter, &self.paper));
                });
            }
        });
    }

    /// The picture of a sheet with `scale` pixels to a point, on which
    /// `preview` draws what is on it.
    pub(crate) fn picture(&self, scale: f64, preview: impl FnOnce(&mut Painter<'_>)) -> Image {
        let image = drawn(self.sheet_size(), scale, |painter| {
            painter.fill(&painter.visible(), Color::rgb8(255, 255, 255));
            preview(painter);
        });
        if self.paper.color() { image } else { in_gray(&image) }
    }

    /// Writes the job's pages as a PDF. `went` hears how many sheets are
    /// done of how many before each one, and says whether it goes on.
    pub(crate) fn write(
        &self,
        job: &(impl PrintJob + ?Sized),
        title: String,
        went: impl FnMut(usize, usize) -> Next,
    ) -> Result<Option<Vec<u8>>, Error> {
        view::keeping(|| {
            let file = self.write_pages(job, title, went)?;
            match view::missing().filter(|_| file.is_some()) {
                Some(picture) => Err(Error::picture(picture)),
                None => Ok(file),
            }
        })
    }

    fn write_pages(
        &self,
        job: &(impl PrintJob + ?Sized),
        title: String,
        mut went: impl FnMut(usize, usize) -> Next,
    ) -> Result<Option<Vec<u8>>, Error> {
        let kit = self.paper.kit();
        kit.enter();
        let count = job.pages(&self.paper);
        if count == 0 {
            return Err(Error::nothing_to_print());
        }
        let sheets = self.sheets(count);
        if sheets == 0 {
            return Err(Error::past_the_end(count));
        }
        let first = self.on_sheet(0, count).first().copied().unwrap_or(0);
        let paper = self.paper.clone().written(first, &title);
        let mut document = Document::new(About {
            title,
            language: kit.language().unwrap_or_else(|| "en-US".to_owned()),
            right_to_left: kit.direction() == Direction::RightToLeft,
            made_at: None,
        });
        for sheet in 0..sheets {
            match went(sheet, sheets) {
                Next::Sheet => {}
                Next::End => break,
                Next::Nothing => return Ok(None),
            }
            let on_it = self.on_sheet(sheet, count);
            let scenes: Vec<Scene> = on_it.iter().map(|page| record(job, *page, &paper)).collect();
            let placed: Vec<Placed<'_>> = scenes
                .iter()
                .enumerate()
                .map(|(index, scene)| {
                    let (at, scale) = self.place(index);
                    let scale = scale * self.paper.scale();
                    Placed { scene, size: self.paper.size(), at, scale }
                })
                .collect();
            document.page(&Page {
                size: self.sheet_size(),
                gray: !self.paper.color(),
                scenes: &placed,
            })?;
        }
        Ok(Some(document.finish()?))
    }
}

/// The page `page` as a scene that keeps its text and tags.
fn record(job: &(impl PrintJob + ?Sized), page: usize, paper: &Paper) -> Scene {
    let mut scene = Scene::for_paper(SCALE);
    let whole = Rect::new(Point::new(0.0, 0.0), paper.size());
    draw_page(job, page, &mut Painter::new(&mut scene, whole), paper);
    scene
}

/// `image`, which nothing shines through, in the grays that the PDF has.
fn in_gray(image: &Image) -> Image {
    let mut pixels = image.drawn_pixels().to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let gray = dukui_pdf::gray([pixel[0], pixel[1], pixel[2]]);
        pixel[..3].fill(gray);
    }
    Image::new(image.width(), image.height(), pixels, Alpha::Premultiplied)
        .unwrap_or_else(|_| image.clone())
}

/// Draws the page `page` of `job` with its number.
fn draw_page(
    job: &(impl PrintJob + ?Sized),
    page: usize,
    painter: &mut Painter<'_>,
    paper: &Paper,
) {
    job.draw(page, painter, paper);
    if !paper.numbers().unwrap_or_else(|| job.numbered()) || paper.margin() < NUMBER_MARGIN {
        return;
    }
    let kit = paper.kit();
    let options = Options {
        align: TextAlign::Center,
        direction: kit.direction(),
        language: kit.language(),
        ..Options::default()
    };
    let number = paper.words(&format::number(page as i64 + 1));
    let style = TextStyle::body().size(NUMBER);
    let sheet = paper.sheet();
    let laid = paper.lay_out(&number, &style, &options, Some(sheet.width));
    let top = sheet.height - (paper.margin() + laid.height()) / 2.0;
    // The number is as large on a page printed smaller.
    painter.transform(Transform::scale(1.0 / paper.scale()), |painter| {
        painter.tagged(Tag::PageNumber, None, |painter| {
            laid.draw(painter, Point::new(0.0, top), NUMBER_INK);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printing(on_a_sheet: usize) -> Printing {
        Printing { on_a_sheet, ..Printing::whole(Paper::LETTER) }
    }

    #[test]
    fn the_pages_chosen_are_held_to_those_there_are() {
        let of = |pages: Option<&[(usize, usize)]>, count| -> Vec<usize> {
            let pages = pages.map(|some| some.iter().map(|(from, to)| *from..=*to).collect());
            let printing = Printing { pages, ..printing(1) };
            (0..printing.sheets(count)).flat_map(|sheet| printing.on_sheet(sheet, count)).collect()
        };
        assert_eq!(of(None, 3), [0, 1, 2]);
        assert_eq!(of(Some(&[(2, 3)]), 5), [1, 2]);
        assert_eq!(of(Some(&[(4, 99)]), 5), [3, 4]);
        assert!(of(Some(&[(9, 99)]), 5).is_empty());
        assert_eq!(of(Some(&[(5, 5), (1, 2)]), 5), [4, 0, 1]);
    }

    #[test]
    fn several_pages_share_a_sheet_and_the_last_may_have_fewer() {
        assert_eq!(printing(2).sheets(5), 3);
        assert_eq!(printing(2).on_sheet(2, 5), [4]);
        assert_eq!(printing(4).on_sheet(1, 5), [4]);
    }

    #[test]
    fn two_pages_lie_side_by_side_on_a_turned_sheet() {
        let two = printing(2);
        assert_eq!(two.sheet_size(), Size::new(792.0, 612.0));
        let ((first, scale), (second, _)) = (two.place(0), two.place(1));
        assert_eq!(first.y, second.y);
        assert!(first.x + 612.0 * scale < second.x);
        assert!(second.x + 612.0 * scale < 792.0);
    }
}
