// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The network of a developer's computer that runs macOS or Windows, for
//! an app shown there (the file `host/network.rs` is Dukovo's and
//! Linux's). Dukovo's network service does not run there, so the computer
//! counts as online, as it does on a Linux without the service.

use std::path::Path;

use dukui_platform::Source;

use crate::network::Network;

/// The network service's file, which is not there.
pub(super) const STATE: &str = "/system/live/network/state";

/// The network's state, which never changes.
#[derive(Default)]
pub(super) struct NetworkWatch(());

#[expect(clippy::unused_self, reason = "the other systems keep what they watch")]
impl NetworkWatch {
    pub(super) fn new(_file: &Path) -> NetworkWatch {
        NetworkWatch(())
    }

    pub(super) fn network(&self) -> Network {
        Network::default()
    }

    pub(super) fn source(&self) -> Option<Source<'_>> {
        None
    }

    pub(super) fn changed(&mut self) -> bool {
        false
    }
}
