// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Atlas, the file manager (atlas(1)).
//!
//! `window` is a window with its tabs, `pane` one view of a place, `common`
//! what all windows share. What a person can do comes in as an
//! [`AtlasCommand`](commands::AtlasCommand) and is done by the files in
//! `acts`; `parts`, `views` and `places` put together what they see. The
//! windows of their own are `properties`, `work_window` and `every_key`.
//!
//! What a folder holds, the menus, the words and the client of docd are
//! file-kit's, which the desktop and the choosers use too.

#![forbid(unsafe_code)]

mod acts;
pub mod address;
mod app;
mod apps;
mod asked;
mod asking;
mod bring_in;
mod choosing;
mod clients;
pub mod commands;
pub mod common;
mod connecting;
mod every_key;
mod halves;
mod held;
pub mod history;
mod inside;
#[cfg(test)]
mod insides;
mod kept;
mod listed;
pub mod look;
mod menu;
mod name_sheet;
mod network;
mod opening;
mod packing;
mod pane;
mod parts;
mod paths;
mod pictured;
mod places;
mod plugged;
mod preview;
mod programs;
mod properties;
mod questions;
mod recent_row;
mod rename_many;
mod saved;
#[cfg(test)]
mod scratch;
mod searching;
mod sharing;
mod sidebar;
pub mod tabs;
mod uninstalling;
mod views;
mod window;
mod words;
mod work_window;
mod working;

pub use app::{app, home, launch};
