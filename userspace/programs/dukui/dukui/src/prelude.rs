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

pub use crate::layout::{Align, Length, Space, grid, grid_auto, layout, scroll, spacer};
pub use crate::menu::{menu_button, split_button};
pub use crate::widget::Edge;
pub use crate::{
    App, Carried, CommandArg, CommandState, Commands, Component, Cx, Declare, Dialog, Element,
    IntoElement, Keys, Model, ModelCx, Presence, QueryValue, Reason, Selection, SelectionChange,
    Shared, Sorted, Text, TreeChildren, avatar, avatar_stack, button, button_row, calendar, canvas,
    card, choice, choices, col, dialog, form, grid_list, icon, image, keys_label, list, menu,
    menu_bar, meter, number_field, part, password_field, popover_button, progress, prompts,
    queries, row, search_field, section, slider, split, stack, status_page, stepper, swatch, t,
    table, table_column, task_dialog, text, text_area, text_editor, text_field, toggle, tree, wrap,
};
