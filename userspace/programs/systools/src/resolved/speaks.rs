// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which servers named by address alone speak DNS over TLS (ADR 0193).
//!
//! Most of those DHCP gives do not, and many networks drop what goes to
//! port 853 without a word, so finding out can take as long as a connection
//! may. A thread of its own finds out, and a lookup waits for it [`HURRY`]
//! at most: a server that speaks it nearly always answers by then, and is
//! asked over TLS from the first name on. Past that, names go over plain
//! DNS until the thread has its answer.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::tls::Stream;

/// How long a lookup waits to hear whether its server speaks TLS: the four
/// round trips of a connection and its handshake, to a server 75 ms away.
const HURRY: Duration = Duration::from_millis(300);
/// How long a server that does not speak it is asked over plain DNS before
/// TLS is tried again.
const RETRY: Duration = Duration::from_secs(3600);

/// What is known of a server.
enum Speaks {
    /// A thread has been finding out since. Lookups wait for it if `wait`:
    /// not for a server that spoke plain DNS until now.
    Asking { since: Instant, wait: bool },
    /// It speaks TLS. The connection that showed it is for whoever asks
    /// first.
    Tls(Option<Box<Stream>>),
    /// It speaks plain DNS only, until TLS is tried again.
    Plain { until: Instant },
}

/// What is known of the servers, by the addresses they are asked at over
/// TLS.
#[derive(Default)]
pub struct Servers {
    known: Mutex<HashMap<SocketAddr, Speaks>>,
    heard: Condvar,
}

impl Servers {
    fn known(&self) -> MutexGuard<'_, HashMap<SocketAddr, Speaks>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether to ask the server at `address` over TLS now. If that is not
    /// known, a thread finds out with `connect`.
    pub fn speaks_tls(
        self: &Arc<Self>,
        address: SocketAddr,
        connect: impl FnOnce() -> io::Result<Stream> + Send + 'static,
    ) -> bool {
        let now = Instant::now();
        let mut known = self.known();
        let wait = match known.get(&address) {
            None => Some(true),
            Some(Speaks::Plain { until }) if *until <= now => Some(false),
            Some(_) => None,
        };
        if let Some(wait) = wait {
            let servers = self.clone();
            let find_out = move || servers.found(address, now, connect().ok());
            if thread::Builder::new().name("speaks-tls".into()).spawn(find_out).is_err() {
                return false;
            }
            known.insert(address, Speaks::Asking { since: now, wait });
        }
        let Some(Speaks::Asking { since, wait: true }) = known.get(&address) else {
            return matches!(known.get(&address), Some(Speaks::Tls(_)));
        };
        let left = (*since + HURRY).saturating_duration_since(now);
        let asking = |known: &mut HashMap<SocketAddr, Speaks>| {
            matches!(known.get(&address), Some(Speaks::Asking { .. }))
        };
        let (known, _) = self
            .heard
            .wait_timeout_while(known, left, asking)
            .unwrap_or_else(PoisonError::into_inner);
        matches!(known.get(&address), Some(Speaks::Tls(_)))
    }

    /// Whether the server at `address` was found to speak TLS.
    pub fn spoke_tls(&self, address: SocketAddr) -> bool {
        matches!(self.known().get(&address), Some(Speaks::Tls(_)))
    }

    /// The connection that showed that the server at `address` speaks TLS,
    /// if no one has taken it.
    pub fn connection(&self, address: SocketAddr) -> Option<Stream> {
        match self.known().get_mut(&address) {
            Some(Speaks::Tls(stream)) => stream.take().map(|stream| *stream),
            _ => None,
        }
    }

    /// Keeps what the thread that began at `since` found, unless the server
    /// was forgotten in the meantime.
    fn found(&self, address: SocketAddr, since: Instant, stream: Option<Stream>) {
        let mut known = self.known();
        match known.get(&address) {
            Some(Speaks::Asking { since: began, .. }) if *began == since => {}
            _ => return,
        }
        let speaks = match stream {
            Some(stream) => Speaks::Tls(Some(Box::new(stream))),
            None => Speaks::Plain { until: Instant::now() + RETRY },
        };
        known.insert(address, speaks);
        self.heard.notify_all();
    }

    /// Has the server at `address`, which failed over TLS, asked over plain
    /// DNS until TLS is tried again.
    pub fn failed(&self, address: SocketAddr) {
        self.known().insert(address, Speaks::Plain { until: Instant::now() + RETRY });
    }

