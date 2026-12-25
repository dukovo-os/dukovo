// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A settings file as it is read: each value checked for what its key
//! takes, and what is wrong said by the file's name and the key's.
//!
//! A check that fails gives nothing, so that the caller leaves the key as
//! it was.

use std::collections::BTreeSet;
use std::fmt::Display;
use std::ops::RangeInclusive;

use serde_json::{Map, Value};

/// How many mistakes of one file are said. A file a person writes has a
/// few; one that is no settings file at all would fill the log.
const WRONG_MOST: usize = 64;

/// How many bytes a line about a mistake has at the most: the file, the
/// key and a value worth reading. A longer value is cut.
const LINE_MOST: usize = 512;

/// One file as it is read: its name, and what was found wrong in it.
#[derive(Debug)]
pub struct Reading<'a> {
    file: &'a str,
    wrong: Vec<String>,
    /// How many mistakes were found beyond [`WRONG_MOST`].
    more: usize,
}

/// The keys of the settings file `file`, whose text is `text`.
///
/// # Errors
///
/// The line that says why the text is no settings file.
pub fn object_of(file: &str, text: &str) -> Result<Map<String, Value>, String> {
    // An empty file sets nothing, as one that is not there.
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(root)) => Ok(root),
        Ok(_) => Err(format!("{file}: not a JSON object")),
        Err(error) => Err(format!("{file}: not JSON: {error}")),
    }
}

/// `line` fit for a terminal and a log: cut to [`LINE_MOST`] bytes, with
/// a question mark for each control character, which a value from the
/// file may hold.
fn plain(line: &str) -> String {
    let mut end = line.len().min(LINE_MOST);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    let cut = line[..end].chars().map(|letter| if letter.is_control() { '?' } else { letter });
    let mut plain: String = cut.collect();
    if end < line.len() {
        plain.push_str("...");
    }
    plain
}

