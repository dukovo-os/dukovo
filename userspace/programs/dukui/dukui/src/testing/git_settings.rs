// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Git's settings in a test: what
//! [`git_settings::read`](crate::git_settings::read) gives in place of what
//! docd(8) would. As docd, it refuses while the app may not read them.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::TestApp;
use crate::git_settings::{ReadError, Settings};

/// The settings of a test's app. That of an app that runs for a person says
/// nothing and is passed over.
#[derive(Default)]
pub(crate) struct GitDouble(Mutex<State>);

#[derive(Default)]
struct State {
    /// Whether this is a test's, which never asks docd.
    stands_in: bool,
    may: bool,
    settings: Settings,
}

impl GitDouble {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn stand_in(&self) {
        self.lock().stands_in = true;
    }

    /// Whether the app may read them from now on.
    pub(crate) fn allow(&self, may: bool) {
        self.lock().may = may;
    }

    /// What a reading comes to, if a test answers it.
    pub(crate) fn answer(&self) -> Option<Result<Settings, ReadError>> {
        let state = self.lock();
        let read = || {
            if state.may { Ok(state.settings.clone()) } else { Err(ReadError::Denied) }
        };
        state.stands_in.then(read)
    }
}

impl TestApp {
    /// What [`git_settings::read`](crate::git_settings::read) gives the app
    /// from now on, once it may: until then it is refused, as on a Dukovo.
    /// Without this line it gives settings that say nothing.
    ///
    /// ```
    /// # use dukui::git_settings::Settings;
    /// # use dukui::prelude::*;
    /// # use dukui::testing::TestApp;
    /// # fn test(app: &mut TestApp) {
    /// let mut settings = Settings::default();
    /// settings.usual.name = Some("Ada".into());
    /// app.set_git_settings(settings);
    /// app.when_asked(PermissionKind::GitSettings, PermissionState::Granted);
    /// # }
    /// ```
    pub fn set_git_settings(&mut self, settings: Settings) {
        self.start();
        let runtime = self.engine_mut().host.runtime_mut();
        runtime.git_double().lock().settings = settings;
    }
}
