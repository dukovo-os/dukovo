// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The examples that the pages of the reference show. Each stands between
//! `ANCHOR: name` and `ANCHOR_END: name` and is named after the item it is
//! of: `button`, `CommandState`, `col`. Its picture is the
//! `#[dukui::preview]` function named after it, such as `button_picture`,
//! and a test uses it as a person would. An item without an example of its
//! own is shown in the shortest one that has its name in it.

#![allow(
    clippy::needless_pass_by_value,
    clippy::ptr_arg,
    clippy::trivially_copy_pass_by_ref,
    clippy::unused_self,
    reason = "DukUI's builders take methods and functions of these shapes"
)]

mod access;
mod ai_clients;
mod app;
mod charts;
mod clipboard;
mod commands;
mod drawing;
mod files;
mod formats;
mod games;
mod input;
mod layout;
mod lists;
mod menus;
mod motion;
mod printing;
mod roles;
mod style;
mod system;
mod tasks;
mod testing;
mod time;
mod web;
mod widgets;
mod windows;
mod words;
