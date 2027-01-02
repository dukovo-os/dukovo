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

    /// Gives the bytes of the picture that `ImageSource::url(address)`
    /// shows. No test reaches a network: a picture whose address was not
    /// given here shows that it could not be fetched, and one whose address
    /// a running app refuses is refused here too.
    pub fn set_web_picture(&mut self, address: &str, bytes: impl Into<Vec<u8>>) {
        self.start();
        // A fetch that is on its way answers first, and is then asked again.
        self.settle_work();
        self.engine_mut().host.pictures().give(address, bytes.into());
        self.settle_work();
    }

    /// The addresses of the pictures from the web that the app asked for
    /// since the last call, in their order. An app that shows what others
    /// wrote is tested with it to ask the person first: none is asked for
    /// until then.
    pub fn take_asked_web_pictures(&mut self) -> Vec<String> {
        self.start();
        self.settle_work();
        self.engine_mut().host.pictures().take_asked()
    }
}
