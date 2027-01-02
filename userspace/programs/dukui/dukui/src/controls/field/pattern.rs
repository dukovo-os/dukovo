// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `.pattern(..)` on a text field: text of a known form, such as a phone or a
//! card number, shaped as the person types it (section 10.2 of the design).
//!
//! A pattern keeps the characters that count apart from the separators it
//! shows between them. The field's text is what [`Shape::shaped`] makes of
//! the characters, every edit goes through [`Shape::edit`], which works on
//! the characters and never reads a separator back, and the command gets
//! [`Shape::value`]. When a field drops what is typed, ask [`Shape::fits`];
//! when the cursor lands wrong, compare the ends [`Shape::shaped`] gives.

use std::net::IpAddr;
use std::ops::Range;
use std::rc::Rc;

use crate::Text;

/// The most groups a code has and the most characters one holds, so that its
/// boxes stay on a screen.
const MOST_GROUPS: usize = 8;
const MOST_IN_GROUP: usize = 16;

/// The most characters of an app's own pattern.
const MOST_CUSTOM: usize = 64;

/// The most digits of a phone number, as E.164 has it.
const MOST_PHONE: usize = 15;

/// The most characters read of a text that is put into a field, which is
/// several times the longest value with its separators.
const MOST_READ: usize = 1024;

/// The digits 0 of the scripts whose keyboards type digits of their own:
/// Arabic, Persian and Urdu, Devanagari, Bengali, and the wide ones of
/// Chinese and Japanese.
const ZEROS: [char; 5] = ['\u{660}', '\u{6f0}', '\u{966}', '\u{9e6}', '\u{ff10}'];

/// `c` as an ASCII digit where it is a digit of another script. The values
/// of these forms are in ASCII, whatever the person's keyboard types.
fn plain_digit(c: char) -> char {
    let of = |zero: char| u32::from(c).checked_sub(u32::from(zero)).filter(|digit| *digit < 10);
    ZEROS.into_iter().find_map(of).and_then(|digit| char::from_digit(digit, 10)).unwrap_or(c)
}

/// What stands between a code's groups: room for the two boxes' edges.
pub(super) const CODE_GAP: &str = "   ";

/// The form of the text a field holds, which shapes what the person types.
///
/// Set it with `text_field(..).pattern(..)`. The field shows the separators
/// and the command gets the text without them, but for an address, which
/// keeps its dots and colons, and a hardware address, which comes as
/// `aa:bb:cc:dd:ee:ff`. A pattern stops what cannot fit; whether a whole
/// value is right is [`InputPattern::check`]'s to say.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InputPattern {
    /// A phone number, grouped as the person's region writes it.
    Phone,
    /// A payment card's number, in groups of four (American Express's in
    /// four, six and five).
    CardNumber,
    /// An international bank account number, in groups of four.
    Iban,
    /// A postal code, as the person's region writes it.
    PostalCode,
    /// An IPv4 or IPv6 address.
    IpAddress,
    /// An address, a slash and the length of a network's prefix.
    IpAddressPrefix,
    /// A port, of five digits at the most.
    Port,
    /// A network card's address of six pairs of hexadecimal digits.
    HardwareAddress,
    /// A code of letters and digits in groups, as [`InputPattern::code`]
    /// makes it.
    Code(Groups),
    /// A form of the app's own, as [`InputPattern::custom`] makes it.
    Custom(Template),
}

/// The sizes of a code's groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Groups(Rc<[usize]>);

impl Groups {
    /// The size of each group.
    pub(super) fn sizes(&self) -> Rc<[usize]> {
        Rc::clone(&self.0)
    }
}

/// An app's own form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template(Rc<str>);

impl InputPattern {
    /// A code of letters and digits in groups of these sizes, shown in
    /// capitals with a box for each group, such as a pairing code of
    /// `code(&[4, 4])`. Eight groups of sixteen are the most.
    #[must_use]
    pub fn code(groups: &[usize]) -> InputPattern {
        let groups = groups.iter().take(MOST_GROUPS).map(|&size| size.clamp(1, MOST_IN_GROUP));
        InputPattern::Code(Groups(groups.collect()))
    }

    /// A form of the app's own, such as `### ### ####`: `#` takes a digit,
    /// `A` a letter and `*` either, and every other character separates.
    #[must_use]
    pub fn custom(template: &str) -> InputPattern {
        InputPattern::Custom(Template(
            template.chars().take(MOST_CUSTOM).collect::<String>().into(),
        ))
    }

