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
//! - [`panel`] is the boxes windowd shows over the windows: its menu
//!   and its list.
//! - [`banner`] is a notification as windowd shows it, and the notice
//!   that a password is asked for.
//! - [`picker`] is the picker of layouts a window snaps to.
//! - [`card`] is the card where the person decides on a shortcut a
//!   program proposes, which works from anywhere.
//! - [`tip`] is the name of a button, shown under it.
//! - [`level`] is the box shown for a moment when the brightness
//!   changes, the touchpad is switched or the charger is plugged in or
//!   pulled.
//! - [`filter`] is a color filter over everything a screen shows (ADR
//!   0887), which windowd runs over what it drew and the host over the
//!   screen it expects.
//!
//! Places are in pixels from the top left corner of the frame's box,
//! which is what the frame's fill covers: a line and a shadow lie
//! outside it, so a place may be negative.

#![forbid(unsafe_code)]

pub mod backdrop;
pub mod banner;
pub mod canvas;
pub mod card;
pub mod colour;
pub mod draw;
pub mod filter;
pub mod layout;
pub mod letters;
pub mod level;
pub mod panel;
pub mod picker;
pub mod theme;
pub mod tip;
pub mod zoom;

pub use backdrop::Beneath;
pub use canvas::{Canvas, Colour, Rect, shown_over};
pub use draw::{Lit, Look};
pub use layout::{Bar, Button, Edge, Layout, Margins, Part, Shape};
pub use theme::Theme;
pub use zoom::Zoom;
