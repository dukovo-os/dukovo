// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which apps ask for actionsd(8) to come to them
//! (`dukovo_app_actions_v1`).
//!
//! An app keeps work that came from an AI client until the person said yes
//! to it, and only actionsd asks the person. It connects to an app when a
//! client uses the app, so an app that holds such work and has no
//! connection asks for one here.
//!
//! **Who may ask.** Every program of the desktop's: windowd does not know
//! which of them is an app started by the system, and actionsd, which asks
//! bundled(8), does. What a program gets by asking is that actionsd runs
//! and looks at it. So one request of a connection in [`ASKS_EVERY_NS`]
//! counts, and the others are passed over.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::Message;
use smithay::reexports::wayland_server::backend::{
    ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use sysapi::time::monotonic_ns;
use window_protocols::consent::{APP_ACTIONS, app_actions};

use crate::clients::Peer;
use crate::shell::Shell;

/// How long after a request of a connection the next one counts, in
/// nanoseconds.
const ASKS_EVERY_NS: u64 = 10_000_000_000;

/// How long a request waits for an actionsd to run, in nanoseconds: an app
/// gives what it holds up after ten seconds.
const WAITS_NS: u64 = 10_000_000_000;

/// How many requests wait at once: more apps than a person has open. With
/// one more, the oldest is forgotten, and its app gives up in time.
const WAITS_MOST: usize = 64;

/// The apps that ask for actionsd.
#[derive(Debug, Default)]
pub struct Wanted {
    /// The connections that asked within the last [`ASKS_EVERY_NS`], each
    /// with when. There are at most as many as there are connections.
    asked: Vec<(ClientId, u64)>,
    /// The processes that asked while no actionsd ran, each with when.
    waits: Vec<(u64, u64)>,
}

impl Wanted {
    /// Whether a request of the connection `client` at `now_ns` counts.
    fn counts(&mut self, client: &ClientId, now_ns: u64) -> bool {
        self.asked.retain(|(_, at)| now_ns.saturating_sub(*at) < ASKS_EVERY_NS);
        let counts = self.asked.iter().all(|(whose, _)| whose != client);
        if counts {
            self.asked.push((client.clone(), now_ns));
        }
        counts
    }

    /// The process `process` waits from `now_ns` for an actionsd to run.
    pub fn wait(&mut self, process: u64, now_ns: u64) {
        self.waits.retain(|(waits, _)| *waits != process);
        if self.waits.len() == WAITS_MOST {
            self.waits.remove(0);
        }
        self.waits.push((process, now_ns));
    }

    /// Whether an app waits at `now_ns` for an actionsd to run.
    pub fn waits(&self, now_ns: u64) -> bool {
        self.waits.iter().any(|(_, at)| is_waiting(*at, now_ns))
    }

    /// An actionsd runs at `now_ns`: the processes that wait for one, the
    /// first that asked first.
    pub fn take(&mut self, now_ns: u64) -> Vec<u64> {
        let waits = std::mem::take(&mut self.waits).into_iter();
        waits.filter(|(_, at)| is_waiting(*at, now_ns)).map(|(process, _)| process).collect()
    }
}

/// Whether an app that asked at `at_ns` still waits at `now_ns`.
fn is_waiting(at_ns: u64, now_ns: u64) -> bool {
    now_ns.saturating_sub(at_ns) < WAITS_NS
}

/// The global, and a program's bound object: both keep nothing.
#[derive(Debug)]
struct Offer;

/// Offers `dukovo_app_actions_v1` on `display`, to every program. The global
/// stays for as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    let handle = display.backend_handle();
    handle.create_global::<Shell>(&APP_ACTIONS, APP_ACTIONS.version, Arc::new(Offer))
}

impl GlobalHandler<Shell> for Offer {
    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let now_ns = monotonic_ns();
        if request.opcode == app_actions::WANTS_SERVICE
            && shell.consents.wanted.counts(&client, now_ns)
            && let Ok(data) = handle.get_client_data(client)
            && let Some(peer) = data.downcast_ref::<Peer>()
        {
            shell.consents.app_wants(peer.who.process, now_ns);
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _object: ObjectId,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_that_asked_waits_ten_seconds_for_an_actionsd() {
        let mut wanted = Wanted::default();
        assert!(!wanted.waits(5));
        wanted.wait(41, 5);
        wanted.wait(42, 9);
        wanted.wait(41, 10);
        assert!(wanted.waits(9 + WAITS_NS));
        assert!(!wanted.waits(10 + WAITS_NS));
        assert_eq!(wanted.take(9 + WAITS_NS), [41], "one is told of once, and the late are not");
        assert!(!wanted.waits(11));
    }

    #[test]
    fn the_apps_that_wait_have_a_bound() {
        let mut wanted = Wanted::default();
        for process in 0..100 {
            wanted.wait(process, 1);
        }
        let kept = wanted.take(2);
        assert_eq!((kept.len(), kept[0], kept[63]), (WAITS_MOST, 36, 99));
    }
}