    /// Whether `value`, as the field's command got it, is a whole one: of
    /// the right length, with the check digits of a card or an account
    /// right, and a port no higher than 65535.
    ///
    /// # Errors
    ///
    /// Why it is none, in words for the field's `.error(..)`.
    pub fn check(&self, value: &str) -> Result<(), Text> {
        let digits = |range: Range<usize>| {
            range.contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
        };
        let shape = self.shape(None);
        let whole = shape.value(&shape.kept(value)) == value;
        let (right, reason) = match self {
            InputPattern::Phone => {
                let number = value.strip_prefix('+').unwrap_or(value);
                let right = (7..=MOST_PHONE).contains(&number.len())
                    && number.bytes().all(|byte| byte.is_ascii_digit());
                (right, "dukui-pattern-phone")
            }
            InputPattern::CardNumber => (digits(12..20) && luhn(value), "dukui-pattern-card"),
            InputPattern::Iban => {
                (whole && (15..=34).contains(&value.len()) && mod_97(value), "dukui-pattern-iban")
            }
            InputPattern::PostalCode => {
                (whole && (3..=10).contains(&value.len()), "dukui-pattern-postal")
            }
            InputPattern::IpAddress => (value.parse::<IpAddr>().is_ok(), "dukui-pattern-address"),
            InputPattern::IpAddressPrefix => (is_prefix(value), "dukui-pattern-prefix"),
            InputPattern::Port => {
                let right = digits(1..6) && value.parse::<u16>().is_ok();
                (right, "dukui-pattern-port")
            }
            InputPattern::HardwareAddress => (whole && value.len() == 17, "dukui-pattern-hardware"),
            InputPattern::Code(Groups(groups)) => {
                let size: usize = groups.iter().sum();
                (whole && value.len() == size, "dukui-pattern-code")
            }
            InputPattern::Custom(Template(template)) => {
                let size = template.chars().filter(|&c| is_place(c)).count();
                (whole && value.chars().count() == size, "dukui-pattern-custom")
            }
        };
        if right { Ok(()) } else { Err(Text::message(reason)) }
    }

    /// Its form in `region`, the two letters of the person's.
    pub(super) fn shape(&self, region: Option<&str>) -> Shape {
        let template = match self {
            InputPattern::Phone => region.and_then(phone_of),
            InputPattern::PostalCode => region.and_then(postal_of),
            _ => None,
        };
        Shape { pattern: self.clone(), template }
    }
}

fn is_prefix(value: &str) -> bool {
    let Some((address, length)) = value.split_once('/') else { return false };
    let most = match address.parse::<IpAddr>() {
        Ok(IpAddr::V4(_)) => 32,
        Ok(IpAddr::V6(_)) => 128,
        Err(_) => return false,
    };
    !length.starts_with('+') && length.parse::<u8>().is_ok_and(|length| length <= most)
}

/// The check digit of a card's number, as ISO/IEC 7812 has it.
fn luhn(digits: &str) -> bool {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(place, byte)| {
            let digit = u32::from(byte - b'0');
            let digit = if place % 2 == 1 { digit * 2 } else { digit };
            digit / 10 + digit % 10
        })
        .sum();
    sum.is_multiple_of(10)
}

/// The check digits of an account's number, as ISO 13616 has them: the first
/// four characters put last, letters as 10 to 35, and the whole leaving 1
/// when divided by 97.
fn mod_97(value: &str) -> bool {
    let Some((head, tail)) = value.split_at_checked(4) else { return false };
    let mut rest = 0;
    for character in tail.chars().chain(head.chars()) {
        let Some(number) = character.to_digit(36) else { return false };
        let shift = if number > 9 { 100 } else { 10 };
        rest = (rest * shift + number) % 97;
    }
    rest == 1
}

fn is_place(c: char) -> bool {
    matches!(c, '#' | 'A' | '*')
}

