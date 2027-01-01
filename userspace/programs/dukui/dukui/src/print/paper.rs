// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The paper a job is printed on, and the text laid out for it.
//!
//! A job measures and draws in points, 72 to the inch, from the page's top
//! left corner. A person who prints smaller has more room on the same sheet:
//! [`Paper::size`] and [`Paper::printable`] grow by as much as the points
//! shrink, so a job never reads [`Paper::scale`] to find its place.

use std::any::TypeId;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Direction, Laid, Options, TextStyle};
use dukui_tokens::{Resolved, Token};
use unic_langid::LanguageIdentifier;

use super::kit::Kit;
use crate::document::Chosen;
use crate::i18n::pieces;
use crate::render::Painter;
use crate::text::Text;
use crate::window_tree::paint;
use crate::{Shared, context};

/// The points in an inch.
pub(crate) const INCH: f64 = 72.0;

/// The margin of a page unless the person or the app says another, in
/// points.
pub(crate) const USUAL_MARGIN: f64 = INCH;

/// The smallest and the largest scale a page is printed at.
const SCALES: std::ops::RangeInclusive<f64> = 0.1..=4.0;

/// The regions whose paper is Letter (the CLDR's `paperSize`); everywhere
/// else it is A4.
const LETTER_REGIONS: [&str; 15] =
    ["BZ", "CA", "CL", "CO", "CR", "GT", "MX", "NI", "PA", "PH", "PR", "SV", "US", "VE", "VI"];

/// Which way a page is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// Higher than it is wide.
    #[default]
    Portrait,
    /// Wider than it is high.
    Landscape,
}

/// The paper a [`PrintJob`](super::PrintJob) counts and draws its pages on:
/// its size, its margins and what the person chose of them.
///
/// `Paper::default()` is the person's own paper with the system's margins.
///
/// ```
/// use dukui::print::{Orientation, Paper};
///
/// let paper = Paper::A4.landscape().margins(36.0);
/// assert_eq!(paper.orientation(), Orientation::Landscape);
/// assert_eq!(paper.printable().height(), paper.size().height - 72.0);
/// ```
#[derive(Clone)]
pub struct Paper {
    /// The sheet as it lies, in points.
    sheet: Size,
    margin: f64,
    color: bool,
    scale: f64,
    numbers: Option<bool>,
    kit: Option<Kit>,
    /// While a PDF is written, its first page and its title.
    first_page: usize,
    title: Option<Arc<str>>,
}

impl Paper {
    /// US Letter, 8.5 by 11 inches, upright, with margins of an inch.
    pub const LETTER: Paper = Paper::of(Size::new(612.0, 792.0));

    /// A4, 210 by 297 millimeters, upright, with margins of an inch.
    pub const A4: Paper = Paper::of(Size::new(595.28, 841.89));

    const fn of(sheet: Size) -> Paper {
        Paper {
            sheet,
            margin: USUAL_MARGIN,
            color: true,
            scale: 1.0,
            numbers: None,
            kit: None,
            first_page: 0,
            title: None,
        }
    }

    /// Paper of another size, in points, 72 to the inch. A side is held
    /// between 10 points and 200 inches, the largest page a PDF has.
    #[must_use]
    pub fn sized(width: f64, height: f64) -> Paper {
        let side = |side: f64| if side.is_nan() { INCH } else { side.clamp(10.0, 14_400.0) };
        Paper::of(Size::new(side(width), side(height)))
    }

    /// The same paper with its long side across.
    #[must_use]
    pub fn landscape(self) -> Paper {
        self.turned(Orientation::Landscape)
    }

    /// The same paper turned as `orientation` says.
    #[must_use]
    pub fn turned(mut self, orientation: Orientation) -> Paper {
        let (short, long) =
            (self.sheet.width.min(self.sheet.height), self.sheet.width.max(self.sheet.height));
        self.sheet = match orientation {
            Orientation::Portrait => Size::new(short, long),
            Orientation::Landscape => Size::new(long, short),
        };
        self
    }

    /// With `points` left free at each edge, 72 to the inch. More than a
    /// third of the paper's short side is held to that third.
    #[must_use]
    pub fn margins(mut self, points: f64) -> Paper {
        let most = self.sheet.width.min(self.sheet.height) / 3.0;
        self.margin = if points.is_nan() { USUAL_MARGIN } else { points.clamp(0.0, most) };
        self
    }

    /// With everything drawn `scale` times as large, 1 for its own size, and
    /// so with more or less room on the page.
    #[must_use]
    pub fn scaled(mut self, scale: f64) -> Paper {
        self.scale = if scale.is_nan() { 1.0 } else { scale.clamp(*SCALES.start(), *SCALES.end()) };
        self
    }

    /// With every color as a gray.
    #[must_use]
    pub fn in_gray(mut self) -> Paper {
        self.color = false;
        self
    }

