// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that reads a folder.

use std::sync::{Arc, Mutex};

use super::Source;
use super::news::News;
use crate::language::Language;
use crate::names::Name;

/// What the window asks of the thread that reads its folder.
#[derive(Debug)]
pub(super) struct Line {
    language: Language,
    wanted: Mutex<Wanted>,
}

/// What is asked for.
#[derive(Debug, Default)]
struct Wanted {
    /// The rows on the screen, whose facts come first.
    seen: Vec<Name>,
    /// Whether the facts of every row are needed.
    all: bool,
    /// Whether what folders hold is counted.
    sizes: bool,
}

impl Line {
    pub(super) fn new(language: Language, all: bool, sizes: bool) -> Line {
        Line { language, wanted: Mutex::new(Wanted { all, sizes, ..Wanted::default() }) }
    }

    pub(super) fn want(&self, _names: Vec<Name>) {}

    pub(super) fn want_all(&self, _all: bool) {}

    pub(super) fn want_sizes(&self, _sizes: bool) {}

    pub(super) fn read_again(&self) {}

    pub(super) fn stop(&self) {}
}

/// Starts the thread.
pub(super) fn start(
    _line: &Arc<Line>,
    _source: Source,
) -> impl futures_core::Stream<Item = News> + Send + use<> {
    let (_, news) = tokio::sync::mpsc::unbounded_channel();
    Heard { news }
}

struct Heard {
    news: tokio::sync::mpsc::UnboundedReceiver<News>,
}

impl futures_core::Stream for Heard {
    type Item = News;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<News>> {
        self.news.poll_recv(cx)
    }
}