/// The phone numbers of the regions DukUI knows, mobile or most common.
fn phone_of(region: &str) -> Option<&'static str> {
    Some(match region {
        "US" | "CA" => "(###) ###-####",
        "GB" => "##### ######",
        "DE" => "#### #######",
        "FR" => "## ## ## ## ##",
        "ES" => "### ## ## ##",
        "IT" | "IE" | "GR" | "NZ" | "ZA" => "### ### ####",
        "NL" => "## ########",
        "BE" => "#### ## ## ##",
        "CH" => "### ### ## ##",
        "AT" => "#### ######",
        "SE" => "###-### ## ##",
        "NO" => "### ## ###",
        "DK" => "## ## ## ##",
        "FI" => "### ### ####",
        "PL" | "CZ" | "PT" | "BG" => "### ### ###",
        "SK" | "AU" => "#### ### ###",
        "HU" => "## ### ####",
        "RO" => "#### ### ###",
        "RU" => "# (###) ###-##-##",
        "UA" => "### ### ## ##",
        "TR" => "#### ### ## ##",
        "IN" => "##### #####",
        "CN" => "### #### ####",
        "JP" | "KR" => "###-####-####",
        "BR" => "(##) #####-####",
        "MX" => "## #### ####",
        "AR" => "### ####-####",
        "IL" => "###-###-####",
        "SG" | "HK" => "#### ####",
        "TW" => "#### ### ###",
        "AE" => "### ### ####",
        _ => return None,
    })
}

/// The postal codes of the regions DukUI knows.
fn postal_of(region: &str) -> Option<&'static str> {
    Some(match region {
        "US" => "#####-####",
        "CA" => "A#A #A#",
        "GB" => "**** ***",
        "IE" => "A** ****",
        "NL" => "#### AA",
        "JP" => "###-####",
        "PL" => "##-###",
        "BR" => "#####-###",
        "PT" => "####-###",
        "SE" | "CZ" | "SK" | "GR" => "### ##",
        "DE" | "FR" | "IT" | "ES" | "FI" | "TR" | "MX" | "KR" | "UA" => "#####",
        "AT" | "CH" | "BE" | "DK" | "NO" | "AU" | "NZ" | "HU" | "BG" | "ZA" => "####",
        "IN" => "### ###",
        "CN" | "RU" | "SG" | "RO" => "######",
        "IL" => "#######",
        _ => return None,
    })
}

/// A pattern as a field in one region applies it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pattern: InputPattern,
    template: Option<&'static str>,
}

/// The text a field shows, and where each character that counts ends in it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Shaped {
    pub(super) text: String,
    pub(super) ends: Vec<usize>,
}

impl Shaped {
    /// How many characters that count stand before `at`.
    pub(super) fn before(&self, at: usize) -> usize {
        self.ends.partition_point(|&end| end <= at)
    }

    /// Where the cursor stands after `count` characters.
    pub(super) fn place(&self, count: usize) -> usize {
        count.checked_sub(1).and_then(|last| self.ends.get(last)).copied().unwrap_or(0)
    }

    /// Where a cursor that went from `from` to `to` stands: over the
    /// separators, one character on.
    pub(super) fn step(&self, from: usize, to: usize) -> usize {
        let count = self.before(to);
        let count = if to > from && self.place(count) <= from { count + 1 } else { count };
        self.place(count.min(self.ends.len()))
    }
}

impl Shape {
    /// `c` as the pattern writes it.
    fn written(&self, c: char) -> char {
        let c = plain_digit(c);
        match self.pattern {
            InputPattern::Iban | InputPattern::PostalCode | InputPattern::Code(_) => {
                c.to_ascii_uppercase()
            }
            InputPattern::HardwareAddress => c.to_ascii_lowercase(),
            _ => c,
        }
    }

