// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What linuxd's callers are answered once it is given up, for `linux run`
//! and for Hull's keeper (ADR 0621).
//!
//! Both hold linuxd's connection to `/devices/fuse` and the endpoint the
//! program forwards its calls to, to start linuxd again with the same. As
//! long as they hold them, a request nobody reads waits for good. Giving
//! linuxd up closes the connection, after which the kernel answers for
//! `/proc` and `/sys` with ENOTCONN, those that already wait included, and
//! answers each call on the endpoint with ENOSYS, as the program would be
//! answered without linuxd.

use std::os::fd::OwnedFd;
use std::sync::mpsc;

use radix_abi::syscalls;

use crate::sys::{self, SYS};

/// The info word of a reply with one word and no capabilities.
const ANSWER_INFO: u64 = 1 << 32;

/// The last descriptor of linuxd's connection once linuxd has ended, and
/// the thread that answers on its endpoint after it is given up.
///
/// The thread is started with it and waits, as a thread may take a slot of
/// its own: it is made before the slots kept for a purpose are taken.
pub struct Fallback {
    connection: Option<OwnedFd>,
    begin: Option<mpsc::Sender<u32>>,
}

impl Fallback {
    /// With `connection`, which linuxd is started with.
    pub fn new(connection: OwnedFd) -> Fallback {
        Fallback::answering(connection, refuse_calls)
    }

    /// With `refuse` to answer the calls on the endpoint in a slot.
    fn answering(connection: OwnedFd, refuse: impl FnOnce(u32) + Send + 'static) -> Fallback {
        let (begin, hear) = mpsc::channel();
        let started = std::thread::Builder::new().name("enosys".into()).spawn(move || {
            if let Ok(endpoint) = hear.recv() {
                refuse(endpoint);
            }
        });
        Fallback { connection: Some(connection), begin: started.is_ok().then_some(begin) }
    }

    /// Gives linuxd up: closes the connection, and answers the calls
    /// received on the endpoint in slot `endpoint` from here on.
    pub fn give_up(&mut self, endpoint: u32) {
        self.connection = None;
        if let Some(begin) = self.begin.take() {
            // The thread ends only after it has heard.
            let _ = begin.send(endpoint);
        }
    }
}

/// Receives each call on the endpoint in `slot` and answers it with
/// ENOSYS, until the endpoint is gone.
fn refuse_calls(slot: u32) {
    let mut owed = false;
    loop {
        let mut words = [0u64; 8];
        words[0] = (-i64::from(libc::ENOSYS)) as u64;
        let received = if owed {
            syscalls::reply_recv(&SYS, slot, ANSWER_INFO, words).map(drop)
        } else {
            syscalls::recv(&SYS, slot, 0).map(drop)
        };
        owed = received.is_ok();
        // An interrupted wait is waited again; any other failure is the
        // endpoint's end.
        if let Err(status) = received
            && sys::errno_of(status) != libc::EINTR
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use super::*;

    #[test]
    fn giving_linuxd_up_closes_its_connection_and_answers_its_endpoint() {
        let (held, mut kernels) = UnixStream::pair().unwrap();
        let (say, heard) = mpsc::channel();
        let mut fallback = Fallback::answering(held.into(), move |slot| say.send(slot).unwrap());
        // Until then the connection is open and nobody answers for linuxd.
        kernels.set_nonblocking(true).unwrap();
        assert_eq!(kernels.read(&mut [0]).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        assert!(heard.try_recv().is_err());
        fallback.give_up(63);
        assert_eq!(kernels.read(&mut [0]).unwrap(), 0);
        assert_eq!(heard.recv_timeout(Duration::from_secs(10)).unwrap(), 63);
    }
}
