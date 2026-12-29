// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The server of a person's `/phones`: it is given their phones and cameras
//! by authd(8), puts each in the folder, and answers their programs what no
//! file operation says ([`file_work::phones`]).
//!
//! Each phone has a thread that waits for what it tells: that it was
//! unlocked, a storage that came or went, its end. It polls only a phone
//! that shows nothing, as not each tells when it is unlocked.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use file_work::phones::{self as words, Ask, Say};
use file_work::said::Why;
use file_work::served::{Folder, Told};
use file_work::{join, lines};
use folder_server::{PlaceId, Tree, Who, next_connection};
use sysapi::memory::MemoryFile;
use sysapi::poll::{PollFd, poll};
use sysapi::{fd, net};

use crate::phone::{Kind, Phone};
use crate::pipe::Device;
use crate::served::{Served, Shared, Used};
use crate::session::Error;
use crate::turns::Turns;
use crate::{names, photos, report};

/// How often a phone that shows nothing is asked whether it does now, and
/// how long apart at most one is that hangs: it answers nothing, and the
/// computer's other devices may wait while it is asked.
const LOOK: Duration = Duration::from_secs(2);
const LOOK_AT_HANGING: Duration = Duration::from_mins(1);
/// How often one that is to be let go of is looked at.
const LET_GO: Duration = Duration::from_secs(1);
/// How often a phone that does not answer at first is tried, and how long
/// apart: some need a moment after they were plugged in.
const TRIES: u32 = 5;
const BETWEEN_TRIES: Duration = Duration::from_secs(1);
/// How long nobody has to have asked anything before the server ends.
const IDLE: Duration = Duration::from_mins(10);
/// How long phones have to end in once the person's last session did.
const END: Duration = Duration::from_secs(8);

/// The server.
#[derive(Clone)]
pub struct Server {
    tree: Tree,
    owner: Who,
    state: Arc<(Mutex<State>, Condvar)>,
}

#[derive(Default)]
struct State {
    /// The phones, by the numbers of their devices.
    held: BTreeMap<u32, Held>,
    /// What wakes those who follow which phones there are, and those who
    /// keep each of them.
    followers: BTreeMap<u64, OwnedFd>,
    /// How many connections there are.
    connections: usize,
    last: u64,
}

/// A phone that is plugged in.
struct Held {
    said: words::Phone,
    /// None until it answered.
    shared: Option<Shared<Device>>,
    /// Whether it is to go once nobody works on it.
    lets_go: bool,
    /// Whether it is to go now.
    goes: bool,
    wake: OwnedFd,
}

