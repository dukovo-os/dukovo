// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's side of what AI clients do in it (Part E of the design, ADR
//! 1045): actionsd(8) connects to the running app, says which command or
//! query a client calls, and hears the words for the person's card, how
//! the call ended, and what clients' changes left on the app's state.
//!
//! `words` says what a card says of a command, and `queries` answers a
//! query, a prompt or a completion that is asked for by its ID.

mod awaited;
pub(crate) mod bridge;
pub(crate) mod calls;
pub(crate) mod link;
#[cfg(test)]
pub(crate) mod memos_app;
pub(crate) mod queries;
pub(crate) mod windows;
mod words;

pub use queries::Answer;
pub use words::ActsOn;
pub(crate) use words::{Node, Treed};
