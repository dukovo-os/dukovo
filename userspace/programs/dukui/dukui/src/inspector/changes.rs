// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a command changed in a stored model, field by field, in words:
//! "4 items became 5: { title: "Ideas" } at place 3".
//!
//! A model's state is the app's own type, which only a `#[stored]` one has a
//! form of that can be read: the one its file has. So two of those are
//! compared, from before the command and from after it.

use std::fmt;

use toml::Value;

use super::record::cut_to;
use super::seen::message;
use crate::Text;
use crate::stored::encode::Tree;

/// The most fields told of one model: those that changed, then others.
const FIELDS: usize = 12;

/// How long the text of a value may be, in bytes.
const LONGEST: usize = 80;

/// A field of a model, and what became of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Field {
    /// Its name with its model's, as in the app's code.
    pub(crate) name: String,
    pub(crate) says: Text,
}

/// What became of the fields of `model`, which was `before` and is `after`.
pub(crate) fn changes(model: &str, before: &Tree, after: &Tree) -> Vec<Field> {
    let (Tree::Record(was), Tree::Record(is)) = (before, after) else {
        return vec![Field { name: model.to_owned(), says: became(Some(before), Some(after)) }];
    };
    // One that holds nothing has no field in the file.
    let mut names: Vec<&String> = was.keys().chain(is.keys()).collect();
    names.sort_unstable();
    names.dedup();
    names.sort_by_key(|name| was.get(*name) == is.get(*name));
    let field = |name: &String| Field {
        name: format!("{model}.{name}"),
        says: became(was.get(name), is.get(name)),
    };
    names.into_iter().take(FIELDS).map(field).collect()
}

/// What became of a value, of which there may have been none.
fn became(was: Option<&Tree>, is: Option<&Tree>) -> Text {
    if was == is {
        return message("kept").arg("value", in_code(is));
    }
    match (was, is) {
        (Some(Tree::List(was)), Some(Tree::List(is))) => list_became(was, is),
        (Some(Tree::Map(was)), Some(Tree::Map(is))) => {
            let counts = message("count-became").arg("was", was.len()).arg("is", is.len());
            let more = is.keys().find(|key| !was.contains_key(*key)).map(|key| (key, "added"));
            let gone = was.keys().find(|key| !is.contains_key(*key)).map(|key| (key, "removed"));
            let other = is.iter().find(|(key, is)| was.get(*key) != Some(*is));
            match more.or(gone).or(other.map(|(key, _)| (key, "changed"))) {
                Some((key, how)) => {
                    let key = cut_to(LONGEST, format_args!("{key:?}"));
                    let which = message(&format!("key-{how}")).arg("key", key);
                    message("with").arg("what", counts).arg("which", which)
                }
                None => counts,
            }
        }
        _ => message("became").arg("was", in_code(was)).arg("is", in_code(is)),
    }
}

fn list_became(was: &[Tree], is: &[Tree]) -> Text {
    let same = was.iter().zip(is).take_while(|(was, is)| was == is).count();
    // The one more, or the one less, where the others are as they were.
    let one_more = is.len() == was.len() + 1 && was[same..] == is[same + 1..];
    let one_less = was.len() == is.len() + 1 && is[same..] == was[same + 1..];
    let counts = message("count-became").arg("was", was.len()).arg("is", is.len());
    let which = |name: &str, item: &Tree| {
        message(name).arg("item", in_code(Some(item))).arg("place", same + 1)
    };
    let which = match () {
        () if one_more => which("item-added", &is[same]),
        () if one_less => which("item-removed", &was[same]),
        () if was.len() == is.len() => {
            return which("item-became", &is[same]).arg("was", in_code(Some(&was[same])));
        }
        () => return counts,
    };
    message("with").arg("what", counts).arg("which", which)
}

/// `value` much as the app's code would write it, cut short.
fn in_code(value: Option<&Tree>) -> Text {
    match value {
        Some(value) if !is_none(value) => {
            Text::data(&cut_to(LONGEST, format_args!("{}", InCode(value))))
        }
        _ => message("nothing"),
    }
}

