// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI on a developer's own computer (ADR 1246): a third platform beside
//! Dukovo's window server and the one with no screen.
//!
//! A [`Stage`] is a window server inside the app's own process. It places
//! the app's windows, gives them the pointer and the keyboard, and draws
//! them as Dukovo would show them: over the wallpaper, in the frame of
//! `window-frame`, with menus and dialogs where windowd puts them. The app
//! draws with the renderer it has on Dukovo, so what shows is Dukovo's to
//! the pixel.
//!
//! A stage has no screen of its own. Whoever shows it holds its [`Desk`],
//! which says what the person does ([`Input`]) and hears what changed
//! ([`News`]), and a [`Painter`], which composes the picture. `dukovo
//! preview` shows it in its window from another process; the preview
//! window itself, a DukUI app too, fills a window of the developer's
//! system with one ([`Dress::Bare`]).
//!
//! The app's UI thread, its render thread and whoever holds the desk may be
//! three threads. They share one lock, which is held for as long as a
//! picture is composed: a frame the painter has not taken yet keeps the
//! render thread from drawing the next, so an app whose picture nobody looks
//! at draws nothing.

#![forbid(unsafe_code)]

mod desk;
pub mod folder;
pub mod game;
mod icon;
mod paint;
mod region;
pub mod report;
pub mod serve;
mod server;
pub mod shown;
mod stage;
mod still;
mod wallpaper;
#[cfg(feature = "window")]
pub mod window;
pub mod wire;

pub use desk::{Cursor, Desk, Dress, Field, Input, News, Placed, Room, Side};
pub use icon::{Icon, Kit};
pub use paint::{Painter, Picture};
pub use stage::Stage;
pub use still::{Drawn, Still};
