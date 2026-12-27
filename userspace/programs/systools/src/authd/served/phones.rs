// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The phones and cameras on USB, which authd gives to the person at the
//! screen: the server of their `/phones` gets the device, open, and is the
//! one program that has it (radix-image(4), ADR 1232).
//!
//! A phone stays with whoever it was given to until it is unplugged, they
//! sign out, or another person is at the screen. Then it is asked back, and
//! comes once no work on its files goes on. While the screen is locked it
//! stays where it is, and one that is plugged in then waits.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};

use file_work::lines;
use file_work::served::{Folder, Told};
use sysapi::net;

use super::Server;
use crate::at_screen::AtScreen;
use crate::authd::Authd;
use crate::device_changes::DeviceChanges;
use crate::util;

/// The folder of the devices, and what the names of phones and cameras in
/// it begin with.
const DEVICES: &str = "/devices";
const IMAGE: &str = "image";

/// How soon a phone is looked at again that a program still has, or that
/// nobody could be given yet.
const AGAIN: Duration = Duration::from_secs(1);

/// The phones and cameras, and what tells of them.
#[derive(Default)]
pub(in crate::authd) struct Phones {
    /// None until authd first looks.
    changes: Option<DeviceChanges>,
    /// None while no phone is there, or sessiond is not.
    at_screen: Option<AtScreen>,
    /// Those that somebody has, by the numbers of their devices.
    given: BTreeMap<u32, Given>,
    /// The number that the last was given by.
    last: u32,
    /// When to look for them.
    look: Option<Instant>,
}

/// A phone that somebody has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Given {
    uid: u32,
    /// What its server knows it by, which no other had.
    told: u32,
    /// Its device's inode number: once it was unplugged, the next device has
    /// its name and another of these.
    node: u64,
    /// Whether it was asked back, or whoever served it is gone, so that it
    /// is to be given again as soon as it can be opened.
    is_free: bool,
}

/// What to do about a phone that is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// Nothing: it is where it belongs, or nobody is there to have it.
    Stay,
    /// Ask this account's server for it.
    AskBack(u32),
    /// Give it to this account, once it can be opened.
    Give(u32),
}

/// What to do about a phone that is `given` so, while `front` is at the
/// screen.
fn next(given: Option<Given>, front: Option<u32>) -> Next {
    match (given, front) {
        (_, None) => Next::Stay,
        (Some(given), Some(front)) if !given.is_free => {
            if given.uid == front {
                Next::Stay
            } else {
                Next::AskBack(given.uid)
            }
        }
        (_, Some(front)) => Next::Give(front),
    }
}

/// The number of the phone or camera whose device has this name.
fn number(name: &str) -> Option<u32> {
    let digits = name.strip_prefix(IMAGE)?;
    digits.bytes().all(|digit| digit.is_ascii_digit()).then(|| digits.parse().ok())?
}

/// The numbers of the phones and cameras that are plugged in, each with its
/// device's inode number.
fn plugged_in() -> io::Result<BTreeMap<u32, u64>> {
    let there = fs::read_dir(DEVICES)?.flatten().filter_map(|entry| {
        let number = number(entry.file_name().to_str()?)?;
        // One without was unplugged just now.
        Some((number, entry.metadata().ok()?.ino()))
    });
    Ok(there.collect())
}

impl Phones {
    /// What can be read once a device came or went, or another person may
    /// be at the screen.
    pub(in crate::authd) fn wakes(&self) -> [Option<BorrowedFd<'_>>; 2] {
        [
            self.changes.as_ref().and_then(DeviceChanges::changes),
            self.at_screen.as_ref().and_then(AtScreen::changes),
        ]
    }

    /// Has authd look for them at its next turn.
    pub(in crate::authd) fn look(&mut self, now: Instant) {
        self.look = Some(now);
    }

    /// The server that `uid` had is gone, and with it the phones it had.
    pub(super) fn server_gone(&mut self, uid: u32, now: Instant) {
        for given in self.given.values_mut().filter(|given| given.uid == uid) {
            given.is_free = true;
            self.look = Some(now);
        }
    }

    /// Who is at the screen. sessiond's folder is there once it runs.
    fn front(&mut self) -> Option<u32> {
        if self.at_screen.as_ref().is_none_or(|at_screen| at_screen.changes().is_none()) {
            self.at_screen = Some(AtScreen::open(|_| {}));
        }
        self.at_screen.as_mut()?.read()
    }
}