/// Whether `value` is a `None` as a stored value has it, for TOML has no
/// word for that.
fn is_none(value: &Tree) -> bool {
    let Tree::Leaf(Value::Table(fields)) = value else { return false };
    fields.len() == 1 && fields.get("none").and_then(Value::as_bool) == Some(true)
}

struct InCode<'a>(&'a Tree);

impl fmt::Display for InCode<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            value if is_none(value) => f.write_str("None"),
            Tree::Leaf(Value::String(text)) => write!(f, "{text:?}"),
            Tree::Leaf(value) => write!(f, "{value}"),
            Tree::Digits(digits) => f.write_str(digits),
            Tree::List(items) => {
                f.write_str("[")?;
                for (at, item) in items.iter().enumerate() {
                    let comma = if at > 0 { ", " } else { "" };
                    write!(f, "{comma}{}", InCode(item))?;
                }
                f.write_str("]")
            }
            Tree::Map(fields) | Tree::Record(fields) => {
                f.write_str("{")?;
                for (at, (name, value)) in fields.iter().enumerate() {
                    let comma = if at > 0 { "," } else { "" };
                    write!(f, "{comma} {name}: {}", InCode(value))?;
                }
                f.write_str(" }")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Serialize;

    use super::*;
    use crate::i18n::Translations;

    #[derive(Serialize)]
    struct Note {
        title: &'static str,
    }

    #[derive(Serialize)]
    struct Library {
        notes: Vec<Note>,
        selected: Option<u32>,
        name: &'static str,
    }

    fn library(notes: &[&'static str], selected: Option<u32>) -> Tree {
        let notes = notes.iter().map(|title| Note { title }).collect();
        Tree::of(&Library { notes, selected, name: "Mine" }).unwrap()
    }

    /// What changed, as the inspector shows it.
    fn told(before: &Tree, after: &Tree) -> Vec<String> {
        let english = Translations::english();
        changes("Library", before, after)
            .into_iter()
            .map(|field| {
                let says = english.format(&field.says).replace(['\u{2068}', '\u{2069}'], "");
                format!("{}: {says}", field.name)
            })
            .collect()
    }

    #[test]
    fn a_field_that_changed_is_told_before_those_that_did_not() {
        let before = library(&["Groceries", "Duke"], Some(2));
        let after = library(&["Groceries", "Ideas", "Duke"], Some(2));
        assert_eq!(
            told(&before, &after),
            [
                "Library.notes: 2 items became 3: { title: \"Ideas\" } at place 2",
                "Library.name: \"Mine\", unchanged",
                "Library.selected: 2, unchanged",
            ]
        );
        assert_eq!(
            told(&after, &before)[0],
            "Library.notes: 3 items became 2: { title: \"Ideas\" } is gone from place 2"
        );
    }

    #[test]
    fn a_list_s_item_and_a_value_that_become_others_are_told_with_both() {
        let one = library(&["Groceries", "Duke"], None);
        let other = library(&["Groceries", "Lake"], Some(1));
        let told = told(&one, &other);
        assert_eq!(
            told[0],
            "Library.notes: { title: \"Duke\" } at place 2 became { title: \"Lake\" }"
        );
        assert_eq!(told[1], "Library.selected: nothing became 1");
        // Several at once are told by their count alone.
        let several = library(&["Lake", "Duke", "Ideas", "Books"], None);
        assert_eq!(self::told(&one, &several)[0], "Library.notes: 2 items became 4");
    }

    #[test]
    fn a_long_value_is_cut_and_many_fields_are_told_in_part() {
        let long = |text: &str| Tree::of(&[text.repeat(500)]).unwrap();
        let text = told(&long("a"), &long("b"));
        assert!(text[0].len() < 1_000, "{}", text[0].len());
        let many = |n: u32| {
            let fields =
                (0..40).map(|at| (format!("f{at:02}"), Tree::Leaf(Value::Integer(n.into()))));
            Tree::Record(fields.collect())
        };
        assert_eq!(changes("Many", &many(1), &many(2)).len(), FIELDS);
    }
}
