// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps DukUI's speed is measured with, each a program of its own
//! (`src/bin`), so that its size and its memory are those of one app.
//! `dukui-speed` (`main.rs`) starts them, drives them and measures; it finds
//! them by the app IDs here. All of them are for test machines and are in no
//! image.

#![forbid(unsafe_code)]

pub mod counter;
pub mod load;
pub mod photos;
pub mod pictures;

/// The app ID of `speed-counter`.
pub const COUNTER: &str = "org.dukovo.speed.counter";

/// The app ID of `speed-notes`, which is the Notes app's own.
pub const NOTES: &str = "org.dukovo.notes";

/// The app ID of `speed-pictures`.
pub const PICTURES: &str = "org.dukovo.speed.pictures";