impl Server {
    /// Gives it the phone `number`, whose device `file` is.
    fn give(&self, number: u32, file: &File) -> io::Result<()> {
        let mut line = Vec::new();
        lines::write(&mut line, &Told::Phone(number))?;
        net::send_with_fds(&self.link, &line, &[file.as_fd()])
    }
}

impl Authd {
    /// Gives each phone that is plugged in to the person at the screen.
    /// Returns when to look again.
    pub(super) fn keep_phones(&mut self, now: Instant) -> Option<Instant> {
        let phones = &mut self.served.phones;
        if phones.changes.is_some() && phones.look.is_none_or(|at| at > now) {
            return phones.look;
        }
        phones.look = None;
        let say = |line: &str| eprintln!("authd: {line}");
        phones.changes.get_or_insert_with(|| DeviceChanges::open(say)).note();
        let there = plugged_in().unwrap_or_else(|error| {
            eprintln!("authd: cannot look for phones: {}", util::strip_os_error(&error));
            BTreeMap::new()
        });
        phones.given.retain(|number, given| there.get(number) == Some(&given.node));
        if there.is_empty() {
            // Who is at the screen matters to nobody here.
            phones.at_screen = None;
            return None;
        }
        let front = phones.front();
        let mut again = front.is_none() && phones.wakes()[1].is_none();
        for number in there.into_keys() {
            match next(self.served.phones.given.get(&number).copied(), front) {
                Next::Stay => {}
                Next::AskBack(uid) => {
                    again = true;
                    let Some(given) = self.served.phones.given.get_mut(&number) else { continue };
                    given.is_free = true;
                    let served = self.served.of.get(&(uid, Folder::Phones));
                    if let Some(server) = served.and_then(|served| served.server.as_ref()) {
                        server.tell(&Told::LetGo(given.told));
                    }
                }
                Next::Give(uid) => again |= !self.give_phone(number, uid, now),
            }
        }
        if again {
            self.served.phones.look = Some(now + AGAIN);
        }
        self.served.phones.look
    }

    /// Gives the phone `number` to the account `uid`. Whether that is
    /// settled: not while another program has it, or its server rests.
    fn give_phone(&mut self, number: u32, uid: u32, now: Instant) -> bool {
        let which = (uid, Folder::Phones);
        // Making the folder has authd look again.
        let Some(served) = self.served.of.get(&which) else { return true };
        let ends = served.server.as_ref().is_some_and(|server| server.ends.is_some());
        if ends || served.rests(now) {
            return false;
        }
        let path = format!("{DEVICES}/{IMAGE}{number}");
        let file = match File::options().read(true).write(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.raw_os_error() == Some(libc::EBUSY) => return false,
            // Unplugged just now, which the kernel tells of.
            Err(error) if matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ENXIO)) => {
                return true;
            }
            Err(error) => {
                eprintln!("authd: {path}: {}", util::strip_os_error(&error));
                return true;
            }
        };
        if served.server.is_none() {
            self.start_server(which, now);
        }
        let served = self.served.of.get(&which);
        let Some(server) = served.and_then(|served| served.server.as_ref()) else { return false };
        let phones = &mut self.served.phones;
        phones.last = phones.last.wrapping_add(1);
        let told = phones.last;
        let node = file.metadata().map(|about| about.ino());
        match node.and_then(|node| server.give(told, &file).map(|()| node)) {
            Ok(node) => {
                phones.given.insert(number, Given { uid, told, node, is_free: false });
                true
            }
            Err(error) => {
                eprintln!("authd: {path} was not given: {}", util::strip_os_error(&error));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Given, Next, next, number};

    #[test]
    fn a_phone_is_the_persons_at_the_screen_unless_somebody_has_it() {
        let given = |uid, is_free| Some(Given { uid, told: 1, node: 1, is_free });
        assert_eq!(next(None, Some(1000)), Next::Give(1000));
        assert_eq!(next(given(1000, false), Some(1000)), Next::Stay);
        assert_eq!(next(given(1000, false), Some(1001)), Next::AskBack(1000));
        assert_eq!(next(given(1000, true), Some(1001)), Next::Give(1001));
        assert_eq!(next(given(1000, true), Some(1000)), Next::Give(1000), "they came back");
        for held in [None, given(1000, false), given(1000, true)] {
            assert_eq!(next(held, None), Next::Stay, "nobody is there, or it is locked");
        }
    }

    #[test]
    fn the_devices_of_phones_are_told_by_their_names() {
        assert_eq!(number("image0"), Some(0));
        assert_eq!(number("image12"), Some(12));
        for other in ["image", "image1a", "images", "input0", "image-1", "image99999999999"] {
            assert_eq!(number(other), None, "{other}");
        }
    }
}
