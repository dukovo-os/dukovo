// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The serving: a UDP socket and a TCP listener for each gateway address
//! of a network, in the network space that serves its names, and the
//! relay of the questions the network does not answer.
//!
//! A [`Binder`] makes the sockets, so that the host's tests serve on
//! loopback sockets where Dukovo serves in a network space. Each socket
//! has a thread, which looks at the stop flag every [`LOOK`] while it
//! waits, since a thread blocked in a call on a socket of a space is not
//! reached by a signal. A question that is passed on waits for its
//! servers, so it has a thread of its own, at most [`RELAYS`] at a time,
//! and a TCP client has one, at most [`CLIENTS`]. Those threads are kept
//! with the server and joined when it ends, so that no socket of the
//! network, nor the space, is open once the server is gone.

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use netproto::dns::{self, Question};
use sysapi::fd::set_nonblocking;
use sysapi::poll::{PollFd, poll, wait_readable};

use super::answer::{Decision, Zone};
use super::files::{Network, Problem};

/// How often a thread that waits looks at whether it is to stop.
const LOOK: Duration = Duration::from_millis(250);
/// How long the servers that a question is passed on to have in all,
/// shared among them equally, as aardvark-dns shares it.
pub const RELAY_TOTAL: Duration = Duration::from_secs(5);
/// How long a TCP client may take to send a question, or to send the
/// next one, and to take an answer.
const CLIENT_IDLE: Duration = Duration::from_secs(10);
/// The questions passed on that wait at once, over UDP: past them, a
/// question is dropped, and its client asks again.
const RELAYS: usize = 64;
/// The TCP clients served at once.
const CLIENTS: usize = 16;
/// How many of [`RELAYS`] and of [`CLIENTS`] one address may hold, so that
/// one container cannot keep the others from being served.
const RELAY_SHARE: usize = 16;
const CLIENT_SHARE: usize = 4;
/// The largest datagram taken.
const DATAGRAM: usize = 4096;
/// The port a name server answers on, and asks on.
pub const PORT: u16 = 53;

/// A socket of datagrams the server answers on.
pub trait Datagrams: AsFd + Send + Sync {
    /// Waits for a datagram: its bytes and where they came from.
    ///
    /// # Errors
    ///
    /// What the socket fails with.
    fn receive(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)>;

    /// Sends `bytes` to `to`.
    ///
    /// # Errors
    ///
    /// What the socket fails with.
    fn send(&self, bytes: &[u8], to: SocketAddr) -> io::Result<usize>;
}

/// A TCP connection a client made.
pub trait Connection: Read + Write + AsFd + Send {}

/// A socket that takes TCP connections.
pub trait Acceptor: AsFd + Send + Sync {
    /// Waits for a connection and takes it.
    ///
    /// # Errors
    ///
    /// What the socket fails with.
    fn accept(&self) -> io::Result<(Box<dyn Connection>, SocketAddr)>;
}

impl Datagrams for UdpSocket {
    fn receive(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        self.recv_from(buffer)
    }

    fn send(&self, bytes: &[u8], to: SocketAddr) -> io::Result<usize> {
        self.send_to(bytes, to)
    }
}

impl Datagrams for sysapi::space::Udp {
    fn receive(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        self.receive_from(buffer)
    }

    fn send(&self, bytes: &[u8], to: SocketAddr) -> io::Result<usize> {
        self.send_to(bytes, to)
    }
}

impl Connection for TcpStream {}
impl Connection for sysapi::space::Stream {}

impl Acceptor for TcpListener {
    fn accept(&self) -> io::Result<(Box<dyn Connection>, SocketAddr)> {
        TcpListener::accept(self).map(|(stream, from)| (Box::new(stream) as _, from))
    }
}

impl Acceptor for sysapi::space::Listener {
    fn accept(&self) -> io::Result<(Box<dyn Connection>, SocketAddr)> {
        sysapi::space::Listener::accept(self).map(|(stream, from)| (Box::new(stream) as _, from))
    }
}

/// The sockets of one network, and what keeps them where they are.
pub struct Bound {
    /// A socket for each gateway address.
    pub udp: Vec<Arc<dyn Datagrams>>,
    /// A listener for each.
    pub tcp: Vec<Arc<dyn Acceptor>>,
    /// What must stay open as long as they are used: the network space.
    pub kept: Box<dyn Any + Send>,
}

