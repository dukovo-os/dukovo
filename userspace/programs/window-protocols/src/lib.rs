// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Wayland protocols that are Dukovo's own, as the window server
//! and a program speak them.
//!
//! One of them, [`web`], has the web engine in the window server's place.
//!
//! A protocol is written in XML, in `protocols/`, which is what a
//! toolkit's own tools read. The window server and the desktop's own
//! programs speak it from the tables here ([`client`] is a program's
//! side): every interface's requests and events with their arguments,
//! written out by hand and held to the XML by this crate's tests. The
//! Wayland crates' tool that writes such tables from the XML writes
//! `unsafe` code with them, for the C library neither side uses, and
//! the desktop's programs have none (docs/coding-standard.md, ADR
//! 0720).
//!
//! Requests and events are numbered in the order the XML has them.

#![forbid(unsafe_code)]

// The tables are written with `wayland-backend`'s types, which builds on
// Dukovo and Linux alone. On a developer's macOS or Windows, where an app is
// previewed with no window server, `protocol` holds the same types under
// the same path.
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
extern crate self as wayland_backend;

use wayland_backend::protocol::Interface;

pub mod accessibility;
pub mod capture;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod client;
pub mod consent;
pub mod drag;
pub mod find_window;
pub mod frame_clock;
pub mod global_shortcuts;
pub mod launchers;
pub mod look;
pub mod pane_terminal;
pub mod permissions;
pub mod power;
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
pub mod protocol;
pub mod reader;
pub mod screens;
pub mod session;
pub mod shell;
pub mod tabs;
pub mod taskbar;
pub mod terminal_pane;
pub mod test_input;
pub mod title_bar;
pub mod typed;
pub mod web;
#[cfg(test)]
mod xml;

/// The interface a request of these protocols names a window by. An
/// argument's interface is held to its name alone, so the name is all
/// there is of it here: the interface itself is the xdg-shell
/// protocol's.
pub static XDG_TOPLEVEL: Interface =
    Interface { name: "xdg_toplevel", version: 1, requests: &[], events: &[], c_ptr: None };

/// The interface a request names a popup by, as [`XDG_TOPLEVEL`] is held
/// to its name alone.
pub static XDG_POPUP: Interface =
    Interface { name: "xdg_popup", version: 1, requests: &[], events: &[], c_ptr: None };

/// The interface a request names a surface by, as [`XDG_TOPLEVEL`] is
/// held to its name alone.
pub static WL_SURFACE: Interface =
    Interface { name: "wl_surface", version: 1, requests: &[], events: &[], c_ptr: None };

/// The interface a request names a copy by, as [`XDG_TOPLEVEL`] is held
/// to its name alone.
pub static WL_DATA_SOURCE: Interface =
    Interface { name: "wl_data_source", version: 1, requests: &[], events: &[], c_ptr: None };

/// The interface an event names a screen by, as [`XDG_TOPLEVEL`] is
/// held to its name alone.
pub static WL_OUTPUT: Interface =
    Interface { name: "wl_output", version: 1, requests: &[], events: &[], c_ptr: None };
