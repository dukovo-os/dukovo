// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app keeps between runs (sections 8.8 and 21.1 of the design,
//! ADR 1094): its settings, its results, a game under way.
//!
//! `#[derive(Stored)]` gives a type its file, and there are two ways to use
//! it:
//!
//! - **A model of the app's**: [`App::stored`](crate::App::stored) reads it
//!   before the first window, writes each change, and tells the person of a
//!   full disk or a damaged file. There is nothing else to call.
//! - **A value read and written when the app says so**, with a window or with
//!   none, as in a command in a terminal: [`read`] and [`write()`], and in a
//!   window `cx.write_stored`, which writes off the UI thread.
//!
//! ```no_run
//! use dukui::app::data_folder_of;
//! use dukui::prelude::*;
//! use dukui::stored;
//!
//! /// The best scores, the first one highest.
//! #[derive(Stored, Clone, Default)]
//! #[stored(name = "results", at_most = 256 << 10, yesterday)]
//! struct Results {
//!     best: Vec<u32>,
//! }
//!
//! fn main() -> dukui::Result {
//!     let folder = data_folder_of("org.example.comet")?;
//!     let found = stored::read::<Results>(&folder)?;
//!     if let Some(name) = &found.set_aside {
//!         println!("The results were damaged and are kept as {name}.");
//!     }
//!     let mut results = found.value.unwrap_or_default();
//!     results.best.insert(0, 120);
//!     stored::write(&folder, &results)?;
//!     Ok(())
//! }
//! ```
//!
//! Either way the file is always whole. A new one is written beside it,
//! synced and renamed over it, so that a power cut or a full disk leaves the
//! old one. A file over the type's limit is not read, a damaged one gets a
//! name that says so, and one of a newer version of the app is left as it is.
//!
//! Where two programs of an app may run at once, such as its window and its
//! command in a terminal, a [`Turn`] keeps them to one at a time. A
//! [`Folder`] takes the turn and reads the files, and says what the person
//! is to be told of them.
//!
//! When something does not come back, look at the file in the app's data
//! folder first, then at the app's log, which names every file that was
//! set aside, left alone or read again, and why.

// - `encode.rs` and `decode.rs` are the file's form, which is TOML.
// - `alone.rs` reads what can be read of a file of settings that does not
//   read as a whole.
// - `disk.rs` reads and writes one file: the digest that tells a file
//   another program changed, the damaged file set aside, the newer one left
//   alone, the copy of the day before.
// - `store.rs` says when each model's file is written: half a second after
//   the last change, off the UI thread, and again after a failure.
// - `file.rs` is a value's file without an app, `turn.rs` the lock, and
//   `folder.rs` the two together for all that an app keeps in one place.

mod alone;
pub(crate) mod decode;
pub(crate) mod disk;
pub(crate) mod encode;
mod file;
mod folder;
pub(crate) mod held;
pub(crate) mod store;
#[cfg(test)]
mod tests;
mod turn;

use std::fmt;

use serde::de::{self, DeserializeOwned, Deserializer, MapAccess, Visitor};
use serde::ser::{Serialize, SerializeStruct, Serializer};
use toml::Table;

use crate::FileError;

#[doc(hidden)]
pub use alone::{Independent, Rest, Together};
pub(crate) use file::write_on;
pub use file::{Found, read, write};
pub use folder::{Folder, SetAside};
pub use turn::{NoTurn, Turn};

/// A value that DukUI keeps between runs: a stored model, or what a window
/// saves to come back as it was. `#[derive(Stored)]` writes it, with the
/// type's encoding:
///
/// ```ignore
/// #[derive(Stored, Clone, Default)]
/// #[stored(version = 2, migrate = EditorSaved::from_v1)]
/// struct EditorSaved {
///     file: Option<FileToken>,
///     wrap_lines: bool, // added in version 2
/// }
/// ```
///
/// A field an older file lacks takes its value from the type's `Default`,
/// or from its own with `#[stored(default)]`, so a field added needs no new
/// version. `#[stored(skip)]` leaves one out of the file.
///
/// A value that would not read back as it was is not written: the file
/// stays as it is, and the write fails with the field's name in the app's
/// log. A field's type with serde's `tag`, `untagged` or `flatten` is one
/// where it holds an integer of 64 or 128 bits, a `None`, or a map whose
/// keys are not text.
///
/// `#[stored(check = Results::is_sound)]` names a function from `&Self` to
/// `bool` that says whether a value that was read is one the app could have
/// written: a person can edit the file. One that is not is damaged.
///
/// A file of a model that derives [`Settings`](macro@crate::Settings) too is
/// not damaged for one setting that does not read, such as a choice that a
/// newer version of the app no longer has: that setting is its default, with
/// a line in the app's log, and the others are what the person set. So is a
/// number outside its `#[setting(range = ..)]`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a value DukUI can keep between runs",
    note = "add `#[derive(Stored)]` to it, with `Clone` and `Default`"
)]
pub trait Stored: Fields + Serialize + DeserializeOwned + Clone + Default + Send + 'static {}