/// Makes the sockets a network is served on.
pub trait Binder {
    /// Takes the place of the name server on the segment of `network`,
    /// opened with its prefixes, and binds port 53 of each of its gateways
    /// over UDP and TCP.
    ///
    /// # Errors
    ///
    /// Why the place or a socket could not be had.
    fn bind(&mut self, network: &Network) -> io::Result<Bound>;
}

impl<T: Binder + ?Sized> Binder for &mut T {
    fn bind(&mut self, network: &Network) -> io::Result<Bound> {
        (**self).bind(network)
    }
}

/// How questions the network does not answer are asked of other servers.
#[derive(Debug, Clone, Copy)]
pub struct Relay {
    /// The machine's resolver, which a network with no servers of its own
    /// asks.
    pub resolver: SocketAddr,
    /// The port the servers a network names are asked on.
    pub port: u16,
    /// How long all the servers asked have between them.
    pub total: Duration,
}

impl Relay {
    fn servers(&self, named: &[IpAddr]) -> Vec<SocketAddr> {
        if named.is_empty() {
            vec![self.resolver]
        } else {
            named.iter().map(|ip| SocketAddr::new(*ip, self.port)).collect()
        }
    }

    /// The time each of `count` servers has, which is an equal share of
    /// the total.
    fn share(&self, count: usize) -> Duration {
        self.total / u32::try_from(count).unwrap_or(u32::MAX).max(1)
    }

    /// The answer to `query` from the first of the servers that gives one,
    /// asked over UDP from a port the kernel picks for each question, in
    /// the machine's own network: never through the space that serves. The
    /// wait ends when `stop` is set.
    fn over_udp(
        &self,
        query: &[u8],
        question: &Question,
        named: &[IpAddr],
        stop: &AtomicBool,
    ) -> Option<Vec<u8>> {
        let id = dns::header(query)?.id;
        let servers = self.servers(named);
        let share = self.share(servers.len());
        for server in servers {
            let any: IpAddr = if server.is_ipv4() {
                Ipv4Addr::UNSPECIFIED.into()
            } else {
                Ipv6Addr::UNSPECIFIED.into()
            };
            let Ok(socket) = UdpSocket::bind(SocketAddr::new(any, 0)) else { continue };
            if socket.send_to(query, server).is_err() {
                continue;
            }
            let deadline = Instant::now() + share;
            let mut buffer = vec![0; 65_535];
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() || stop.load(Ordering::Acquire) {
                    break;
                }
                match wait_readable(&socket, left.min(LOOK)) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(_) => break,
                }
                let Ok((len, from)) = socket.recv_from(&mut buffer) else { break };
                // An answer is taken from the server asked, for the
                // question asked, with its number.
                if from == server
                    && dns::header(&buffer[..len]).is_some_and(|header| header.id == id)
                    && dns::answers(&buffer[..len], question)
                {
                    return Some(buffer[..len].to_vec());
                }
            }
        }
        None
    }

    /// As [`Relay::over_udp`], over TCP, for a client that asked so.
    fn over_tcp(
        &self,
        query: &[u8],
        question: &Question,
        named: &[IpAddr],
        stop: &AtomicBool,
    ) -> Option<Vec<u8>> {
        let id = dns::header(query)?.id;
        let framed = framed(query)?;
        let servers = self.servers(named);
        let share = self.share(servers.len());
        for server in servers {
            if stop.load(Ordering::Acquire) {
                return None;
            }
            let deadline = Instant::now() + share;
            let Ok(mut stream) = TcpStream::connect_timeout(&server, share) else { continue };
            let mut length = [0; 2];
            if !write_before(&mut stream, &framed, deadline)
                || !read_before(&mut stream, &mut length, deadline)
            {
                continue;
            }
            let mut answer = vec![0; usize::from(u16::from_be_bytes(length))];
            if read_before(&mut stream, &mut answer, deadline)
                && dns::header(&answer).is_some_and(|header| header.id == id)
                && dns::answers(&answer, question)
            {
                return Some(answer);
            }
        }
        None
    }
}

/// Writes `bytes` to `stream` within the time left to `deadline`. A
/// timeout that cannot be set is a failure: the call would wait for as
/// long as the server likes.
fn write_before(stream: &mut TcpStream, bytes: &[u8], deadline: Instant) -> bool {
    let left = deadline.saturating_duration_since(Instant::now());
    !left.is_zero()
        && stream.set_write_timeout(Some(left)).is_ok()
        && stream.write_all(bytes).is_ok()
}

