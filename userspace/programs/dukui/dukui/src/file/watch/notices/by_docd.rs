// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When to look at a file that docd(8) serves, as docd says it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::time::{Instant, sleep_until, timeout};

use super::super::LOOK_EVERY;
use super::{QUIET, WAIT_MOST};
use crate::file::FileRef;
use crate::file::service::Service;
use crate::file::service::follows::Followed;
use crate::log;

/// What docd says of one file.
pub(in crate::file::watch) struct ByDocd {
    service: Arc<Service>,
    path: PathBuf,
    /// None while docd does not follow it.
    followed: Option<Followed>,
    /// When it was asked to.
    asked: Instant,
}

impl ByDocd {
    /// None for a file that docd does not serve. Asks docd for nothing yet.
    pub(super) fn of(file: &FileRef) -> Option<ByDocd> {
        let service = file.served_by()?;
        Some(ByDocd { service, path: file.path(), followed: None, asked: Instant::now() })
    }

    /// Has docd follow the file at `path`, if it does not. It may wait for
    /// docd.
    pub(super) fn listen(&mut self, path: PathBuf) {
        let is_followed = |followed: &Followed| !followed.is_over();
        if self.path == path && self.followed.as_ref().is_some_and(is_followed) {
            return;
        }
        // The old one goes first: an app follows only so many.
        self.followed = None;
        self.followed = follow(&self.service, &path);
        (self.path, self.asked) = (path, Instant::now());
    }

    /// Waits until there may be something new. docd tells of a file from
    /// the moment that it follows it, so nothing between the last look and
    /// that is missed.
    pub(super) async fn wait(&mut self) {
        if let Some(followed) = self.followed.as_ref().filter(|followed| !followed.is_over()) {
            followed.news().await;
            let since = Instant::now();
            while since.elapsed() < WAIT_MOST && timeout(QUIET, followed.news()).await.is_ok() {}
        }
        if self.followed.as_ref().is_none_or(Followed::is_over) {
            // The look after this asks docd again, and not without end where
            // it refuses each time.
            sleep_until(self.asked + LOOK_EVERY).await;
        }
    }
}

fn follow(service: &Service, path: &Path) -> Option<Followed> {
    let followed = service.follow(path);
    let is_said = |why: &_| {
        log::debug(format_args!("a file is looked at every {LOOK_EVERY:?}: {why}"));
    };
    followed.inspect_err(is_said).ok()
}
