// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command group whose arguments `dukui-value` reads: one that holds a
//! value of every type a command's argument can have.

use std::collections::BTreeMap;
use std::time::Duration;

use dukui::dynamic::Command;
use dukui::layout::{Point, Transform};
use dukui::style::Color;
use dukui::time::{Date, Time, Weekday};
use dukui::{CommandArg, Commands, DateTime, Decimal, Keys, QueryValue, Url};

/// An ID, as an app's rows have one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CommandArg)]
pub struct RowId(u64);

/// A row, whose rows nest as deep as the bytes say.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub enum Row {
    /// One without anything in it.
    Empty,
    /// A folder of others.
    Folder {
        /// The rows in it.
        rows: Vec<Row>,
    },
}

/// The numbers, each width of them.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub struct Numbers {
    small: (i8, u8, i16, u16),
    middle: (i32, u32, f32),
    large: (i64, u64, f64),
    huge: (i128, u128),
}

/// The types that are written as text or as a count.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub struct Words {
    text: String,
    letter: char,
    price: Decimal,
    link: Option<Url>,
    color: Color,
    day: Weekday,
}

/// The counts of time, and the records of DukUI's own.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub struct Moments {
    due: Date,
    at: Time,
    changed: Option<DateTime>,
    lasts: Duration,
    place: Vec<Point>,
    turned: Transform,
}

/// The commands the target reads.
#[derive(Commands)]
#[commands(prefix = "fuzz")]
pub enum FuzzCommand {
    /// Takes nothing.
    Clear,
    /// Takes the keys of a selection.
    Delete(Keys<RowId>),
    /// Takes a record.
    SetNumbers(Numbers),
    /// Takes two fields.
    SetWords {
        /// The row.
        row: RowId,
        /// Its words.
        #[value]
        words: Words,
    },
    /// Takes records inside a record.
    SetMoments(Moments),
}

/// The IDs of the commands, which the first byte of an input picks from.
pub const IDS: [&str; 5] =
    ["fuzz.clear", "fuzz.delete", "fuzz.set-numbers", "fuzz.set-words", "fuzz.set-moments"];

/// A command of each kind, encoded.
///
/// # Panics
///
/// Never: every value has an encoding.
#[must_use]
pub fn seeds() -> Vec<Command> {
    let numbers = Numbers {
        small: (-1, 255, i16::MIN, 24),
        middle: (-25, 65_536, 0.5),
        large: (i64::MIN, u64::MAX, -1.5),
        huge: (i128::MIN, u128::MAX),
    };
    let words = Words {
        text: "Größe".to_owned(),
        letter: 'é',
        price: "12.50".parse().expect("a decimal"),
        link: Some(Url::parse("https://example.org/a").expect("a URL")),
        color: Color::parse("color(display-p3 1 0.25 0.1)").expect("a color"),
        day: Weekday::Friday,
    };
    let moments = Moments {
        due: Date::new(1969, 12, 31).expect("a day"),
        at: Time::new(9, 30),
        changed: Some("2026-12-08T04:58:00.5Z".parse().expect("an instant")),
        lasts: Duration::from_millis(1500),
        place: vec![Point { x: 1.0, y: 2.0 }],
        turned: Transform { scale: 2.0, ..Transform::default() },
    };
    let commands = [
        FuzzCommand::Clear,
        FuzzCommand::Delete([RowId(1), RowId(u64::MAX)].into()),
        FuzzCommand::SetNumbers(numbers),
        FuzzCommand::SetWords { row: RowId(7), words },
        FuzzCommand::SetMoments(moments),
    ];
    commands.iter().map(|command| Command::of(command).expect("it has an encoding")).collect()
}

/// An encoding that was read, as its lists, its records and the bytes of
/// everything else.
#[derive(Debug, PartialEq, Eq)]
enum Item<'a> {
    Leaf(&'a [u8]),
    List(Vec<Item<'a>>),
    /// The fields by the bytes of their encoded names.
    Record(BTreeMap<&'a [u8], Item<'a>>),
}

impl<'a> Item<'a> {
    /// Takes the next item off the front of `bytes`, which were read, so
    /// they hold it whole. Of the tags, only a large integer's is kept.
    fn take(bytes: &mut &'a [u8]) -> Item<'a> {
        let whole = *bytes;
        let (major, form) = (whole[0] >> 5, whole[0] & 0x1f);
        let width = if form < 24 { 0 } else { 1 << (form - 24) };
        let (head, rest) = whole.split_at(1 + width);
        let count = head[1..].iter().fold(0, |count, byte| count << 8 | usize::from(*byte));
        let count = if width == 0 { usize::from(form) } else { count };
        *bytes = rest;
        match major {
            2 | 3 => *bytes = &rest[count..],
            4 => return Item::List((0..count).map(|_| Item::take(bytes)).collect()),
            5 => {
                let field = |_| {
                    let name = *bytes;
                    Item::take(bytes);
                    (&name[..name.len() - bytes.len()], Item::take(bytes))
                };
                return Item::Record((0..count).map(field).collect());
            }
            6 if count > 3 => return Item::take(bytes),
            6 => drop(Item::take(bytes)),
            _ => {}
        }
        Item::Leaf(&whole[..whole.len() - bytes.len()])
    }

    /// Whether each value that both hold has the same bytes in both: one of
    /// them may have fields that the other does not.
    fn agrees_with(&self, other: &Item<'_>) -> bool {
        match (self, other) {
            (Item::List(items), Item::List(others)) => {
                items.len() == others.len()
                    && items.iter().zip(others).all(|(item, other)| item.agrees_with(other))
            }
            (Item::Record(fields), Item::Record(others)) => fields
                .iter()
                .all(|(name, field)| others.get(name).is_none_or(|other| field.agrees_with(other))),
            (Item::Leaf(leaf), Item::Leaf(other)) => leaf == other,
            _ => false,
        }
    }
}

/// Whether `encoded`, the encoding of the value that `sent` was read as, has
/// each value of it that `sent` holds in the same bytes: a value has no
/// second encoding that is read.
#[must_use]
pub fn is_the_one_encoding(sent: &[u8], encoded: &[u8]) -> bool {
    let (mut sent, mut encoded) = (sent, encoded);
    Item::take(&mut sent).agrees_with(&Item::take(&mut encoded))
}

#[cfg(test)]
mod tests {
    use super::is_the_one_encoding;

    #[test]
    fn another_text_of_a_value_is_another_encoding() {
        // {"a": "#fff"} and {"a": "#ffffff"}
        let (short, long) = (b"\xa1\x61a\x64#fff", b"\xa1\x61a\x67#ffffff");
        assert!(is_the_one_encoding(long, long));
        assert!(!is_the_one_encoding(short, long));
        // A field that one of them does not have, a tag that is skipped,
        // and a large integer.
        assert!(is_the_one_encoding(b"\xa2\x61a\x01\x61b\x02", b"\xa2\x61a\x01\x61c\x03"));
        assert!(is_the_one_encoding(b"\x81\xda\x54\x74\x00\x01\x07", b"\x81\x07"));
        let big = b"\xc2\x49\x01\x00\x00\x00\x00\x00\x00\x00\x00";
        assert!(is_the_one_encoding(big, big));
    }
}
