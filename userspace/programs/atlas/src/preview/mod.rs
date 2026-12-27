// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is inside a file, without opening it: in a window of its own over
//! the one it was asked from, in the pane at the side of a window, and in
//! the last of the columns.
//!
//! Nothing here reads a file but to count a folder. docd starts a worker for
//! each file, which holds that one alone, and what it finds comes back as
//! pixels and words ([`peek`]). `sight` is how a picture is looked at,
//! `find` looks for words in a text, `shelves` makes rows of what an archive
//! holds, `parts` draws what the window and the pane both show, and `window`
//! and `pane` are those two. A file with no preview says why in its place;
//! `log docd` says more.

mod command;
mod find;
mod pane;
mod parts;
mod peek;
mod shelves;
mod sight;
mod stage;
mod window;

pub(crate) use pane::SIDE;
pub use pane::{OnPreview, about, pane};
pub use peek::{OnPeek, Peek};
pub use window::Preview;
