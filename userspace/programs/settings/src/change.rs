// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A change of one of the person's files: which keys it sets or takes out,
//! how that is done to the file's text, and the writing of it, which waits
//! for the disk and so is not for the thread that draws.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use settings_file::desktop::Whose;
use settings_file::{self as file, Change};

use crate::key::{File, Held, Key};

/// Makes a list, or another value that is changed in a part, from what it
/// is in the file by then. Another program may have changed it too.
#[derive(Clone)]
pub struct Edit(Arc<Made>);

/// What an edit makes of a key's value, and of what the person's file has
/// for the key, if it has it.
type Made = dyn Fn(Value, Option<&Value>) -> Value + Send + Sync;

impl Edit {
    /// The edit that `make` does.
    pub fn new(make: impl Fn(Value) -> Value + Send + Sync + 'static) -> Edit {
        Edit(Arc::new(move |value, _| make(value)))
    }

    /// The edit of a list that keeps what the desktop does not read in the
    /// person's: `make` gets that list too.
    pub fn over(make: impl Fn(Value, Option<&Value>) -> Value + Send + Sync + 'static) -> Edit {
        Edit(Arc::new(make))
    }

    /// What it makes of `value`.
    #[cfg(test)]
    pub(crate) fn of(&self, value: Value) -> Value {
        (self.0)(value, None)
    }
}

impl fmt::Debug for Edit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Edit")
    }
}

impl PartialEq for Edit {
    fn eq(&self, other: &Edit) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What a change does to a file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Does {
    /// Each key gets this value; without one, the person's is taken out,
    /// so that the system's holds.
    Puts(Vec<(Key, Option<Value>)>),
    /// Each key gets what its edit makes of its value, in one write.
    Edits(Vec<(Key, Edit)>),
}

impl Does {
    /// The text of `file` with this done to `text`, which is laid over
    /// `built` where an edit asks for a key's value.
    ///
    /// # Errors
    ///
    /// Why the text cannot be changed, in words for the person.
    pub(crate) fn done(
        &self,
        file: File,
        text: Option<&str>,
        built: &Held,
    ) -> Result<Option<String>, String> {
        match self {
            Does::Puts(keys) => {
                let mut text = text.map(str::to_owned);
                for (key, value) in keys {
                    text = put(text, *key, value.as_ref())?;
                }
                Ok(text)
            }
            Does::Edits(edits) => {
                let mut held = built.clone();
                if let Some(text) = text {
                    held.lay(file, text, Whose::Person);
                }
                let mut text = text.map(str::to_owned);
                for (key, Edit(edit)) in edits {
                    let had = text.as_deref().and_then(|text| had(text, *key));
                    text = put(text, *key, Some(&edit(held.value(*key), had.as_ref())))?;
                }
                Ok(text)
            }
        }
    }

    /// Whether this sets the one key that `other` does and nothing more, so
    /// that `other` need not be written first.
    pub(crate) fn replaces(&self, other: &Does) -> bool {
        let one = |does: &Does| match does {
            Does::Puts(keys) => match keys[..] {
                [(key, Some(_))] => Some(key),
                _ => None,
            },
            Does::Edits(..) => None,
        };
        one(self).is_some_and(|key| one(other) == Some(key))
    }
}

/// What `text` has for `key`.
fn had(text: &str, key: Key) -> Option<Value> {
    let root: Value = serde_json::from_str(text).ok()?;
    let (group, name) = key.path();
    group.map_or(Some(&root), |group| root.get(group))?.get(name).cloned()
}

/// `text` with `value` for `key`, or without the key.
fn put(text: Option<String>, key: Key, value: Option<&Value>) -> Result<Option<String>, String> {
    let (group, name) = key.path();
    let within = group.as_slice();
    match (value, text) {
        (Some(value), text) => file::with(text.as_deref(), within, name, value).map(Some),
        (None, Some(text)) => file::without(&text, within, name).map(Some),
        (None, None) => Ok(None),
    }
}

/// A change that is to be written.
#[derive(Clone, Debug)]
pub(crate) struct Write {
    pub(crate) file: File,
    pub(crate) path: PathBuf,
    pub(crate) does: Does,
    pub(crate) built: Arc<Held>,
}

impl Write {
    /// Writes it over what the person's file has by now, under the file's
    /// lock. It waits for the disk, and for a moment if another program is
    /// writing the file.
    ///
    /// # Errors
    ///
    /// Why the file was not written, in words for the person.
    pub(crate) fn write(&self) -> Result<Option<Change>, String> {
        file::change(&self.path, |text| self.does.done(self.file, text, &self.built))
    }
}