/// Reads `buffer` full from `stream` within the time left to `deadline`,
/// as [`write_before`] writes.
fn read_before(stream: &mut TcpStream, buffer: &mut [u8], deadline: Instant) -> bool {
    let left = deadline.saturating_duration_since(Instant::now());
    !left.is_zero()
        && stream.set_read_timeout(Some(left)).is_ok()
        && stream.read_exact(buffer).is_ok()
}

/// `message` behind the two bytes of its length, as DNS over TCP sends it
/// (RFC 1035 4.2.2); `None` for one too long to have a length.
#[must_use]
pub fn framed(message: &[u8]) -> Option<Vec<u8>> {
    let length = u16::try_from(message.len()).ok()?;
    let mut out = length.to_be_bytes().to_vec();
    out.extend_from_slice(message);
    Some(out)
}

/// The zone a server answers from, which a reload replaces.
type Shared = Arc<RwLock<Arc<Zone>>>;

/// Places for what waits on a client, so many in all and so many for one
/// address.
struct Slots {
    all: usize,
    each: usize,
    held: Mutex<HashMap<IpAddr, usize>>,
}

/// One of the [`Slots`], free again when it is dropped.
struct Slot {
    slots: Arc<Slots>,
    holder: IpAddr,
}

impl Slots {
    fn new(all: usize, each: usize) -> Arc<Slots> {
        Arc::new(Slots { all, each, held: Mutex::new(HashMap::new()) })
    }

    /// A place for `holder`, if one is free and its share is not used up.
    fn take(self: &Arc<Slots>, holder: IpAddr) -> Option<Slot> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if held.values().sum::<usize>() >= self.all
            || held.get(&holder).is_some_and(|&count| count >= self.each)
        {
            return None;
        }
        *held.entry(holder).or_default() += 1;
        Some(Slot { slots: self.clone(), holder })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut held = self.slots.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = held.get_mut(&self.holder) {
            *count -= 1;
            if *count == 0 {
                held.remove(&self.holder);
            }
        }
    }
}

