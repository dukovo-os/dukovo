// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `number_field` and `stepper` (sections 10.1 and 14.6 of the design): a
//! text field whose text is a number written the way the person's language
//! writes it.
//!
//! The field keeps a number's *plain* text: ASCII digits, a `-` and a `.`
//! as `Number::parse_plain` reads them, and for a percentage the digits of
//! the percent (25 for 0.25). `Numbers` turns the plain text into the
//! person's and back. The digits, the decimal separator and the minus sign
//! are those the language's own number formatter writes, found by having it
//! format a few numbers, so no table of languages is kept here. The
//! grouping of thousands is read and left out of what the field shows,
//! since the person edits it.

use std::fmt::Display;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::rc::Rc;

use dukui_text::TextAlign;

use super::line::{Edits, LineKind, Look};
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::format;
use crate::i18n::Translations;
use crate::number::{Number, NumberError, NumberFormat, NumberStyle};
use crate::{Reason, Text};

/// The number a field shows, as the field's widget meets it: in its plain
/// text, and in the person's.
pub(super) trait Numbers {
    /// `plain` as the person writes it.
    fn show(&self, plain: &str, words: &Translations) -> String;

    /// The plain text of the number `shown` reads, or why it is none: the
    /// text is no number, or the number is out of range.
    fn read(&self, shown: &str, words: &Translations) -> Result<String, Text>;

    /// The plain text of the number a step up or down from `plain`.
    fn step(&self, plain: &str, up: bool) -> String;

    /// The plain text of `value`, as a screen reader's request sets it, if
    /// it is a number of the field's type and in its range.
    fn set(&self, value: f64) -> Option<String>;

    /// The command that gives the field's number the value `plain` says.
    fn send(&self, plain: &str) -> Act;

    /// The number `plain` says as a screen reader reads it, with the range
    /// the field accepts, if it has one.
    fn reading(&self, plain: &str) -> Option<(f64, Option<RangeInclusive<f64>>)>;
}

