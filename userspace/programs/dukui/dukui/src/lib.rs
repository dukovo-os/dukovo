// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI, Dukovo's UI kit: the one crate an app depends on (section 34 of
//! the design, ADR 1022).
//!
//! An app is components and models of plain state. Each changes only in
//! its `run`, and only through a command: a named, typed verb that says
//! what it acts on ([`Commands`]), the same whether a person, a script or
//! a client sent it. Who began each chain of commands travels with it as
//! its [`Origin`], so the system can hold what a client's request sets
//! going to what the person allowed (section 42.3).
//!
//! The values commands carry are here as well: what a person reads
//! ([`Text`], [`Reason`]), whether a command can run ([`CommandState`]),
//! a selection's keys ([`Keys`]), a task's result that cannot be cloned
//! ([`Carried`]), and the instant a command ran at ([`DateTime`]).
//!
//! An [`App`] names the app, makes its window's component and launches
//! it; `main` returns the [`Error`] that stopped it, if one did.

#![forbid(unsafe_code)]
// Until PR 2e's widgets and accessibility use them, only the runtime's
// tests drive parts of it.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "PR 2e's widgets and accessibility use the rest")
)]

// The derives name DukUI's items as `::dukui::..`, as they are named in
// an app, so DukUI's own tests can use them too.
extern crate self as dukui;

pub mod access;
mod access_keys;
mod app;
mod arg;
mod bar;
mod carried;
mod chain;
mod changed;
pub mod clipboard;
pub mod collate;
mod collection;
pub mod command;
mod component;
mod context;
mod controls;
mod cx;
mod deferred;
pub mod dialog;
pub mod document;
pub mod drag;
mod element;
mod emoji;
mod error;
pub mod feedback;
#[doc(hidden)]
pub mod folder;
pub mod format;
pub mod gates;
mod global_shortcuts;
pub mod gpu;
mod host;
pub mod i18n;
pub mod icon;
mod ids;
pub mod image;
mod key;
mod keymap;
mod keys;
pub mod layout;
mod log;
mod model;
mod modifiers;
pub mod motion;
mod number;
mod origin;
pub mod outbound;
pub mod par;
mod part;
mod pool;
mod popover;
pub mod prelude;
mod query;
mod reconcile;
pub mod render;
mod rng;
mod runtime;
mod secret;
mod sorted;
mod standard;
pub mod style;
mod subscription;
pub mod system;
pub mod task;
#[cfg(test)]
mod test_gate;
#[cfg(feature = "testing")]
pub mod testing;
pub mod text;
pub mod time;
mod url;
pub mod widget;
mod window;
mod window_tree;

/// What the macros' expansions name, which no app names itself.
#[doc(hidden)]
pub mod __private {
    pub use crate::command::{
        CommandField, Keyed, KeyedMake, Number, Route, clone_field, debug_field, eq_field,
        fill_value, float_range, in_range, no_value_field,
    };
    pub use crate::controls::{command_bar_of, form, section, status_bar_of};
    pub use crate::folder;
    pub use crate::query::{
        Declared, DocumentPrompts, DocumentQueries, Prompts, Queries, component_declared,
        model_declared,
    };
    pub use crate::text::{Probe, Readable, TextArg, Unreadable};
}

pub use app::App;
pub use arg::{Choices, CommandArg};
pub use carried::Carried;
pub use changed::Changed;
pub use collection::{
    Activate, ChildrenMethod, ColumnLayout, GridList, IntoItems, IntoSections, IntoTreeChildren,
    Items, ItemsMethod, List, MOST_SORTS, MarkKind, Move, Place, ScrollMark, SectionsMethod,
    Selection, SelectionChange, Sort, Sorts, Table, TableColumn, Tree, TreeAnswer, TreeChildren,
    Visible, grid_list, list, table, table_column, table_copy, tree,
};
pub use command::{Attributes, CommandState, Commands, ModelCommands, NewId, SetsValue, Uses};
pub use component::{Component, Declare};
pub use controls::menu;
pub use controls::{
    Avatar, AvatarStack, Bar, Button, Calendar, Canvas, CanvasCx, CanvasNode, Card, Choice,
    CursorShape, Editor, Field, Fit, Gesture, KeysLabel, Mark, Meter, NumberField, Picture,
    Presence, Several, Slider, SliderValue, StatusPage, Suggestion, Swatch, Toggle, TokenField,
    TokenLook, Words, avatar, avatar_stack, button, calendar, canvas, card, choice, choices,
    combo_field, double_tap_at, image, keys_label, meter, number_field, password_field,
    pen_gesture, progress, search_field, slider, status_page, stepper, swatch, text, text_area,
    text_editor, text_field, toggle, token_field,
};
pub use controls::{
    CommandBar, Crumb, InfoBar, InfoKind, IntoBarEntries, KeepVisible, Kept, NavItem, Page, Tab,
    breadcrumb, disclosure, info_bar, nav_item, nav_pane, nav_section, pages, tab, tabs,
};
pub use cx::{Cx, ModelCx, Noting, Recipient, Sending};
pub use deferred::{Idiom, SizeClass};
pub use dialog::{Dialog, dialog, task_dialog};
pub use document::{Edit, EditKind, TextDocument};
pub use dukui_macros::{CommandArg, Commands, QueryValue, Reason, library, prompts, queries, t};
pub use dukui_text::{Numerals, TextAlign, TextStyle, Truncate, Weight};
pub use element::{Element, IntoElement, memo};
pub use error::{Error, Result};
pub use icon::icon;
pub use keys::{Iter as KeysIter, Keys};
pub use layout::{Adaptive, Pane, Room, Split, adaptive, pane, responsive, split, wrap};
pub use model::{Model, Read, Shared};
pub use number::{
    Currency, Decimal, Number, NumberError, NumberFormat, NumberStyle, ParseDecimalError,
};
pub use origin::{ClientName, Origin};
pub use part::{Part, PartCollection, PartElement, PartField, part};
pub use popover::popover_button;
pub use query::{DocumentId, Later, Names, Prompt, Query};
pub use secret::Secret;
pub use sorted::{Rebuilding, Sorted};
pub use standard::{Standard, StandardGroup};
pub use subscription::{Subscription, Subscriptions, changed_keys, changes};
pub use task::{Priority, Progress, Report, Sender, Spawning, TaskEnd};
pub use text::{Arg, Reason, Text};
pub use time::{DateTime, DateTimeError};
pub use url::{Url, UrlError};
pub use widget::{Capitalize, Content, SubmitLabel};
pub use window::{IntoWindow, Tabbing, Window, WindowId, WindowKind};
