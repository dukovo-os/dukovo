// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stored value's file, read and written when the app says so.

use std::path::Path;

use super::StoredFile;
use super::disk::Disk;
use super::encode::Tree;
use super::held;
use super::store::OWN;
use crate::chain::SavedMark;
use crate::time::Date;
use crate::{FileError, FileErrorKind, log, system};

/// What [`read`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found<T> {
    /// The value. None where there is no file yet, and where it was damaged
    /// and there is no copy to go back to.
    pub value: Option<T>,
    /// The name that a damaged file has from here on, in the same folder.
    /// Only the call that found it damaged says so.
    pub set_aside: Option<String>,
    /// Whether the value is from the copy of the day before, which has taken
    /// the place of a file that was damaged or gone.
    pub yesterday: bool,
}

/// Reads the value of the type `T` that `folder` holds: the app's data
/// folder, or one in it where the app keeps several values of one type.
///
/// It reads the disk, so a window calls it in `cx.spawn_blocking`.
///
/// # Errors
///
/// The file is there and is not to be used: the system does not let it be
/// read, or a newer version of the app wrote it ([`FileErrorKind::Newer`]).
/// It stays as it is, and [`write()`] fails for the same reason.
pub fn read<T: StoredFile>(folder: &Path) -> Result<Found<T>, FileError> {
    let disk = Disk::of::<T>(folder);
    let loaded = disk.load(tree_of::<T>);
    match disk.why_left_alone() {
        Some(error) => Err(error),
        None => Ok(Found {
            value: loaded.value.map(within),
            set_aside: loaded.set_aside,
            yesterday: loaded.yesterday,
        }),
    }
}

/// [`read`] for a folder that another program may write: nothing on the disk
/// changes, whatever is found.
pub(super) fn peek<T: StoredFile>(folder: &Path) -> Result<Option<T>, FileError> {
    Disk::of::<T>(folder).peek().map(|value| value.map(within))
}

/// `value` with each setting that is outside its range at its default, as an
/// app that runs takes it.
fn within<T: StoredFile>(mut value: T) -> T {
    for key in value.__hold() {
        log::info(format_args!("{}.toml: {key} is outside its range, and is its default", T::NAME));
    }
    value
}

/// Writes `value` as the whole of its type's file in `folder`, which is made
/// if it is not there. What a newer version of the app added to the file, and
/// what DukUI notes in it, stays.
///
/// It waits for the disk, so a window has `cx.write_stored` for it. Where
/// another program of the app may write the file too, a [`Turn`](super::Turn)
/// says whose it is; a model of [`App::stored`](crate::App::stored) needs
/// none, and takes what is written here before its own next write.
///
/// # Errors
///
/// The old file is whole and in its place then: the disk is full
/// ([`FileErrorKind::Full`]) or may not be written ([`FileErrorKind::Denied`]),
/// the value is over its type's limit ([`FileErrorKind::TooLarge`]) or would
/// not read back, or the file that is there is not to be used, as [`read`]
/// says.
pub fn write<T: StoredFile>(folder: &Path, value: &T) -> Result<(), FileError> {
    write_on(system::today(), folder, value)
}

/// [`write()`], on the day `today`, which a thread of the pool cannot ask of
/// the app it works for.
pub(crate) fn write_on<T: StoredFile>(
    today: Date,
    folder: &Path,
    value: &T,
) -> Result<(), FileError> {
    let tree = Tree::that_reads_back(value).map_err(|why| {
        log::info(format_args!("{}.toml was not written: {why}", T::NAME));
        FileError::of(FileErrorKind::Other)
    })?;
    // Only the app's data folder has one, where its models are and where
    // Settings changes them.
    let has_lock = folder.join(OWN).is_dir();
    let _held = if has_lock { held::hold(folder)? } else { None };
    let disk = Disk::of::<T>(folder);
    let loaded = disk.load_replaced(tree_of::<T>);
    if let Some(error) = disk.why_left_alone() {
        return Err(error);
    }
    let mut marks = loaded.marks;
    // What another program wrote stays marked as that, as in the app.
    marks.extend(loaded.foreign.then(|| SavedMark::of_another_program(T::NAME, None)));
    disk.write(tree, &marks, today)
}

fn tree_of<T: StoredFile>(value: &T) -> Tree {
    Tree::of(value).unwrap_or(Tree::List(Vec::new()))
}
