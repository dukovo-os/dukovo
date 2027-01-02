// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings files that a person, the desktop and the Settings
//! program all write: windowd.json(5), desktop.json(5), files.json(5) and
//! documents.json(5), each one JSON object in `/system/settings` for
//! everyone and in `~/.config` for the person (ADR 1207).
//!
//! The parts, in the order a program needs them:
//!
//! - [`Reading`] checks what a file has, key by key, and names what is
//!   wrong, so that a mistake costs its own key alone.
//! - [`with`] and [`without`] change one key of a file's text and leave
//!   every other byte as it was: the keys keep their order and the
//!   person's own spacing, and a key no program here knows stays.
//! - [`change`] does that to a file: under a lock, in a new file beside
//!   the old one, which then takes its place. [`leave_one_name`] puts a new
//!   file there in the same way for one that has a second name.
//! - [`Watched`] says when a file holds something else.
//! - [`desktop`] is what desktop.json holds, [`files`] what files.json
//!   holds, [`documents`] what documents.json holds, [`windows`] the keys of windowd.json for a program that shows
//!   them, and [`region`] how a person writes the time and the date, by
//!   their country until they choose.
//! - [`before`] remembers the theme that high contrast replaces and the size
//!   that "Larger text" off leaves, for whatever turns them back.
//! - [`lately`] notes who changed which key from what to what, and puts a
//!   change back while nobody changed the key since.
//! - [`keys`] is the one reader of what a person set of the desktop's
//!   keys, for the window server and for whatever shows a key.
//! - [`screens`] is where windowd.json's `screens` and `layouts` put the
//!   screens on the desktop.
//! - [`hours`] says when hours of the day that a file names begin and end,
//!   by the clock on the wall.
//! - [`updates`] and [`went_out`] are no settings, but what the system's
//!   services write down and Settings and the desktop show.
//!
//! The crate prints nothing: what goes wrong is returned in words for the
//! person, with the file's name, and the program says it (`log windowd`
//! for the desktop's).

#![forbid(unsafe_code)]

pub mod before;
pub mod desktop;
pub mod documents;
mod edit;
mod file;
pub mod files;
pub mod hours;
pub mod keys;
mod laid;
pub mod lately;
mod reading;
pub mod region;
pub mod screens;
pub mod updates;
mod watched;
pub mod went_out;
pub mod windows;

pub use edit::{with, without};
pub use file::{
    Change, FILE_MOST, bytes_within, change, leave_one_name, locked_by, read, read_within, replace,
    written_in,
};
pub use reading::{Reading, object_of};
pub use watched::Watched;