/// A number field showing `value`, which the person's change sends the
/// command `make` gives for.
pub struct NumberField<C, G, T> {
    value: T,
    command: G,
    format: NumberFormat<T>,
    look: Look,
    placeholder: Option<Text>,
    align: TextAlign,
    unit: Option<Text>,
    submit: Option<Act>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Shows a field that edits `value`, a number of an integer type, an `f64` or a `Decimal`, written
/// in the person's language. The text that is a number in range sends the command `make` gives for
/// it; other text sends nothing, marks the field refused with the reason, and goes back to the last
/// value when the focus leaves. Up and Down step the value.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn number_field<C, G, T>(value: T, make: impl Fn(T) -> G) -> NumberField<C, G, T>
where
    T: Number + Display,
    G: Commands + SetsValue<T>,
{
    numeric(value, Look::Number, NumberFormat::integer(), make)
}

/// Shows a field that edits the whole number `value`, with buttons that step it up and down: a
/// number field of an integer type, which a range makes useful.
///
/// # Panics
///
/// As [`number_field`].
#[track_caller]
pub fn stepper<C, G, T>(value: T, make: impl Fn(T) -> G) -> NumberField<C, G, T>
where
    T: Number + Display,
    G: Commands + SetsValue<T>,
{
    numeric(value, Look::Stepper, NumberFormat::integer(), make)
}

fn numeric<C, G, T>(
    value: T,
    look: Look,
    format: NumberFormat<T>,
    make: impl Fn(T) -> G,
) -> NumberField<C, G, T>
where
    T: Number + Display,
    G: Commands + SetsValue<T>,
{
    let command = make(value);
    // Another value of the type, if there is one, for the check of `make`.
    let other = format.stepped(value, true);
    let other = if other == value { format.stepped(value, false) } else { other };
    debug_assert!(
        other == value || command.clone().with_value(other) == make(other),
        "the `make` of the field for {command:?} does more than place its argument in the \
         command's value field: it must make the same command for either value"
    );
    NumberField {
        value,
        command,
        format,
        look,
        placeholder: None,
        align: TextAlign::Start,
        unit: None,
        submit: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G: Commands, T: Number + Display> NumberField<C, G, T> {
    /// Says how the number is shown, which values are accepted and how far
    /// Up and Down step. Until it says, the number is shown in its type's
    /// own digits, and any value of the type is accepted.
    #[must_use]
    pub fn format(mut self, format: NumberFormat<T>) -> NumberField<C, G, T> {
        self.format = format;
        self
    }

    /// Shows `text`, in the placeholder's color, while the field is empty.
    #[must_use]
    pub fn placeholder(mut self, text: impl Into<Text>) -> NumberField<C, G, T> {
        self.placeholder = Some(text.into());
        self
    }

    /// Places the number at the start of the box, in its middle or at its
    /// end, where the digits of fields one below the other line up.
    #[must_use]
    pub fn text_align(mut self, align: TextAlign) -> NumberField<C, G, T> {
        self.align = align;
        self
    }

    /// Shows `unit`, what the number counts, at the end of the box, such as
    /// "tiles" or a percent sign: right after the number with
    /// `.text_align(TextAlign::End)`, a space between them unless the unit
    /// is a sign such as "%" or "°". The person types the number alone.
    #[must_use]
    pub fn unit(mut self, unit: impl Into<Text>) -> NumberField<C, G, T> {
        self.unit = Some(unit.into());
        self
    }

    /// Sends `command` when the person presses Enter.
    #[must_use]
    pub fn on_submit<D: Commands>(mut self, command: D) -> NumberField<C, G, T>
    where
        C: Uses<D>,
    {
        self.submit = Some(Act::new(Rc::new(command), C::route()));
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<T>, T: Number + Display + 'static> IntoElement<C>
    for NumberField<C, G, T>
{
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let route = C::route();
        let shown = Act::new(Rc::new(self.command.clone()), route);
        let format = within_command_range(self.format, &self.command);
        let command = self.command;
        let make = move |value: T| Act::new(Rc::new(command.clone().with_value(value)), route);
        let numbers = Rc::new(Plain { format, value: self.value, make: Rc::new(make) });
        let plain = numbers.plain(self.value);
        let mut kind =
            LineKind::numeric(plain, shown, self.look, self.placeholder, self.submit, numbers);
        kind.align = self.align;
        kind.unit = self.unit;
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(made)
    }
}

/// `format`, or without a range of its own, `format` with the range of
/// `command`'s value: `command_state` refuses a value outside it, so the
/// field sends none.
fn within_command_range<T: Number>(
    format: NumberFormat<T>,
    command: &impl Commands,
) -> NumberFormat<T> {
    if format.bounds().is_some() {
        return format;
    }
    let end = |end: &f64| T::parse_plain(&end.to_string());
    match command.value_range().and_then(|range| Some(end(range.start())?..=end(range.end())?)) {
        Some(range) => format.range(range),
        None => format,
    }
}

/// The numbers of one field: its format, and the command for each value.
struct Plain<T> {
    format: NumberFormat<T>,
    /// The value the field was made for, which a plain text that reads no
    /// number stands for.
    value: T,
    make: Rc<dyn Fn(T) -> Act>,
}

impl<T: Number + Display> Plain<T> {
    /// The plain text of `value`, with the places its style shows: a
    /// percentage in percent, and no more digits than the style has, and
    /// no fewer.
    fn plain(&self, value: T) -> String {
        let text = value.to_string();
        match self.format.style() {
            NumberStyle::Decimal { places } => with_places(&text, places),
            NumberStyle::Currency(currency) => {
                with_places(&text, u32::from(currency.minor_unit_digits().unwrap_or(2)))
            }
            NumberStyle::Percent => shift_point(&with_places(&text, 2), 2),
            _ => text,
        }
    }

    /// The value `plain` says, undoing what `plain` does to a percentage.
    fn value_of(&self, plain: &str) -> Option<T> {
        match self.format.style() {
            NumberStyle::Percent => T::parse_plain(&shift_point(plain, -2)),
            _ => T::parse_plain(plain),
        }
    }
}

impl<T: Number + Display> Numbers for Plain<T> {
    fn show(&self, plain: &str, words: &Translations) -> String {
        let glyphs = Glyphs::of(words);
        plain.chars().map(|character| glyphs.written(character)).collect()
    }

    fn read(&self, shown: &str, words: &Translations) -> Result<String, Text> {
        let percent = self.format.style() == NumberStyle::Percent;
        let read = Glyphs::of(words).plain(shown, percent).and_then(|plain| self.value_of(&plain));
        let value = read.ok_or(NumberError::NotANumber).map_err(|error| error.reason())?;
        self.format.check(value).map_err(|error| error.reason())?;
        Ok(self.plain(value))
    }

    fn step(&self, plain: &str, up: bool) -> String {
        let value = self.value_of(plain).unwrap_or(self.value);
        self.plain(self.format.stepped(value, up))
    }

    fn set(&self, value: f64) -> Option<String> {
        let value = T::parse_plain(&value.to_string())?;
        self.format.check(value).ok()?;
        Some(self.plain(value))
    }

    fn send(&self, plain: &str) -> Act {
        (self.make)(self.value_of(plain).unwrap_or(self.value))
    }

    fn reading(&self, plain: &str) -> Option<(f64, Option<RangeInclusive<f64>>)> {
        let value = self.value_of(plain)?;
        let range =
            self.format.bounds().map(|bounds| bounds.start().as_f64()..=bounds.end().as_f64());
        Some((value.as_f64(), range))
    }
}

/// `text`, the plain text of a number, with exactly `places` digits after
/// the point: more are rounded away, half away from zero, in the digits
/// themselves, so a `Decimal` of money rounds as written (0.125 to 0.13)
/// and not as the nearest float does; fewer are made up with zeros.
fn with_places(text: &str, places: u32) -> String {
    let places = places as usize;
    let have = text.split_once('.').map_or(0, |(_, fraction)| fraction.len());
    if have > places {
        return rounded(text, places);
    }
    let mut padded = text.to_owned();
    if have == 0 && places > 0 {
        padded.push('.');
    }
    padded.extend(std::iter::repeat_n('0', places - have));
    padded
}

/// `text`, the plain text of a number with more than `places` digits after
/// its point, rounded half away from zero to `places` of them.
fn rounded(text: &str, places: usize) -> String {
    let (sign, unsigned) = text.strip_prefix('-').map_or(("", text), |rest| ("-", rest));
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let mut digits: Vec<u8> = whole.bytes().chain(fraction.bytes().take(places)).collect();
    if fraction.as_bytes().get(places).is_some_and(|digit| *digit >= b'5') {
        let mut at = digits.len();
        loop {
            if at == 0 {
                digits.insert(0, b'1');
                break;
            }
            at -= 1;
            if digits[at] == b'9' {
                digits[at] = b'0';
            } else {
                digits[at] += 1;
                break;
            }
        }
    }
    let point = digits.len() - places;
    let (whole, fraction) = digits.split_at(point);
    let whole = if whole.is_empty() { "0" } else { std::str::from_utf8(whole).unwrap_or("0") };
    let fraction = std::str::from_utf8(fraction).unwrap_or_default();
    // A number that rounds to zero has no sign.
    let sign = if digits.iter().all(|digit| *digit == b'0') { "" } else { sign };
    if places == 0 { format!("{sign}{whole}") } else { format!("{sign}{whole}.{fraction}") }
}

/// `plain` with its decimal point moved `by` digits to the right, or to the
/// left when negative, without the zeros that come to stand before or after
/// the number.
fn shift_point(plain: &str, by: i32) -> String {
    let (sign, unsigned) = plain.strip_prefix('-').map_or(("", plain), |rest| ("-", rest));
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits = format!("{whole}{fraction}");
    let point = whole.len() as i64 + i64::from(by);
    let (mut whole, mut fraction) = if point <= 0 {
        ("0".to_owned(), format!("{}{digits}", "0".repeat(point.unsigned_abs() as usize)))
    } else if point as usize >= digits.len() {
        (format!("{digits}{}", "0".repeat(point as usize - digits.len())), String::new())
    } else {
        (digits[..point as usize].to_owned(), digits[point as usize..].to_owned())
    };
    whole = whole.trim_start_matches('0').to_owned();
    if whole.is_empty() {
        whole.push('0');
    }
    fraction.truncate(fraction.trim_end_matches('0').len());
    let point = if fraction.is_empty() { "" } else { "." };
    format!("{sign}{whole}{point}{fraction}")
}

/// How a language writes a number: the characters its formatter gives to
/// the digits, the decimal point and the minus sign, and those it
/// separates thousands with.
pub(crate) struct Glyphs {
    digits: [char; 10],
    point: char,
    minus: char,
    groups: Vec<char>,
}

impl Glyphs {
    /// What the formatter of the person's language writes for a few numbers.
    pub(crate) fn of(words: &Translations) -> Glyphs {
        let write = |value: f64| words.format(&format::number(value));
        let mut digits = ['0'; 10];
        for (digit, written) in digits.iter_mut().zip(0..10) {
            *digit = write(f64::from(written)).chars().find(|c| c.is_alphanumeric()).unwrap_or('0');
        }
        let marks = |text: &str| -> Vec<char> {
            text.chars().filter(|c| !digits.contains(c) && !is_invisible(*c)).collect()
        };
        let point = marks(&write(0.5)).first().copied().unwrap_or('.');
        let minus = marks(&write(-1.0)).first().copied().unwrap_or('-');
        let groups = marks(&write(1_234_567.0)).into_iter().filter(|c| *c != point).collect();
        Glyphs { digits, point, minus, groups }
    }

    /// The value of `character` as a digit of the person's, or an ASCII one.
    pub(crate) fn digit(&self, character: char) -> Option<u32> {
        let theirs = self.digits.iter().position(|digit| *digit == character);
        theirs.map(|digit| digit as u32).or_else(|| character.to_digit(10))
    }

    /// `plain`'s character as the person writes it.
    pub(crate) fn written(&self, character: char) -> char {
        match character {
            '0'..='9' => self.digits[character as usize - '0' as usize],
            '.' => self.point,
            '-' => self.minus,
            other => other,
        }
    }

    /// The plain text of what the person wrote: their digits, point and
    /// minus sign, or the ASCII ones, with the grouping, the spaces and
    /// marks of direction left out, and a percent sign when `percent`
    /// allows it. `None` for any other character.
    fn plain(&self, shown: &str, percent: bool) -> Option<String> {
        let mut plain = String::with_capacity(shown.len());
        for character in shown.chars() {
            if let Some(digit) = self.digits.iter().position(|d| *d == character) {
                plain.push(char::from_digit(digit as u32, 10)?);
            } else if character.is_ascii_digit() {
                plain.push(character);
            } else if character == self.point || (character == '.' && !self.groups.contains(&'.')) {
                plain.push('.');
            } else if character == self.minus || matches!(character, '-' | '\u{2212}') {
                plain.push('-');
            } else if !(self.groups.contains(&character)
                || is_invisible(character)
                || (percent && matches!(character, '%' | '\u{66a}')))
            {
                return None;
            }
        }
        Some(plain)
    }
}

/// Whether `character` shows nothing a person types: a space, or a mark that
/// says which way the text reads.
fn is_invisible(character: char) -> bool {
    character.is_whitespace()
        || matches!(character, '\u{200e}' | '\u{200f}' | '\u{61c}' | '\u{2066}'..='\u{2069}')
}

impl LineKind<String> {
    /// The field for a number whose plain text is `plain`.
    pub(super) fn numeric(
        plain: String,
        shown: Act,
        look: Look,
        placeholder: Option<Text>,
        submit: Option<Act>,
        numbers: Rc<dyn Numbers>,
    ) -> LineKind<String> {
        let send = Rc::clone(&numbers);
        LineKind {
            value: plain,
            shown,
            edits: Edits::Sent(Rc::new(move |plain: String| send.send(&plain))),
            look,
            mono: false,
            placeholder,
            content: crate::widget::Content::Text,
            capitalize: None,
            autocorrect: Some(false),
            submit_label: crate::widget::SubmitLabel::Return,
            max_length: None,
            submit,
            cancel: None,
            selected: 0..0,
            focus: None,
            error: None,
            numbers: Some(numbers),
            align: TextAlign::Start,
            unit: None,
            suggestions: None,
            tab_completes: false,
            lens_at_end: false,
            pattern: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_moves_with_the_zeros_that_come_to_stand_around_the_number() {
        assert_eq!(shift_point("0.26", 2), "26");
        assert_eq!(shift_point("0.05", 2), "5");
        assert_eq!(shift_point("1.5", 2), "150");
        assert_eq!(shift_point("-0.256", 2), "-25.6");
        assert_eq!(shift_point("26", -2), "0.26");
        assert_eq!(shift_point("5", -2), "0.05");
        assert_eq!(shift_point("0", 2), "0");
        assert_eq!(shift_point("12.50", -2), "0.125");
    }

    #[test]
    fn a_value_has_the_places_of_its_style_no_more_and_no_fewer() {
        assert_eq!(with_places("3", 2), "3.00");
        assert_eq!(with_places("3.5", 2), "3.50");
        assert_eq!(with_places("0.30000000000000004", 2), "0.30");
        assert_eq!(with_places("7", 0), "7");
    }

    #[test]
    fn more_places_than_the_style_has_round_half_away_from_zero_as_written() {
        assert_eq!(with_places("0.125", 2), "0.13");
        assert_eq!(with_places("1.005", 2), "1.01");
        assert_eq!(with_places("-2.675", 2), "-2.68");
        assert_eq!(with_places("9.995", 2), "10.00");
        assert_eq!(with_places("99.5", 0), "100");
        assert_eq!(with_places("0.124", 2), "0.12");
        assert_eq!(with_places("-0.001", 2), "0.00");
    }
}
