// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens of the graphical sign-in (sessiond(8), ADR 1120): the
//! people, a person's panel, the lock, secure and power screens, drawn
//! as the window server draws its own panels (window-frame). The views
//! are plain data, so the host tests check what each page shows and
//! says without a screen.
//!
//! - [`backdrop`] is the blurred, dimmed picture of the desktop that
//!   stays behind a prompt.
//! - [`draw`] paints a view as pixels and says where each control
//!   lies, for the pointer.
//! - [`magnify`] shows a picture twice as large around a point, for
//!   the magnifier.
//! - [`picture`] decodes an account's picture, in a child process of
//!   sessiond(8), and scales it to the side it is drawn at.
//! - [`secret`] is the password field's text, which never leaves it
//!   but in the request to authd, and is wiped when it goes.
//! - [`spoken`] is what the screen reader says of a page and of a
//!   control.
//! - [`view`] is what a screen shows, as plain data, and the order the
//!   focus moves in.
//!
//! Nothing here reads a file or makes a system call: sessiond reads the
//! theme and the fonts and gives them, and puts the pixels on the
//! screens.

#![forbid(unsafe_code)]

pub mod backdrop;
pub mod draw;
pub mod magnify;
pub mod picture;
pub mod secret;
pub mod spoken;
pub mod view;

pub use secret::Secret;
pub use view::View;