    /// Whether `characters` can be the beginning of a value.
    pub(super) fn fits(&self, characters: &[char]) -> bool {
        let count = characters.len();
        let digits = characters.iter().all(char::is_ascii_digit);
        let letters_and_digits = characters.iter().all(char::is_ascii_alphanumeric);
        let by = |template: &str| {
            let mut places = template.chars().filter(|&c| is_place(c));
            characters.iter().all(|c| match places.next() {
                Some('#') => c.is_ascii_digit(),
                Some('A') => c.is_ascii_alphabetic(),
                Some(_) => c.is_ascii_alphanumeric(),
                None => false,
            })
        };
        match &self.pattern {
            InputPattern::Phone => {
                let number = characters.strip_prefix(&['+']).unwrap_or(characters);
                number.len() <= MOST_PHONE && number.iter().all(char::is_ascii_digit)
            }
            InputPattern::CardNumber => count <= 19 && digits,
            InputPattern::Iban => {
                count <= 34
                    && characters.iter().enumerate().all(|(at, c)| match at {
                        0 | 1 => c.is_ascii_alphabetic(),
                        2 | 3 => c.is_ascii_digit(),
                        _ => c.is_ascii_alphanumeric(),
                    })
            }
            InputPattern::PostalCode => match self.template {
                Some(template) => by(template),
                None => count <= 10 && letters_and_digits,
            },
            InputPattern::IpAddress => fits_address(characters),
            InputPattern::IpAddressPrefix => {
                let slash = characters.iter().position(|&c| c == '/');
                let (address, length) = characters.split_at(slash.unwrap_or(count));
                let length = length.get(1..).unwrap_or_default();
                let most = if address.contains(&':') { 3 } else { 2 };
                fits_address(address)
                    && (slash.is_none() || !address.is_empty())
                    && length.len() <= most
                    && length.iter().all(char::is_ascii_digit)
            }
            InputPattern::Port => count <= 5 && digits,
            InputPattern::HardwareAddress => {
                count <= 12 && characters.iter().all(char::is_ascii_hexdigit)
            }
            InputPattern::Code(Groups(groups)) => {
                count <= groups.iter().sum() && letters_and_digits
            }
            InputPattern::Custom(Template(template)) => by(template),
        }
    }

    /// `characters` with those of `more` put in at `at`, one at a time, each
    /// only where the whole still fits; and how many went in.
    fn put(&self, characters: &mut Vec<char>, at: usize, more: &str) -> usize {
        let mut put = 0;
        for c in more.chars().take(MOST_READ) {
            characters.insert(at + put, self.written(c));
            if self.fits(characters) {
                put += 1;
            } else {
                characters.remove(at + put);
            }
        }
        put
    }

    /// The characters of `text` that count, as far as they fit.
    pub(super) fn kept(&self, text: &str) -> Vec<char> {
        let mut characters = Vec::new();
        self.put(&mut characters, 0, text);
        characters
    }

