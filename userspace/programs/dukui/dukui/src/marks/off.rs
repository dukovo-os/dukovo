// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Marks in a build that has none: every call is empty, and gone from the
//! program.

use std::marker::PhantomData;
use std::time::Duration;

use dukui_platform::WindowId;

use crate::render::Record;

/// What [`span!`](crate::span) gives: a stretch of work, until it is
/// dropped.
#[must_use = "a span ends where it is dropped, so it is held: let _span = .."]
#[derive(Debug)]
pub struct Span(PhantomData<*const ()>);

impl Span {
    /// What `span!` becomes.
    #[doc(hidden)]
    #[inline(always)]
    pub const fn own() -> Span {
        Span(PhantomData)
    }
}

#[inline(always)]
pub(crate) fn start() {}

#[inline(always)]
pub(crate) fn turn() -> Span {
    Span::own()
}

#[inline(always)]
pub(crate) fn command(_: &'static str, _: &'static str, _: bool) -> Span {
    Span::own()
}

#[inline(always)]
pub(crate) fn view(_: &'static str) -> Span {
    Span::own()
}

#[inline(always)]
pub(crate) fn layout() -> Span {
    Span::own()
}

#[inline(always)]
pub(crate) fn paint() -> Span {
    Span::own()
}

#[inline(always)]
pub(crate) fn draw(_: WindowId, _: u64) -> Span {
    Span::own()
}

#[inline(always)]
pub(crate) fn shown(_: WindowId, _: &Record, _: Option<Duration>) {}
