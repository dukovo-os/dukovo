// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! On another system nobody starts a child with less than the app.

use std::io;

use super::{Asked, Ended, NotStarted, Signal, Streams};

/// No child runs here.
#[derive(Debug)]
pub(super) enum Running {}

pub(super) fn start(_: &Asked, _: &Streams) -> Result<Running, NotStarted> {
    Err(NotStarted::NotHere)
}

impl Running {
    pub(super) fn signal(&self, _: Signal) -> io::Result<()> {
        match *self {}
    }

    pub(super) fn wait(&self) -> io::Result<Ended> {
        match *self {}
    }

    pub(super) fn end(&self) {
        match *self {}
    }
}