    /// The separators that stand before the character at `index`.
    fn separators(&self, index: usize, characters: &[char]) -> &'static str {
        // Where a new group of `sizes`, repeated from `repeat`, begins.
        let grouped = |sizes: &[usize]| {
            let mut start = 0;
            sizes.iter().any(|size| {
                start += size;
                start == index
            })
        };
        match &self.pattern {
            InputPattern::CardNumber => {
                let amex = matches!(characters, ['3', '4' | '7', ..]);
                let breaks = if amex { grouped(&[4, 6]) } else { index.is_multiple_of(4) };
                if breaks && index > 0 { " " } else { "" }
            }
            InputPattern::Iban if index > 0 && index.is_multiple_of(4) => " ",
            InputPattern::Code(Groups(groups)) if grouped(groups) => CODE_GAP,
            _ => "",
        }
    }

    /// The separators of `template` before its place `index`.
    fn from_template(template: &str, index: usize) -> String {
        let mut between = String::new();
        let mut places = 0;
        for c in template.chars() {
            if !is_place(c) {
                between.push(c);
                continue;
            }
            if places == index {
                return between;
            }
            places += 1;
            between.clear();
        }
        String::new()
    }

    /// `characters` as the field shows them. A separator shows once the
    /// character after it is there.
    pub(super) fn shaped(&self, characters: &[char]) -> Shaped {
        let template = match &self.pattern {
            InputPattern::Custom(Template(template)) => Some(&**template),
            _ => self.template,
        };
        // A number with a country's code, or longer than the region's own,
        // is grouped as elsewhere.
        let template = template.filter(|template| {
            self.pattern != InputPattern::Phone
                || (characters.first() != Some(&'+')
                    && characters.len() <= template.chars().filter(|&c| is_place(c)).count())
        });
        let mut shaped = Shaped::default();
        for (index, &c) in characters.iter().enumerate() {
            match template {
                Some(template) if self.pattern == InputPattern::PostalCode => {
                    // A British code's last three stand apart, however
                    // long the part before them.
                    if template == "**** ***" {
                        if characters.len() >= 5 && index == characters.len() - 3 {
                            shaped.text.push(' ');
                        }
                    } else {
                        shaped.text.push_str(&Shape::from_template(template, index));
                    }
                }
                Some(template) => shaped.text.push_str(&Shape::from_template(template, index)),
                None if self.pattern == InputPattern::Phone => {
                    // Three, three, then fours.
                    let number =
                        index.saturating_sub(usize::from(characters.first() == Some(&'+')));
                    let breaks =
                        number == 3 || number == 6 || (number > 6 && (number - 6) % 4 == 0);
                    if index > 0 && breaks {
                        shaped.text.push(' ');
                    }
                }
                None if self.pattern == InputPattern::HardwareAddress => {
                    if index > 0 && index % 2 == 0 {
                        shaped.text.push(':');
                    }
                }
                None if self.pattern == InputPattern::IpAddressPrefix && c == '/' => {
                    shaped.text.push(' ');
                }
                None if self.pattern == InputPattern::IpAddressPrefix
                    && index > 0
                    && characters[index - 1] == '/' =>
                {
                    shaped.text.push(' ');
                }
                None => shaped.text.push_str(self.separators(index, characters)),
            }
            shaped.text.push(c);
            shaped.ends.push(shaped.text.len());
        }
        shaped
    }

    /// What the command gets for `characters`.
    pub(super) fn value(&self, characters: &[char]) -> String {
        match self.pattern {
            InputPattern::HardwareAddress => self.shaped(characters).text,
            _ => characters.iter().collect(),
        }
    }

    /// Makes to `characters`, which show as `shaped`, the person's change of
    /// the bytes `range` of that text to `inserted`, with the cursor at
    /// `cursor` before it, and says after how many characters the cursor
    /// then stands. A delete of separators alone takes the character beyond
    /// them, on the side the cursor went.
    pub(super) fn edit(
        &self,
        characters: &mut Vec<char>,
        shaped: &Shaped,
        range: Range<usize>,
        inserted: &str,
        cursor: usize,
    ) -> usize {
        let (from, to) = (shaped.before(range.start), shaped.before(range.end));
        let (from, to) = (from.min(characters.len()), to.min(characters.len()));
        if inserted.is_empty() && from == to {
            if cursor >= range.end && from > 0 {
                characters.remove(from - 1);
                self.settle(characters, from - 1);
                return from - 1;
            }
            if cursor < range.end && from < characters.len() {
                characters.remove(from);
                self.settle(characters, from);
            }
            return from;
        }
        let taken: Vec<char> = characters.drain(from..to).collect();
        let put = self.put(characters, from, inserted);
        // What cannot fit in another's place leaves that one there.
        if put == 0 && !inserted.is_empty() {
            characters.splice(from..from, taken.iter().copied());
            return to;
        }
        self.settle(characters, from + put);
        from + put
    }

    /// Leaves out what no longer fits from `at` on: taking characters out
    /// moves those after them to places that they may not fit.
    fn settle(&self, characters: &mut Vec<char>, at: usize) {
        if !self.fits(characters) {
            let rest: String = characters.split_off(at).into_iter().collect();
            self.put(characters, at, &rest);
        }
    }
}

/// Whether `characters` can begin an IPv4 or an IPv6 address.
fn fits_address(characters: &[char]) -> bool {
    let text: String = characters.iter().collect();
    let hex = |group: &str| group.len() <= 4 && group.bytes().all(|b| b.is_ascii_hexdigit());
    let four = |tail: &str| {
        let parts: Vec<&str> = tail.split('.').collect();
        let last = parts.len() - 1;
        parts.len() <= 4
            && parts.iter().enumerate().all(|(at, part)| {
                (!part.is_empty() || at == last)
                    && part.len() <= 3
                    && part.bytes().all(|b| b.is_ascii_digit())
                    && part.parse::<u16>().map_or(part.is_empty(), |number| number <= 255)
            })
    };
    if !text.contains(':') {
        // Digits and dots are an IPv4 address; letters begin an IPv6 one.
        return if text.contains('.') { four(&text) } else { hex(&text) };
    }
    if text.contains(":::") || text.matches("::").count() > 1 {
        return false;
    }
    let (groups, tail) = match text.rsplit_once(':') {
        Some((groups, tail)) if tail.contains('.') => (groups, four(tail)),
        _ => (text.as_str(), true),
    };
    tail && groups.split(':').count() <= 8 && groups.split(':').all(hex)
}

#[cfg(test)]
mod tests;
