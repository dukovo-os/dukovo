// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How much memory the system wants back (sections 18.6 and 39.5 of the
//! design).
//!
//! The app host gives DukUI's own caches back first and then calls `trim`
//! on every model and component (`host/memory.rs`).

/// How much memory a `trim` is to give back, from the least to the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrimLevel {
    /// None of the app's windows has been seen for a while: what only
    /// makes them quicker to show can go.
    Hidden,
    /// The system is low on memory: caches can go, those of what shows
    /// among them.
    Low,
    /// The system ends programs soon to get memory back: everything that
    /// can be made again is to go.
    Critical,
}