/// A stored value with a file of its own, which `#[stored(name = "prefs")]`
/// names: `prefs.toml` in the app's data folder. The name is not the
/// type's, so that renaming the type loses nobody's settings.
///
/// Beside the name it takes:
///
/// - `at_most = 256 << 10`, the most bytes the file has. A longer one is
///   damaged, by its length and before it is read, and a value that would
///   make it longer is not written.
/// - `yesterday`, to keep a copy of the file as it was before the first
///   change of each day, as `prefs.yesterday.toml`. It takes the place of a
///   file that is damaged or gone.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no name for its file",
    note = "`App::stored` keeps a model in a file of its own: add `#[stored(name = \"..\")]` \
            beside its `#[derive(Stored)]`"
)]
pub trait StoredFile: Stored {
    /// The file's name, without `.toml`.
    const NAME: &'static str;

    /// The most bytes the file has: 64 MiB unless the type says less.
    const AT_MOST: u64 = disk::MOST;

    /// Whether a copy of the file as it was the day before is kept.
    const YESTERDAY: bool = false;

    /// What can be read of `fields`, a whole file that does not read: of a
    /// model of settings, each of which stands by itself, and of nothing
    /// else. `#[derive(Stored)]` writes it.
    #[doc(hidden)]
    fn __rest(_fields: Table) -> Option<Rest> {
        None
    }

    /// Puts each setting that is outside its range back to its default, and
    /// gives their names. `#[derive(Stored)]` writes it.
    #[doc(hidden)]
    fn __hold(&mut self) -> Vec<&'static str> {
        Vec::new()
    }
}

/// How the last write of a stored model went
/// ([`app::stored_status`](crate::app::stored_status)).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum StoredStatus {
    /// The file holds the model as it is.
    Saved,
    /// A change is on its way to the file.
    Writing,
    /// The last write failed. The value is kept in memory, and written
    /// again at the next change and every 30 seconds.
    Failed(FileError),
}

/// The key a file's version is under. No field has it: a field's key has
/// no capital, and the derive refuses `stored_version`.
pub(crate) const VERSION_KEY: &str = "stored-version";

/// What `#[derive(Stored)]` writes: the type's fields one by one. The rest,
/// the version among it, is the same for every type and is here.
#[doc(hidden)]
pub trait Fields: Sized {
    /// The version of the type's shape, from 1.
    const VERSION: u32;

    /// How many fields `write` writes.
    const COUNT: usize;

    /// The value that a file's fields are read into: the type's `Default`,
    /// with each `#[stored(default)]` field at its own type's.
    fn start() -> Self;

    /// Writes each stored field under its key.
    ///
    /// # Errors
    ///
    /// The serializer's.
    fn write<S: SerializeStruct>(&self, fields: &mut S) -> Result<(), S::Error>;

    /// Reads the field `key` from `map`, or returns `false`, having read
    /// nothing, when no field has it.
    ///
    /// # Errors
    ///
    /// The deserializer's.
    fn read<'de, M: MapAccess<'de>>(&mut self, key: &str, map: &mut M) -> Result<bool, M::Error>;

    /// Whether the app could have written this value.
    fn is_sound(&self) -> bool {
        true
    }

    /// The value a file of the older version `version` holds, brought
    /// forward by `migrate`.
    ///
    /// # Errors
    ///
    /// Why it cannot be read or brought forward.
    fn older(version: u32, fields: Table) -> Result<Self, String>;
}

/// `Serialize::serialize` of a stored type: its version first, unless it is
/// 1, then its fields.
///
/// # Errors
///
/// The serializer's.
#[doc(hidden)]
pub fn serialize<T: Fields, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    let versioned = T::VERSION > 1;
    let mut fields = serializer.serialize_struct("Stored", T::COUNT + usize::from(versioned))?;
    if versioned {
        fields.serialize_field(VERSION_KEY, &T::VERSION)?;
    }
    value.write(&mut fields)?;
    fields.end()
}

