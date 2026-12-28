// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The resolved table as a small UTF-8 text file: the compact form
//! windowd gives every app (dukovo-look(7)).
//!
//! The first line is `dukovo-tokens 1`. Each line after it is a token's
//! name, a space and its value, in the fixed order of [`SPECS`]: colors
//! as `#RRGGBBAA`, sizes in logical pixels (`24px`), durations in
//! milliseconds (`160ms`), font families in quotes, a shadow as
//! `shadow(across down blur spread #RRGGBBAA; ...)` and the curve of
//! motion as `ease(x1 y1 x2 y2)`.
//!
//! A reader trusts nothing in the file. It refuses one over [`FILE_MOST`]
//! bytes, one that is not UTF-8, one whose first line is not the one it
//! reads, and a line it cannot make a token of. A name of a later
//! version is kept as it is, and written again with the rest; a token
//! the file lacks has the built-in value.

use std::fmt;

use crate::Resolved;
use crate::spec::{SPECS, is_name, place};
use crate::value::{Value, parse};

/// The first line of a file of this version.
pub const FIRST_LINE: &str = "dukovo-tokens 1";

/// How many bytes a file has at the most.
pub const FILE_MOST: usize = 64 * 1024;

/// Why a file was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The file has more bytes than [`FILE_MOST`].
    TooLarge(usize),
    /// The file is not UTF-8 text.
    NotText,
    /// The first line is not [`FIRST_LINE`].
    FirstLine,
    /// A line, counted from 2, is not a token.
    Line(usize, String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TooLarge(size) => {
                write!(f, "the token file has {size} bytes, and may have {FILE_MOST}")
            }
            Refusal::NotText => f.write_str("the token file is not UTF-8 text"),
            Refusal::FirstLine => write!(f, "the token file does not begin with \"{FIRST_LINE}\""),
            Refusal::Line(number, why) => write!(f, "line {number} of the token file: {why}"),
        }
    }
}

impl std::error::Error for Refusal {}

impl Resolved {
    /// The compact form of the tokens: [`FIRST_LINE`], and a line for
    /// each token, those of a later version after the rest.
    pub fn write(&self) -> String {
        let mut text = format!("{FIRST_LINE}\n");
        let named = SPECS.iter().zip(self.values()).map(|(spec, value)| (spec.name, value));
        let later = self.later().iter().map(|(name, value)| (name.as_str(), value));
        for (name, value) in named.chain(later) {
            text.push_str(&format!("{name} {value}\n"));
        }
        text
    }

    /// The tokens a file holds, with the built-in value for each it
    /// lacks.
    ///
    /// # Errors
    ///
    /// Why the file was refused.
    pub fn read(file: &[u8]) -> Result<Resolved, Refusal> {
        if file.len() > FILE_MOST {
            return Err(Refusal::TooLarge(file.len()));
        }
        let text = std::str::from_utf8(file).map_err(|_| Refusal::NotText)?;
        let mut lines = text.strip_suffix('\n').unwrap_or(text).split('\n');
        if lines.next() != Some(FIRST_LINE) {
            return Err(Refusal::FirstLine);
        }
        let mut values: Vec<Option<Value>> = vec![None; SPECS.len()];
        let mut later: Vec<(String, Value)> = Vec::new();
        for (at, line) in lines.enumerate() {
            let number = at + 2;
            let refuse = |why: &str| Refusal::Line(number, why.to_owned());
            let (name, text) =
                line.split_once(' ').ok_or_else(|| refuse("is not a name and a value"))?;
            if !is_name(name) {
                return Err(refuse("does not begin with a token's name"));
            }
            let value =
                parse(text).map_err(|why| Refusal::Line(number, format!("{name}: {why}")))?;
            match place(name) {
                Some(place) if values[place].is_some() => {
                    return Err(refuse("names a token again"));
                }
                Some(place) if SPECS[place].kind != value.kind() => {
                    return Err(refuse(&format!("{name} holds another kind of value")));
                }
                Some(place) => values[place] = Some(value),
                None if later.iter().any(|(known, _)| known == name) => {
                    return Err(refuse("names a token again"));
                }
                None => later.push((name.to_owned(), value)),
            }
        }
        // The built-in theme is long, and the window server's file lacks
        // nothing: an app that starts does not wait for it.
        let values = values.into_iter().enumerate().map(|(place, value)| {
            value.unwrap_or_else(|| Resolved::built_in().values()[place].clone())
        });
        Ok(Resolved::with_later(values.collect(), later))
    }
}
