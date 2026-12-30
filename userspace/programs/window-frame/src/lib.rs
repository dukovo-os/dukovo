// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frame windowd draws around every window (windowd(1), ADR 0719):
//! the title bar with the window's name and its three buttons, and the
//! edges a window is resized by.
//!
//! The library knows nothing of Wayland or of the screens. Given the
//! size of a window's content and what the frame is to show, it says
//! where each part of the frame is and what its pixels are, so that
//! windowd and the boot tests on the host, which compare a screen with
//! what it should show pixel for pixel, draw the same frame.
//!
//! - [`theme`] is the frame's sizes and colours, read from a theme
//!   file (windowd-theme(5)): the one built in, and a person's own
//!   laid over it.
//! - [`colour`] turns a theme's colours to the window colour a person
//!   picked, and says whether words read on a ground.
//! - [`layout`] is where the parts are, and which part a point is in.
//! - [`canvas`] is the pixels a frame is drawn in, and what is drawn:
//!   boxes with round corners, fills that change from row to row,
//!   strokes and text.
//! - [`letters`] writes the words: in the desktop's fonts, or in the
//!   consoles' letters where those are not installed.
//! - [`draw`] is the frame itself.
//! - [`tabs`] is the bar of tabs of a frame that several windows share.
//! - [`developed`] is what marks the windows of an app in the making.
//! - [`menu`] is the look of a window's menu.
//! - [`panel`] is the boxes windowd shows over the windows: its menu
//!   and its list.
//! - [`banner`] is a notification as windowd shows it, and the notice
//!   that a password is asked for.
//! - [`picker`] is the pictures of the layouts a window snaps to.
//! - [`tiles`] is the windows offered for a place that is free.
//! - [`consent`] is the card that asks the person yes or no: before an
//!   AI client uses an app, or a program gets a shortcut that works from
//!   anywhere.
//! - [`stuck`] is the box over a window whose program does not answer.
//! - [`tip`] is the name of a button, shown under it.
//! - [`level`] is the box shown for a moment when the brightness
//!   changes, the touchpad is switched or the charger is plugged in or
//!   pulled.
//! - [`number`] is the large number a screen shows for a moment, so that
//!   the person can tell the screens apart.
//!
//! Places are in pixels from the top left corner of the frame's box,
//! which is what the frame's fill covers: a line and a shadow lie
//! outside it, so a place may be negative.

#![forbid(unsafe_code)]

pub mod app_icon;
pub mod backdrop;
pub mod banner;
pub mod canvas;
pub mod colour;
pub mod consent;
pub mod developed;
pub mod draw;
pub mod layout;
pub mod letters;
pub mod level;
pub mod menu;
pub mod number;
pub mod panel;
pub mod picker;
pub mod pill;
pub mod stuck;
pub mod tabs;
pub mod theme;
pub mod tiles;
pub mod tip;
pub mod veil;
pub mod zoom;

pub use app_icon::AppIcon;
pub use backdrop::Beneath;
pub use canvas::{Canvas, Colour, Rect, shown_over};
pub use draw::{Lit, Look};
pub use layout::{Bar, Button, Edge, Layout, Margins, Part, Shape};
pub use theme::Theme;
pub use zoom::Zoom;
