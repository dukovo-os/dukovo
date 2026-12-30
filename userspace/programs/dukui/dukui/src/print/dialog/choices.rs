// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chooses on the sheet of Print, each choice with the words
//! it is shown by, and the [`Printing`] that comes of them.

use std::iter;
use std::ops::RangeInclusive;

use super::message;
use crate::format;
use crate::print::paper::{INCH, USUAL_MARGIN, person_s_paper};
use crate::print::sheets::Printing;
use crate::print::{Orientation, Paper};
use crate::text::Text;

/// A choice of one of a few, by its place among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    /// Where it goes; the file is the one there is.
    Printer,
    Which,
    Paper,
    Turned,
    Margins,
    Scale,
    OnASheet,
    Color,
}

/// Which pages are printed, by their places in [`Field::Which`].
pub(super) const ALL_PAGES: u32 = 0;
pub(super) const ONE_PAGE: u32 = 1;
pub(super) const SOME_PAGES: u32 = 2;

/// A paper the sheet offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Size {
    Letter,
    Legal,
    Tabloid,
    A3,
    A4,
    A5,
}

impl Size {
    const ALL: [Size; 6] = [Size::Letter, Size::Legal, Size::Tabloid, Size::A4, Size::A3, Size::A5];

    /// Its message, and how wide and high it is, in inches or in
    /// centimeters, as people know it by.
    fn known(self) -> (&'static str, f64, f64) {
        match self {
            Size::Letter => ("letter", 8.5, 11.0),
            Size::Legal => ("legal", 8.5, 14.0),
            Size::Tabloid => ("tabloid", 11.0, 17.0),
            Size::A3 => ("a3", 29.7, 42.0),
            Size::A4 => ("a4", 21.0, 29.7),
            Size::A5 => ("a5", 14.8, 21.0),
        }
    }

    /// Whether it is one of the papers measured in inches.
    fn in_inches(self) -> bool {
        matches!(self, Size::Letter | Size::Legal | Size::Tabloid)
    }

    /// How many points one of its units has.
    fn unit(self) -> f64 {
        if self.in_inches() { INCH } else { INCH / 2.54 }
    }

    fn words(self) -> Text {
        let (name, width, height) = self.known();
        message(&format!("paper-{name}")).arg("width", length(width)).arg("height", length(height))
    }

    fn paper(self) -> Paper {
        let (_, width, height) = self.known();
        Paper::sized(width * self.unit(), height * self.unit())
    }

    /// The size of `paper`, one that a person can choose for all they print.
    fn of(paper: &Paper) -> Size {
        if *paper == Paper::LETTER { Size::Letter } else { Size::A4 }
    }
}

/// How much is left free around the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Margins {
    Usual,
    Narrow,
    Wide,
    None,
}

impl Margins {
    const ALL: [Margins; 4] = [Margins::Usual, Margins::Narrow, Margins::Wide, Margins::None];

    fn points(self) -> f64 {
        match self {
            Margins::Usual => USUAL_MARGIN,
            Margins::Narrow => USUAL_MARGIN / 2.0,
            Margins::Wide => USUAL_MARGIN * 2.0,
            Margins::None => 0.0,
        }
    }

    /// Its words, with the length in the unit the paper `size` has.
    fn words(self, size: Size) -> Text {
        let name = match self {
            Margins::Usual => "usual",
            Margins::Narrow => "narrow",
            Margins::Wide => "wide",
            Margins::None => return message("margins-none"),
        };
        let unit = if size.in_inches() { "inch" } else { "centimeter" };
        let length = message(unit).arg("length", length(self.points() / size.unit()));
        message(&format!("margins-{name}")).arg("length", length)
    }
}

/// A length as people write it: 8.5, and 2.5 for 2.54.
fn length(length: f64) -> Text {
    format::number((length * 10.0).round() / 10.0)
}

/// How large the job may be printed, in percent of its own size.
const SCALES: [u16; 8] = [100, 50, 75, 90, 110, 125, 150, 200];

/// How many pages a sheet may have.
const ON_A_SHEET: [usize; 3] = [1, 2, 4];

/// The person's choices.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choices {
    /// One of [`ALL_PAGES`], [`ONE_PAGE`] and [`SOME_PAGES`].
    pub(super) which: u32,
    /// The one page, counted from 0: the one looked at when it was chosen.
    pub(super) one: usize,
    /// The pages typed, as "1-3, 5".
    pub(super) typed: String,
    pub(super) size: Size,
    pub(super) wide: bool,
    pub(super) margins: Margins,
    pub(super) scale: u16,
    pub(super) on_a_sheet: usize,
    pub(super) color: bool,
    pub(super) numbers: bool,
}

