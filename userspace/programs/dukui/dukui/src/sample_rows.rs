// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `sample_rows!("previews/week.csv")`: rows for a preview, a test or an
//! app whose real source is still to be written, from a file of the
//! project.
//!
//! The file is built into the program, so `dukovo preview` shows a saved
//! change of it as it shows one of the code. A file of JSON holds a list of
//! objects. One of CSV holds a row in each line, with the names of the
//! columns in the first, as a spreadsheet writes it (RFC 4180): a cell with
//! a comma, a quote or a line end in it stands in quotes.
//!
//! A row is a type that derives serde's `Deserialize`. When a row does not
//! fit it, the panic names the file, the line and the column.

use serde::Deserializer;
use serde::de::value::Error as Refused;
use serde::de::{DeserializeOwned, DeserializeSeed, Error, IntoDeserializer, MapAccess};
use serde::de::{Unexpected, Visitor};
use serde::forward_to_deserialize_any;

/// The rows of a file of the project, as a `Vec` of a type that derives
/// serde's `Deserialize`: `let week: Vec<Day> = sample_rows!("previews/week.csv");`.
///
/// The file is JSON (`.json`, a list of objects) or CSV (`.csv`, with the
/// names of the columns in its first line), and its path begins at the folder
/// of `Cargo.toml`. An empty cell is `None`, or an empty text. A column that no
/// field is named after is passed over.
///
/// # Panics
///
/// When a row does not fit the type. The message names the line and the
/// column.
#[macro_export]
macro_rules! sample_rows {
    ($file:literal) => {
        $crate::__private::sample_rows(
            $file,
            ::core::include_str!(::core::concat!(::core::env!("CARGO_MANIFEST_DIR"), "/", $file)),
        )
    };
}

/// The rows in `text`, which the file `name` holds.
///
/// # Panics
///
/// When they are not rows of `T`.
#[track_caller]
#[must_use]
pub fn read<T: DeserializeOwned>(name: &str, text: &str) -> Vec<T> {
    // A spreadsheet may begin its file with the mark of UTF-8.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rows = match name.rsplit_once('.') {
        Some((_, "json")) => serde_json::from_str(text).map_err(|error| format!("{name}: {error}")),
        Some((_, "csv")) => rows_of(text).map_err(|error| format!("{name}, {error}")),
        _ => Err(format!("{name} is no file of rows: one ends in .json or .csv")),
    };
    // A closure would be told as the place of the panic, in this file.
    match rows {
        Ok(rows) => rows,
        Err(error) => panic!("{error}"),
    }
}

/// The rows of a file of CSV, or the line and what is wrong with it.
fn rows_of<T: DeserializeOwned>(text: &str) -> Result<Vec<T>, String> {
    let mut lines = lines(text)?.into_iter();
    let Some((_, names)) = lines.next() else {
        return Err("line 1: the names of the columns are missing".to_owned());
    };
    // Where a comma is the decimal mark, a spreadsheet writes this for one.
    if let [name] = names.as_slice()
        && let Some(mark) = [";", "\t"].into_iter().find(|mark| name.contains(mark))
    {
        return Err(format!("line 1: a comma goes between two columns, and here is {mark:?}"));
    }
    let row = |(line, cells): (usize, Vec<String>)| {
        if cells.len() != names.len() {
            let (named, held) = (names.len(), cells.len());
            return Err(format!("line {line}: line 1 has columns: {named}, this line has: {held}"));
        }
        T::deserialize(Row { names: &names, cells: &cells, at: 0 })
            .map_err(|error| format!("line {line}: {error}"))
    };
    lines.map(row).collect()
}