    /// With or without the number of each page at its foot, whatever the job
    /// does by itself ([`PrintJob::numbered`](super::PrintJob::numbered)).
    #[must_use]
    pub fn page_numbers(mut self, shown: bool) -> Paper {
        self.numbers = Some(shown);
        self
    }

    /// The page's size in points, as large as the job sees it.
    #[must_use]
    pub fn size(&self) -> Size {
        Size::new(self.sheet.width / self.scale, self.sheet.height / self.scale)
    }

    /// The part of the page inside the margins, where a job draws.
    #[must_use]
    pub fn printable(&self) -> Rect {
        Rect::new(Point::new(0.0, 0.0), self.size()).inset(self.margin / self.scale)
    }

    /// Which way the page is turned. A square one stands upright.
    #[must_use]
    pub fn orientation(&self) -> Orientation {
        if self.sheet.width > self.sheet.height {
            Orientation::Landscape
        } else {
            Orientation::Portrait
        }
    }

    /// Whether colors are printed as colors, and not as grays.
    #[must_use]
    pub fn color(&self) -> bool {
        self.color
    }

    /// How large the job's points come out on the paper: 0.5 is half as
    /// large. The sizes this type gives take it into account already.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The color of `token` on paper, which is always light:
    /// `paper.ink(Token::Text)` for words.
    #[must_use]
    pub fn ink(&self, token: Token) -> Color {
        paint::color(Resolved::built_in_light().color(token))
    }

    /// `text` in the person's language.
    #[must_use]
    pub fn words(&self, text: &Text) -> String {
        self.kit().text(text)
    }

    /// `text` laid out in `style`, wrapped at `width` when there is one, for
    /// a job that measures its words before it draws them, as one does to
    /// find where a page ends.
    #[must_use]
    pub fn layout_text(&self, text: &str, style: &TextStyle, width: Option<f64>) -> PageText {
        let kit = self.kit();
        let options =
            Options { direction: kit.direction(), language: kit.language(), ..Options::default() };
        self.lay_out(text, style, &options, width)
    }

    /// `text` laid out as `options` say.
    pub(crate) fn lay_out(
        &self,
        text: &str,
        style: &TextStyle,
        options: &Options,
        width: Option<f64>,
    ) -> PageText {
        let width = width.filter(|width| width.is_finite() && *width >= 0.0);
        // Always at a page's own scale, so a preview breaks its lines where
        // the page does.
        let laid = self.kit().shaper().layout(text, style, options, width, dukui_pdf::SCALE);
        PageText { laid }
    }

    /// Whether the person's language reads from right to left.
    #[must_use]
    pub fn right_to_left(&self) -> bool {
        self.kit().direction() == Direction::RightToLeft
    }

    /// The size of the sheet in the printer, which the scale leaves as it is.
    pub(crate) fn sheet(&self) -> Size {
        self.sheet
    }

    /// The margin on the sheet, in points.
    pub(crate) fn margin(&self) -> f64 {
        self.margin
    }

    /// Whether pages show their numbers, if anyone said.
    pub(crate) fn numbers(&self) -> Option<bool> {
        self.numbers
    }

    /// The fonts and words its text is set in.
    pub(crate) fn kit(&self) -> Kit {
        self.kit.clone().unwrap_or_else(Kit::current)
    }

    /// The same paper for the pages of a PDF called `title`, of which the
    /// job's page `first_page` is written first.
    pub(super) fn written(mut self, first_page: usize, title: &str) -> Paper {
        self.first_page = first_page;
        self.title = Some(title.into());
        self
    }

    /// The first of the job's pages in what is written, or the job's first
    /// where nothing is.
    pub(super) fn first_page(&self) -> usize {
        self.first_page
    }

    /// The title of the PDF that is written, or nothing where none is.
    pub(super) fn title(&self) -> &str {
        self.title.as_deref().unwrap_or_default()
    }

    /// The same paper with a shaper of its own, for one of several threads
    /// that count lines: at a shared one they wait for each other.
    pub(crate) fn beside(&self) -> Paper {
        self.clone().with_kit(self.kit().apart())
    }

    /// The same paper with `kit`'s fonts and words, for threads that have
    /// none of their own.
    pub(crate) fn with_kit(mut self, kit: Kit) -> Paper {
        self.kit = Some(kit);
        self
    }

    /// With the fonts and words of this thread's app, unless it has some, to
    /// lay a whole job out on.
    pub(crate) fn supplied(self) -> Paper {
        match self.kit {
            Some(_) => self,
            None => self.with_kit(Kit::current().apart()),
        }
    }

    /// What tells whether two papers have the same room for a job.
    pub(crate) fn room(&self) -> [u64; 3] {
        let area = self.printable();
        [area.width(), area.height(), area.left()].map(f64::to_bits)
    }
}

/// The person's own paper, with the system's margins.
impl Default for Paper {
    fn default() -> Paper {
        person_s_paper()
    }
}

