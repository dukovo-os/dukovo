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
pub use crate::{
    App, Carried, CommandArg, CommandState, Commands, Component, Cx, Declare, Element, IntoElement,
    Keys, Model, ModelCx, QueryValue, Reason, Selection, SelectionChange, Shared, Sorted, Text,
    TreeChildren, button, button_row, choice, choices, col, form, grid_list, icon, image, list,
    number_field, part, password_field, progress, prompts, queries, row, search_field, section,
    slider, split, stack, stepper, swatch, t, table, table_column, text, text_area, text_editor,
    text_field, toggle, tree, wrap,
};
