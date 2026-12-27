// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A workbook's numbers as its sheets show them (ECMA-376 part 1, 18.8):
//! a cell's style names a format, which makes a number a date, a time or a
//! percentage. Dates and times are written one way whatever the format's
//! own order (`2026-12-24 14:05`), as the same words stand everywhere in
//! Dukovo's previews.

use std::collections::HashMap;

use super::xml::{Node, Xml};

/// The most cell styles and formats that are kept.
const STYLES_MOST: usize = 1 << 16;

/// The digits of a number that are its own: what a spreadsheet shows.
const DIGITS: usize = 15;

/// The last day a sheet has, 9999-12-31, as a number.
const LAST_DAY: f64 = 2_958_465.0;

/// How a number is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shown {
    #[default]
    Plain,
    /// With so many places after the point.
    Percent(usize),
    Date,
    DateAndTime,
    Time,
    /// Hours that go on past a day.
    Span,
}

/// The formats that every workbook has without saying them (18.8.30).
fn built_in(id: u32) -> Shown {
    match id {
        9 => Shown::Percent(0),
        10 => Shown::Percent(2),
        14..=17 | 27..=36 | 50..=58 => Shown::Date,
        18..=21 | 45 | 47 => Shown::Time,
        22 => Shown::DateAndTime,
        46 => Shown::Span,
        _ => Shown::Plain,
    }
}

/// What a format's code makes of a number, by its first section.
fn by_code(code: &str) -> Shown {
    // The letters that stand for something: not those in quotes, after a
    // backslash, or in brackets, where colors and languages are.
    let mut letters = String::new();
    let mut is_span = false;
    let mut rest = code.chars();
    while let Some(letter) = rest.next() {
        match letter {
            '"' => while rest.next().is_some_and(|it| it != '"') {},
            '\\' | '_' | '*' => _ = rest.next(),
            '[' => {
                let inside: String = rest.by_ref().take_while(|&it| it != ']').collect();
                let is_hours = |it: char| it.eq_ignore_ascii_case(&'h');
                is_span |= !inside.is_empty() && inside.chars().all(is_hours);
            }
            ';' => break,
            letter => letters.push(letter.to_ascii_lowercase()),
        }
    }
    if is_span {
        return Shown::Span;
    }
    if let Some((before, _)) = letters.split_once('%') {
        let places = before.split_once('.').map_or(0, |(_, after)| {
            after.chars().take_while(|&it| matches!(it, '0' | '#' | '?')).count()
        });
        return Shown::Percent(places.min(DIGITS));
    }
    let letters = letters.replace("am/pm", "h").replace("a/p", "h").replace("general", "");
    let is_time = letters.contains(['h', 's']);
    // An `m` alone is a month, beside hours or seconds a minute.
    let is_date = letters.contains(['y', 'd']) || (letters.contains('m') && !is_time);
    match (is_date, is_time) {
        (true, true) => Shown::DateAndTime,
        (true, false) => Shown::Date,
        (false, true) => Shown::Time,
        (false, false) => Shown::Plain,
    }
}

/// How the numbers of a workbook are shown.
#[derive(Debug, Default)]
pub struct Styles {
    /// By a cell's style number.
    cells: Vec<Shown>,
    /// Whether day 0 is in 1904, as workbooks from Macs of old count.
    pub from_1904: bool,
}

impl Styles {
    /// The styles that `part`, which is `xl/styles.xml`, lists.
    pub fn read(part: &[u8]) -> Styles {
        let mut styles = Styles::default();
        let mut formats = HashMap::new();
        let mut is_of_cells = false;
        let mut xml = Xml::new(part);
        while let Some(node) = xml.next() {
            match node {
                Node::Open(element) => match element.name.as_slice() {
                    b"numFmt" if formats.len() < STYLES_MOST => {
                        let id = element.get("numFmtId").and_then(|id| id.parse::<u32>().ok());
                        if let (Some(id), Some(code)) = (id, element.get("formatCode")) {
                            formats.insert(id, by_code(code));
                        }
                    }
                    b"cellXfs" => is_of_cells = true,
                    b"xf" if is_of_cells && styles.cells.len() < STYLES_MOST => {
                        let id = element.get("numFmtId").and_then(|id| id.parse().ok());
                        let id = id.unwrap_or(0);
                        let shown = formats.get(&id).copied().unwrap_or_else(|| built_in(id));
                        styles.cells.push(shown);
                    }
                    _ => {}
                },
                Node::Close(name) if name == b"cellXfs" => is_of_cells = false,
                _ => {}
            }
        }
        styles
    }

    /// The number `value` as a cell of style `style` shows it; none for
    /// what is no number.
    pub fn show(&self, value: &str, style: Option<&str>) -> Option<String> {
        let number: f64 = value.trim().parse().ok().filter(|number: &f64| number.is_finite())?;
        let style = style.and_then(|style| style.parse::<usize>().ok()).unwrap_or(0);
        let shown = self.cells.get(style).copied().unwrap_or_default();
        Some(match shown {
            Shown::Plain => plain(number),
            Shown::Percent(places) => format!("{:.places$}%", rounded(number * 100.0)),
            _ => self.time(number, shown).unwrap_or_else(|| plain(number)),
        })
    }

    /// The day and time that `number` counts; none for one a sheet cannot
    /// show.
    fn time(&self, number: f64, shown: Shown) -> Option<String> {
        if !(0.0..LAST_DAY + 1.0).contains(&number) {
            return None;
        }
        // To the nearest second; the number is small by the check.
        let seconds = (number * 86_400.0).round() as u64;
        let (day, second) = (seconds / 86_400, seconds % 86_400);
        let (hour, minute, second) = (second / 3600, second / 60 % 60, second % 60);
        Some(match shown {
            Shown::Span => format!("{}:{minute:02}:{second:02}", day * 24 + hour),
            Shown::Time => format!("{hour:02}:{minute:02}:{second:02}"),
            Shown::Date => self.date(day),
            _ => format!("{} {hour:02}:{minute:02}", self.date(day)),
        })
    }

    /// The date of day number `day`.
    fn date(&self, day: u64) -> String {
        // Days from 0000-03-01, of which 1899-12-30 is number 693,899.
        let since = match day {
            _ if self.from_1904 => day + 695_361,
            // Lotus 1-2-3 took 1900 for a leap year, and sheets still do:
            // day 60 is its 29th of February.
            60 => return "1900-02-29".to_owned(),
            0..60 => day + 693_900,
            _ => day + 693_899,
        };
        // Howard Hinnant's `civil_from_days`: years count from March, in
        // eras of 400.
        let era = since / 146_097;
        let of_era = since % 146_097;
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        let year = era * 400 + year + u64::from(month <= 2);
        format!("{year:04}-{month:02}-{day:02}")
    }
}

/// `number` with no more digits than are its own.
fn rounded(number: f64) -> f64 {
    format!("{number:.places$e}", places = DIGITS - 1).parse().unwrap_or(number)
}

/// A number without a format of its own.
fn plain(number: f64) -> String {
    let number = rounded(number);
    let size = number.abs();
    if size != 0.0 && !(1e-9..1e21).contains(&size) {
        let written = format!("{number:E}");
        return if written.contains("E-") { written } else { written.replace('E', "E+") };
    }
    // Also -0, which a sheet shows as 0.
    if size == 0.0 { "0".to_owned() } else { number.to_string() }
}

#[cfg(test)]
mod tests;
