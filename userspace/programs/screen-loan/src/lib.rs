// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The borrower's end of consoled's loan of the screens (consoled(8),
//! ADR 0713), shared by the programs that borrow them: the window server
//! of a desktop started at a console (windowd(1)) and the graphical
//! sign-in (sessiond(8)).
//!
//! - [`borrowed`] asks consoled for the screens, hears what it tells on
//!   the connection kept, passes it the screen reader's speech and text
//!   screen, and asks the consoled that starts in its place to let the
//!   borrower stand in its console again.
//! - [`aloud`] is sessiond's end of the connection of a screen session's
//!   screen reader.
//! - [`retry`] is when a service that went away is asked again.
//! - [`link`] is either end of the link between sessiond and a screen
//!   session's window server.
//!
//! The lines both ends say are the display library's
//! ([`display::loan`], [`display::screen_link`]); this crate makes the
//! system calls.

#![forbid(unsafe_code)]

pub mod aloud;
pub mod borrowed;
pub mod link;
pub mod retry;

pub use aloud::Aloud;
pub use borrowed::{Borrowed, Unlent, lendable};
pub use link::LineLink;
pub use retry::Retry;
