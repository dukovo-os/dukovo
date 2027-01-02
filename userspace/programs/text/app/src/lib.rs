// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor (text-editor(1)): text, settings files and logs, with
//! what is wrong in them said in words.
//!
//! `window` is a window, which shows one document and is a tab beside
//! others: its commands, menus, bars, foot, list of findings and sheets.
//! `papers` is what all windows share. `content` is the document, which
//! DukUI opens and saves, and `file` how its bytes are read as text. `kinds`
//! knows what each kind of text brings, `checks` keeps what is wrong with it
//! and `colors` how it is colored, and `page` is what a Markdown text makes.
//! `prefs` is what a person chooses in
//! Preferences, whose window is `prefs_window`, and `kept` what the editor
//! remembers by itself. `schemas` finds what a file is held to, `sizes` how
//! much of a large one is read, `follow` adds what comes to a log. `clients`
//! is what AI clients can do, and `secrets` knows the files that none of
//! them reads. `system` is what is asked of Dukovo about its own files.

#![forbid(unsafe_code)]

mod app;
mod checks;
mod clients;
mod colors;
mod content;
mod file;
mod follow;
mod kept;
mod kinds;
mod page;
mod papers;
mod prefs;
mod prefs_window;
mod schemas;
mod secrets;
mod sizes;
pub mod system;
mod window;
mod words;

pub use app::{app, app_of, launch};
