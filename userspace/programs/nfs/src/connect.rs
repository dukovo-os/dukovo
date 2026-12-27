// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Finds a server's folder: the server's address, a session with it, and
//! the walk from its root to the folder.

use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use nfsd::nfs::{kind, op};
use sysapi::{process, system};

use crate::attrs::{self, Attr};
use crate::client::{Client, Fail, Ops, Timing};
use crate::ids::Ids;
use crate::options::{Options, PORT, Target};
use crate::rpc::Cred;
use crate::security;

/// How many LOOKUPs one COMPOUND carries, well within the operations a
/// session takes.
const LOOKUPS: usize = 8;

/// Why a server's folder was not reached, in words for a person.
#[derive(Debug)]
pub enum ConnectError {
    /// The server cannot be found or does not answer: later it may.
    Unreachable(String),
    /// The server did not take who asks: a Kerberos ticket, another
    /// `sec=` or a right is missing.
    Refused(String),
    /// Anything else, such as a folder the server does not have.
    Failed(String),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (ConnectError::Unreachable(why)
        | ConnectError::Refused(why)
        | ConnectError::Failed(why)) = self;
        f.write_str(why)
    }
}

impl std::error::Error for ConnectError {}

/// The calling process's credential: its user and group, with the other
/// groups this machine lists the user in.
#[must_use]
pub fn caller() -> Cred {
    Ids::new().cred(process::uid(), process::gid())
}

/// Connects to the server and finds the folder, as `cred`: the client, and
/// the folder's filehandle, for [`crate::NfsFs::new`]. Until the folder is
/// found, calls fail after `retrans` tries, `hard` or not.
///
/// # Errors
///
/// [`ConnectError`].
pub fn connect(
    target: &Target,
    options: &Options,
    cred: &Cred,
) -> Result<(Client, Vec<u8>), ConnectError> {
    let kerberos = match options.sec {
        Some(service) => {
            let config = kerberos::config::Config::load()
                .map_err(|err| ConnectError::Failed(err.to_string()))?;
            let server =
                security::server_principal(&target.host, &config).map_err(ConnectError::Failed)?;
            let tickets = Box::new(security::AuthdTickets::new(config, &hostname()));
            Some(security::Kerberos::new(service, server, tickets))
        }
        None => None,
    };
    connect_with(target, options, cred, kerberos)
}

/// [`connect`], with each caller's Kerberos contexts from `kerberos`.
pub(crate) fn connect_with(
    target: &Target,
    options: &Options,
    cred: &Cred,
    kerberos: Option<security::Kerberos>,
) -> Result<(Client, Vec<u8>), ConnectError> {
    let addr = address(target, options)?;
    let source = target.source();
    let timing = Timing {
        timeout: options.timeout(),
        retrans: options.retrans,
        hard: false,
        within: options.begins_within.or(options.within),
    };
    let machine = hostname();
    let verifier: [u8; 8] = sysapi::random::bytes()
        .map_err(|err| ConnectError::Failed(format!("no random bytes: {err}")))?;
    let mut owner = format!("dukovo-nfs {machine} ").into_bytes();
    owner.extend_from_slice(&verifier);
    let mut client = Client::new(addr, timing, options.minor, machine.as_bytes(), &owner, verifier);
    if let Some(kerberos) = kerberos {
        client.use_kerberos(kerberos);
    }
    client.begin(Instant::now());
    let (root, a) =
        walk(&mut client, cred, &target.names).map_err(|fail| not_found(&source, &fail))?;
    if a.kind != kind::DIR {
        return Err(ConnectError::Failed(format!("{source}: not a folder")));
    }
    if a.lease != 0 {
        client.lease = Duration::from_secs(u64::from(a.lease));
    }
    // The least of what was asked and what the server takes, if it says
    // (0 where it does not, or nothing was asked).
    let least = |asked: Option<u32>, server: u64| match asked.map(u64::from) {
        Some(asked) if server != 0 => asked.min(server),
        Some(asked) => asked,
        None => server,
    };
    client.limit_io(least(options.rsize, a.max_read), least(options.wsize, a.max_write));
    (client.timing.hard, client.timing.within) = (options.hard, options.within);
    Ok((client, root))
}

/// Why the walk to `source` failed.
fn not_found(source: &str, fail: &Fail) -> ConnectError {
    let why = format!("{source}: {fail}");
    match fail {
        _ if matches!(fail.errno(), libc::EACCES | libc::EPERM) => ConnectError::Refused(why),
        Fail::Io(e) if e.kind() != io::ErrorKind::InvalidData => ConnectError::Unreachable(why),
        _ => ConnectError::Failed(why),
    }
}

/// The server's address: `addr=`'s, the target's own, or its name's.
fn address(target: &Target, options: &Options) -> Result<SocketAddr, ConnectError> {
    let port = options.port.or(target.port).unwrap_or(PORT);
    if let Some(ip) = options.addr {
        return Ok(SocketAddr::new(ip, port));
    }
    if let Ok(ip) = target.host.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, port));
    }
    let unreachable = |why| ConnectError::Unreachable(format!("{}: {why}", target.host));
    (target.host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| unreachable(e.to_string()))?
        .next()
        .ok_or_else(|| unreachable("no address".into()))
}

/// This machine's name, which calls carry.
fn hostname() -> String {
    system::host_name().unwrap_or_else(|_| "dukovo".into())
}

/// Walks from the server's root through `names`, as `cred`: the folder's
/// filehandle and attributes.
fn walk(client: &mut Client, cred: &Cred, names: &[String]) -> Result<(Vec<u8>, Attr), Fail> {
    let mut fh: Option<Vec<u8>> = None;
    let mut chunks: Vec<&[String]> = names.chunks(LOOKUPS).collect();
    if chunks.is_empty() {
        chunks.push(&[]);
    }
    let last = chunks.len() - 1;
    for (i, chunk) in chunks.into_iter().enumerate() {
        let mut ops = Ops::new();
        match &fh {
            None => {
                ops.op(op::PUTROOTFH);
            }
            Some(fh) => {
                ops.putfh(fh);
            }
        }
        for name in chunk {
            ops.op(op::LOOKUP).opaque(name.as_bytes());
        }
        ops.op(op::GETFH);
        if i == last {
            attrs::ask(ops.op(op::GETATTR), attrs::SERVER);
        }
        let results = client.run(cred, &ops)?;
        let mut walk = results.walk();
        walk.next(if fh.is_none() { op::PUTROOTFH } else { op::PUTFH })?;
        for _ in chunk {
            walk.next(op::LOOKUP)?;
        }
        fh = Some(walk.next(op::GETFH)?.opaque(128)?.to_vec());
        if i == last {
            let a = attrs::decode(walk.next(op::GETATTR)?)?;
            return Ok((fh.unwrap_or_default(), a));
        }
    }
    Err(Fail::Status(nfsd::nfs::err::SERVERFAULT))
}