impl<'a> Reading<'a> {
    /// The reading of the file `file`, with nothing wrong yet.
    pub fn new(file: &'a str) -> Reading<'a> {
        Reading { file, wrong: Vec::new(), more: 0 }
    }

    /// What was wrong in the file, a line for each thing.
    pub fn into_wrong(mut self) -> Vec<String> {
        if self.more > 0 {
            self.wrong.push(format!("{}: and {} more mistakes", self.file, self.more));
        }
        self.wrong
    }

    /// Notes that the file is wrong in the way `why` says.
    pub fn note(&mut self, why: impl Display) {
        if self.wrong.len() == WRONG_MOST {
            self.more += 1;
            return;
        }
        self.wrong.push(plain(&format!("{}: {why}", self.file)));
    }

    /// Notes that the value of `key` is wrong in the way `why` says.
    pub fn complain(&mut self, key: &str, why: impl Display) {
        self.note(format_args!("`{key}` {why}"));
    }

    /// The keys of `value`, which is to be an object.
    pub fn object<'v>(&mut self, key: &str, value: &'v Value) -> Option<&'v Map<String, Value>> {
        let object = value.as_object();
        if object.is_none() {
            self.complain(key, "is not an object");
        }
        object
    }

    /// `value`, which is to be a whole number in `range`.
    pub fn whole(&mut self, key: &str, value: &Value, range: &RangeInclusive<u32>) -> Option<u32> {
        let whole = value.as_u64().and_then(|whole| u32::try_from(whole).ok());
        let whole = whole.filter(|whole| range.contains(whole));
        if whole.is_none() {
            let (least, most) = (range.start(), range.end());
            self.complain(
                key,
                format_args!("is {value}, not a whole number from {least} to {most}"),
            );
        }
        whole
    }

    /// `value`, which is to be a number in `range`.
    pub fn number(&mut self, key: &str, value: &Value, range: &RangeInclusive<f64>) -> Option<f64> {
        let number = value.as_f64().filter(|number| range.contains(number));
        if number.is_none() {
            let (least, most) = (range.start(), range.end());
            self.complain(key, format_args!("is {value}, not a number from {least} to {most}"));
        }
        number
    }

    /// `value`, which is to be true or false.
    pub fn flag(&mut self, key: &str, value: &Value) -> Option<bool> {
        let flag = value.as_bool();
        if flag.is_none() {
            self.complain(key, format_args!("is {value}, not true or false"));
        }
        flag
    }

    /// `value`, which is to be a file's `fixed`: a list of keys that
    /// `is_key` knows, one of which is `example`.
    pub fn fixed(
        &mut self,
        value: &Value,
        is_key: impl Fn(&str) -> bool,
        example: &str,
    ) -> BTreeSet<String> {
        let Some(list) = value.as_array() else {
            self.complain("fixed", format_args!("is {value}, not a list of keys"));
            return BTreeSet::new();
        };
        let mut keys = BTreeSet::new();
        for entry in list {
            match entry.as_str().filter(|key| is_key(key)) {
                Some(key) => {
                    keys.insert(key.to_owned());
                }
                None => self.complain(
                    "fixed",
                    format_args!("has {entry}, not a key such as \"{example}\""),
                ),
            }
        }
        keys
    }

    /// `value`, which is to be one of `words`, with what each stands
    /// for.
    pub fn word<T: Copy>(&mut self, key: &str, value: &Value, words: &[(&str, T)]) -> Option<T> {
        let word = value.as_str().and_then(|word| words.iter().find(|(its, _)| *its == word));
        if word.is_none() {
            let (last, others) =
                words.split_last().map_or(("", &[][..]), |(last, others)| (last.0, others));
            let others: Vec<String> =
                others.iter().map(|(word, _)| format!("\"{word}\"")).collect();
            self.complain(key, format_args!("is {value}, not {} or \"{last}\"", others.join(", ")));
        }
        word.map(|(_, stands_for)| *stands_for)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_value_of_the_wrong_kind_is_named_with_its_file_and_key() {
        let mut reading = Reading::new("personal");
        assert_eq!(reading.flag("a.on", &json!(true)), Some(true));
        assert_eq!(reading.flag("a.on", &json!("yes")), None);
        assert_eq!(reading.whole("a.size", &json!(70), &(24..=64)), None);
        assert_eq!(reading.number("a.speed", &json!(-0.5), &(-1.0..=1.0)), Some(-0.5));
        let words = [("left", 1), ("right", 2), ("both", 3)];
        assert_eq!(reading.word("a.side", &json!("right"), &words), Some(2));
        assert_eq!(reading.word("a.side", &json!("up"), &words), None);
        assert_eq!(
            reading.into_wrong(),
            [
                "personal: `a.on` is \"yes\", not true or false",
                "personal: `a.size` is 70, not a whole number from 24 to 64",
                "personal: `a.side` is \"up\", not \"left\", \"right\" or \"both\"",
            ]
        );
    }

    #[test]
    fn a_line_is_cut_and_holds_no_control_character() {
        let mut reading = Reading::new("personal");
        reading.flag("a\u{1b}[31m", &json!("\u{9b}é".repeat(4000)));
        let wrong = reading.into_wrong();
        assert_eq!(wrong.len(), 1);
        assert!(wrong[0].starts_with("personal: `a?[31m` is \"?é?é"), "{}", wrong[0]);
        assert!(wrong[0].len() <= LINE_MOST + 3 && wrong[0].ends_with("..."));
        assert!(!wrong[0].chars().any(char::is_control));
    }

    #[test]
    fn a_file_with_very_many_mistakes_has_them_counted_and_not_all_said() {
        let mut reading = Reading::new("personal");
        for at in 0..1000 {
            reading.complain(&format!("a.{at}"), "is not a setting");
        }
        let wrong = reading.into_wrong();
        assert_eq!(wrong.len(), WRONG_MOST + 1);
        assert_eq!(wrong[WRONG_MOST], "personal: and 936 more mistakes");
    }

    #[test]
    fn what_is_no_object_of_keys_is_no_settings_file() {
        assert_eq!(object_of("f", "[]").unwrap_err(), "f: not a JSON object");
        assert!(object_of("f", "{ nope").unwrap_err().starts_with("f: not JSON: "));
        assert_eq!(object_of("f", r#"{"a": 1}"#).unwrap()["a"], 1);
    }
}