/// The cells of each line that has any, with the number of the line.
fn lines(text: &str) -> Result<Vec<(usize, Vec<String>)>, String> {
    let mut lines = Vec::new();
    let mut letters = text.chars().peekable();
    let mut line = 1;
    while letters.peek().is_some() {
        let began = line;
        let mut cells = Vec::new();
        loop {
            let mut cell = String::new();
            if letters.next_if_eq(&'"').is_some() {
                loop {
                    match letters.next() {
                        Some('"') if letters.next_if_eq(&'"').is_none() => break,
                        Some(letter) => {
                            line += usize::from(letter == '\n');
                            cell.push(letter);
                        }
                        None => return Err(format!("line {began}: a quote is not closed")),
                    }
                }
            }
            while let Some(letter) = letters.next_if(|letter| !matches!(letter, ',' | '\n')) {
                cell.push(letter);
            }
            let ends = letters.next() != Some(',');
            if ends && cell.ends_with('\r') {
                cell.pop();
            }
            cells.push(cell);
            if ends {
                break;
            }
        }
        line += 1;
        if cells != [""] {
            lines.push((began, cells));
        }
    }
    Ok(lines)
}

/// One row, which gives serde each column's name and its cell.
struct Row<'a> {
    names: &'a [String],
    cells: &'a [String],
    at: usize,
}

impl<'de> Deserializer<'de> for Row<'_> {
    type Error = Refused;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_map(self)
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        option unit unit_struct newtype_struct seq tuple tuple_struct map struct enum identifier
        ignored_any
    }
}

impl<'de> MapAccess<'de> for Row<'_> {
    type Error = Refused;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Refused> {
        let name = self.names.get(self.at);
        name.map(|name| seed.deserialize(name.trim().into_deserializer())).transpose()
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Refused> {
        let (name, cell) = (&self.names[self.at], &self.cells[self.at]);
        self.at += 1;
        seed.deserialize(Cell(cell)).map_err(|error| Refused::custom(format!("{name}: {error}")))
    }
}

/// The text of one cell, which is read as the type its field has.
struct Cell<'a>(&'a str);

/// Reads the cell as the type `$kind`.
macro_rules! parsed {
    ($($read:ident $visit:ident $kind:ty,)+) => {
        $(fn $read<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
            match self.0.trim().parse::<$kind>() {
                Ok(value) => visitor.$visit(value),
                Err(_) => Err(Refused::invalid_value(Unexpected::Str(self.0), &visitor)),
            }
        })+
    };
}