impl Server {
    /// One that serves `owner` with `tree`.
    #[must_use]
    pub fn new(tree: Tree, owner: Who) -> Server {
        Server { tree, owner, state: Arc::default() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells all who follow that something changed.
    fn changed(&self, state: &State) {
        state.followers.values().for_each(wake);
        self.state.1.notify_all();
    }

    /// Does what authd says on `link`, until it says that this is over or is
    /// gone.
    pub fn listen_to_authd(&self, link: &UnixStream) {
        let (mut line, mut fds) = (Vec::new(), Vec::new());
        let mut buffer = [0; 4096];
        loop {
            match net::receive_with_fds(link, &mut buffer, &mut fds, 16) {
                Ok(0) => return,
                Ok(count) => line.extend_from_slice(&buffer[..count]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return report(&format!("cannot hear authd: {error}")),
            }
            while let Some(end) = line.iter().position(|&byte| byte == b'\n') {
                let said: Vec<u8> = line.drain(..=end).collect();
                match lines::read::<Told>(&mut said.as_slice()) {
                    Ok(Some(Told::Phone(number))) if !fds.is_empty() => {
                        self.take(number, File::from(fds.remove(0)));
                    }
                    Ok(Some(Told::LetGo(number))) => {
                        if let Some(held) = self.state().held.get_mut(&number) {
                            held.lets_go = true;
                            wake(&held.wake);
                        }
                    }
                    Ok(Some(Told::End)) => return,
                    // What a later authd may say.
                    _ => {}
                }
            }
        }
    }

    /// Takes the phone whose device `file` is, until it goes.
    fn take(&self, number: u32, file: File) {
        let (read, write) = match waker() {
            Ok(ends) => ends,
            Err(error) => return report(&format!("cannot take a phone: {error}")),
        };
        let said = words::Phone {
            path: String::new(),
            name: String::new(),
            kind: words::Kind::Phone,
            known_by: String::new(),
            is_open: false,
        };
        let held = Held { said, shared: None, lets_go: false, goes: false, wake: write };
        self.state().held.insert(number, held);
        let server = self.clone();
        thread::spawn(move || {
            if let Err(error) = server.keep(number, file, &read) {
                report(&format!("a phone or camera is not shown: {error}"));
            }
            let mut state = server.state();
            state.held.remove(&number);
            server.changed(&state);
        });
    }

    /// Keeps the phone `number` until it is unplugged or let go of.
    fn keep(&self, number: u32, file: File, wakes: &OwnedFd) -> io::Result<()> {
        // It is polled while others transfer.
        let polled = file.try_clone()?;
        let Some(phone) = first_answer(&file)? else { return Ok(()) };
        drop(file);
        let is_apples = phone.is_apples();
        let kind = match phone.kind() {
            Kind::Phone if is_apples => words::Kind::Iphone,
            Kind::Phone => words::Kind::Phone,
            Kind::Camera => words::Kind::Camera,
            Kind::Player => words::Kind::Player,
        };
        let (name, serial) = (phone.name().to_owned(), phone.serial().to_owned());
        let shared: Shared<Device> = Arc::new(Turns::new(Used::new(phone)));
        let place = {
            let mut state = self.state();
            let is_taken = |name: &str| state.held.values().any(|held| held.said.name == name);
            let name = names::free(name, is_taken);
            let known_by = if serial.is_empty() { name.clone() } else { serial };
            let served = Box::new(Served::new(shared.clone(), self.owner));
            let place = self.tree.put(&[&name], served);
            let Some(held) = state.held.get_mut(&number) else { return Ok(()) };
            let path = join(&Folder::Phones.path(), &name);
            held.said = words::Phone { path, name, kind, known_by, is_open: false };
            held.shared = Some(shared.clone());
            self.changed(&state);
            place
        };
        let done = self.follow(number, &shared, &polled, wakes);
        if let Some(place) = place {
            self.leave(place, &shared);
        }
        done
    }

    /// Takes the phone out of the folder, and waits until it was told.
    fn leave(&self, place: PlaceId, shared: &Shared<Device>) {
        self.tree.take_away(place);
        shared.take().phone.close();
    }

    /// Follows what the phone `number` tells, until it is to go.
    fn follow(
        &self,
        number: u32,
        shared: &Shared<Device>,
        polled: &File,
        wakes: &OwnedFd,
    ) -> io::Result<()> {
        let mut look = LOOK;
        loop {
            let mut used = shared.take();
            let followed = used.phone.follow().and_then(|()| used.phone.look_again());
            // It may answer the next time.
            look = match followed {
                Err(Error::Unplugged) => return Ok(()),
                Err(Error::TimedOut) => (2 * look).min(LOOK_AT_HANGING),
                _ => LOOK,
            };
            let is_open = !used.phone.storages().is_empty();
            let is_at_work = used.is_at_work();
            drop(used);
            let time = {
                let mut state = self.state();
                let Some(held) = state.held.get_mut(&number) else { return Ok(()) };
                if held.goes || held.lets_go && !is_at_work {
                    return Ok(());
                }
                let lets_go = held.lets_go;
                if held.said.is_open != is_open {
                    held.said.is_open = is_open;
                    self.changed(&state);
                }
                if lets_go { Some(LET_GO) } else { (!is_open).then_some(look) }
            };
            let mut fds = [
                PollFd::new(polled.as_fd(), libc::POLLIN),
                PollFd::new(wakes.as_fd(), libc::POLLIN),
            ];
            match poll(&mut fds, time) {
                Err(error) if error.kind() != io::ErrorKind::Interrupted => return Err(error),
                _ => {}
            }
            if fds[1].revents() != 0 {
                drained(wakes);
            }
        }
    }

    /// Answers those who connect to `listener`.
    ///
    /// # Errors
    ///
    /// When `listener` cannot be waited at.
    pub fn answer(&self, listener: &UnixListener) -> io::Result<()> {
        listener.set_nonblocking(false)?;
        loop {
            let stream = next_connection(listener, crate::report);
            self.state().connections += 1;
            let server = self.clone();
            thread::spawn(move || {
                // Whoever asked is gone, or never spoke these words.
                let _ = server.converse(&stream);
                drop(stream);
                server.state().connections -= 1;
                server.state.1.notify_all();
            });
        }
    }

    fn converse(&self, stream: &UnixStream) -> io::Result<()> {
        let mut to = stream;
        let mut from = BufReader::new(stream);
        while let Some(ask) = lines::read::<Ask>(&mut from)? {
            match ask {
                Ask::Phones => return self.tell_of_phones(stream),
                Ask::Photos(path) => {
                    let said = match self.shared(&path) {
                        Some(shared) => tell_of_photos(&shared, &path, to)?,
                        None => Say::Refused(Why::Missing),
                    };
                    lines::write(&mut to, &said)?;
                }
                Ask::Small(path) => match self.small(&path) {
                    Ok((said, file)) => {
                        let mut line = Vec::new();
                        lines::write(&mut line, &said)?;
                        net::send_with_fds(stream, &line, &[file.as_fd()])?;
                    }
                    Err(why) => lines::write(&mut to, &Say::Refused(why))?,
                },
                Ask::Disconnect(path) => {
                    let said = match self.disconnect(&path) {
                        Ok(()) => Say::Done,
                        Err(why) => Say::Refused(why),
                    };
                    lines::write(&mut to, &said)?;
                }
            }
        }
        Ok(())
    }

    /// The phone whose folder `path` is, or is in.
    fn shared(&self, path: &str) -> Option<Shared<Device>> {
        let state = self.state();
        let is_it = |held: &&Held| held.shared.is_some() && file_work::is_in(path, &held.said.path);
        state.held.values().find(is_it)?.shared.clone()
    }

    /// Tells of the phones there are on `stream`, now and after every
    /// change, until it ends.
    fn tell_of_phones(&self, mut stream: &UnixStream) -> io::Result<()> {
        let (read, write) = waker()?;
        let number = {
            let mut state = self.state();
            state.last += 1;
            let number = state.last;
            state.followers.insert(number, write);
            number
        };
        let mut before = None;
        let told = loop {
            let phones: Vec<words::Phone> = {
                let state = self.state();
                let answered = state.held.values().filter(|held| held.shared.is_some());
                answered.map(|held| held.said.clone()).collect()
            };
            if before.as_ref() != Some(&phones) {
                if let Err(error) = lines::write(&mut stream, &Say::Phones(phones.clone())) {
                    break Err(error);
                }
                before = Some(phones);
            }
            let mut fds = [
                PollFd::new(stream.as_fd(), libc::POLLIN),
                PollFd::new(read.as_fd(), libc::POLLIN),
            ];
            match poll(&mut fds, None) {
                Err(error) if error.kind() != io::ErrorKind::Interrupted => break Err(error),
                _ => {}
            }
            // Its end, or something that belongs on another connection.
            if fds[0].revents() != 0 {
                break Ok(());
            }
            drained(&read);
        };
        self.state().followers.remove(&number);
        told
    }

    /// The phone's small picture of the photo at `path`.
    fn small(&self, path: &str) -> Result<(Say, OwnedFd), Why> {
        let shared = self.shared(path).ok_or(Why::Missing)?;
        let bytes = {
            let mut used = shared.take();
            let parts: Vec<&str> = path.split('/').skip(3).collect();
            let found = photos::find(&mut used.phone, &parts).map_err(why)?;
            used.phone.thumb(found.ok_or(Why::Missing)?).map_err(why)?
        };
        let other = |error: io::Error| Why::Other(error.to_string());
        let length = u32::try_from(bytes.len()).map_err(|_| Why::TooLarge)?;
        let file = MemoryFile::new().map_err(other)?;
        let (mut mapping, file) = file.seal_and_give(bytes.len()).map_err(other)?;
        mapping.bytes_mut().copy_from_slice(&bytes);
        Ok((Say::Small(length), file))
    }

    /// Lets go of the phone whose folder is `path`.
    fn disconnect(&self, path: &str) -> Result<(), Why> {
        let shared = self.shared(path).ok_or(Why::Missing)?;
        if shared.take().is_at_work() {
            return Err(Why::InUse);
        }
        let mut state = self.state();
        let held = state.held.values_mut().find(|held| held.said.path == path);
        let held = held.ok_or(Why::Missing)?;
        held.goes = true;
        wake(&held.wake);
        // It is gone once its thread has let go of it.
        while state.held.values().any(|held| held.said.path == path && held.goes) {
            state = self.state.1.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        Ok(())
    }

    /// Waits until there is nothing to serve and nobody has asked anything
    /// for a while.
    pub fn wait_idle(&self) {
        let mut state = self.state();
        loop {
            if !state.held.is_empty() || state.connections > 0 {
                state = self.state.1.wait(state).unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            let left = IDLE.saturating_sub(self.tree.idle());
            if left.is_zero() {
                return;
            }
            let waited = self.state.1.wait_timeout(state, left);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Has every phone end.
    pub fn end(&self) {
        self.tree.end(END);
    }
}

/// The phone whose device `file` is, once it answers. None if it was
/// unplugged before.
fn first_answer(file: &File) -> io::Result<Option<Phone<Device>>> {
    let mut last = Error::Broken;
    for tried in 0..TRIES {
        if tried > 0 {
            thread::sleep(BETWEEN_TRIES);
        }
        match Phone::new(Device::new(file.try_clone()?)?) {
            Ok(phone) => return Ok(Some(phone)),
            Err(Error::Unplugged) => return Ok(None),
            Err(error) => last = error,
        }
    }
    Err(io::Error::other(format!("it does not answer as one should: {last:?}")))
}

/// Tells of the photos on the phone at `path`; the last line to say.
fn tell_of_photos(shared: &Shared<Device>, path: &str, to: &UnixStream) -> io::Result<Say> {
    let mut to = to;
    let mut told = Ok(());
    let looked = photos::each(shared, path, |photos| {
        told = lines::write(&mut to, &Say::Photos(photos));
        told.is_ok()
    });
    told?;
    Ok(match looked {
        Ok(0) => Say::Done,
        Ok(left_out) => Say::AllBut(left_out as u64),
        Err(error) => Say::Refused(why(error)),
    })
}

/// What `error` means to a person.
fn why(error: Error) -> Why {
    match error {
        Error::Said(crate::ptp::response::ACCESS_DENIED) => Why::Denied,
        Error::Said(crate::ptp::response::INVALID_OBJECT_HANDLE) => Why::Missing,
        Error::Unplugged => Why::DriveGone,
        Error::Said(_) | Error::TimedOut | Error::Broken | Error::NotEmpty => Why::Unreadable,
    }
}

/// A pipe that wakes whoever polls its first end.
fn waker() -> io::Result<(OwnedFd, OwnedFd)> {
    let (read, write) = fd::pipe()?;
    fd::set_nonblocking(&read, true)?;
    fd::set_nonblocking(&write, true)?;
    Ok((read, write))
}

fn wake(end: &OwnedFd) {
    // A full pipe wakes as well.
    let _ = fd::write(end, &[0]);
}

fn drained(end: &OwnedFd) {
    let mut bytes = [0; 64];
    while fd::read(end, &mut bytes).is_ok_and(|count| count == bytes.len()) {}
}