/// What a thread of a server shares.
struct Context {
    zone: Shared,
    relay: Relay,
    stop: AtomicBool,
    /// How long a TCP client has for each part of a question and for an
    /// answer.
    idle: Duration,
    relays: Arc<Slots>,
    clients: Arc<Slots>,
    /// The threads of relayed questions and of TCP clients, which the
    /// server joins when it ends.
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl Context {
    fn zone(&self) -> Arc<Zone> {
        self.zone.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Starts `run` in a thread of its own that the server will join, and
    /// forgets the threads that have ended.
    fn spawn_worker(&self, name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
        let worker = thread::Builder::new().name(name.into()).spawn(run)?;
        let mut workers = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        workers.retain(|other| !other.is_finished());
        workers.push(worker);
        Ok(())
    }

    /// The answer to `query`, which `decision` was made for: given, or
    /// asked of the servers `decision` names, for a client that asked over
    /// `tcp` or not.
    fn answer(&self, query: &[u8], decision: Decision, tcp: bool) -> Option<Vec<u8>> {
        let servers = match decision {
            Decision::Reply(answer) => return Some(answer),
            Decision::Ignore => return None,
            Decision::Forward(servers) => servers,
        };
        let question = dns::question(query)?;
        let answer = if tcp {
            self.relay.over_tcp(query, &question, &servers, &self.stop)
        } else {
            self.relay.over_udp(query, &question, &servers, &self.stop)
        };
        answer.or_else(|| Some(dns::failure(query, &question, dns::SERVFAIL)))
    }
}

/// A network being served: the threads of its sockets.
pub struct Server {
    zone: Shared,
    context: Arc<Context>,
    threads: Vec<JoinHandle<()>>,
    segment: String,
    subnets: Vec<String>,
    gateways: Vec<IpAddr>,
    // The network space the sockets are in, which goes when the server
    // does and gives port 53 of the gateway back to the machine.
    _kept: Box<dyn Any + Send>,
}

impl Server {
    /// Binds the sockets for `network` and starts the threads that serve
    /// them.
    ///
    /// # Errors
    ///
    /// Why the sockets could not be had, or a thread started.
    pub fn start(
        binder: &mut dyn Binder,
        network: &Network,
        world: &[Network],
        relay: Relay,
    ) -> io::Result<Server> {
        let bound = binder.bind(network)?;
        let zone: Shared = Arc::new(RwLock::new(Arc::new(Zone::of(network, world))));
        let context = Arc::new(Context {
            zone: zone.clone(),
            relay,
            stop: AtomicBool::new(false),
            idle: CLIENT_IDLE,
            relays: Slots::new(RELAYS, RELAY_SHARE),
            clients: Slots::new(CLIENTS, CLIENT_SHARE),
            workers: Mutex::new(Vec::new()),
        });
        let mut server = Server {
            zone,
            context: context.clone(),
            threads: Vec::new(),
            segment: network.segment.clone(),
            subnets: network.subnets.clone(),
            gateways: network.gateways.clone(),
            _kept: bound.kept,
        };
        for socket in bound.udp {
            let context = context.clone();
            server.spawn(&network.name, "udp", move || serve_datagrams(&socket, &context))?;
        }
        for listener in bound.tcp {
            let context = context.clone();
            server.spawn(&network.name, "tcp", move || serve_connections(&listener, &context))?;
        }
        Ok(server)
    }

    fn spawn(
        &mut self,
        network: &str,
        kind: &str,
        run: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        let thread = thread::Builder::new().name(format!("{network}-{kind}")).spawn(run)?;
        self.threads.push(thread);
        Ok(())
    }

    /// Whether `network` is served by this one as it is: on the same
    /// segment, with the same prefixes, at the same addresses. Another is
    /// a server to make anew.
    fn serves(&self, network: &Network) -> bool {
        self.segment == network.segment
            && self.subnets == network.subnets
            && self.gateways == network.gateways
    }

    fn replace(&self, network: &Network, world: &[Network]) {
        *self.zone.write().unwrap_or_else(PoisonError::into_inner) =
            Arc::new(Zone::of(network, world));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.context.stop.store(true, Ordering::Release);
        // The threads of the sockets end first, since they start the
        // others.
        for thread in self.threads.drain(..) {
            // A thread that panicked has said so; its sockets are closed.
            let _ = thread.join();
        }
        let workers = std::mem::take(
            &mut *self.context.workers.lock().unwrap_or_else(PoisonError::into_inner),
        );
        for worker in workers {
            // As above.
            let _ = worker.join();
        }
    }
}

/// Answers the datagrams that come to `socket`.
fn serve_datagrams(socket: &Arc<dyn Datagrams>, context: &Arc<Context>) {
    let mut buffer = vec![0; DATAGRAM];
    while !context.stopping() {
        if !wait_readable(socket.as_ref(), LOOK).unwrap_or(false) {
            continue;
        }
        let Ok((len, from)) = socket.receive(&mut buffer) else { continue };
        let query = buffer[..len].to_vec();
        // Answers the network gives are quick; those passed on wait for a
        // server, and are answered from a thread of their own.
        match context.zone().decide(&query, from.ip()) {
            Decision::Ignore => {}
            Decision::Reply(answer) => send_datagram(socket.as_ref(), &query, answer, from),
            forward @ Decision::Forward(_) => {
                relay_datagram(socket, context, query, forward, from);
            }
        }
    }
}

fn send_datagram(socket: &dyn Datagrams, query: &[u8], answer: Vec<u8>, to: SocketAddr) {
    // A client that is gone is not told so; its answer is not missed.
    let _ = socket.send(&dns::fit(answer, dns::udp_size(query)), to);
}

fn relay_datagram(
    socket: &Arc<dyn Datagrams>,
    context: &Arc<Context>,
    query: Vec<u8>,
    forward: Decision,
    from: SocketAddr,
) {
    let Some(slot) = context.relays.take(from.ip()) else { return };
    let started = context.spawn_worker("relay", {
        let (socket, context) = (socket.clone(), context.clone());
        move || {
            let _slot = slot;
            if let Some(answer) = context.answer(&query, forward, false) {
                send_datagram(socket.as_ref(), &query, answer, from);
            }
        }
    });
    // A thread that cannot be started drops the question, and its place
    // with it: the client asks again.
    drop(started);
}

/// Takes the connections that come to `listener`, each in a thread of its
/// own.
fn serve_connections(listener: &Arc<dyn Acceptor>, context: &Arc<Context>) {
    while !context.stopping() {
        if !wait_readable(listener.as_ref(), LOOK).unwrap_or(false) {
            continue;
        }
        let Ok((connection, from)) = listener.accept() else { continue };
        // A write to a connection that does not read would wait for ever;
        // one that cannot be made to fail instead is not served.
        if set_nonblocking(connection.as_fd(), true).is_err() {
            continue;
        }
        let Some(slot) = context.clients.take(from.ip()) else { continue };
        let started = context.spawn_worker("client", {
            let context = context.clone();
            move || {
                let _slot = slot;
                serve_client(connection, from, &context);
            }
        });
        // As for a question that is passed on.
        drop(started);
    }
}

/// Reads `buffer` full from `connection`, waiting at most the context's
/// idle time for each part of it and looking for the stop. `false` at the end of the
/// connection, a failure, a wait that ran out, or the stop.
fn read_all(connection: &mut dyn Connection, buffer: &mut [u8], context: &Context) -> bool {
    let deadline = Instant::now() + context.idle;
    let mut got = 0;
    while got < buffer.len() {
        if context.stopping() || Instant::now() >= deadline {
            return false;
        }
        if !wait_readable(&*connection, LOOK).unwrap_or(false) {
            continue;
        }
        match connection.read(&mut buffer[got..]) {
            Ok(0) => return false,
            Ok(n) => got += n,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return false,
        }
    }
    true
}

/// Writes `bytes` to `connection`, which does not block, waiting at most
/// the context's idle time for it to take them all and looking for the stop: a client that
/// does not read cannot hold the thread. `false` for a failure, a wait that
/// ran out, or the stop.
fn send_all(connection: &mut dyn Connection, mut bytes: &[u8], context: &Context) -> bool {
    let deadline = Instant::now() + context.idle;
    while !bytes.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if context.stopping() || left.is_zero() {
            return false;
        }
        let mut fds = [PollFd::new(connection.as_fd(), libc::POLLOUT)];
        match poll(&mut fds, Some(left.min(LOOK))) {
            Ok(0) => continue,
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
        match connection.write(bytes) {
            Ok(0) => return false,
            Ok(n) => bytes = &bytes[n..],
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return false,
        }
    }
    true
}

/// Answers a client's questions until it ends the connection or stops
/// asking.
fn serve_client(mut connection: Box<dyn Connection>, from: SocketAddr, context: &Context) {
    loop {
        let mut length = [0; 2];
        if !read_all(connection.as_mut(), &mut length, context) {
            return;
        }
        let mut query = vec![0; usize::from(u16::from_be_bytes(length))];
        if !read_all(connection.as_mut(), &mut query, context) {
            return;
        }
        let decision = context.zone().decide(&query, from.ip());
        let Some(answer) = context.answer(&query, decision, true) else { return };
        let Some(framed) = framed(&answer) else { return };
        if !send_all(connection.as_mut(), &framed, context) {
            return;
        }
    }
}

/// The networks being served, by name.
pub struct Servers<B> {
    binder: B,
    relay: Relay,
    running: BTreeMap<String, Server>,
}

impl<B: Binder> Servers<B> {
    /// No network served yet.
    pub fn new(binder: B, relay: Relay) -> Servers<B> {
        Servers { binder, relay, running: BTreeMap::new() }
    }

    /// Serves `networks` and no other: a network that is no more, or has
    /// another segment, other prefixes or other gateways, stops, and one
    /// that is new starts; one that goes on has its containers changed
    /// under the threads that serve it, with none of their sockets
    /// closed.
    ///
    /// Returns what could not be started, each with its network's name:
    /// the others are served.
    pub fn serve(&mut self, networks: &[Network]) -> Vec<Problem> {
        self.running.retain(|name, server| {
            networks.iter().any(|network| &network.name == name && server.serves(network))
        });
        let mut problems = Vec::new();
        for network in networks {
            if let Some(server) = self.running.get(&network.name) {
                server.replace(network, networks);
                continue;
            }
            match Server::start(&mut self.binder, network, networks, self.relay) {
                Ok(server) => {
                    self.running.insert(network.name.clone(), server);
                }
                Err(error) => problems.push(Problem {
                    network: network.name.clone(),
                    why: format!(
                        "network {} is not served on segment {}: {error}",
                        network.name, network.segment
                    ),
                }),
            }
        }
        problems
    }

    /// The names of the networks served.
    #[cfg(test)]
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.running.keys().map(String::as_str).collect()
    }

    /// Whether no network is served.
    #[cfg(test)]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::hull_dns::files::Entry;
    use crate::stand_in::gets_its_port;

    /// What was bound: the segment, the UDP address and the TCP one.
    type Seen = Arc<Mutex<Vec<(String, SocketAddr, SocketAddr)>>>;

    /// Binds loopback sockets on ports the system picks, and records them.
    struct Loopback {
        bound: Seen,
        refuse: Option<&'static str>,
    }

    impl Binder for Loopback {
        fn bind(&mut self, network: &Network) -> io::Result<Bound> {
            if self.refuse == Some(network.segment.as_str()) {
                return Err(io::Error::other("the segment has a name server already"));
            }
            let udp = UdpSocket::bind("127.0.0.1:0")?;
            let tcp = TcpListener::bind("127.0.0.1:0")?;
            assert!(!network.gateways.is_empty());
            self.bound.lock().unwrap().push((
                network.segment.clone(),
                udp.local_addr()?,
                tcp.local_addr()?,
            ));
            Ok(Bound { udp: vec![Arc::new(udp)], tcp: vec![Arc::new(tcp)], kept: Box::new(()) })
        }
    }

    fn network(name: &str, segment: &str, servers: &[SocketAddr]) -> Network {
        Network {
            name: name.into(),
            segment: segment.into(),
            subnets: vec!["10.89.0.0/24".into()],
            gateways: vec!["10.89.0.1".parse().unwrap()],
            servers: servers.iter().map(SocketAddr::ip).collect(),
            internal: false,
            entries: vec![Entry {
                id: "ab12".into(),
                v4: vec!["127.0.0.1".parse().unwrap()],
                v6: Vec::new(),
                names: vec!["web".into()],
                servers: Vec::new(),
            }],
        }
    }

    /// A server of the machine's that answers every A question with
    /// 192.0.2.7, and says what it was asked, over UDP and TCP on one
    /// port.
    struct Upstream {
        address: SocketAddr,
        asked: Arc<Mutex<Vec<String>>>,
        stop: Arc<AtomicBool>,
    }

    /// Sockets on one port of the loopback. One that is free over UDP may be
    /// another test's over TCP.
    fn on_one_port() -> (UdpSocket, TcpListener) {
        let pair = || {
            let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
            let tcp = TcpListener::bind(udp.local_addr().unwrap()).ok()?;
            Some((udp, tcp))
        };
        (0..100).find_map(|_| pair()).expect("a port that is free over both")
    }

    impl Upstream {
        fn start() -> Upstream {
            let (udp, tcp) = on_one_port();
            let address = udp.local_addr().unwrap();
            let asked = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let (log, flag) = (asked.clone(), stop.clone());
            thread::spawn(move || {
                let mut buffer = [0; 512];
                while !flag.load(Ordering::Acquire) {
                    if !wait_readable(&udp, Duration::from_millis(50)).unwrap() {
                        continue;
                    }
                    let (len, from) = udp.recv_from(&mut buffer).unwrap();
                    let query = &buffer[..len];
                    let question = dns::question(query).unwrap();
                    log.lock().unwrap().push(format!("udp {}", question.name));
                    let answer =
                        dns::address_answer(query, &question, &["192.0.2.7".parse().unwrap()], 30);
                    udp.send_to(&answer, from).unwrap();
                }
            });
            let (log, flag) = (asked.clone(), stop.clone());
            thread::spawn(move || {
                while !flag.load(Ordering::Acquire) {
                    if !wait_readable(&tcp, Duration::from_millis(50)).unwrap() {
                        continue;
                    }
                    let (mut stream, _) = tcp.accept().unwrap();
                    let mut length = [0; 2];
                    stream.read_exact(&mut length).unwrap();
                    let mut query = vec![0; usize::from(u16::from_be_bytes(length))];
                    stream.read_exact(&mut query).unwrap();
                    let question = dns::question(&query).unwrap();
                    log.lock().unwrap().push(format!("tcp {}", question.name));
                    let answer =
                        dns::address_answer(&query, &question, &["192.0.2.7".parse().unwrap()], 30);
                    stream.write_all(&framed(&answer).unwrap()).unwrap();
                }
            });
            Upstream { address, asked, stop }
        }
    }

    impl Drop for Upstream {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
        }
    }

