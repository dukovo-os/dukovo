// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Menus (sections 12, 16.6 and 20.1 of the design, ADR 1038): the menu
//! bar, menus, context menus, submenus built when they open, menu and
//! split buttons, and the standard menus.
//!
//! A menu is data a view builds from commands (`build`), made of entries
//! (`spec`). The element that opens it (`opener`) keeps its state while
//! it is open (`panel`) and shows it as a popup surface of the window
//! (section 35.1) whose content is the menu's widgets (`widget`). What
//! only the window knows (which standard commands it handles and whether
//! they can run, and the menus a component's methods build) is answered by
//! the window host (`host/menus.rs`).
//!
//! When a menu is wrong, start where it is made: a missing item is a
//! `None` or an entry the window did not resolve; a wrong state is the
//! entry's `state`; a wrong place is the opener's `surface`.

mod make;
mod opener;
mod panel;
mod rolls;
mod slide;
mod spec;
mod widget;

pub use make::{
    Collector, ContextMenu, Entry, IntoEntries, Menu, MenuBar, MenuCommand, Specs, StandardMenu,
    check_item, heading, icon_row, item, radio_item, radio_items, radio_items_of, separator,
    slider_item, submenu, submenu_of,
};
pub use opener::{IntoMenuSource, PopupButton, menu_button, split_button};
// The standard menus are written with their module, `menu::file![]`:
// Rust's own `file!` and `format!` would clash with a glob import.
pub use crate::{
    __menu_edit as edit, __menu_file as file, __menu_format as format, __menu_help as help,
    __menu_view as view, __menu_window as window,
};

pub(crate) use opener::{
    MenuArg, bar_menu_button, context_menu_of, empty_menu_of, fold_menu_button,
};
pub(crate) use spec::{Ask, Beside, Check, Group, Mark, MenuSource, Need, Placed, Spec};
pub(crate) use widget::{ItemKind, MENU};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod golden;

#[cfg(all(test, feature = "testing"))]
mod icon_row_tests;

#[cfg(all(test, feature = "testing"))]
mod reader_tests;
#[cfg(all(test, feature = "testing"))]
mod roll_tests;
#[cfg(all(test, feature = "testing"))]
mod slider_tests;
