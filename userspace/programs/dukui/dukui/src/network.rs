// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The state of the machine's network, as an app reads it (section 18.7 of
//! the design).
//!
//! `system::network()` gives the [`Network`] a view, a subscription or a
//! command reads. The network service writes the state to a file that the
//! app's host reads and follows (`host/network.rs`). It says nothing of
//! which network the machine is on, so reading it needs no permission.

use std::cell::Cell;

use crate::Url;

/// How far the machine's network reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Connectivity {
    /// There is no network at all.
    Offline,
    /// There is a network, but no way from it to the internet.
    Local,
    /// The network wants the person to sign in on a page first, as in a
    /// hotel or on a train. The system shows them that page; the app only
    /// says why it cannot reach its server.
    CaptivePortal,
    /// It leads to the internet. A machine whose network service says
    /// nothing counts as online, so that an app tries and finds out.
    #[default]
    Online,
}

/// The machine's network, as [`system::network`](crate::system::network)
/// gives it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Network {
    connectivity: Connectivity,
    metered: bool,
    constrained: bool,
}

impl Network {
    /// How far the network reaches.
    #[must_use]
    pub fn connectivity(&self) -> Connectivity {
        self.connectivity
    }

    /// Whether the network leads to the internet.
    #[must_use]
    pub fn online(&self) -> bool {
        self.connectivity == Connectivity::Online
    }

    /// Whether the person pays by the byte or has a cap: a phone's hotspot,
    /// or a network they marked so in Settings. An app then fetches only
    /// what the person waits for.
    #[must_use]
    pub fn metered(&self) -> bool {
        self.metered
    }

    /// Whether the app is to use little of the network, as the person asked
    /// or a slow connection has it. The network service does not tell this
    /// yet, so it is false.
    #[must_use]
    pub fn constrained(&self) -> bool {
        self.constrained
    }

    /// The proxy the system's settings give for `url`, for a library the
    /// app brings that does not ask the system itself. The system has no
    /// such setting yet, so there is none.
    #[must_use]
    pub fn proxy_for(&self, _url: &Url) -> Option<Url> {
        None
    }

    /// The state in `text`, the network service's file: how far the network
    /// reaches, then a word for each thing that holds of it. A later
    /// service's word that this version does not know is passed over, and so
    /// is a line that says nothing it knows.
    pub(crate) fn parse(text: &str) -> Network {
        let mut words = text.lines().next().unwrap_or_default().split_whitespace();
        let connectivity = match words.next() {
            Some("offline") => Connectivity::Offline,
            Some("local") => Connectivity::Local,
            Some("portal") => Connectivity::CaptivePortal,
            _ => Connectivity::Online,
        };
        let mut network = Network { connectivity, ..Network::default() };
        for word in words {
            match word {
                "metered" => network.metered = true,
                "constrained" => network.constrained = true,
                _ => {}
            }
        }
        network
    }
}

thread_local! {
    /// The machine's network, for the views and commands of this thread:
    /// the UI thread.
    static NETWORK: Cell<Network> = const {
        Cell::new(Network {
            connectivity: Connectivity::Online,
            metered: false,
            constrained: false,
        })
    };
}

/// The state of the machine's network. A view that reads it is built again
/// when it changes, and a model hears of a change from
/// [`events`](crate::system::events), as `SystemEvent::Network`.
#[must_use]
pub fn current() -> Network {
    NETWORK.get()
}

/// Records the network's state, and gives the one before if this is news.
pub(crate) fn hold(network: Network) -> Option<Network> {
    let before = NETWORK.replace(network);
    (before != network).then_some(before)
}

crate::recording::kept::own_variants!(Connectivity { Offline, Local, CaptivePortal, Online });
crate::recording::kept::own_record!(Network { connectivity, metered, constrained });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_services_line_says_how_far_the_network_reaches_and_what_holds_of_it() {
        for (text, connectivity, metered, constrained) in [
            ("offline\n", Connectivity::Offline, false, false),
            ("local\n", Connectivity::Local, false, false),
            ("portal\n", Connectivity::CaptivePortal, false, false),
            ("online\n", Connectivity::Online, false, false),
            ("online metered\n", Connectivity::Online, true, false),
            ("online constrained metered\n", Connectivity::Online, true, true),
            // What a later service adds.
            ("online roaming metered\nseen 7\n", Connectivity::Online, true, false),
        ] {
            let expected = Network { connectivity, metered, constrained };
            assert_eq!(Network::parse(text), expected, "{text:?}");
        }
    }

    #[test]
    fn a_state_that_says_nothing_counts_as_online() {
        for text in ["", "\n", "elsewhere\n", "\u{0}\u{0}\u{0}"] {
            assert_eq!(Network::parse(text), Network::default(), "{text:?}");
            assert!(Network::parse(text).online());
        }
    }
}