    fn relay_to(upstream: &Upstream) -> Relay {
        Relay {
            resolver: upstream.address,
            port: upstream.address.port(),
            total: Duration::from_secs(2),
        }
    }

    fn ask_udp(server: SocketAddr, name: &str, qtype: u16, id: u16, udp: u16) -> Vec<u8> {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        socket.send_to(&dns::query(name, qtype, id, udp).unwrap(), server).unwrap();
        let mut buffer = vec![0; 4096];
        let (len, _) = socket.recv_from(&mut buffer).unwrap();
        buffer.truncate(len);
        buffer
    }

    fn ask_tcp(stream: &mut TcpStream, name: &str, id: u16) -> Vec<u8> {
        stream.write_all(&framed(&dns::query(name, dns::A, id, 512).unwrap()).unwrap()).unwrap();
        let mut length = [0; 2];
        stream.read_exact(&mut length).unwrap();
        let mut answer = vec![0; usize::from(u16::from_be_bytes(length))];
        stream.read_exact(&mut answer).unwrap();
        answer
    }

    fn texts(answer: &[u8]) -> Vec<String> {
        dns::records(answer).unwrap().iter().map(|r| dns::data_text(answer, r)).collect()
    }

    fn loopback() -> (Loopback, Seen) {
        let bound = Arc::new(Mutex::new(Vec::new()));
        (Loopback { bound: bound.clone(), refuse: None }, bound)
    }

