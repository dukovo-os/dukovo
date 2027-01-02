// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What can be read of a file of settings that does not read as a whole, or
//! that holds a number outside its range.
//!
//! Settings stand each by itself: a person who chose the size of the text
//! and a color that a newer version of the app no longer has loses the
//! color alone. So of a model that derives `Settings` the values that do not
//! read are left out, and are their defaults. The parts of any other stored
//! value may belong together, such as a game and whose turn it is, and one
//! of them that does not read has the whole file set aside.
//!
//! A setting that is its default though the person changed it has a line in
//! the app's log that names it and says why.

use toml::Table;

use super::decode::NEWER;
use super::{Fields, VERSION_KEY, read_fields};
use crate::folder::{Probe, SettingsFile};

/// A file's fields without those that do not read.
#[derive(Debug, PartialEq)]
pub struct Rest {
    pub(crate) fields: Table,
    /// Why each of the others does not, with its key.
    pub(crate) unread: Vec<String>,
}

/// Reads each of `fields` by itself. None where every one does.
fn rest<T: Fields>(mut fields: Table) -> Option<Rest> {
    let version = match fields.get(VERSION_KEY) {
        Some(version) => u32::try_from(version.as_integer()?).ok()?,
        None => 1,
    };
    let mut unread = Vec::new();
    fields.retain(|key, field| {
        if key == VERSION_KEY {
            return true;
        }
        let one = Table::from_iter([(key.to_owned(), field.clone())]);
        let read =
            if version < T::VERSION { T::older(version, one) } else { read_fields::<T>(one) };
        match read {
            // What a newer version wrote is not to be left out: it has the
            // file be left alone.
            Err(why) if why != NEWER => {
                unread.push(why);
                false
            }
            _ => true,
        }
    });
    (!unread.is_empty()).then_some(Rest { fields, unread })
}

/// Answers for a model of settings that has a file.
#[doc(hidden)]
pub trait Independent {
    /// The model.
    type Of;

    /// What can be read of `fields`.
    fn rest(&self, fields: Table) -> Option<Rest>;

    /// Puts each setting of `value` that is outside its range back to its
    /// default, and gives their names.
    fn hold(&self, value: &mut Self::Of) -> Vec<&'static str>;
}

impl<T: SettingsFile> Independent for Probe<T> {
    type Of = T;

    fn rest(&self, fields: Table) -> Option<Rest> {
        rest::<T>(fields)
    }

    fn hold(&self, value: &mut T) -> Vec<&'static str> {
        value.__hold_to_ranges()
    }
}

/// Answers nothing for any other type.
#[doc(hidden)]
pub trait Together {
    /// The type.
    type Of;

    /// Nothing.
    fn rest(&self, fields: Table) -> Option<Rest>;

    /// Nothing: only a setting has a range.
    fn hold(&self, value: &mut Self::Of) -> Vec<&'static str>;
}

impl<T> Together for &Probe<T> {
    type Of = T;

    fn rest(&self, _fields: Table) -> Option<Rest> {
        None
    }

    fn hold(&self, _value: &mut T) -> Vec<&'static str> {
        Vec::new()
    }
}
