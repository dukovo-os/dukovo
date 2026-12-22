// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Starting apps (ADR 1098): every app that runs in its sandbox for a
//! person is started by authd, whether they type its command or their
//! desktop opens it.
//!
//! An app is known by who started it, never by the file that runs, as any
//! program of a person's can run any file, with an environment that has it
//! load what they like. So no program of theirs makes an app's runner:
//! `bundle run` asks authd (`run-app`), which starts the runner as the
//! person, from the system's own files, in a view it builds itself
//! ([`signin::start_runner`]). authd opens a connection to bundled for
//! each run, says on it as root whose app it is and how it was started,
//! and gives it to the runner; bundled takes the word of that connection
//! for what the runner does next, and tells the service that serves AI
//! clients which processes are apps.
//!
//! authd keeps nothing of a run. The program that asked holds one end of
//! a link to the runner, on which it says what to run and hears how it
//! ended (`bundles::started`), so apps outlive authd's end, and as many
//! run as their person's limits let.
//!
//! An app shows its windows on the desktop of the login session it was
//! asked for in, whatever socket the asker names: a person's program that
//! passed for their desktop would see what the app draws, and type in it.

use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use accounts::User;
use accounts::request::Answer;
use radix_abi::process::LoginKind;

use super::{Authd, Files, Peer, ai_store, guest, screens};
use crate::bundles::protocol::{self, Started};
use crate::signin::{self, Runner, Shows};
use crate::{elevate, proc, util};

/// What a program outside a person's desktop is told when it names one.
const NOT_YOUR_DESKTOP: &str = "it was not started on a desktop you are signed in to";

impl Authd {
    /// `run-app`: runs the app `id` for `peer`, client `i`, with the
    /// descriptors it sent: the app's three, and its runner's end of the
    /// link. The answer is the runner's process number.
    pub(super) fn run_app(
        &mut self,
        i: usize,
        files: &Files,
        id: &str,
        display: &[u8],
        peer: Peer,
    ) -> Answer {
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        let Ok([input, output, error, link]) = <[OwnedFd; 4]>::try_from(descriptors) else {
            return refused("a run-app request comes with the app's three descriptors and a link");
        };
        let user = files.users.entries().find(|user| user.uid == peer.user).cloned();
        let Some(user) = user.filter(|user| user.is_person() || files.is_guest(user)) else {
            return refused("authd starts apps for people alone");
        };
        // In a help screen, in its domain, which the session's end stops
        // (ADR 0540).
        let help = match self.help_domain(peer) {
            Ok(domain) => domain,
            Err(why) => return Answer::Refused(why),
        };
        let shows = match self.shows(peer, display) {
            Ok(shows) if help.is_none() => shows,
            Ok(_) => Shows::Nowhere,
            Err(why) => return Answer::Refused(why),
        };
        let domain = help.or_else(|| self.people.of(&user));
        let app = App {
            id,
            started: Started::Asked,
            descriptors: [&input, &output, &error],
            link: Some(&link),
            shows,
            quiet: false,
            beside: Some(peer.process),
            login: peer.login,
            domain,
        };
        match self.start_app(files, &user, app) {
            Ok(process) => Answer::Done(process.to_string()),
            Err(why) => Answer::Refused(why),
        }
    }

    /// `screen-app`: the desktop of screen session `number` starts the app
    /// `id` in it, as [`Authd::screen_terminal`] starts a terminal.
    pub(super) fn screen_app(
        &mut self,
        files: &Files,
        number: u64,
        id: &str,
        quiet: bool,
        peer: Peer,
    ) -> Answer {
        let user = match self.running_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        let null = match std::fs::File::open("/devices/null") {
            Ok(null) => OwnedFd::from(null),
            Err(err) => return screens::failed(&format!("cannot open /devices/null: {err}")),
        };
        let domain = self.people.of(&user);
        let app = App {
            id,
            started: Started::Launched,
            descriptors: [&null; 3],
            link: None,
            shows: Shows::At(signin::wayland_display(number)),
            quiet,
            beside: None,
            login: number,
            domain,
        };
        match self.start_app(files, &user, app) {
            Ok(process) => {
                audit!("{} started {id} in screen session {number}: process {process}", user.name);
                Answer::Done(process.to_string())
            }
            Err(why) => screens::failed(&why),
        }
    }

