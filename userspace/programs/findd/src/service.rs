// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The service: the programs that connect, and what the person wants in
//! the index, as files.json(5) says it.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use accounts::guest;
use settings_file::Watched;
use settings_file::files::Files;
use sysapi::poll::{PollFd, poll_until};
use sysapi::{net, time};

use crate::bell::{Tells, line};
use crate::desk;
use crate::keeper::{Keeper, Times, Word};
use crate::power::{Places, Power};
use crate::report::report;
use crate::rules::Rules;
use crate::shared::Shared;

/// How many programs are served at once at the most.
const PROGRAMS_MOST: usize = 64;

/// How long after the last question the names stay in memory.
const SHELF_STAYS: Duration = Duration::from_mins(1);

/// What the service is started with.
pub struct Given {
    /// The number of the person whose files are found.
    pub uid: u32,
    /// Their home.
    pub home: String,
    /// The settings of files: the system's, and the person's own.
    pub settings: (PathBuf, PathBuf),
    /// Where the machine says what power it has.
    pub power: Places,
    /// How long things wait.
    pub times: Times,
}

impl Given {
    /// What the person wants in the index.
    #[must_use]
    pub fn rules(&self) -> Rules {
        // What is wrong in the files the programs that show them say.
        let (files, _) = Files::read(&self.settings.0, Some(&self.settings.1));
        Rules {
            // Nothing of a guest stays, so there is nothing to keep.
            on: files.search.files && !guest::BLOCK.contains(&self.uid),
            home: self.home.clone(),
            also: files.search.add,
            without: files.search.skip,
            made: files.search.built,
            inside: files.search.inside,
            on_battery: files.search.battery,
        }
    }
}

/// Takes the socket to serve, which docd(8) sends over `from`.
///
/// # Errors
///
/// When none comes.
pub fn socket(from: &UnixStream) -> io::Result<UnixListener> {
    let mut given: Vec<OwnedFd> = Vec::new();
    net::receive_with_fds(from, &mut [0; 16], &mut given, 1)?;
    let socket = given.pop().ok_or_else(|| io::Error::other("no socket was given"))?;
    let socket = UnixListener::from(socket);
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// Serves `socket` with the index of `shared` until the other end of
/// `starter`, docd's, is closed.
///
/// # Errors
///
/// When it cannot be begun, or waiting fails.
pub fn serve(
    socket: &UnixListener,
    starter: &UnixStream,
    given: &Given,
    shared: &Arc<Shared>,
) -> io::Result<()> {
    let (tells, told) = line()?;
    let keeper = Keeper::new(shared.clone(), told, Power::new(given.power.clone()), given.times);
    let keeps = std::thread::Builder::new().name("keeper".into()).spawn(|| {
        // With its keeper gone the index would stay as it is for good. docd
        // starts findd again when it ends.
        if catch_unwind(AssertUnwindSafe(|| keeper.run())).is_err() {
            std::process::exit(1);
        }
    })?;
    let served = attend(socket, starter, given, shared, &tells);
    // Programs may still be connected, which end with this process. What was
    // changed is written down before.
    tells.tell(Word::End);
    let _ = keeps.join();
    served
}

fn attend(
    socket: &UnixListener,
    starter: &UnixStream,
    given: &Given,
    shared: &Arc<Shared>,
    tells: &Tells<Word>,
) -> io::Result<()> {
    let paths = [given.settings.0.as_path(), given.settings.1.as_path()];
    let mut settings = Watched::new(paths, []);
    let mut rules = given.rules();
    if *shared.rules() != rules {
        tells.tell(Word::Rules(rules.clone()));
    }
    let programs = Arc::new(AtomicUsize::new(0));
    loop {
        let drops = shared
            .has_shelf()
            .then(|| shared.asked().map_or_else(Instant::now, |asked| asked + SHELF_STAYS));
        if drops.is_some_and(|drops| drops <= Instant::now()) {
            shared.drop_shelf();
            continue;
        }
        let looks = settings.due().map(|due| {
            Instant::now() + Duration::from_nanos(due.saturating_sub(time::monotonic_ns()))
        });
        let (connects, ends) = {
            let mut fds = [
                PollFd::new(socket.as_fd(), libc::POLLIN),
                PollFd::new(starter.as_fd(), libc::POLLIN),
                PollFd::optional(settings.waited_on(), libc::POLLIN),
            ];
            poll_until(&mut fds, [drops, looks].into_iter().flatten().min())?;
            (fds[0].revents() != 0, fds[1].revents() != 0)
        };
        if ends {
            return Ok(());
        }
        if connects {
            connected(socket, given.uid, shared, tells, &programs);
        }
        if !settings.changed(time::monotonic_ns()).is_empty() {
            let now = given.rules();
            if now != rules {
                tells.tell(Word::Rules(now.clone()));
                rules = now;
            }
        }
    }
}

/// Takes one program that connects.
fn connected(
    socket: &UnixListener,
    uid: u32,
    shared: &Arc<Shared>,
    tells: &Tells<Word>,
    programs: &Arc<AtomicUsize>,
) {
    let stream = match socket.accept() {
        Ok((stream, _)) => stream,
        // It is gone again.
        Err(why) if why.kind() == io::ErrorKind::WouldBlock => return,
        Err(why) => {
            // With no descriptor left it would be asked again at once.
            std::thread::sleep(Duration::from_millis(100));
            return report(&format!("a program could not connect: {why}"));
        }
    };
    let is_theirs = net::peer_user(&stream).is_ok_and(|user| user == uid);
    if !is_theirs || programs.load(Ordering::Relaxed) >= PROGRAMS_MOST {
        return;
    }
    let begun = stream
        .set_nonblocking(false)
        .and_then(|()| tells.another())
        .and_then(|tells| desk::serve(stream, shared.clone(), tells, Counted::new(programs)));
    if let Err(why) = begun {
        report(&format!("a program could not be served: {why}"));
    }
}

/// One of the programs that are served, as long as this is there.
pub struct Counted(Arc<AtomicUsize>);

impl Counted {
    fn new(programs: &Arc<AtomicUsize>) -> Counted {
        programs.fetch_add(1, Ordering::Relaxed);
        Counted(programs.clone())
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Where the index of the person `uid` is.
#[must_use]
pub fn place(uid: u32) -> PathBuf {
    Path::new("/system/state/files").join(uid.to_string()).join("index")
}
