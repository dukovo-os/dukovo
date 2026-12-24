// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys of the desktop, in one table (ADR 1213).
//!
//! [`TABLE`] has a [`Row`] for each thing a key of the desktop's does: its
//! ID, which a settings file names it by, its group, its keys as built and
//! whether they can be changed. The window server looks a press up in it,
//! the Settings program lists it, the menus' key column shows it, and a
//! test holds the list of keys in desktop(1) to it. What a key does in words
//! is said by the program that shows it.
//!
//! [`Table`] is the table with the changes of windowd.json(5) laid over it
//! (`keys.changed`), and with the keys the person gave to apps of their
//! choice (`keys.own`). It is made of any changes at all: one that cannot be
//! is a [`Mistake`], and the row keeps the keys it is built with.
//!
//! A key is written as a shortcut of an app is (ADR 1087), by the reader
//! DukUI has too ([`shortcut`]). [`Keys`] knows more: Super alone, the keys
//! of [`Special`], and that a digit is the key of its place in the row and
//! `` ` `` the key above Tab, whatever the layout types there, so that Shift
//! with it is another key.
//!
//! A key more is a row more. One that desktopd(8) acts on needs nothing
//! else; the window server has an arm for each it acts on itself, which a
//! test of its own asks for.

#![forbid(unsafe_code)]

mod keys;
#[path = "../../dukui/interface/shortcut.rs"]
pub mod shortcut;
mod table;

pub use keys::{Key, Keys, Special};
pub use table::{
    Change, Does, For, Group, Held, Mistake, Row, TABLE, Table, Why, is_desktops, row,
};
