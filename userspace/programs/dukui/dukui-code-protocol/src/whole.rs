// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is asked of a text as a whole, as to bring versions of it together:
//! its lists, its names and how many errors it has.

use std::ops::Range;

use crate::fields::{Fields, Malformed, put_offset, put_range};

/// The most items that all the lists of a text may have for them to be told,
/// and the most names. A text with more gets no answer rather than a part of
/// one.
pub const ITEMS_MAX: usize = 1 << 16;
/// See [`ITEMS_MAX`].
pub const NAMES_MAX: usize = 1 << 17;

/// The longest [`Defined::within`]. An app keeps it for each name.
pub const WITHIN_MAX: usize = 128;

/// The bytes of a [`List`] without its items, of an [`Item`], of a
/// [`Defined`] and of a name that is used.
const LIST_BYTES: usize = 6;
const ITEM_BYTES: usize = 16;
const DEFINED_BYTES: usize = 17;
const USED_BYTES: usize = 8;

/// What is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Question {
    /// Its lists, and how many errors it has.
    Structure = 1,
    /// The names that it defines and uses.
    Names = 2,
    /// How many errors it has, alone.
    Errors = 3,
}

impl Question {
    const ALL: [Question; 3] = [Question::Structure, Question::Names, Question::Errors];

    pub(crate) fn read(fields: &mut Fields<'_>) -> Result<Question, Malformed> {
        let number = fields.byte()?;
        Question::ALL.into_iter().find(|question| *question as u8 == number).ok_or(Malformed)
    }
}

/// What a [`Question`] is answered with: nothing where the text has no
/// grammar, more than may be told, or takes too long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// To [`Question::Structure`].
    Structure(Option<Structure>),
    /// To [`Question::Names`].
    Names(Option<Names>),
    /// To [`Question::Errors`].
    Errors(Option<usize>),
}

/// The lists of a text, and its errors.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Structure {
    /// Its lists, in any order; one may lie in another.
    pub lists: Vec<List>,
    /// How many parts of the text the grammar has no place for, and how many
    /// it misses.
    pub errors: usize,
}

/// A list, which has an item at least.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    /// Its items, in order and apart.
    pub items: Vec<Item>,
    /// Whether their order has a meaning.
    pub ordered: bool,
    /// What separates two of them beside spaces: a sign of ASCII.
    pub separator: Option<char>,
}

/// An item of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// All of it, with the comments above it.
    pub range: Range<usize>,
    /// What tells it from the others, which is a part of it.
    pub key: Range<usize>,
}

/// The names of a text, in order and apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    /// Those that it defines.
    pub defined: Vec<Defined>,
    /// Those that it uses. One may be defined at the same place.
    pub used: Vec<Range<usize>>,
}

/// A name that a text defines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defined {
    /// Where.
    pub at: Range<usize>,
    /// Where it says what the name belongs to, as the type of a method: at
    /// most [`WITHIN_MAX`] bytes, and none for the whole text. `None` for a
    /// name that may be defined there more than once, such as an argument.
    pub within: Option<Range<usize>>,
}

/// Takes ranges that are in order, apart and not empty.
struct Apart(usize);

impl Apart {
    fn take(&mut self, range: Range<usize>) -> Result<Range<usize>, Malformed> {
        if range.is_empty() || range.start < self.0 {
            return Err(Malformed);
        }
        self.0 = range.end;
        Ok(range)
    }
}

impl Structure {
    fn read(fields: &mut Fields<'_>) -> Result<Structure, Malformed> {
        let errors = fields.word()? as usize;
        let count = fields.count(LIST_BYTES + ITEM_BYTES, ITEMS_MAX)?;
        let mut left = ITEMS_MAX;
        let mut lists = Vec::with_capacity(count);
        for _ in 0..count {
            let ordered = flag(fields)?;
            let separator = match fields.byte()? {
                0 => None,
                sign if sign.is_ascii_punctuation() => Some(char::from(sign)),
                _ => return Err(Malformed),
            };
            let count = fields.count(ITEM_BYTES, left)?;
            left -= count;
            let mut apart = Apart(0);
            let item = |_| {
                let (range, key) = (apart.take(fields.range()?)?, fields.range()?);
                let is_in_it = range.start <= key.start && key.end <= range.end;
                if is_in_it { Ok(Item { range, key }) } else { Err(Malformed) }
            };
            let items = (0..count).map(item).collect::<Result<Vec<_>, _>>()?;
            if items.is_empty() {
                return Err(Malformed);
            }
            lists.push(List { items, ordered, separator });
        }
        Ok(Structure { lists, errors })
    }

    fn write(&self, out: &mut Vec<u8>) {
        put_offset(out, self.errors);
        put_offset(out, self.lists.len());
        for List { items, ordered, separator } in &self.lists {
            out.push(u8::from(*ordered));
            // The tables have no other separators.
            out.push(separator.and_then(|sign| u8::try_from(sign).ok()).unwrap_or(0));
            put_offset(out, items.len());
            for Item { range, key } in items {
                put_range(out, range);
                put_range(out, key);
            }
        }
    }
}

impl Names {
    fn read(fields: &mut Fields<'_>) -> Result<Names, Malformed> {
        let mut apart = Apart(0);
        let count = fields.count(DEFINED_BYTES, NAMES_MAX)?;
        let defined = |_| {
            let at = apart.take(fields.range()?)?;
            let within = match (flag(fields)?, fields.range()?) {
                (true, range) if range.len() <= WITHIN_MAX => Some(range),
                (false, Range { start: 0, end: 0 }) => None,
                _ => return Err(Malformed),
            };
            Ok(Defined { at, within })
        };
        let defined = (0..count).map(defined).collect::<Result<Vec<_>, _>>()?;
        let mut apart = Apart(0);
        let count = fields.count(USED_BYTES, NAMES_MAX)?;
        let used = (0..count).map(|_| apart.take(fields.range()?)).collect::<Result<_, _>>()?;
        Ok(Names { defined, used })
    }

