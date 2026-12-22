// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's network in a test (section 18.7 of the design).

use super::TestApp;
use crate::network::Network;

/// The machine's network, for a test to set with
/// [`TestApp::set_network`].
///
/// ```
/// use dukui::testing::TestNetwork;
///
/// let hotspot = TestNetwork::metered();
/// # let _ = hotspot;
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestNetwork(Network);

impl TestNetwork {
    /// One that leads to the internet and costs nothing, as a test begins
    /// with.
    #[must_use]
    pub fn online() -> TestNetwork {
        TestNetwork(Network::parse("online"))
    }

    /// No network at all.
    #[must_use]
    pub fn offline() -> TestNetwork {
        TestNetwork(Network::parse("offline"))
    }

    /// One with no way to the internet.
    #[must_use]
    pub fn local() -> TestNetwork {
        TestNetwork(Network::parse("local"))
    }

    /// One that leads to the internet and that the person pays for by the
    /// byte, such as a phone's hotspot.
    #[must_use]
    pub fn metered() -> TestNetwork {
        TestNetwork(Network::parse("online metered"))
    }

    /// One that wants the person to sign in on a page first.
    #[must_use]
    pub fn captive_portal() -> TestNetwork {
        TestNetwork(Network::parse("portal"))
    }
}

impl TestApp {
    /// Sets the machine's network, which the app hears of at once: its
    /// views, subscriptions and streams follow it as they would the
    /// machine's own.
    pub fn set_network(&mut self, network: TestNetwork) {
        self.start();
        self.engine_mut().host.network_is(network.0);
        self.settle_work();
    }
}