    #[test]
    fn one_address_cannot_take_every_place() {
        let slots = Slots::new(5, 2);
        let of = |last: u8| IpAddr::from([10, 89, 0, last]);
        let first: Vec<Slot> = (0..4).filter_map(|_| slots.take(of(2))).collect();
        assert_eq!(first.len(), 2);
        let others: Vec<Slot> =
            [3, 3, 4, 5].into_iter().filter_map(|n| slots.take(of(n))).collect();
        assert_eq!(others.len(), 3, "the places in all are five");
        drop(first);
        assert!(slots.take(of(5)).is_some());
    }

    #[test]
    fn a_name_of_the_network_is_answered_over_udp_and_tcp() {
        let upstream = Upstream::start();
        let (binder, bound) = loopback();
        let mut servers = Servers::new(binder, relay_to(&upstream));
        assert!(servers.serve(&[network("lab", "podman1", &[])]).is_empty());
        let (_, udp, tcp) = bound.lock().unwrap()[0].clone();
        let answer = ask_udp(udp, "web.dns.podman", dns::A, 31, 512);
        assert_eq!(texts(&answer), ["127.0.0.1"]);
        assert_eq!(dns::header(&answer).unwrap().id, 31);
        let mut stream = TcpStream::connect(tcp).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(texts(&ask_tcp(&mut stream, "web", 1)), ["127.0.0.1"]);
        // The connection takes a second question.
        assert_eq!(texts(&ask_tcp(&mut stream, "web", 2)), ["127.0.0.1"]);
        assert!(upstream.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn a_question_passed_on_is_answered_with_the_number_it_came_with() {
        let upstream = Upstream::start();
        let (binder, bound) = loopback();
        let mut servers = Servers::new(binder, relay_to(&upstream));
        servers.serve(&[network("lab", "podman1", &[])]);
        let (_, udp, tcp) = bound.lock().unwrap()[0].clone();
        let answer = ask_udp(udp, "example.com", dns::A, 4242, 512);
        assert_eq!(dns::header(&answer).unwrap().id, 4242);
        assert_eq!(texts(&answer), ["192.0.2.7"]);
        let mut stream = TcpStream::connect(tcp).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let answer = ask_tcp(&mut stream, "example.org", 77);
        assert_eq!(
            (dns::header(&answer).unwrap().id, texts(&answer)),
            (77, vec!["192.0.2.7".to_string()])
        );
        let asked = upstream.asked.lock().unwrap().clone();
        assert_eq!(asked, ["udp example.com", "tcp example.org"]);
    }

    #[test]
    fn a_server_that_gives_no_answer_is_a_server_failure() {
        // Nothing listens at the port, and its network says to ask there.
        let dead = UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = dead.local_addr().unwrap();
        let (binder, bound) = loopback();
        let relay =
            Relay { resolver: address, port: address.port(), total: Duration::from_millis(600) };
        let mut servers = Servers::new(binder, relay);
        servers.serve(&[network("lab", "podman1", &[])]);
        let (_, udp, _) = bound.lock().unwrap()[0].clone();
        let started = Instant::now();
        let answer = ask_udp(udp, "example.com", dns::A, 5, 512);
        assert_eq!(dns::header(&answer).unwrap().rcode(), dns::SERVFAIL);
        // The one server has the whole time and no more.
        assert!(started.elapsed() >= Duration::from_millis(600));
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn an_answer_over_the_size_a_client_takes_is_cut_and_marked() {
        let mut big = network("lab", "podman1", &[]);
        big.entries[0].v4 = (1..=40).map(|n| Ipv4Addr::new(10, 89, 0, n)).collect();
        let upstream = Upstream::start();
        let (binder, bound) = loopback();
        let mut servers = Servers::new(binder, relay_to(&upstream));
        servers.serve(&[big]);
        let (_, udp, tcp) = bound.lock().unwrap()[0].clone();
        // 40 addresses are 40 records of 16 bytes: past the 512 a query
        // without an OPT record allows.
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut query = dns::query("web", dns::A, 8, 512).unwrap();
        // Without the OPT record, which is the last 11 bytes.
        query.truncate(query.len() - 11);
        query[11] = 0;
        socket.send_to(&query, udp).unwrap();
        let mut buffer = vec![0; 4096];
        let (len, _) = socket.recv_from(&mut buffer).unwrap();
        let header = dns::header(&buffer[..len]).unwrap();
        assert!(header.flags & dns::TC != 0 && header.answers == 0, "{header:?}");
        // Over TCP the whole answer comes.
        let mut stream = TcpStream::connect(tcp).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(texts(&ask_tcp(&mut stream, "web", 9)).len(), 40);
    }

    #[test]
    fn a_reload_changes_the_containers_and_keeps_the_sockets() {
        let upstream = Upstream::start();
        let (binder, bound) = loopback();
        let mut servers = Servers::new(binder, relay_to(&upstream));
        servers.serve(&[network("lab", "podman1", &[])]);
        let (_, udp, _) = bound.lock().unwrap()[0].clone();
        let mut changed = network("lab", "podman1", &[]);
        changed.entries[0].names = vec!["site".into()];
        assert!(servers.serve(&[changed]).is_empty());
        assert_eq!(bound.lock().unwrap().len(), 1, "no new sockets");
        assert_eq!(texts(&ask_udp(udp, "site", dns::A, 1, 512)), ["127.0.0.1"]);
        // "web" is no name now, and goes on to the server.
        assert_eq!(texts(&ask_udp(udp, "web", dns::A, 2, 512)), ["192.0.2.7"]);
    }

    #[test]
    fn a_network_that_goes_stops_and_its_sockets_close() {
        let upstream = Upstream::start();
        let (binder, bound) = loopback();
        let mut servers = Servers::new(binder, relay_to(&upstream));
        servers.serve(&[network("lab", "podman1", &[]), network("blue", "podman2", &[])]);
        assert_eq!(servers.names(), ["blue", "lab"]);
        let (_, gone, gone_tcp) = bound.lock().unwrap()[0].clone();
        let (segment, ..) = bound.lock().unwrap()[0].clone();
        assert_eq!(segment, "podman1");
        servers.serve(&[network("blue", "podman2", &[])]);
        assert_eq!(servers.names(), ["blue"]);
        // The ports are free again.
        assert!(gets_its_port(|| UdpSocket::bind(gone)));
        assert!(gets_its_port(|| TcpListener::bind(gone_tcp)));
        // Another segment is another server.
        servers.serve(&[network("blue", "podman3", &[])]);
        assert_eq!(bound.lock().unwrap().len(), 3);
        servers.serve(&[]);
        assert!(servers.is_empty());
    }

    #[test]
    fn a_network_that_cannot_be_served_is_told_and_the_others_are() {
        let upstream = Upstream::start();
        let (mut binder, bound) = loopback();
        binder.refuse = Some("podman1");
        let mut servers = Servers::new(binder, relay_to(&upstream));
        let problems =
            servers.serve(&[network("lab", "podman1", &[]), network("blue", "podman2", &[])]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].network, "lab");
        assert!(problems[0].why.contains("network lab is not served on segment podman1"));
        assert!(problems[0].why.contains("name server already"));
        assert_eq!(servers.names(), ["blue"]);
        let (segment, udp, _) = bound.lock().unwrap()[0].clone();
        assert_eq!(segment, "podman2");
        assert_eq!(texts(&ask_udp(udp, "web", dns::A, 1, 512)), ["127.0.0.1"]);
    }
}