/// Two papers are equal when a job comes out the same on both.
impl PartialEq for Paper {
    fn eq(&self, other: &Paper) -> bool {
        let sizes = |paper: &Paper| (paper.sheet, paper.margin, paper.scale);
        sizes(self) == sizes(other) && self.color == other.color && self.numbers == other.numbers
    }
}

impl fmt::Debug for Paper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paper")
            .field("sheet", &self.sheet)
            .field("margin", &self.margin)
            .field("color", &self.color)
            .field("scale", &self.scale)
            .field("numbers", &self.numbers)
            .finish_non_exhaustive()
    }
}

/// The paper the person's printer takes: what they chose in Settings, where
/// that is known, or Letter where it is sold, by the region their dates and
/// numbers are written for, and A4 everywhere else.
pub(crate) fn person_s_paper() -> Paper {
    let chosen = context::app_model(TypeId::of::<Chosen>())
        .and_then(|_| Shared::<Chosen>::of_app().get().paper());
    if let Some(paper) = chosen {
        return paper;
    }
    let (translations, _) = pieces::current();
    let first = translations.formats().or_else(|| translations.languages().first());
    paper_of(first)
}

/// The paper of the region that `locale` names. American English is what a
/// program speaks that was told nothing, and what English alone means.
fn paper_of(locale: Option<&LanguageIdentifier>) -> Paper {
    let letter = locale.is_none_or(|locale| match locale.region {
        Some(region) => LETTER_REGIONS.contains(&region.as_str()),
        None => locale.language.as_str() == "en",
    });
    if letter { Paper::LETTER } else { Paper::A4 }
}

/// A text laid out for a page, as [`Paper::layout_text`] gives it. A page
/// draws the lines that fit it, and the next page the others.
#[derive(Clone, Debug)]
pub struct PageText {
    laid: Arc<Laid>,
}

impl PageText {
    /// How wide its widest line is.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.laid.size().width
    }

    /// How high all its lines are together.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.laid.size().height
    }

    /// How many lines it has.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.laid.lines().len()
    }

    /// Where the line `line` begins, from the text's top. After the last one
    /// it is the text's height.
    #[must_use]
    pub fn line_top(&self, line: usize) -> f64 {
        self.laid.lines().get(line).map_or(self.height(), |line| line.top)
    }

    /// Draws it with its top left corner at `at`, in `color`.
    pub fn draw(&self, painter: &mut Painter<'_>, at: Point, color: Color) {
        self.laid.paint(painter, at, color, Antialias::Gray);
    }

    /// Draws only the lines `lines`, the first of them with its top at `at`.
    pub fn draw_lines(
        &self,
        painter: &mut Painter<'_>,
        lines: Range<usize>,
        at: Point,
        color: Color,
    ) {
        let from = Point::new(at.x, at.y - self.line_top(lines.start));
        self.laid.paint_lines(painter, lines, from, color, Antialias::Gray);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(tag: &str) -> Paper {
        paper_of(Some(&tag.parse().expect("a language tag")))
    }

    #[test]
    fn the_person_s_paper_is_letter_where_it_is_sold_and_a4_elsewhere() {
        for tag in ["en-US", "en", "es-MX", "fr-CA"] {
            assert_eq!(paper(tag), Paper::LETTER, "{tag}");
        }
        for tag in ["en-GB", "fr", "de-DE", "ja-JP", "es"] {
            assert_eq!(paper(tag), Paper::A4, "{tag}");
        }
        assert_eq!(paper_of(None), Paper::LETTER);
    }

    #[test]
    fn a_smaller_print_has_more_room_on_the_same_sheet() {
        let paper = Paper::LETTER.margins(36.0).scaled(0.5);
        assert_eq!(paper.size(), Size::new(1224.0, 1584.0));
        assert_eq!(paper.printable().left(), 72.0);
        assert_eq!(paper.sheet(), Size::new(612.0, 792.0));
    }

    #[test]
    fn turning_the_paper_twice_turns_it_back() {
        let wide = Paper::A4.landscape();
        assert_eq!(wide.orientation(), Orientation::Landscape);
        assert_eq!(wide.clone().landscape(), wide);
        assert_eq!(wide.turned(Orientation::Portrait), Paper::A4);
    }

    #[test]
    fn margins_leave_room_on_any_paper() {
        let small = Paper::sized(90.0, 120.0).margins(500.0);
        assert_eq!(small.printable().width(), 30.0);
        assert_eq!(Paper::LETTER.margins(f64::NAN), Paper::LETTER);
    }

    #[test]
    fn a_page_draws_the_lines_it_has_room_for() {
        let paper = Paper::LETTER.supplied();
        let text = "One line after another, until the page is full.".repeat(4);
        let laid = paper.layout_text(&text, &TextStyle::body(), Some(120.0));
        assert!(laid.line_count() > 4);
        assert_eq!(laid.line_top(2), 2.0 * laid.line_top(1));
        assert_eq!(laid.line_top(laid.line_count()), laid.height());
    }
}
