// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app writes in most files: `use dukui::prelude::*;`.
//!
//! It holds the traits an app implements, the derives, the attribute
//! macros, `t!`, the layout macros and functions with their types, the
//! menus, `part!`, the widgets' functions, the subscriptions, `App`, the
//! types an app's everyday calls take and give, and the modules whose
//! functions are written with their module, such as `format::date` and
//! `system::today`. It names no macro or item of Rust's standard
//! prelude, so a glob import beside an app's own items clashes with
//! neither; `tests/prelude.rs` builds that case. When a name here collides
//! with an app's, add the app's item by name, which wins over a glob.

pub use std::time::Duration;

pub use crate::access::Politeness;
pub use crate::capture::{CaptureRequest, CaptureStream, capture_view};
pub use crate::chart;
pub use crate::chart::{
    Axis, Legend, Rows, Ticks, area_mark, band_x, band_y, bar_mark, line_mark, point_mark,
    rect_mark, rule_x, rule_y, sector_mark,
};
pub use crate::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
pub use crate::feedback::Sound;
pub use crate::format::{DateStyle, NameStyle, PersonName, Width};
pub use crate::graph::{GraphCell, GraphWords, Lanes, LanesBuilder, graph_cell, graph_cell_of};
pub use crate::image::{Image, ImageFailure, ImageSource};
pub use crate::layout::{
    Align, Anchor, Children, Circle, Constraints, Gap, Grid, Inset, Layout, Length, Line, Path,
    Point, Rect, RoundedRect, Scroll, ScrollPosition, Shape, Size, Snap, Space, Split, Transform,
    Vector, first_fit, grid, grid_auto, layout, row_ends, scroll, spacer,
};
pub use crate::menu::{
    ContextMenu, Menu, MenuBar, check_item, heading, item, menu_button, radio_item, radio_items,
    separator, slider_item, split_button, submenu,
};
pub use crate::motion::{Motion, Transition};
pub use crate::print::{Paper, PrintJob, PrintOutcome};
pub use crate::render::Painter;
pub use crate::style::{Color, Gradient, Outline, Scheme, Token};
pub use crate::subscription::stream;
pub use crate::system::Feature;
pub use crate::terminal_pane::{LaidLine, TerminalPane, TerminalState, terminal_pane};
pub use crate::time::{Date, Time};
pub use crate::widget::{Edge, KeyCode, KeySet, PointerEvent, PointerPhase};
pub use crate::{
    Adaptive, App, Autosave, Backoff, BadgeTone, Carried, Changed, ColorWell, CommandArg,
    CommandState, Commands, Component, Connectivity, Content, Crumb, Currency, Cx, DateField,
    DateRangeField, DateTime, Decimal, Declare, Dialog, Doc, DocState, Document, DocumentError,
    Element, FieldFit, FileChange, FileCheck, FileError, FileField, FileKind, FileMistake, FileRef,
    FileRequest, FileSaving, FileToken, Files, FirstClick, Fit, FolderField, FolderRequest,
    FontFamily, FontField, GameKeys, GridColumns, GridFlow, Idiom, InfoKind, InputPattern,
    IntoElement, IntoWindow, Job, JobState, KeepVisible, Keys, Later, Loaded, Model, ModelCx, Move,
    Names, NeverSaved, NotChecked, NotSaved, Notification, NumberFormat, Opened, Origin, Pace,
    Page, Pane, Panned, Part, PermissionKind, PermissionRequest, PermissionState,
    PictureDifference, Place, Presence, Priority, Progress, Prompt, QueryValue, Quoted, Random,
    RangeShortcut, Reason, Report, Restore, Room, RowState, SavedAsAdministrator, ScrollMark,
    SearchPart, SearchQuery, Secret, Selecting, Selection, SelectionChange, SetsValue, Settings,
    SettingsPage, Shared, Shortcut, SignInCode, SizeClass, Sort, Sorted, Sorts, Standard,
    StartPage, Stored, Subscriptions, Suggestion, SystemEvent, Tabbing, Taken, TaskEnd, Text,
    TextStyle, TickState, TimeField, TimeRuler, TokenLook, TreeChange, TreeChildren, TrimLevel,
    Url, Uses, Window, WindowId, WindowKind, adaptive, address_bar, after, app, at, avatar,
    avatar_stack, badge, breadcrumb, browser_column, button, button_row, calendar,
    can_show_windows, canvas, card, changed_keys, changes, choice, choices, code_sheet, col,
    collate, color_well, column_browser, combo_field, command_bar, context_menu, cover, crop_frame,
    date_field, date_range_field, dialog, disclosure, divider, doc_changes, double_tap_at, every,
    facts, figure, file_field, filter_chip, folder_field, font_field, form, form_row, format,
    frames, full_view, game_canvas, grid_list, icon, image, info_bar, job_list, job_view,
    key_field, keys_label, labeled, link, list, long_press, long_press_at, menu, menu_bar, meter,
    nav_group, nav_item, nav_pane, nav_pane_within, nav_section, next_keys, number_field, outcomes,
    pager, pages, pan, pane, part, password_field, pdf, pen_gesture, picture_compare, plate,
    popover_button, print, progress, prompts, queries, range_slider, rating, rating_shown, render,
    responsive, rich_text, row, row_edit, sample_rows, search_field, section, service, shelf,
    shortcut_field, slider, split, stack, status_bar, status_page, step_row, stepper, submenu,
    subscription, subscriptions, swatch, system, t, tab, table, table_column, tabs, task_dialog,
    teaching_tip, text, text_area, text_editor, text_field, text_table, time_field, time_ruler,
    toggle, token_field, tree, watch, watch_tree, week, wrap, zoomable,
};
pub use crate::{BoxLine, LineBox, box_line, line_box};
pub use crate::{
    Decoration, Decorations, Diagnostic, Diagnostics, Folds, GutterMark, GutterMarks, Indent,
    Severity, code_editor,
};
pub use crate::{DiffEditor, PartHeading, PastEnd, diff_editor};
pub use crate::{MergeEditor, merge_editor};
pub use crate::{Verified, VerifyRequest};
