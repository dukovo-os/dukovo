// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The process of actionsd(8), the service that answers the person's AI
//! clients in a screen session (ADR 1048).
//!
//! authd bound the socket its clients connect to, `actions-0`, beside the
//! desktop's own, and the session's keeper hands it to each window server.
//! Nothing runs until a client connects: windowd then asks sessiond for
//! what the service needs of the system, which authd gives, and starts it
//! with four descriptors, whose numbers are its one argument: that socket,
//! the folder in which it keeps what it knows of the person, its connection
//! to bundled(8), and its connection to the desktop, the one connection
//! `dukovo_consent_v1` is offered on. Once it has started, windowd holds
//! none of them but the socket and its own end of the last.
//!
//! A service that ended is started again for the next client that waits,
//! a few times in a minute at the most ([`Starts`]).

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command};

use crate::handed::Handed;
use crate::starts::Starts;

/// Where the service is.
pub const PROGRAM: &str = "/system/commands/actionsd";

/// The service's process, and the socket its clients wait at while none
/// runs.
#[derive(Debug)]
pub struct Service {
    program: PathBuf,
    clients: OwnedFd,
    /// Whether sessiond was asked for what it needs and has not answered.
    asked: bool,
    running: Option<Child>,
    starts: Starts,
}

impl Service {
    /// The service `program`, which does not run yet, of the clients that
    /// connect to `clients`.
    pub fn new(clients: OwnedFd, program: PathBuf) -> Service {
        Service { program, clients, asked: false, running: None, starts: Starts::default() }
    }

