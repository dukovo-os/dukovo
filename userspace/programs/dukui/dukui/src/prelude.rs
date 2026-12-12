// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app writes in most files: `use dukui::prelude::*;`.
//!
//! It holds the derives with their traits, the attribute macros, `t!`, the
//! layout macros, `part!`, and the types a component's or a model's `impl`
//! names. It names no macro or item of Rust's standard prelude, so a glob
//! import beside an app's own items clashes with neither; `tests/prelude.rs`
//! builds that case. When a name here collides with an app's, add the
//! app's item by name, which wins over a glob.

pub use crate::{
    Carried, CommandArg, CommandState, Commands, Component, Cx, Declare, Element, IntoElement,
    Keys, Model, ModelCx, QueryValue, Reason, Shared, Text, button_row, col, part, prompts,
    queries, row, split, stack, t, wrap,
};
