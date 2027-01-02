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
// The widget API is behind a feature, and the tests alone call some parts
// until the rest of DukUI does.
#![cfg_attr(not(test), expect(dead_code, reason = "a feature or the tests alone call it"))]

#[cfg(all(feature = "preview", target_os = "radix"))]
compile_error!(
    "the feature `preview` is for the developer's own computer: no program for Dukovo has it"
);

// The derives name DukUI's items as `::dukui::..`, as they are named in
// an app, so DukUI's own tests can use them too.
extern crate self as dukui;

/// Runs a statement in measuring builds alone, so that no other build pays
/// for a count.
macro_rules! measure {
    ($counted:expr) => {
        #[cfg(feature = "measure")]
        {
            $counted;
        }
    };
}

mod about;
pub mod access;
mod access_keys;
mod actions;
mod administrator;
pub mod app;
mod arg;
mod bar;
pub mod capture;
mod carried;
mod chain;
mod changed;
pub mod chart;
pub mod child;
mod chooser;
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
#[cfg(any(test, feature = "unstable-dynamic"))]
pub mod dynamic;
mod element;
mod emoji;
mod encoding;
mod error;
mod feed;
pub mod feedback;
mod file;
mod find_window;
#[doc(hidden)]
pub mod folder;
pub mod format;
mod game;
mod game_keys;
pub mod gates;
mod gesture;
pub mod git_settings;
mod global_shortcuts;
pub mod gpu;
pub mod graph;
mod holders;
mod host;
pub mod i18n;
pub mod icon;
mod ids;
pub mod image;
mod inspector;
mod keep;
mod key;
mod keymap;
mod keys;
mod launch;
pub mod layout;
mod log;
#[doc(hidden)]
pub mod marks;
#[cfg(feature = "measure")]
pub mod measure;
mod memory;
pub mod merging;
mod model;
mod modifiers;
pub mod motion;
mod network;
mod notification;
mod number;
mod opened;
mod origin;
pub mod outbound;
pub mod par;
mod part;
pub mod pdf;
mod permission;
mod pool;
mod popover;
mod power;
pub mod prelude;
#[cfg(feature = "preview")]
mod preview;
pub mod print;
mod query;
mod quoted;
mod random;
mod reconcile;
pub mod recording;
pub mod render;
mod restore;
pub mod rich;
mod rng;
mod runtime;
mod sample_rows;
#[cfg(feature = "testing")]
mod sdk_files;
mod search_query;
mod secret;
#[cfg(any(test, feature = "shell"))]
pub mod shell;
mod shows;
mod sign_in;
mod sorted;
mod standard;
pub mod stored;
pub mod style;
pub mod subscription;
pub mod system;
mod system_event;
mod system_fonts;
pub mod task;
mod terminal_pane;
#[cfg(test)]
mod test_gate;
#[cfg(feature = "testing")]
pub mod testing;
pub mod text;
pub mod time;
mod url;
mod verify;
pub mod versions;
pub mod web;
pub mod widget;
mod window;
mod window_tree;

/// Without the feature `testing` a preview has no test.
#[cfg(not(feature = "testing"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __preview_test {
    ($($preview:tt)*) => {};
}

/// What the macros' expansions name, which no app names itself.
#[doc(hidden)]
pub mod __private {
    pub use crate::actions::Answer;
    pub use crate::command::{
        Asked, BridgeArg, CommandField, Keyed, KeyedMake, Number, OfHolder, OfModel, Route, Used,
        clone_field, debug_field, eq_field, fill_value, float_range, in_range, no_args,
        no_value_field, typed_by_the_person,
    };
    pub use crate::controls::{command_bar_of, form, section, status_bar_of};
    pub use crate::encoding::{In, Out, Value, read_newtype};
    pub use crate::folder;
    pub use crate::query::{
        Declared, DocumentPrompts, DocumentQueries, PromptArgs, Prompts, Queries, answer,
        answer_result, component_declared, model_declared, only_arguments, read_argument,
    };
    pub use crate::recording::kept;
    pub use crate::sample_rows::read as sample_rows;
    pub use serde_json::{Map, Value as Json};
    /// What `#[derive(Stored)]` names.
    pub mod stored {
        pub use serde;
        pub use toml::Table;

        pub use crate::folder::Probe;
        pub use crate::stored::{
            Fields, Independent, Rest, Together, deserialize, migrate, next_in_place, serialize,
        };
    }
    pub use crate::text::{Chosen, Named, Probe, Readable, TextArg, Unchosen, Unreadable};
}