/// `Deserialize::deserialize` of a stored type of any version.
///
/// # Errors
///
/// The deserializer's, and why a value of another version cannot be read.
#[doc(hidden)]
pub fn deserialize<'de, T: Fields, D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
    struct Read<T>(std::marker::PhantomData<T>);

    impl<'de, T: Fields> Visitor<'de> for Read<T> {
        type Value = T;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a table of fields")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<T, M::Error> {
            // The version decides how the fields read, and a table's keys
            // come in their own order, so they wait for it.
            let mut waiting = Table::new();
            let mut version = 1;
            while let Some(key) = map.next_key::<String>()? {
                if key == VERSION_KEY {
                    version = map.next_value()?;
                } else {
                    waiting.insert(key, map.next_value()?);
                }
            }
            read_version(version, waiting).map_err(de::Error::custom)
        }
    }

    deserializer.deserialize_map(Read(std::marker::PhantomData))
}

/// Reads the next value of `map` over `place`, so that a field that knows
/// only what differs from the value its type starts with, as
/// [`GameKeys`](crate::GameKeys) does, keeps the rest.
///
/// # Errors
///
/// The deserializer's.
#[doc(hidden)]
pub fn next_in_place<'de, M: MapAccess<'de>, T: serde::Deserialize<'de>>(
    map: &mut M,
    place: &mut T,
) -> Result<(), M::Error> {
    struct Over<'a, T>(&'a mut T);

    impl<'de, T: serde::Deserialize<'de>> de::DeserializeSeed<'de> for Over<'_, T> {
        type Value = ();

        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
            T::deserialize_in_place(deserializer, self.0)
        }
    }

    map.next_value_seed(Over(place))
}

/// Reads the fields of a value that `version` of its type wrote.
fn read_version<T: Fields>(version: u32, fields: Table) -> Result<T, String> {
    if version > T::VERSION {
        return Err(decode::NEWER.to_owned());
    }
    if version < T::VERSION {
        return T::older(version, fields).and_then(sound);
    }
    read_fields(fields).and_then(sound)
}

/// Reads the fields of a value that this version of its type wrote.
fn read_fields<T: Fields>(fields: Table) -> Result<T, String> {
    let mut value = T::start();
    let mut map = de::value::MapDeserializer::<_, decode::Unread>::new(
        fields.into_iter().map(|(key, field)| (key, decode::Decoder(field))),
    );
    while let Some(key) = map.next_key::<String>().map_err(|error| error.to_string())? {
        let read = value.read(&key, &mut map).map_err(|error| match error {
            decode::Unread::Newer => decode::NEWER.to_owned(),
            decode::Unread::Damaged(why) => format!("`{key}`: {why}"),
        });
        if !read? {
            map.next_value::<de::IgnoredAny>().map_err(|error| error.to_string())?;
        }
    }
    Ok(value)
}

/// `value`, if the app could have written it.
fn sound<T: Fields>(value: T) -> Result<T, String> {
    if value.is_sound() {
        return Ok(value);
    }
    Err("the app writes no such value: its `check` refused it".to_owned())
}

/// What a `migrate` function may return: the value, or a `Result` of it.
#[doc(hidden)]
pub trait Migrated<T> {
    /// The value, or why it could not be brought forward.
    ///
    /// # Errors
    ///
    /// The function's own.
    fn migrated(self) -> Result<T, String>;
}

impl<T: Stored> Migrated<T> for T {
    fn migrated(self) -> Result<T, String> {
        Ok(self)
    }
}

impl<T: Stored, E: fmt::Display> Migrated<T> for Result<T, E> {
    fn migrated(self) -> Result<T, String> {
        self.map_err(|error| error.to_string())
    }
}

/// `Fields::older` of a type with `migrate`: reads the older type, which
/// brings its own older versions forward in the same way, and hands it to
/// `migrate`.
///
/// # Errors
///
/// Why the older value cannot be read, and `migrate`'s error.
#[doc(hidden)]
pub fn migrate<Old: Stored, New: Stored, R: Migrated<New>>(
    version: u32,
    fields: Table,
    migrate: impl FnOnce(Old) -> R,
) -> Result<New, String> {
    const {
        assert!(Old::VERSION < New::VERSION, "`migrate` takes a type of an older version");
    }
    migrate(read_version(version, fields)?).migrated()
}
