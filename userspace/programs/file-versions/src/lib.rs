// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The earlier versions of a file or folder (ADR 1233).
//!
//! The snap service makes snapshots of the places of people's files, each a
//! picture of the whole place at a moment (snap(1)). [`Earlier`] finds them
//! for one path. For a file it gives the versions that differ from what is
//! there now, and for a folder the moments it can be looked at as it was;
//! [`since`] says what became of something in it. [`put_back`] is the work,
//! for docd(8), that brings versions back.
//!
//! Everything is read as the person who asks and with their rights: a
//! snapshot shows them what they could read when it was made. A link on the
//! way to a file is never followed in a snapshot, since it leads out of it,
//! to what is there now.

#![forbid(unsafe_code)]

mod back;
mod place;
#[cfg(test)]
mod scratch;
mod settings;
#[cfg(feature = "testing")]
pub mod testing;
mod versions;

pub use back::{Back, answer, put_back};
pub use file_work::snapshots::{OF_DRIVE as SNAPSHOTS, SHOWN};
pub use place::{Earlier, Often, Snapshot, TOP_ID, folder_name};
pub use settings::{Rule, SETTINGS, Settings};
pub use versions::{Folder, Since, Version, Versions, since};
