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
//! none of them but the socket and its own end of the last. Its `LANGUAGE`
//! is the person's languages, in which it names apps and their actions.
//!
//! A service that ended is started again for the next client that waits,
//! a few times in a minute at the most ([`Starts`]).
//!
//! It ends with the desktop, as its connection to it does
//! ([`Clients::hang_up`](crate::clients::Clients::hang_up)): it writes what
//! changed of what it keeps of the person then, for which it has
//! [`ENDS_WITHIN`].

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use crate::handed::Handed;
use crate::log;
use crate::starts::Starts;

/// Where the service is.
pub const PROGRAM: &str = "/system/commands/actionsd";

/// How long the service has to end once the desktop's connection to it did:
/// many times what it takes to write its files, and less than the session's
/// keeper waits for the window server.
const ENDS_WITHIN: Duration = Duration::from_secs(1);

/// How often it is looked at until then.
const LOOKS_EVERY: Duration = Duration::from_millis(5);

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
    /// started, for a person who reads `languages`, the most wanted first.
    /// Returns windowd's end of its connection.
    pub fn answered(
        &mut self,
        needs: Option<[OwnedFd; 2]>,
        languages: &[String],
    ) -> Option<UnixStream> {
        if !std::mem::take(&mut self.asked) {
            return None;
        }
        let started = match needs {
            Some(needs) => self.start(needs, languages),
            None => Err(io::Error::other("the system gave nothing to start it with")),
        };
        if let Err(why) = &started
            && self.starts.is_first()
        {
            log::say(&format!("the service for AI clients could not be started: {why}"));
        }
        started.ok()
    }

    fn start(&mut self, needs: [OwnedFd; 2], languages: &[String]) -> io::Result<UnixStream> {
        let (ours, theirs) = UnixStream::pair()?;
        let mut handed = Handed::default();
        let [store, apps] = needs;
        for end in [self.clients.try_clone()?, store, apps, theirs.into()] {
            handed.give(end)?;
        }
        let mut service = Command::new(&self.program);
        service.arg(handed.argument()).env("LANGUAGE", languages.join(":"));
        self.running = Some(service.spawn()?);
        Ok(ours)
    }

    /// Waits for a service that ended.
    pub fn look_after(&mut self) {
        let Some(running) = &mut self.running else { return };
        let ended = match running.try_wait() {
            Ok(None) => return,
            Ok(Some(status)) => status.to_string(),
            Err(why) => why.to_string(),
        };
        log::say(&format!("the service for AI clients ended: {ended}"));
        self.running = None;
    }

    /// Waits for the service to end with the desktop, whose connection to it
    /// ended, and kills one that does not within [`ENDS_WITHIN`].
    pub fn end(&mut self) {
        let Some(mut running) = self.running.take() else { return };
        let until = Instant::now() + ENDS_WITHIN;
        while matches!(running.try_wait(), Ok(None)) {
            if Instant::now() >= until {
                log::say("the service for AI clients did not end, and is killed");
                // One that ended just then has nothing to be told.
                let _ = running.kill();
                let _ = running.wait();
                return;
            }
            thread::sleep(LOOKS_EVERY);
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

    /// The person's languages in the tests.
    fn languages() -> [String; 2] {
        ["de-AT".into(), "en-US".into()]
    }

    #[test]
    fn a_client_that_waits_has_the_service_started_with_its_four_descriptors() {
        let script = r#"IFS=, read -r clients store apps desktop rest <<< "$1"
            [ -S /proc/self/fd/$clients ] && [ -z "$rest" ] && [ "$LANGUAGE" = de-AT:en-US ] || exit 1
            printf store >&"$store"; printf apps >&"$apps"; printf desktop >&"$desktop""#;
        let mut rig = rig("start", script);
        let service = &mut rig.service;
        assert!(service.waited_on(1).is_some());
        service.ask(1);
        assert!(service.waited_on(1).is_none());
        let ([mut store, mut apps], given) = needs();
        let mut desktop = service.answered(Some(given), &languages()).unwrap();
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
            assert!(service.answered(None, &languages()).is_none());
        }
        assert!(service.waited_on(4).is_none());
        assert_eq!(service.due(), Some(1 + MINUTE_NS));
        // An answer nobody waits for starts nothing, and neither does one
        // that sessiond took with it.
        assert!(service.answered(Some(needs().1), &languages()).is_none());
        service.ask(1 + MINUTE_NS);
        service.unlinked();
        assert!(service.answered(Some(needs().1), &languages()).is_none());
        assert!(service.running.is_none());
    }

    #[test]
    fn the_service_keeps_what_changed_and_ends_with_the_desktop() {
        let script = r#"IFS=, read -r clients store apps desktop <<< "$1"
            cat <&"$desktop" > /dev/null; sleep 0.1; printf kept >&"$store""#;
        let mut rig = rig("end", script);
        let service = &mut rig.service;
        service.ask(1);
        let ([mut store, _apps], given) = needs();
        // The desktop's end of the connection goes.
        drop(service.answered(Some(given), &languages()).unwrap());
        service.end();
        let mut said = String::new();
        store.read_to_string(&mut said).unwrap();
        assert_eq!(said, "kept");
        assert!(service.running.is_none());
    }

    #[test]
    fn a_service_that_does_not_end_with_the_desktop_is_killed() {
        let mut rig = rig("killed", "exec sleep 600");
        let service = &mut rig.service;
        service.ask(1);
        let (_ends, given) = needs();
        drop(service.answered(Some(given), &languages()).unwrap());
        let process = service.running.as_ref().unwrap().id();
        let start = Instant::now();
        service.end();
        assert!(start.elapsed() >= ENDS_WITHIN);
        assert!(sysapi::process::kill(process.cast_signed(), 0).is_err());
    }
}