    /// Forgets the server at `address`, which answers in no way: what was
    /// found says nothing of how it answers when it is back.
    pub fn forget(&self, address: SocketAddr) {
        self.known().remove(&address);
    }

    /// Forgets every server: the same address on another network is another
    /// server's.
    pub fn forget_all(&self) {
        self.known().clear();
        self.heard.notify_all();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;

    const SERVER: SocketAddr =
        SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 853);

    /// A connection to nobody, as one that shook hands would be kept.
    fn stream() -> Stream {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let config = crate::tls::opportunistic(&[]);
        let name = crate::tls::server_name(None, SERVER).unwrap();
        Stream::new(rustls::ClientConnection::new(config, name).unwrap(), tcp)
    }

    fn never() -> io::Result<Stream> {
        panic!("it was asked again")
    }

    /// Waits until the server is no longer being asked.
    fn settled(servers: &Servers) {
        let until = Instant::now() + Duration::from_secs(30);
        while matches!(servers.known().get(&SERVER), Some(Speaks::Asking { .. })) {
            assert!(Instant::now() < until, "the thread never told what it found");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn one_that_speaks_tls_is_asked_over_it_from_the_first_name_on() {
        let servers = Arc::new(Servers::default());
        // The thread's time to run is the machine's, not the server's.
        let first = servers.speaks_tls(SERVER, || Ok(stream()));
        settled(&servers);
        assert!(first || servers.speaks_tls(SERVER, never));
        assert!(servers.speaks_tls(SERVER, never) && servers.spoke_tls(SERVER));
        assert!(servers.connection(SERVER).is_some());
        assert!(servers.connection(SERVER).is_none() && servers.spoke_tls(SERVER));
        servers.failed(SERVER);
        assert!(!servers.speaks_tls(SERVER, never));
    }

    #[test]
    fn one_that_says_nothing_holds_no_name_up() {
        let servers = Arc::new(Servers::default());
        let (answer, answered) = mpsc::channel::<bool>();
        let connect = move || match answered.recv() {
            Ok(true) => Ok(stream()),
            _ => Err(io::ErrorKind::TimedOut.into()),
        };
        let began = Instant::now();
        assert!(!servers.speaks_tls(SERVER, connect));
        assert!(began.elapsed() >= HURRY);
        // Those after it wait for what is left of that time: nothing.
        for _ in 0..1000 {
            assert!(!servers.speaks_tls(SERVER, never));
        }
        // It speaks TLS after all: what is asked from then on goes so.
        answer.send(true).unwrap();
        settled(&servers);
        assert!(servers.speaks_tls(SERVER, never));
    }

    #[test]
    fn one_that_speaks_plain_dns_is_tried_again_behind_the_lookups() {
        let servers = Arc::new(Servers::default());
        let refused = || Err(io::ErrorKind::ConnectionRefused.into());
        assert!(!servers.speaks_tls(SERVER, refused));
        settled(&servers);
        assert!(!servers.speaks_tls(SERVER, never));
        servers.known().insert(SERVER, Speaks::Plain { until: Instant::now() });
        let (answer, answered) = mpsc::channel::<()>();
        let connect = move || answered.recv().map(|()| stream()).map_err(io::Error::other);
        assert!(!servers.speaks_tls(SERVER, connect));
        assert!(matches!(servers.known().get(&SERVER), Some(Speaks::Asking { wait: false, .. })));
        answer.send(()).unwrap();
        settled(&servers);
        assert!(servers.spoke_tls(SERVER));
    }

    #[test]
    fn what_is_found_of_a_server_forgotten_since_is_dropped() {
        let servers = Arc::new(Servers::default());
        let ways: [fn(&Servers); 2] = [Servers::forget_all, |servers| servers.forget(SERVER)];
        for forget in ways {
            let (answer, answered) = mpsc::channel::<()>();
            let (done, ended) = mpsc::channel::<()>();
            let connect = move || {
                let _done = done;
                answered.recv().map(|()| stream()).map_err(io::Error::other)
            };
            assert!(!servers.speaks_tls(SERVER, connect));
            forget(&servers);
            answer.send(()).unwrap();
            assert!(ended.recv().is_err());
            servers.found(SERVER, Instant::now(), Some(stream()));
            assert!(servers.known().is_empty());
        }
    }
}
