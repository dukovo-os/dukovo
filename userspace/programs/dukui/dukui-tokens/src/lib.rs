// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's design tokens (dukui design, appendix B): every color,
//! size, corner, duration and font family an app draws with, named,
//! read from the theme file, resolved for a scheme and written in the
//! compact form windowd gives every app (dukovo-look(7), ADR 1024).
//!
//! The values live in the theme file's `app` tables
//! (`window-frame/themes/dukovo.toml`, windowd-theme(5)), which this
//! crate includes as the built-in table: [`Resolved::built_in`] is the
//! dark scheme as designed. window-frame lays a scheme's table over the
//! dark one and a person's file over both, and hands the result to
//! [`Resolved::from_table`]; a key it does not take is reported by
//! file and key as every other key of a theme file is. windowd writes
//! the resolved table with [`Resolved::write`] and an app reads it with
//! [`Resolved::read`], which trusts nothing it is given.
//!
//! [`script`] is no token, and here since windowd and the apps have to agree
//! on it as well: which languages read from the right. So is [`called`], what
//! a color is called.
//!
//! The tests hold the theme file to the spec: every token has a value
//! in each of the three schemes, and every text and ground pair
//! meets WCAG 2.2 ([`contrast`]).

#![forbid(unsafe_code)]

pub mod called;
pub mod compact;
pub mod contrast;
pub mod script;
pub mod spec;
pub mod theme;
pub mod value;

use std::sync::OnceLock;

use toml::Table;

pub use compact::{FILE_MOST, FIRST_LINE, Refusal};
pub use spec::{NamedColor, SPECS, Spec, Token};
pub use theme::Refused;
pub use value::{Color, Kind, Layer, Value};

/// The theme file that is built in, whose `app` table is the dark
/// scheme's tokens. It is window-frame's file, so that the frame and
/// the app inside it have one set of values.
const BUILT_IN: &str = include_str!("../../../window-frame/themes/dukovo.toml");

/// The value of every token for one scheme.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// One value for each of [`SPECS`], in its order.
    values: Vec<Value>,
    /// The tokens of a later version that the file had, as it had
    /// them.
    later: Vec<(String, Value)>,
}

impl Resolved {
    /// Tokens of `values`, one for each of [`SPECS`], in its order.
    pub(crate) fn of(values: Vec<Value>) -> Resolved {
        Resolved::with_later(values, Vec::new())
    }

    /// As [`Resolved::of`], with the tokens of a later version.
    pub(crate) fn with_later(values: Vec<Value>, later: Vec<(String, Value)>) -> Resolved {
        debug_assert_eq!(values.len(), SPECS.len());
        Resolved { values, later }
    }

    /// The values in the order of [`SPECS`].
    pub(crate) fn values(&self) -> &[Value] {
        &self.values
    }

    /// The tokens of a later version.
    pub fn later(&self) -> &[(String, Value)] {
        &self.later
    }

    /// The tokens of the built-in theme in its dark scheme, as it is
    /// designed.
    ///
    /// # Panics
    ///
    /// If the built-in theme has no `app` table of tokens, which a unit
    /// test holds it to have.
    pub fn built_in() -> &'static Resolved {
        static BUILT: OnceLock<Resolved> = OnceLock::new();
        BUILT.get_or_init(|| built_in_scheme(None))
    }

    /// The tokens of the built-in theme in its light scheme, for a
    /// `.scheme(Light)` region of a window in another scheme.
    ///
    /// # Panics
    ///
    /// As [`Resolved::built_in`], or if the theme's light table holds a
    /// key that is not a token, which a unit test holds it not to.
    pub fn built_in_light() -> &'static Resolved {
        static BUILT: OnceLock<Resolved> = OnceLock::new();
        BUILT.get_or_init(|| built_in_scheme(Some("light")))
    }

    /// The tokens of the built-in theme in its high contrast scheme.
    ///
    /// # Panics
    ///
    /// As [`Resolved::built_in_light`].
    pub fn built_in_high_contrast() -> &'static Resolved {
        static BUILT: OnceLock<Resolved> = OnceLock::new();
        BUILT.get_or_init(|| built_in_scheme(Some("high-contrast")))
    }

    /// The value of the token `name`, if it is one: a token of
    /// [`SPECS`] or one of a later version the file had.
    pub fn get(&self, name: &str) -> Option<&Value> {
        match spec::place(name) {
            Some(at) => self.values.get(at),
            None => self.later.iter().find(|(known, _)| known == name).map(|(_, value)| value),
        }
    }

    /// The color of a public token.
    ///
    /// # Panics
    ///
    /// If the table holds another kind of value for the token, which
    /// no way of making one lets it.
    pub fn color(&self, token: Token) -> Color {
        match &self.values[token.place()] {
            Value::Color(color) => *color,
            other => panic!("the token {} holds {other:?}", token.name()),
        }
    }

    /// The color of the token `name`, if it is a color.
    pub fn color_named(&self, name: &str) -> Option<Color> {
        match self.get(name)? {
            Value::Color(color) => Some(*color),
            _ => None,
        }
    }

    /// The size, in logical pixels, of the token `name`, if it is one.
    pub fn size_named(&self, name: &str) -> Option<u32> {
        match self.get(name)? {
            Value::Size(size) => Some(*size),
            _ => None,
        }
    }

    /// The duration, in milliseconds, of the token `name`, if it is
    /// one.
    pub fn duration_named(&self, name: &str) -> Option<u32> {
        match self.get(name)? {
            Value::Duration(ms) => Some(*ms),
            _ => None,
        }
    }
}

/// The built-in theme's tokens for the scheme whose table, laid over the
/// dark one, is `table`: `None` for dark.
fn built_in_scheme(table: Option<&str>) -> Resolved {
    let file = BUILT_IN.parse::<Table>().expect("the built-in theme is TOML");
    let Some(mut app) = file.get("app").and_then(toml::Value::as_table).cloned() else {
        panic!("the built-in theme has no app table");
    };
    if let Some(table) = table {
        let over = file.get(table).and_then(|scheme| scheme.get("app"));
        let Some(over) = over.and_then(toml::Value::as_table) else {
            panic!("the built-in theme has no {table}.app table");
        };
        lay(&mut app, over);
    }
    match Resolved::from_table(&app) {
        Ok(built) => built,
        Err(refused) => panic!("the built-in theme's app token {}: {}", refused.key, refused.why),
    }
}

/// Lays `over` on `under` key by key, as window-frame lays a scheme's
/// table over the dark one.
fn lay(under: &mut Table, over: &Table) {
    for (key, value) in over {
        match (under.get_mut(key), value) {
            (Some(toml::Value::Table(under)), toml::Value::Table(over)) => lay(under, over),
            _ => {
                under.insert(key.clone(), value.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests;
