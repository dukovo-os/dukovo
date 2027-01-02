// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widgets of the catalog that every app starts with (section 12 of
//! the design): `text`, `image`, `button`, `toggle`, `choice`, `choices`,
//! `slider`, `progress`, `swatch`, `meter`, `avatar`, `avatar_stack`, `card`,
//! `status_page`, `key_field`, `keys_label` and `calendar`, and the text
//! controls `text_field`, `search_field`, `password_field`, `text_area`,
//! `text_editor`, `number_field` and `stepper` (sections 10.2 and 14.6),
//! drawn from the tokens of the approved canvas, and the `form!` and
//! `section!` layouts that put a value control's label before it (section
//! 10.3).
//!
//! Each is a builder that becomes an element (`IntoElement`), whose kind
//! builds the widget the window tree keeps (`crate::widget::AnyWidget`). A
//! control made from a command asks the window for what the command shows
//! of itself: its label for its name, whether it can run (`command_state`)
//! for its look, and the reason it cannot for its screen reader node
//! (section 17.1). `look` holds the drawing the controls share.
//!
//! When a control looks wrong, compare the token it names in `look` with
//! the theme file's `[app]` table (windowd-theme(5)); when it reads wrong,
//! compare the node of its `accessibility` with the tests of this module.

mod avatar;
pub(crate) mod badge;
mod bars;
mod breadcrumb;
mod button;
pub(crate) mod calendar;
pub(crate) mod canvas;
mod card;
mod catch;
mod choice;
mod code_sheet;
#[cfg(all(test, feature = "testing"))]
mod code_sheet_tests;
pub(crate) mod color;
pub(crate) use choice::combo::{paint_arrow, paint_drop_box};
pub(crate) use choice::list::paint_tick;
mod crop;
mod dates;
mod disclosure;
mod divider;
mod facts;
mod field;
mod figure;
pub(crate) mod file;
mod filter_chip;
pub(crate) mod font;
mod form;
mod game_canvas;
mod job;
mod key_field;
mod keys_label;
mod lines;
mod link;
pub(crate) mod look;
pub mod menu;
pub(in crate::controls) mod merging;
mod meter;
mod nav;
mod next_keys;
mod outcomes;
pub(crate) mod own;
mod pager;
pub(crate) mod pages;
mod picture;
mod picture_compare;
#[cfg(all(test, feature = "testing"))]
mod picture_compare_tests;
pub(crate) mod placeholder;
mod plate;
pub mod progress;
mod rating;
mod rich;
mod shelf;
pub(crate) mod shortcut_field;
mod slider;
mod step_row;
#[cfg(all(test, feature = "testing"))]
mod step_row_tests;
mod swatch;
mod tabs;
mod text;
mod text_table;
mod time_ruler;
mod tip;
mod toggle;
pub(crate) mod turn;
mod versions;
mod zoomable;

#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod display_golden;
#[cfg(test)]
pub(crate) mod display_tests;
#[cfg(all(test, feature = "testing"))]
mod figures_tests;
#[cfg(all(test, feature = "testing"))]
mod filter_chip_tests;
#[cfg(test)]
pub(crate) mod golden;
#[cfg(test)]
mod picture_golden;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod unavailable_tests;

pub use avatar::{Avatar, AvatarStack, Presence, avatar, avatar_stack};
pub use badge::{Badge, BadgeTone, badge};
pub(crate) use bars::{BarItem, Bars, own_info_bar, strip};
pub use bars::{
    CommandBar, InfoBar, InfoKind, IntoBarEntries, KeepVisible, Kept, command_bar_of, info_bar,
    status_bar_of,
};
pub use breadcrumb::{Crumb, address_bar, breadcrumb};
pub use button::{Button, button};
pub use calendar::{Calendar, Week, calendar, week};
pub use canvas::{
    Canvas, CanvasCx, CanvasGesture, CanvasNode, CursorShape, canvas, double_tap_at, pen_gesture,
};
pub use card::{Card, StatusPage, card, status_page};
pub(crate) use choice::list::RowKind as ChoiceRow;
pub use choice::{Choice, Several, choice, choices};
pub use code_sheet::{SignInCode, SignInCodeCommand, code_sheet};
pub use color::{ColorWell, color_well};
pub use crop::{CropFrame, crop_frame};
pub use dates::{
    DateField, DateRangeField, RangeShortcut, TimeField, date_field, date_range_field, time_field,
};
pub use disclosure::disclosure;
pub use divider::{Divider, divider};
pub use facts::{Facts, facts};
pub(crate) use field::{AboutAsk, Offered, SuggestionsAsk};
pub use field::{
    CodeEditor, Decoration, Decorations, Diagnostic, Diagnostics, Folds, GutterMark, GutterMarks,
    Indent, Severity, code_editor,
};
pub(crate) use field::{Draft, draft_field};
pub use field::{
    Editor, Field, Groups, InputPattern, NumberField, Suggestion, Template, TokenField, TokenLook,
    combo_field, number_field, password_field, search_field, stepper, text_area, text_editor,
    text_field, token_field,
};
pub use figure::{Figure, figure};
pub use file::{FileField, FolderField, file_field, folder_field};
pub use filter_chip::{FilterChip, filter_chip};
pub use font::{FontFamily, FontField, font_field};
pub use form::{form, form_row, labeled, section};
pub use game_canvas::{GameCanvas, game_canvas};
pub use job::{Job, JobState, Pace, job_list, job_view};
pub use key_field::{KeyField, key_field};
pub use keys_label::{KeysLabel, keys_label};
pub use lines::{BoxLine, LineBox, box_line, line_box};
pub use link::{Link, link};
pub use merging::{MergeEditor, merge_editor};
pub use meter::{Meter, meter};
pub use nav::{NavItem, NavPane, nav_group, nav_item, nav_pane, nav_pane_within, nav_section};
pub use next_keys::{NextKeys, next_keys};
pub use outcomes::outcomes;
pub use pager::{FullView, Pager, full_view, pager};
pub use pages::{Page, Pages, pages};
pub use picture::{Fit, Picture, image};
pub(crate) use picture::{note_row, retry_button};
pub use picture_compare::{PictureCompare, PictureDifference, picture_compare};
pub use plate::{Cover, Plate, cover, plate};
pub use progress::{Bar, progress};
pub use rating::{Rating, RatingShown, rating, rating_shown};
pub(crate) use rich::RichWidget;
pub use rich::{Measure, Pictures, RemotePictures, RichTextView, rich_text};
pub use shelf::{Shelf, shelf};
pub use shortcut_field::{NotAShortcut, Shortcut, ShortcutField, Taken, shortcut_field};
pub use slider::{RangeSlider, Slider, SliderValue, range_slider, slider};
pub use step_row::{StepRow, step_row};
pub use swatch::{Swatch, swatch};
pub(crate) use tabs::tabs_among;
pub use tabs::{Tab, tab, tabs};
pub use text::{Mark, Words, text};
pub(crate) use text::{WordsKind, extent};
pub use text_table::{TextTable, text_table};
pub use time_ruler::{TimeRuler, time_ruler};
pub(crate) use toggle::{BOX as CHECK_BOX, DIM as CHECK_DIM, paint_check_box, paint_tick_box};
pub use toggle::{Toggle, toggle};
pub use versions::{DiffEditor, PartHeading, PastEnd, diff_editor};
pub use zoomable::{Zoomable, zoomable};
