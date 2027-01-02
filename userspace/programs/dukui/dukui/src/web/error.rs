// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why a page is not there.

use window_protocols::web::Reason as Why;

use crate::{Reason, Text};

/// Why a page is not there, for the person ([`Reason::reason`]) and for a
/// report ([`WebError::name`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebError {
    why: Why,
    name: String,
    /// The engine itself went, and not only the page.
    is_engine: bool,
}

impl WebError {
    pub(super) fn new(why: Why, name: String) -> WebError {
        WebError { why, name, is_engine: false }
    }

    /// The engine ended, or there is none.
    pub(super) fn engine_is_gone() -> WebError {
        WebError { why: Why::Crashed, name: "ENGINE_GONE".to_owned(), is_engine: true }
    }

    pub(super) fn is_of_the_engine(&self) -> bool {
        self.is_engine
    }

    /// The engine's own name for it: `ERR_NAME_NOT_RESOLVED`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Reason for WebError {
    fn reason(&self) -> Text {
        Text::message(match self.why {
            Why::NoNetwork => "dukui-web-no-network",
            Why::NoSuchName => "dukui-web-no-such-name",
            Why::NoAnswer => "dukui-web-no-answer",
            Why::NotSecure => "dukui-web-not-secure",
            Why::NotAllowed => "dukui-web-not-allowed",
            Why::NotFound => "dukui-web-not-found",
            Why::Other => "dukui-web-other",
            Why::Crashed => "dukui-web-crashed",
            Why::OutOfMemory => "dukui-web-out-of-memory",
        })
    }
}