    /// The socket, to wait on for a client that has no service, while one
    /// may be started at `now_ns`.
    pub fn waited_on(&self, now_ns: u64) -> Option<BorrowedFd<'_>> {
        let may = self.running.is_none() && !self.asked && self.starts.may(now_ns);
        may.then(|| self.clients.as_fd())
    }

    /// When it may be started again, on the monotonic clock, if it was
    /// started too often.
    pub fn due(&self) -> Option<u64> {
        self.starts.due().filter(|_| self.running.is_none() && !self.asked)
    }

    /// A client waits at `now_ns`: sessiond is asked for what the service
    /// needs.
    pub fn ask(&mut self, now_ns: u64) {
        self.asked = true;
        self.starts.started(now_ns);
    }

    /// sessiond is gone, and answers nothing any more.
    pub fn unlinked(&mut self) {
        self.asked = false;
    }

    /// sessiond answered, with `needs` if authd gave it: the service is
    /// started. Returns windowd's end of its connection.
    pub fn answered(&mut self, needs: Option<[OwnedFd; 2]>) -> Option<UnixStream> {
        if !std::mem::take(&mut self.asked) {
            return None;
        }
        match self.start(needs?) {
            Ok(connection) => Some(connection),
            Err(why) => {
                if self.starts.is_first() {
                    eprintln!("desktop: the service for AI clients could not be started: {why}");
                }
                None
            }
        }
    }

    fn start(&mut self, needs: [OwnedFd; 2]) -> io::Result<UnixStream> {
        let (ours, theirs) = UnixStream::pair()?;
        let mut handed = Handed::default();
        let [store, apps] = needs;
        for end in [self.clients.try_clone()?, store, apps, theirs.into()] {
            handed.give(end)?;
        }
        self.running = Some(Command::new(&self.program).arg(handed.argument()).spawn()?);
        Ok(ours)
    }

    /// Waits for a service that ended.
    pub fn look_after(&mut self) {
        if let Some(running) = &mut self.running
            && !matches!(running.try_wait(), Ok(None))
        {
            eprintln!("desktop: the service for AI clients ended");
            self.running = None;
        }
    }

    /// Ends the service with the desktop.
    pub fn end(&mut self) {
        if let Some(mut running) = self.running.take() {
            // One that ended already has nothing to be told.
            let _ = running.kill();
            let _ = running.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::starts::MINUTE_NS;

    /// A service, a client that waits for it, and the folder of the test's
    /// own they are in, which goes with them.
    struct Rig {
        service: Service,
        _client: UnixStream,
        folder: PathBuf,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// A service whose program is a shell with the script `script`, in a
    /// folder for the test `name`.
    fn rig(name: &str, script: &str) -> Rig {
        let folder = std::env::temp_dir().join(format!("actions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("service");
        // Written by a shell, not the test: a descriptor of the test's own
        // that is open for writing is held for a moment by whatever another
        // test starts just then, and the file then does not run (ETXTBSY).
        // The script is bash's, which writes to descriptors past 9.
        let written = Command::new("/bin/sh")
            .args(["-c", "printf '#!/bin/bash\n%s\n' \"$1\" > \"$0\" && chmod 700 \"$0\""])
            .arg(&program)
            .arg(script)
            .status();
        assert!(written.unwrap().success());
        let socket = folder.join("actions-0");
        let listener = UnixListener::bind(&socket).unwrap();
        let client = UnixStream::connect(&socket).unwrap();
        Rig { service: Service::new(listener.into(), program), _client: client, folder }
    }

    /// Two ends that stand in for the service's folder and its connection
    /// to bundled, and the test's ends of them.
    fn needs() -> ([UnixStream; 2], [OwnedFd; 2]) {
        let [one, other] = [0; 2].map(|_| UnixStream::pair().unwrap());
        ([one.0, other.0], [one.1.into(), other.1.into()])
    }

    #[test]
    fn a_client_that_waits_has_the_service_started_with_its_four_descriptors() {
        let script = r#"IFS=, read -r clients store apps desktop rest <<< "$1"
            [ -S /proc/self/fd/$clients ] && [ -z "$rest" ] || exit 1
            printf store >&"$store"; printf apps >&"$apps"; printf desktop >&"$desktop""#;
        let mut rig = rig("start", script);
        let service = &mut rig.service;
        assert!(service.waited_on(1).is_some());
        service.ask(1);
        assert!(service.waited_on(1).is_none());
        let ([mut store, mut apps], given) = needs();
        let mut desktop = service.answered(Some(given)).unwrap();
        // Nothing of windowd's holds the service's ends: each read ends as
        // the service does.
        for (end, says) in [(&mut store, "store"), (&mut apps, "apps"), (&mut desktop, "desktop")] {
            let mut said = String::new();
            end.read_to_string(&mut said).unwrap();
            assert_eq!(said, says);
        }
        while service.running.is_some() {
            assert!(service.waited_on(2).is_none());
            service.look_after();
        }
        assert!(service.waited_on(2).is_some());
    }

    #[test]
    fn a_service_that_does_not_run_is_asked_for_three_times_in_a_minute() {
        let mut rig = rig("refused", "exit 0");
        let service = &mut rig.service;
        for now in 1..=3 {
            assert!(service.waited_on(now).is_some() && service.due().is_none());
            service.ask(now);
            assert!(service.answered(None).is_none());
        }
        assert!(service.waited_on(4).is_none());
        assert_eq!(service.due(), Some(1 + MINUTE_NS));
        // An answer nobody waits for starts nothing, and neither does one
        // that sessiond took with it.
        assert!(service.answered(Some(needs().1)).is_none());
        service.ask(1 + MINUTE_NS);
        service.unlinked();
        assert!(service.answered(Some(needs().1)).is_none());
        assert!(service.running.is_none());
    }

    #[test]
    fn the_service_ends_with_the_desktop() {
        let mut rig = rig("end", "exec sleep 600");
        let service = &mut rig.service;
        service.ask(1);
        let (_ends, given) = needs();
        assert!(service.answered(Some(given)).is_some());
        let process = service.running.as_ref().unwrap().id();
        service.end();
        assert!(sysapi::process::kill(process.cast_signed(), 0).is_err());
    }
}
