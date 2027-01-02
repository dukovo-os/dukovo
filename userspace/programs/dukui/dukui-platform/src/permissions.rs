// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a platform tells an app of the permissions it asks for while it
//! runs (ADR 1270).
//!
//! The app asks with a reason ([`crate::Platform::ask_permission`]) and the
//! window server decides whether the person sees the question: only what they
//! pressed in the app a moment ago brings it up. Where each permission stands
//! and what became of a question arrive as
//! [`Event::Permission`](crate::Event::Permission).

pub use window_protocols::permissions::{Outcome, State};

/// What a platform tells of one permission, by its name in the manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Permission {
    /// The permission stands so from now on.
    Stands {
        /// Its name.
        permission: String,
        /// Where it stands.
        state: State,
    },
    /// The oldest question for the permission is done with.
    Answered {
        /// Its name.
        permission: String,
        /// What became of it.
        outcome: Outcome,
    },
}
