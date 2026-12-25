// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window of `dukovo preview` (ADR 1247): the previews of an app, each
//! of which is the app itself, alive, as the person writes its code.
//!
//! `dukovo` starts it with an [`app_watch::Opening`]. [`session`] follows
//! the project and has the programs that show.
#![forbid(unsafe_code)]

pub mod session;
pub mod window;