    /// Starts `app`'s runner as `user`: its process number.
    fn start_app(&self, files: &Files, user: &User, app: App<'_>) -> Result<u64, String> {
        manifest::bundle::check_full_id(app.id).map_err(|why| format!("{:?}: {why}", app.id))?;
        let names = self.names.ok_or("authd holds no names capability to start apps with")?;
        let proof = proof(app.id, user.uid, app.started)?;
        let groups = guest::other_groups(files, user);
        let runner = Runner {
            id: app.id,
            descriptors: app.descriptors.map(AsFd::as_fd),
            link: app.link.map(AsFd::as_fd),
            proof: proof.as_fd(),
            shows: app.shows,
            quiet: app.quiet,
            beside: app.beside,
            login: app.login,
            domain: app.domain,
        };
        signin::start_runner(names, user, &groups, &runner)
    }

    /// Where an app that `peer` asks for shows its windows, when `peer`
    /// says it is on the desktop that listens at `asked`, a path, empty for
    /// none: on that of its own login session, and elsewhere on any the
    /// person is signed in to. A console's session has no desktop but the
    /// one its person starts there with desktop(1), which is theirs to
    /// name.
    ///
    /// # Errors
    ///
    /// Why the app is not started, when `peer` runs on one desktop and
    /// names another.
    fn shows(&self, peer: Peer, asked: &[u8]) -> Result<Shows, String> {
        if asked.is_empty() {
            return Ok(Shows::Nowhere);
        }
        let asked = String::from_utf8_lossy(asked).into_owned();
        if let Some(number) = self.screens.open_number(peer.login) {
            let own = signin::wayland_display(number);
            if asked == own {
                return Ok(Shows::At(own));
            }
            return Err(format!(
                "an app shows its windows on the desktop you signed in to, not on {}: unset \
                 WAYLAND_DISPLAY to run it with none",
                accounts::shown(&asked)
            ));
        }
        if self.screens.numbers_of(peer.user).any(|number| signin::wayland_display(number) == asked)
        {
            return Ok(Shows::At(asked));
        }
        let kind = proc::process(peer.process).ok().and_then(|process| process.login_kind);
        if kind == Some(LoginKind::Console)
            && elevate::display(asked.as_bytes(), peer.user).is_some()
        {
            return Ok(Shows::At(asked));
        }
        Ok(Shows::Refused(NOT_YOUR_DESKTOP.into()))
    }
}

impl Authd {
    /// `screen-ai-service`: what actionsd(8) needs in screen session
    /// `number`, whose window server starts it: with the answer to client
    /// `i` go the folder in which it keeps what it knows of the person,
    /// and a connection to bundled that speaks for their account. It is a
    /// connection for this start alone, so that no answer to an actionsd
    /// that ended reaches the next, and one that lost bundled starts again
    /// with another.
    pub(super) fn screen_ai_service(
        &mut self,
        i: usize,
        files: &Files,
        number: u64,
        peer: Peer,
    ) -> Answer {
        let user = match self.running_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        let line = protocol::Request::Account { uid: user.uid }.line();
        match ai_store::open(&user).and_then(|store| Ok([store, tell_bundled(&line)?])) {
            Ok(descriptors) => {
                self.clients[i].answer_fds = descriptors.into();
                Answer::Done(String::new())
            }
            Err(why) => screens::failed(&why),
        }
    }
}

/// An app to start.
struct App<'a> {
    id: &'a str,
    started: Started,
    descriptors: [&'a OwnedFd; 3],
    link: Option<&'a OwnedFd>,
    shows: Shows,
    quiet: bool,
    beside: Option<u64>,
    login: u64,
    domain: Option<u32>,
}

/// A connection to bundled that says, as root, that the app `id` runs for
/// the account `uid`, and how it was `started`.
fn proof(id: &str, uid: u32, started: Started) -> Result<OwnedFd, String> {
    tell_bundled(&protocol::Request::Started { id: id.into(), uid, how: started }.line())
}

/// A connection to bundled that has said `line`, as root. It never waits:
/// bundled may be busy, and authd is not to stop for it. The line is far
/// shorter than what a new connection takes at once.
fn tell_bundled(line: &str) -> Result<OwnedFd, String> {
    let failed = |err: std::io::Error| {
        format!("bundled, which keeps the apps, does not answer: {}", util::strip_os_error(&err))
    };
    let mut stream = sysapi::net::connect_now(Path::new(protocol::SOCKET)).map_err(failed)?;
    stream.write_all(line.as_bytes()).map_err(failed)?;
    Ok(stream.into())
}

fn refused(why: &str) -> Answer {
    Answer::Refused(why.into())
}