impl Choices {
    /// The choices the sheet opens with, for a job whose pages are
    /// `numbered` by themselves or not.
    pub(super) fn new(numbered: bool) -> Choices {
        Choices {
            which: ALL_PAGES,
            one: 0,
            typed: String::new(),
            size: Size::of(&person_s_paper()),
            wide: false,
            margins: Margins::Usual,
            scale: 100,
            on_a_sheet: 1,
            color: true,
            numbers: numbered,
        }
    }

    /// `paper` is what the person chose in Settings for all they print, which
    /// is known soon after the sheet opened: it is the size until they choose
    /// another here.
    pub(super) fn is_of_person(&mut self, paper: &Paper) {
        if self.size == Size::of(&person_s_paper()) {
            self.size = Size::of(paper);
        }
    }

    /// How many there are to choose from.
    pub(super) fn count(field: Field) -> u32 {
        let count = match field {
            Field::Printer => 1,
            Field::Which => 3,
            Field::Paper => Size::ALL.len(),
            Field::Turned | Field::Color => 2,
            Field::Margins => Margins::ALL.len(),
            Field::Scale => SCALES.len(),
            Field::OnASheet => ON_A_SHEET.len(),
        };
        count as u32
    }

    /// The place of the one chosen.
    pub(super) fn chosen(&self, field: Field) -> u32 {
        let place = match field {
            Field::Printer => Some(0),
            Field::Which => Some(self.which as usize),
            Field::Paper => Size::ALL.iter().position(|size| *size == self.size),
            Field::Turned => Some(usize::from(self.wide)),
            Field::Margins => Margins::ALL.iter().position(|margins| *margins == self.margins),
            Field::Scale => SCALES.iter().position(|scale| *scale == self.scale),
            Field::OnASheet => ON_A_SHEET.iter().position(|pages| *pages == self.on_a_sheet),
            Field::Color => Some(usize::from(!self.color)),
        };
        place.unwrap_or(0) as u32
    }

    /// Chooses the one at `place`; nothing changes where there is none.
    pub(super) fn choose(&mut self, field: Field, place: u32) {
        /// Puts the one at `place` into `chosen`.
        fn take<T: Copy>(chosen: &mut T, all: &[T], place: usize) {
            if let Some(one) = all.get(place) {
                *chosen = *one;
            }
        }
        let at = place as usize;
        match field {
            Field::Printer => {}
            Field::Which => take(&mut self.which, &[ALL_PAGES, ONE_PAGE, SOME_PAGES], at),
            Field::Paper => take(&mut self.size, &Size::ALL, at),
            Field::Turned => take(&mut self.wide, &[false, true], at),
            Field::Margins => take(&mut self.margins, &Margins::ALL, at),
            Field::Scale => take(&mut self.scale, &SCALES, at),
            Field::OnASheet => take(&mut self.on_a_sheet, &ON_A_SHEET, at),
            Field::Color => take(&mut self.color, &[true, false], at),
        }
    }

    /// What the one at `place` is called, for a job that has `count` pages,
    /// once they are counted.
    pub(super) fn words(&self, field: Field, place: u32, count: Option<usize>) -> Text {
        let at = place as usize;
        match field {
            Field::Printer => message("title"),
            Field::Which => match (place, count) {
                (ALL_PAGES, Some(count)) => message("which-all").arg("count", count as u64),
                (ALL_PAGES, None) => message("which-every"),
                (ONE_PAGE, _) => message("which-one").arg("page", self.one as u64 + 1),
                _ => message("which-some"),
            },
            Field::Paper => Size::ALL.get(at).copied().unwrap_or(self.size).words(),
            Field::Turned => message(if at == 0 { "upright" } else { "wide" }),
            Field::Margins => {
                Margins::ALL.get(at).copied().unwrap_or(self.margins).words(self.size)
            }
            // The job's own size is made to fit the page, so it is called
            // that.
            Field::Scale if at == 0 => message("fit"),
            Field::Scale => {
                let percent = SCALES.get(at).copied().unwrap_or(self.scale);
                format::percent(f64::from(percent) / 100.0)
            }
            Field::OnASheet => {
                let pages = ON_A_SHEET.get(at).copied().unwrap_or(self.on_a_sheet);
                message("pages").arg("count", pages as u64)
            }
            Field::Color => message(if at == 0 { "in-color" } else { "in-gray" }),
        }
    }