pub use actions::ActsOn;
pub use administrator::{
    AdministratorPlan, AdministratorsWork, NotAdministered, ServiceAct, UnlockedPage,
};
pub use app::App;
pub use arg::{Choices, CommandArg};
pub use capture::{CaptureRequest, CaptureStream, capture_view};
pub use carried::Carried;
pub use changed::Changed;
pub use chooser::{FileRequest, FolderRequest, OpenAnswer, OpenMany, OpenOne, SaveAs};
pub use collection::{
    Activate, BrowserColumn, ChildrenMethod, ColumnBrowser, ColumnLayout, GridColumns, GridFlow,
    GridList, IntoItems, IntoSections, IntoTreeChildren, Items, ItemsMethod, List, MOST_SORTS,
    MarkKind, Move, Need, Paged, PagedList, PagedTable, Place, Ranges, RowEdit, RowState,
    ScrollMark, SectionsMethod, Selecting, Selection, SelectionChange, Sort, Sorts, Table,
    TableColumn, TickState, Tree, TreeAnswer, TreeChildren, TreeTable, Visible, browser_column,
    column_browser, grid_list, list, paged_list, paged_table, row_edit, table, table_column,
    table_copy, tree,
};
pub use command::{
    Attributes, CallingClient, CommandState, Commands, ModelCommands, NewId, NoCommands, SetsValue,
    Uses, calling_client,
};
pub use component::{Component, Declare};
pub use consent::Act as DesktopAct;
/// The desktop that a [`DesktopAct`] names, and the places it lays windows
/// into.
pub use consent::{Desktop as DesktopPlace, Layout as DesktopLayout};
pub use controls::menu;
pub use controls::{
    Avatar, AvatarStack, Badge, BadgeTone, Bar, Button, Calendar, Canvas, CanvasCx, CanvasGesture,
    CanvasNode, Card, Choice, CursorShape, Editor, Field, Fit, Job, JobState, KeyField, KeysLabel,
    Link, Mark, Meter, NextKeys, NumberField, Pace, Picture, Presence, RangeSlider, Rating,
    RatingShown, Several, Slider, SliderValue, StatusPage, Suggestion, Swatch, TimeRuler, Toggle,
    TokenField, TokenLook, Words, avatar, avatar_stack, badge, button, calendar, canvas, card,
    choice, choices, combo_field, double_tap_at, facts, form_row, image, key_field, keys_label,
    labeled, link, meter, next_keys, number_field, password_field, pen_gesture, progress,
    range_slider, rating, rating_shown, search_field, slider, status_page, stepper, swatch, text,
    text_area, text_editor, text_field, toggle, token_field,
};
pub use controls::{BoxLine, LineBox, box_line, line_box};
pub use controls::{
    CodeEditor, Decoration, Decorations, Diagnostic, Diagnostics, Folds, GutterMark, GutterMarks,
    Indent, Severity, code_editor,
};
pub use controls::{
    ColorWell, FileField, FolderField, FontFamily, FontField, color_well, file_field, folder_field,
    font_field,
};
pub use controls::{
    CommandBar, Crumb, Divider, InfoBar, InfoKind, IntoBarEntries, KeepVisible, Kept, NavItem,
    NavPane, Page, Pages, Tab, address_bar, breadcrumb, disclosure, divider, info_bar, job_list,
    job_view, nav_group, nav_item, nav_pane, nav_pane_within, nav_section, pages, tab, tabs,
    time_ruler,
};
pub use controls::{
    Cover, CropFrame, Facts, Figure, FullView, Pager, Plate, Shelf, TextTable, Week, Zoomable,
    cover, crop_frame, figure, full_view, outcomes, pager, plate, shelf, text_table, week,
    zoomable,
};
pub use controls::{
    DateField, DateRangeField, NotAShortcut, RangeShortcut, Shortcut, ShortcutField, Taken,
    TimeField, date_field, date_range_field, shortcut_field, time_field,
};
pub use controls::{DiffEditor, PartHeading, PastEnd, diff_editor};
pub use controls::{FilterChip, filter_chip};
pub use controls::{GameCanvas, game_canvas};
pub use controls::{Groups, InputPattern, Template};
pub use controls::{Measure, Pictures, RemotePictures, RichTextView, rich_text};
pub use controls::{MergeEditor, merge_editor};
pub use controls::{PictureCompare, PictureDifference, picture_compare};
pub use controls::{SignInCode, SignInCodeCommand, code_sheet};
pub use controls::{StepRow, step_row};
pub use cx::{Cx, ModelCx, Noting, Recipient, Sending};
pub use deferred::{Idiom, SizeClass};
pub use dialog::{Dialog, dialog, sheet, task_dialog};
pub use document::{
    Autosave, Doc, DocChange, DocEdit, DocRead, DocState, Document, DocumentError, DocumentReader,
    DocumentWriter, Edit, EditKind, Loaded, Package, PackageWriter, RecentDocument, StartCommand,
    StartPage, SystemFile, TextDocument, ToOpen, doc_changes, doc_states, recent_documents,
};
pub use dukui_actions_protocol::{Arguments, ClientApp, Stricter};
pub use dukui_macros::{
    CommandArg, Commands, QueryValue, Reason, Settings, Stored, allow, library, preview, prompts,
    queries, t, test,
};
pub use dukui_text::{BRAND_FAMILY, Numerals, TextAlign, TextStyle, Truncate, Weight};
pub use element::{Element, IntoElement, memo};
pub use error::{Error, Result};
pub use feed::{Changes, Feed};
pub use file::{
    Access, FileChange, FileCheck, FileError, FileErrorKind, FileHandle, FileInfo, FileKind,
    FileMistake, FileRef, FileSaving, FileToken, Files, NeverSaved, NotChecked, NotSaved,
    READ_MOST, RelativePath, SavedAsAdministrator,
};
pub use game_keys::GameKeys;
pub use gesture::{Gesture, LongPress, Pan, Panned, long_press, long_press_at, pan};
pub use icon::icon;
pub use keys::{Iter as KeysIter, Keys};
pub use layout::{
    Adaptive, FieldFit, Inset, Pane, Room, Split, adaptive, col, first_fit, pane, responsive, row,
    row_ends, split, stack, wrap,
};
pub use memory::TrimLevel;
pub use model::{Model, Read, Shared};
pub use network::{Connectivity, Network};
pub use notification::{
    LockScreen, Notification, NotificationEvent, NotificationKey, NotifyAt, Recurrence, Urgency,
};
pub use number::{
    Currency, Decimal, Number, NumberError, NumberFormat, NumberStyle, ParseDecimalError,
};
pub use opened::Opened;
pub use origin::{ClientName, Origin};
pub use part::{Part, PartCollection, PartElement, PartField, part};
pub use permission::{
    PermissionKind, PermissionRequest, PermissionState, ReasonedRequest, SettingsPage,
};
pub use popover::{PopoverButton, TeachingTip, popover_button, teaching_tip};
pub use power::{Power, PowerSource, Thermal};
#[cfg(all(feature = "window", not(target_os = "radix")))]
#[doc(hidden)]
pub use preview::native;
pub use query::{DocumentId, Later, Names, Prompt, Query};
pub use quoted::Quoted;
pub use random::Random;
pub use recording::{Played, Recording};
pub use restore::Restore;
pub use search_query::{SearchPart, SearchQuery};
pub use secret::Secret;
/// The version of serde that DukUI stores values with: an app's own field
/// type derives its traits, with `#[serde(crate = "dukui::serde")]`.
#[doc(no_inline)]
pub use serde;
pub use shows::can_show_windows;
pub use sign_in::Authentication;
pub use sorted::{Rebuilding, Sorted};
pub use standard::{Standard, StandardGroup};
pub use stored::{Stored, StoredFile, StoredStatus};
pub use subscription::{
    Backoff, Connection, Subscription, Subscriptions, after, at, changed_keys, changes, every,
    frames, service, watch, watch_tree,
};
pub use sysapi::tree_change::TreeChange;
pub use system_event::SystemEvent;
pub use system_fonts::{SystemFont, SystemFonts};
pub use task::{Priority, Progress, Report, Sender, Spawning, TaskEnd};
pub use terminal_pane::{
    CannotOpen, LaidLine, TerminalPane, TerminalPaneView, TerminalState, terminal_pane,
};
pub use text::{Arg, Reason, Text};
pub use time::{DateTime, DateTimeError, Frame, FrameTime};
pub use url::{Url, UrlError};
pub use verify::{Verified, VerifyRequest};
pub use widget::{Capitalize, Content, KeyCode, KeySet, SubmitLabel};
pub use window::{FirstClick, IntoWindow, Tabbing, Window, WindowId, WindowKey, WindowKind};
