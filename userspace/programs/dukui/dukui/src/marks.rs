// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app is doing, for the trace that `dukovo trace` makes of it
//! (ADR 1249): a mark for each turn, command, view, layout, picture and
//! frame, and for what the app names itself with [`span!`](crate::span).
//! `sysapi::marks` has the form they are written in and says why writing
//! one neither waits nor takes memory.
//!
//! Marks are in debug builds, and in builds with the feature `marks`, which
//! `dukovo` turns on for its own runs and for `--profile trace`. Every
//! other build, a release's above all, has [`off`] in their place, and
//! nothing of a mark is in its program: neither the calls nor the names.
//! In a build that has them, an app that nobody traces looks at one
//! address for each.

#[cfg(all(
    any(debug_assertions, feature = "marks"),
    any(target_os = "linux", target_os = "radix")
))]
mod on;
#[cfg(all(
    any(debug_assertions, feature = "marks"),
    any(target_os = "linux", target_os = "radix")
))]
pub use on::Span;
#[cfg(all(
    any(debug_assertions, feature = "marks"),
    any(target_os = "linux", target_os = "radix")
))]
pub(crate) use on::{command, draw, layout, paint, shown, start, turn, view};

#[cfg(not(all(
    any(debug_assertions, feature = "marks"),
    any(target_os = "linux", target_os = "radix")
)))]
mod off;
#[cfg(not(all(
    any(debug_assertions, feature = "marks"),
    any(target_os = "linux", target_os = "radix")
)))]
pub use off::Span;
#[cfg(not(all(
    any(debug_assertions, feature = "marks"),
    any(target_os = "linux", target_os = "radix")
)))]
pub(crate) use off::{command, draw, layout, paint, shown, start, turn, view};

/// Names a stretch of the app's own work for its trace: from this line to
/// the end of the block it is in.
///
/// ```
/// fn sync() {
///     let _span = dukui::span!("sync");
///     // What is done here is under `sync` in the picture that
///     // `dukovo trace` draws.
/// }
/// ```
///
/// The value is held, not dropped at once: `let _ = ..` would end the span
/// where it began. It stays on its thread, so in a task it ends before the
/// next `.await`. A release build has no trace of it.
#[cfg(all(
    any(debug_assertions, feature = "marks"),
    any(target_os = "linux", target_os = "radix")
))]
#[macro_export]
macro_rules! span {
    ($name:literal) => {
        $crate::marks::Span::own($name, ::core::file!(), ::core::line!())
    };
}

/// Names a stretch of the app's own work for its trace: from this line to
/// the end of the block it is in.
///
/// ```
/// fn sync() {
///     let _span = dukui::span!("sync");
///     // What is done here is under `sync` in the picture that
///     // `dukovo trace` draws.
/// }
/// ```
///
/// The value is held, not dropped at once: `let _ = ..` would end the span
/// where it began. It stays on its thread, so in a task it ends before the
/// next `.await`. A release build has no trace of it.
#[cfg(not(all(
    any(debug_assertions, feature = "marks"),
    any(target_os = "linux", target_os = "radix")
)))]
#[macro_export]
macro_rules! span {
    ($name:literal) => {{
        // Held to be a text, and left out of the program.
        const _: &str = $name;
        $crate::marks::Span::own()
    }};
}