impl<'de> Deserializer<'de> for Cell<'_> {
    type Error = Refused;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_str(self.0)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        if self.0.is_empty() { visitor.visit_none() } else { visitor.visit_some(self) }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Refused> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Refused> {
        visitor.visit_enum(self.0.into_deserializer())
    }

    parsed! {
        deserialize_bool visit_bool bool,
        deserialize_i8 visit_i8 i8,
        deserialize_i16 visit_i16 i16,
        deserialize_i32 visit_i32 i32,
        deserialize_i64 visit_i64 i64,
        deserialize_i128 visit_i128 i128,
        deserialize_u8 visit_u8 u8,
        deserialize_u16 visit_u16 u16,
        deserialize_u32 visit_u32 u32,
        deserialize_u64 visit_u64 u64,
        deserialize_u128 visit_u128 u128,
        deserialize_f32 visit_f32 f32,
        deserialize_f64 visit_f64 f64,
    }

    forward_to_deserialize_any! {
        char str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde::Deserialize;

    use super::*;
    use crate::time::Date;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(rename_all = "lowercase")]
    enum Sky {
        Clear,
        Rain,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Number(u32);

    #[derive(Debug, Deserialize, PartialEq)]
    struct Day {
        number: Number,
        date: Date,
        warmest: Option<f64>,
        sky: Sky,
        windy: bool,
        told: String,
    }

    const WEEK: &str = "number,date,warmest,sky,windy,told,seen by\n\
                        1,2026-06-01,21.5,clear,false,\"Warm, and still\",Ada\n\
                        2,2026-06-02,,rain,true,\"She said \"\"rain\"\"\ntwice\",Ben\n";

    fn week() -> Vec<Day> {
        let day = |number, day, warmest, sky, told: &str| Day {
            number: Number(number),
            date: Date::new(2026, 6, day).unwrap(),
            windy: sky == Sky::Rain,
            warmest,
            sky,
            told: told.to_owned(),
        };
        vec![
            day(1, 1, Some(21.5), Sky::Clear, "Warm, and still"),
            day(2, 2, None, Sky::Rain, "She said \"rain\"\ntwice"),
        ]
    }

    /// What a developer reads of a file `name` that holds `text`.
    fn refused(name: &str, text: &str) -> String {
        let read = std::panic::catch_unwind(|| read::<Day>(name, text));
        *read.unwrap_err().downcast::<String>().unwrap()
    }

    thread_local! {
        /// The line that the last panic of this thread named.
        static AT: Cell<Option<u32>> = const { Cell::new(None) };
    }

    #[test]
    fn a_row_that_does_not_fit_is_told_at_the_line_that_reads_the_file() {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |told| {
            AT.set(told.location().map(std::panic::Location::line));
            before(told);
        }));
        let (line, read) = (line!(), std::panic::catch_unwind(|| read::<Day>("week.csv", "")));
        assert!(read.is_err());
        assert_eq!(AT.take(), Some(line));
    }

    #[test]
    fn a_table_is_read_by_the_names_of_its_columns() {
        assert_eq!(read::<Day>("week.csv", WEEK), week());
        assert_eq!(read::<Day>("week.csv", "number,date\n"), []);
    }

    #[test]
    fn a_spreadsheet_s_line_ends_empty_lines_and_first_mark_are_no_part_of_a_row() {
        let theirs = format!("\u{feff}{}\r\n", WEEK.replace(",Ada\n", ",Ada\r\n\r\n"));
        assert_eq!(read::<Day>("week.csv", &theirs), week());
        let no_end = WEEK.trim_end();
        assert_eq!(read::<Day>("week.csv", no_end), week());
    }

    #[test]
    fn a_list_of_objects_is_read() {
        let text = r#"[{"number": 1, "date": "2026-06-01", "warmest": 21.5, "sky": "clear",
                        "windy": false, "told": "Warm, and still"}]"#;
        assert_eq!(read::<Day>("week.json", text), week()[..1]);
    }

    #[test]
    fn a_cell_that_does_not_fit_is_named_by_its_line_and_its_column() {
        let text = WEEK.replace("2,2026-06-02,,", "2,2026-06-02,mild,");
        assert_eq!(
            refused("previews/week.csv", &text),
            "previews/week.csv, line 3: warmest: invalid value: string \"mild\", expected f64"
        );
        let text = WEEK.replace("clear", "blue");
        let why = refused("week.csv", &text);
        assert!(why.starts_with("week.csv, line 2: sky: unknown variant `blue`"), "{why}");
        // The second row's text goes over two lines, so the third is line 5.
        let why = refused("week.csv", &format!("{WEEK}x,2026-06-03,,rain,true,,\n"));
        assert!(why.starts_with("week.csv, line 5: number: "), "{why}");
    }

    #[test]
    fn a_row_of_another_length_a_missing_column_and_an_open_quote_are_said() {
        assert_eq!(
            refused("week.csv", "number,date\n1,2026-06-01\n2\n1"),
            "week.csv, line 2: missing field `sky`"
        );
        assert_eq!(
            refused("week.csv", "number,date\n2\n"),
            "week.csv, line 2: line 1 has columns: 2, this line has: 1"
        );
        assert_eq!(refused("week.csv", "a\n\"b\n"), "week.csv, line 2: a quote is not closed");
        assert_eq!(
            refused("week.csv", ""),
            "week.csv, line 1: the names of the columns are missing"
        );
        assert_eq!(
            refused("week.csv", "number;date\n1;2026-06-01\n"),
            "week.csv, line 1: a comma goes between two columns, and here is \";\""
        );
    }

    #[test]
    fn a_file_of_another_kind_and_json_that_does_not_fit_are_said() {
        assert_eq!(
            refused("week.txt", WEEK),
            "week.txt is no file of rows: one ends in .json or .csv"
        );
        let why = refused("week.json", "[\n{\"number\": \"one\"}]");
        assert!(why.starts_with("week.json: invalid type") && why.contains("line 2"), "{why}");
    }
}
