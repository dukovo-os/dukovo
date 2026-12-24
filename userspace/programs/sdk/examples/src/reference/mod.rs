// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The examples that the pages of the reference show. Each stands between
//! `ANCHOR: name` and `ANCHOR_END: name` and is named after the item it is
//! of: `button`, `CommandState`, `col`. Its picture is the
//! `#[dukui::preview]` function named after it, such as `button_picture`,
//! and a test uses it as a person would. An item without an example of its
//! own is shown in the shortest one that has its name in it.

mod access;
mod ai_clients;
mod app;
mod clipboard;
mod commands;
mod menus;
mod system;
mod widgets;
mod windows;