    fn write(&self, out: &mut Vec<u8>) {
        put_offset(out, self.defined.len());
        for Defined { at, within } in &self.defined {
            put_range(out, at);
            out.push(u8::from(within.is_some()));
            put_range(out, within.as_ref().unwrap_or(&(0..0)));
        }
        put_offset(out, self.used.len());
        for name in &self.used {
            put_range(out, name);
        }
    }
}

impl Answer {
    /// Which question it answers.
    #[must_use]
    pub fn question(&self) -> Question {
        match self {
            Answer::Structure(_) => Question::Structure,
            Answer::Names(_) => Question::Names,
            Answer::Errors(_) => Question::Errors,
        }
    }

    /// The answer that there is none.
    #[must_use]
    pub fn none(question: Question) -> Answer {
        match question {
            Question::Structure => Answer::Structure(None),
            Question::Names => Answer::Names(None),
            Question::Errors => Answer::Errors(None),
        }
    }

    /// Every place of the text that it names.
    pub fn places(&self) -> impl Iterator<Item = &Range<usize>> {
        let structure = if let Answer::Structure(told) = self { told.as_ref() } else { None };
        let names = if let Answer::Names(told) = self { told.as_ref() } else { None };
        let items = structure.into_iter().flat_map(|told| &told.lists).flat_map(|list| &list.items);
        let defined = names.into_iter().flat_map(|names| &names.defined);
        let used = names.into_iter().flat_map(|names| &names.used);
        items
            .flat_map(|item| [&item.range, &item.key])
            .chain(defined.flat_map(|name| [&name.at].into_iter().chain(&name.within)))
            .chain(used)
    }

    pub(crate) fn read(fields: &mut Fields<'_>) -> Result<Answer, Malformed> {
        let question = Question::read(fields)?;
        if !flag(fields)? {
            return Ok(Answer::none(question));
        }
        Ok(match question {
            Question::Structure => Answer::Structure(Some(Structure::read(fields)?)),
            Question::Names => Answer::Names(Some(Names::read(fields)?)),
            Question::Errors => Answer::Errors(Some(fields.word()? as usize)),
        })
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.push(self.question() as u8);
        match self {
            Answer::Structure(Some(structure)) => {
                out.push(1);
                structure.write(out);
            }
            Answer::Names(Some(names)) => {
                out.push(1);
                names.write(out);
            }
            Answer::Errors(Some(errors)) => {
                out.push(1);
                put_offset(out, *errors);
            }
            Answer::Structure(None) | Answer::Names(None) | Answer::Errors(None) => out.push(0),
        }
    }
}

/// A byte that is 0 or 1.
fn flag(fields: &mut Fields<'_>) -> Result<bool, Malformed> {
    match fields.byte()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Malformed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::FRAME_MAX;

    fn read(answer: &Answer) -> Result<Answer, Malformed> {
        let mut out = Vec::new();
        answer.write(&mut out);
        let mut fields = Fields(&out);
        let read = Answer::read(&mut fields)?;
        fields.end()?;
        Ok(read)
    }

    fn list(items: &[(Range<usize>, Range<usize>)]) -> Answer {
        let item = |(range, key): &(Range<usize>, Range<usize>)| Item {
            range: range.clone(),
            key: key.clone(),
        };
        let items = items.iter().map(item).collect();
        let list = List { items, ordered: false, separator: Some(',') };
        Answer::Structure(Some(Structure { lists: vec![list], errors: 0 }))
    }

    fn defined(at: Range<usize>, within: Option<Range<usize>>) -> Answer {
        let names = Names { defined: vec![Defined { at, within }], used: Vec::new() };
        Answer::Names(Some(names))
    }

    #[test]
    fn items_are_in_order_apart_and_have_their_keys() {
        assert!(read(&list(&[(2..5, 2..3), (5..9, 7..9)])).is_ok());
        for items in [
            &[][..],
            &[(2..2, 2..2)],
            &[(2..5, 1..3)],
            &[(2..5, 4..6)],
            &[(2..5, 2..3), (4..9, 4..5)],
            &[(5..9, 5..9), (2..5, 2..3)],
        ] {
            assert_eq!(read(&list(items)), Err(Malformed), "{items:?}");
        }
    }

    #[test]
    fn what_a_name_belongs_to_is_short_and_is_there_or_not() {
        for within in [None, Some(0..0), Some(7..7 + WITHIN_MAX)] {
            let answer = defined(3..4, within);
            assert_eq!(read(&answer).as_ref(), Ok(&answer));
        }
        assert_eq!(read(&defined(3..4, Some(7..8 + WITHIN_MAX))), Err(Malformed));
        assert_eq!(read(&defined(3..3, None)), Err(Malformed));
    }

    #[test]
    fn the_longest_answers_fit_in_a_message() {
        let longest = |lists: usize, items: usize| lists * LIST_BYTES + items * ITEM_BYTES;
        assert!(longest(ITEMS_MAX, ITEMS_MAX) < FRAME_MAX / 2);
        const { assert!(NAMES_MAX * (DEFINED_BYTES + USED_BYTES) < FRAME_MAX - 64) };
        let items = vec![(0..1, 0..1); ITEMS_MAX + 1];
        assert_eq!(read(&list(&items)), Err(Malformed));
    }
}