    /// What is printed by these choices, or none while the pages typed say
    /// nothing.
    pub(super) fn printing(&self) -> Option<Printing> {
        let pages = match self.which {
            ONE_PAGE => Some(iter::once(self.one + 1..=self.one + 1).collect()),
            SOME_PAGES => Some(pages_of(&self.typed)?),
            _ => None,
        };
        let turned = if self.wide { Orientation::Landscape } else { Orientation::Portrait };
        let paper = self.size.paper().turned(turned).margins(self.margins.points());
        let paper = paper.scaled(f64::from(self.scale) / 100.0).page_numbers(self.numbers);
        let paper = if self.color { paper } else { paper.in_gray() };
        Some(Printing { paper: paper.supplied(), pages, on_a_sheet: self.on_a_sheet })
    }
}

/// The zero of each script that pages may be numbered in.
const ZEROS: [char; 18] = [
    '\u{660}', '\u{6f0}', '\u{7c0}', '\u{966}', '\u{9e6}', '\u{a66}', '\u{ae6}', '\u{b66}',
    '\u{be6}', '\u{c66}', '\u{ce6}', '\u{d66}', '\u{e50}', '\u{ed0}', '\u{f20}', '\u{1040}',
    '\u{17e0}', '\u{ff10}',
];

/// `typed` with the digits of any script as ASCII's.
fn in_ascii(typed: &str) -> String {
    let ascii = |letter: char| {
        let in_script = |zero: &char| u32::from(letter).checked_sub(u32::from(*zero));
        let digit = ZEROS.iter().filter_map(in_script).find(|digit| *digit < 10);
        digit.and_then(|digit| char::from_digit(digit, 10)).unwrap_or(letter)
    };
    typed.chars().map(ascii).collect()
}

/// The pages that `typed` names, as "1-3, 5", "4-" for all from the fourth
/// and "-4" for the first four; none where it names none.
fn pages_of(typed: &str) -> Option<Vec<RangeInclusive<usize>>> {
    let number = |typed: &str| match typed.trim() {
        "" => Some(None),
        typed => in_ascii(typed).parse::<usize>().ok().filter(|page| *page > 0).map(Some),
    };
    let mut pages = Vec::new();
    for part in typed.split([',', ';', '،']).filter(|part| !part.trim().is_empty()) {
        let (first, last) = part.split_once(['-', '–', '—']).unwrap_or((part, part));
        let (first, last) = (number(first)?, number(last)?);
        if first.is_none() && last.is_none() {
            return None;
        }
        let (first, last) = (first.unwrap_or(1), last.unwrap_or(usize::MAX));
        pages.push(first.min(last)..=first.max(last));
    }
    (!pages.is_empty()).then_some(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_typed_are_read_as_people_write_them() {
        let read = |typed| -> Option<Vec<_>> {
            Some(pages_of(typed)?.into_iter().map(RangeInclusive::into_inner).collect())
        };
        assert_eq!(read("1-3, 5"), Some(vec![(1, 3), (5, 5)]));
        assert_eq!(read(" 7 – 4 ;"), Some(vec![(4, 7)]));
        assert_eq!(read("-4, 9-"), Some(vec![(1, 4), (9, usize::MAX)]));
        assert_eq!(read("٢-٣، ۵"), Some(vec![(2, 3), (5, 5)]));
        assert_eq!(read("१२"), Some(vec![(12, 12)]));
        for nothing in ["", " , ", "-", "0", "two", "1-x"] {
            assert_eq!(pages_of(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn the_papers_are_as_large_as_people_know_them() {
        let same = |size: Size, paper: Paper| {
            let (ours, known) = (size.paper().size(), paper.size());
            assert!((ours.width - known.width).abs() < 0.5, "{size:?}");
            assert!((ours.height - known.height).abs() < 0.5, "{size:?}");
        };
        same(Size::Letter, Paper::LETTER);
        same(Size::A4, Paper::A4);
    }

    #[test]
    fn the_choices_make_the_paper() {
        let mut choices = Choices { size: Size::Letter, ..Choices::new(true) };
        let paper = |choices: &Choices| choices.printing().expect("all pages are printed").paper;
        assert_eq!(paper(&choices).printable().size.width.round(), 468.0);
        choices.wide = true;
        choices.margins = Margins::None;
        choices.scale = 50;
        let turned = paper(&choices);
        assert_eq!(turned.size().width.round(), 1584.0);
        assert_eq!(turned.orientation(), Orientation::Landscape);
        choices.which = SOME_PAGES;
        assert_eq!(choices.printing().map(|printing| printing.pages), None);
    }
}
