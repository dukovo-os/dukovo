// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's AI clients do now, for the marks that show it (ADR
//! 1049): the status area names each client that acts, and a window one
//! acts in has its name on the title bar.
//!
//! A mark stays for [`STAYS_NS`] after what it shows is over, so that a
//! call the person could not have seen is seen.

use ::consent::plain;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use window_protocols::consent::CLIENTS_MOST;

/// How long a mark stays once what it shows is over, in nanoseconds.
pub const STAYS_NS: u64 = 10_000_000_000;

/// How many windows have a mark of one client at the most: no more are
/// kept than a person could look at.
const WINDOWS_MOST: usize = 256;

/// A client that acts.
#[derive(Debug)]
struct Client {
    /// Its number.
    number: u32,
    /// Its name, and what it is doing, as a mark shows them.
    name: String,
    doing: String,
    /// When its marks go, once it does nothing more.
    until: Option<u64>,
}

/// A window a client acts in.
#[derive(Debug)]
struct Mark {
    client: u32,
    surface: WlSurface,
    /// When the mark goes, once the client's call is over.
    until: Option<u64>,
}

/// A client that acts, as the marks and the list name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor<'a> {
    /// Its number, which tells clients of one name apart.
    pub number: u32,
    /// Its name, and what it is doing.
    pub name: &'a str,
    pub doing: &'a str,
}

/// More clients would act than may.
#[derive(Debug, PartialEq, Eq)]
pub struct TooMany;

/// The clients that act, and where.
#[derive(Debug, Default)]
pub struct Acting {
    clients: Vec<Client>,
    marks: Vec<Mark>,
}

impl Acting {
    /// The client `number`, called `name`, is `doing` this now.
    ///
    /// # Errors
    ///
    /// [`TooMany`] when [`CLIENTS_MOST`] others are.
    pub fn does(&mut self, number: u32, name: &str, doing: &str) -> Result<(), TooMany> {
        let (name, doing) = (plain(name), plain(doing));
        let client = Client { number, name, doing, until: None };
        if let Some(known) = self.clients.iter_mut().find(|client| client.number == number) {
            *known = client;
            return Ok(());
        }
        // One whose mark only stays a while makes room.
        if self.clients.iter().filter(|client| client.until.is_none()).count() >= CLIENTS_MOST {
            return Err(TooMany);
        }
        self.clients.push(client);
        Ok(())
    }

    /// What the client `number` is called, if it was named and is not gone.
    pub fn name_of(&self, number: u32) -> Option<&str> {
        let is_it = |client: &&Client| client.number == number && client.until.is_none();
        self.clients.iter().find(is_it).map(|client| &*client.name)
    }

    /// The client `number` does nothing more, from `now_ns` on.
    pub fn gone(&mut self, number: u32, now_ns: u64) {
        let until = now_ns.saturating_add(STAYS_NS);
        let its = self.clients.iter_mut().filter(|client| client.number == number);
        its.for_each(|client| client.until = client.until.or(Some(until)));
        let its = self.marks.iter_mut().filter(|mark| mark.client == number);
        its.for_each(|mark| mark.until = mark.until.or(Some(until)));
    }

    /// The client `number` acts in the window of `surface`. One that was
    /// not named is passed over.
    pub fn acts(&mut self, number: u32, surface: &WlSurface) {
        if !self.clients.iter().any(|client| client.number == number) {
            return;
        }
        // The marks are in the order the clients last acted in.
        let of = |mark: &Mark| mark.client == number && mark.surface == *surface;
        if let Some(at) = self.marks.iter().position(of) {
            self.marks.remove(at);
        }
        if self.marks.len() < WINDOWS_MOST {
            self.marks.push(Mark { client: number, surface: surface.clone(), until: None });
        }
    }

    /// The call of the client `number` in the window of `surface` is over
    /// at `now_ns`.
    pub fn done(&mut self, number: u32, surface: &WlSurface, now_ns: u64) {
        let of = |mark: &&mut Mark| mark.client == number && mark.surface == *surface;
        if let Some(mark) = self.marks.iter_mut().find(of) {
            mark.until = mark.until.or(Some(now_ns.saturating_add(STAYS_NS)));
        }
    }

    /// Lets go of the marks whose time is over at `now_ns`, and of those
    /// of windows that are gone. Returns whether any went.
    pub fn settle(&mut self, now_ns: u64) -> bool {
        let before = (self.clients.len(), self.marks.len());
        let stays = |until: Option<u64>| until.is_none_or(|until| now_ns < until);
        self.clients.retain(|client| stays(client.until));
        let clients = &self.clients;
        self.marks.retain(|mark| {
            stays(mark.until)
                && mark.surface.is_alive()
                && clients.iter().any(|client| client.number == mark.client)
        });
        before != (self.clients.len(), self.marks.len())
    }

    /// When the next mark goes, on the monotonic clock.
    pub fn due(&self) -> Option<u64> {
        let clients = self.clients.iter().filter_map(|client| client.until);
        clients.chain(self.marks.iter().filter_map(|mark| mark.until)).min()
    }

    /// Who acts, and what each is doing.
    pub fn clients(&self) -> impl Iterator<Item = Actor<'_>> {
        self.clients.iter().map(|client| Actor {
            number: client.number,
            name: &client.name,
            doing: &client.doing,
        })
    }

    /// Whether a client acts in any window.
    pub fn has_marks(&self) -> bool {
        !self.marks.is_empty()
    }

    /// Whom a title bar over the windows of `surfaces` names, and how many
    /// more act in them: of those whose call goes on the one that acted
    /// last, and else the one that acted last of all.
    pub fn in_window(&self, surfaces: &[WlSurface]) -> Option<(&str, usize)> {
        let here = self.marks.iter().filter(|mark| surfaces.contains(&mark.surface));
        // The last of the greatest is the one that acted last.
        let named = here.clone().max_by_key(|mark| mark.until.is_none())?;
        let client = self.clients.iter().find(|client| client.number == named.client)?;
        let mut others: Vec<u32> = here.map(|mark| mark.client).collect();
        others.sort_unstable();
        others.dedup();
        Some((&client.name, others.len() - 1))
    }
}
