// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's permissions (section 23.2 of the design): their states, the
//! question the person is asked and their answer, and the Settings pages
//! the app opened.

use super::TestApp;
use crate::permission::{PermissionKind, PermissionService, PermissionState, Permissions};
use crate::runtime::Runtime;
use crate::{SettingsPage, Text};

/// The service of a test: every permission reads as for an app that never
/// asked, and each question waits for [`TestApp::answer_permission`].
struct TestService;

impl PermissionService for TestService {
    fn state(&self, _kind: PermissionKind) -> PermissionState {
        PermissionState::NotAsked
    }

    fn ask(&mut self, _kind: PermissionKind, _reason: &Text) -> bool {
        true
    }
}

impl Runtime {
    /// Has the permissions be a test's.
    pub(super) fn use_test_permissions(&mut self) {
        self.permissions = Permissions::new(Box::new(TestService));
    }
}

impl TestApp {
    /// Puts the permission `kind` at `state`, as the person does in
    /// Settings. A permission reads [`PermissionState::NotAsked`] until the
    /// app asks or a test sets it.
    pub fn set_permission(&mut self, kind: PermissionKind, state: PermissionState) {
        self.start();
        self.engine_mut().host.runtime_mut().permission_changed(kind, state);
        self.settle();
    }

    /// The permission question open now: its kind, and the app's reason as
    /// the person reads it.
    #[must_use]
    pub fn permission_question(&mut self) -> Option<(PermissionKind, String)> {
        self.start();
        let host = &mut self.engine_mut().host;
        let (kind, reason) = host.runtime_mut().permissions.question()?;
        let reason = reason.clone();
        Some((kind, host.shown().tree().env().text(&reason)))
    }

    /// Answers the permission question open with `state`.
    ///
    /// # Panics
    ///
    /// When no question is open, so that an answer meant for the person's
    /// question never answers one that was never put.
    pub fn answer_permission(&mut self, state: PermissionState) {
        self.start();
        assert!(
            self.engine_mut().host.runtime_mut().permission_answered(state),
            "no permission question is open, so it is not answered with {state:?}"
        );
        self.settle();
    }

    /// The Settings pages the app opened with `cx.open_settings`, in order.
    #[must_use]
    pub fn opened_settings(&mut self) -> Vec<SettingsPage> {
        self.start();
        self.engine_mut().host.runtime_mut().permissions.opened().to_vec()
    }
}
