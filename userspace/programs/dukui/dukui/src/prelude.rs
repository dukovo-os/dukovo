// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app writes in most files: `use dukui::prelude::*;`.
//!
//! It holds the derives with their traits, the attribute macros, `t!`, the
//! layout macros and functions with the spacing grid's `Space`, `part!`,
//! the widgets' functions, `App`, and the types a component's or a
//! model's `impl` names. It names no macro or item of Rust's standard
//! prelude, so a glob import beside an app's own items clashes with
//! neither; `tests/prelude.rs` builds that case. When a name here collides
//! with an app's, add the app's item by name, which wins over a glob.

pub use crate::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
pub use crate::layout::{Align, Length, Space, grid, grid_auto, layout, scroll, spacer};
pub use crate::menu::{menu_button, split_button};
pub use crate::motion::{Motion, Transition};
pub use crate::widget::Edge;
pub use crate::{
    App, Carried, CommandArg, CommandState, Commands, Component, Crumb, Cx, Declare, Dialog,
    Element, FileError, FileKind, FileRef, FileRequest, FileToken, FolderRequest, Idiom, InfoKind,
    IntoElement, IntoWindow, KeepVisible, Keys, Model, ModelCx, Notification, Page, Pane,
    PermissionKind, PermissionRequest, PermissionState, Presence, QueryValue, Reason, Room,
    Selection, SelectionChange, Settings, SettingsPage, Shared, SizeClass, Sorted, Stored,
    Suggestion, Tabbing, Text, TokenLook, TreeChildren, Window, WindowId, WindowKind, adaptive,
    avatar, avatar_stack, breadcrumb, button, button_row, calendar, canvas, card, choice, choices,
    col, combo_field, command_bar, dialog, disclosure, form, grid_list, icon, image, info_bar,
    keys_label, list, menu, menu_bar, meter, nav_item, nav_pane, nav_section, number_field, pages,
    pane, part, password_field, popover_button, progress, prompts, queries, responsive, row,
    search_field, section, slider, split, stack, status_bar, status_page, stepper, swatch, t, tab,
    table, table_column, tabs, task_dialog, text, text_area, text_editor, text_field, toggle,
    token_field, tree, wrap,
};
