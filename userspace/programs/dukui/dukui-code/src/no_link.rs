// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! In place of the thread that talks with a parser, where there is no coded
//! to start one: an app that a developer runs on another system. Every text
//! stays plain, and says so.

#[cfg(feature = "testing")]
use std::path::Path;
use std::sync::{Arc, Mutex};
#[cfg(feature = "testing")]
use std::time::Duration;

use crate::text::Text;
use crate::{Plain, locked};

pub(crate) struct Link;

#[expect(clippy::unused_self, reason = "they are asked as the thread is")]
impl Link {
    pub(crate) fn of_app() -> Arc<Link> {
        Arc::new(Link)
    }

    #[cfg(feature = "testing")]
    pub(crate) fn to(_socket: &Path, _kept: Duration) -> Arc<Link> {
        Link::of_app()
    }

    pub(crate) fn add(&self, text: &Arc<Mutex<Text>>) -> u32 {
        locked(text).refuse(Plain::NoService);
        0
    }

    pub(crate) fn remove(&self, _number: u32) {}

    pub(crate) fn call(&self) {}
}
