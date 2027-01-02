// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Atlas, the desktop and Settings share about a person's files. It
//! opens no window and draws nothing: it holds models that a component
//! keeps in its state, the words that say what they hold, and menus as
//! lists of lines.
//!
//! - [`list`]: a folder's rows, read on a thread of their own so that a
//!   drive that does not answer stops no window; [`order`] sorts and groups
//!   them.
//! - [`names`], [`kinds`], [`places`] and [`marks`]: how a name, a size, a
//!   date, a kind of file, a folder and what is special about a file are
//!   said and drawn.
//! - [`drives`]: what is attached, and the room it has; [`trash`]: whether
//!   something is in the Trash.
//! - [`menus`]: every line of every menu and the key of each.
//! - [`work`]: the client of docd(8), which does the work on files, and the
//!   words for work that runs, waits, met trouble or ended.
//! - [`opening`]: which apps open a file, and how one is started with it;
//!   [`asked`]: what the desktop has Atlas do with files.
//! - [`search`]: what a window looks for, where, and how far that is.
//! - [`earlier`]: files and folders as they were.
//! - [`pictures`]: the small pictures of files that views show.
//! - [`in_front`]: whether a menu or a dialog is open over the files.
//! - [`drag`]: what a drop does; [`paste`]: files that come from a drop or
//!   the clipboard; [`naming`]: what is wrong with a name that is typed.
//! - [`access`]: who may use a file; [`household`]: who is here and what
//!   they share; [`sharing`]: what makes a folder shared with whom somebody
//!   wants; [`reach`]: which files an AI client gets to.
//! - [`archives`]: what can be unpacked, and what a new archive is called.
//! - [`phones`]: the phones and cameras that are plugged in; [`photos`]:
//!   what is new on one, and the work that brings it in.
//! - [`settings`]: files.json(5); [`views`]: how each folder is shown;
//!   [`sidebar`]: which folders of the home the sidebar has; [`lately`]:
//!   the folders that were opened last.
//!
//! What a window shows wrong is wrong here first, and each part is tested
//! without a screen. A folder whose rows are not as the disk has them
//! begins in `list::reader`; work that does not start begins in `work`.

#![forbid(unsafe_code)]

pub mod access;
pub mod archives;
pub mod asked;
pub mod asking;
mod bell;
pub mod branch;
pub mod branches;
pub mod content;
pub mod drag;
pub mod drives;
pub mod earlier;
pub mod folder_lines;
mod following;
pub mod household;
pub mod in_front;
pub mod index;
pub mod kinds;
pub mod language;
pub mod lately;
pub mod list;
pub mod marks;
pub mod menus;
pub mod names;
pub mod naming;
pub mod network;
pub mod opening;
pub mod order;
pub mod paste;
pub mod people;
pub mod phones;
pub mod photos;
pub mod pictures;
pub mod places;
pub mod reach;
#[cfg(test)]
mod scratch;
pub mod search;
pub mod settings;
pub mod sharing;
pub mod sidebar;
pub mod trash;
pub mod views;
pub mod wallpaper;
pub mod work;

pub use language::Language;

dukui::library!("file-kit");
