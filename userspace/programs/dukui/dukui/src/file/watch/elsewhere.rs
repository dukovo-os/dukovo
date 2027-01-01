// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notices of a file on macOS and Windows, of which an app has none:
//! it looks at the file every [`LOOK_EVERY`](super::LOOK_EVERY).

use std::convert::Infallible;
use std::path::PathBuf;

use crate::file::{FileRef, Identity};

pub(super) struct Notices(Infallible);

pub(super) type BySystem = Notices;

impl Notices {
    pub(super) fn of(_: &FileRef) -> Option<Notices> {
        Notices::new()
    }

    pub(super) fn new() -> Option<Notices> {
        None
    }

    pub(super) fn take_written(&mut self) -> bool {
        match self.0 {}
    }

    pub(super) fn listen(&mut self, _path: PathBuf, _identity: Option<Identity>) -> bool {
        match self.0 {}
    }

    #[expect(clippy::unused_async, reason = "the other systems wait")]
    pub(super) async fn wait(&mut self) {
        match self.0 {}
    }
}
