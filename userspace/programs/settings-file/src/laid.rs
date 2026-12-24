// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the person's settings file is laid over the system's, key by key,
//! for each file that is a table of keys: [`crate::desktop`] and
//! [`crate::files`].
//!
//! A mistake in one key costs that key alone, which stays as it was before
//! the file. A key that is not in the table is said and stays in the file,
//! as a later version's may. `fixed` in the system's file names the keys
//! that the person's does not change.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use crate::{Reading, object_of, read};

/// Whose file is laid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The system's, which sets a key for everyone and may fix it.
    System,
    /// The person's own.
    Person,
}

/// Lays the value of a key, given its name, over the settings.
pub(crate) type Lay<T> = fn(&mut T, &mut Reading<'_>, &str, &Value);

/// Settings that are a table of keys.
pub(crate) trait Laid: Default + 'static {
    /// The system's file, for the words of what is wrong.
    const SYSTEM: &'static str;
    /// Every key but `fixed`: a group's as `group.key`.
    const KEYS: &'static [(&'static str, Lay<Self>)];
    /// The keys that count in the system's file alone.
    const FOR_EVERYONE: &'static [&'static str] = &[];
    /// Who knows the keys, for "is not a setting the desktop knows".
    const KNOWN_BY: &'static str;
    /// One of the keys, for "not a key such as".
    const EXAMPLE: &'static str;

    /// The keys that the system's file fixes.
    fn fixed(&mut self) -> &mut BTreeSet<String>;
}

fn is_key<T: Laid>(key: &str) -> bool {
    T::KEYS.iter().any(|(name, _)| *name == key)
}

/// Puts what a key has in its place, if it is right.
pub(crate) fn put<T>(set: &mut T, read: Option<T>) {
    if let Some(read) = read {
        *set = read;
    }
}

/// The word of `value` among `words`, as the file has it. Every value has
/// one.
pub(crate) fn word<T: PartialEq>(words: &[(&'static str, T)], value: &T) -> Value {
    words.iter().find(|(_, its)| its == value).map_or(Value::Null, |(word, _)| (*word).into())
}

/// Lays the settings of `text`, the JSON of the file `file`, over `set`.
/// Returns what is wrong in the text, a line for each thing.
pub(crate) fn lay<T: Laid>(set: &mut T, file: &str, text: &str, whose: Whose) -> Vec<String> {
    let root = match object_of(file, text) {
        Ok(root) => root,
        Err(why) => return vec![why],
    };
    let mut reading = Reading::new(file);
    for (key, value) in &root {
        if key == "fixed" {
            lay_fixed(set, &mut reading, value, whose);
            continue;
        }
        // A group's keys are in it; a key by itself is at the root.
        if is_key::<T>(key) {
            lay_key(set, &mut reading, key, value, whose);
            continue;
        }
        let Some(group) = reading.object(key, value) else { continue };
        for (within, value) in group {
            lay_key(set, &mut reading, &format!("{key}.{within}"), value, whose);
        }
    }
    reading.into_wrong()
}

/// Lays `value` over the key `key`.
fn lay_key<T: Laid>(
    set: &mut T,
    reading: &mut Reading<'_>,
    key: &str,
    value: &Value,
    whose: Whose,
) {
    let Some((_, lay)) = T::KEYS.iter().find(|(name, _)| *name == key) else {
        reading.complain(key, format_args!("is not a setting {} knows", T::KNOWN_BY));
        return;
    };
    if whose == Whose::Person && T::FOR_EVERYONE.contains(&key) {
        reading.complain(key, format_args!("counts in {} alone", T::SYSTEM));
        return;
    }
    if whose == Whose::Person && set.fixed().contains(key) {
        reading.complain(key, format_args!("is fixed in {}, and stays as it is there", T::SYSTEM));
        return;
    }
    lay(set, reading, key, value);
}

/// Lays `value`, a file's list of the keys that are fixed.
fn lay_fixed<T: Laid>(set: &mut T, reading: &mut Reading<'_>, value: &Value, whose: Whose) {
    if whose == Whose::Person {
        reading.complain("fixed", format_args!("counts in {} alone", T::SYSTEM));
        return;
    }
    let Some(list) = value.as_array() else {
        reading.complain("fixed", format_args!("is {value}, not a list of keys"));
        return;
    };
    for entry in list {
        match entry.as_str().filter(|key| is_key::<T>(key)) {
            Some(key) => {
                set.fixed().insert(key.to_owned());
            }
            None => reading.complain(
                "fixed",
                format_args!("has {entry}, not a key such as \"{}\"", T::EXAMPLE),
            ),
        }
    }
}

/// The settings of the system's file `system` with the person's `personal`
/// laid over them, and what is wrong in the two. A file that is not there is
/// not wrong.
pub(crate) fn read_both<T: Laid>(system: &Path, personal: Option<&Path>) -> (T, Vec<String>) {
    let mut set = T::default();
    let mut wrong = Vec::new();
    let files = [(Some(system), Whose::System), (personal, Whose::Person)];
    for (file, whose) in files {
        let Some(file) = file else { continue };
        let name = file.display().to_string();
        match read(file) {
            Ok(None) => {}
            Ok(Some(text)) => wrong.extend(lay(&mut set, &name, &text, whose)),
            Err(error) => wrong.push(format!("{name}: {error}")),
        }
    }
    (set, wrong)
}
