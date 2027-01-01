// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the windows know of other computers: the places on them, the room
//! on those that are connected, and the computers that share files.
//!
//! The places that are kept are read from their file, always. How they stand
//! is only known while a window is at one of them or at Network, since
//! remote-files(8) runs for whoever asks it. So a place may be connected
//! where this says that it waits, and the other way around: whoever goes to
//! one asks remote-files, and does not go by this.

use std::collections::BTreeMap;
use std::mem;
use std::sync::Arc;

use dukui::Subscription;
use dukui::clipboard::ClipboardData;
use dukui::format;
use dukui::prelude::*;
use file_kit::drives::Room;
use file_kit::names::Name;
use file_kit::network::{Network, joined, words};
use file_kit::places::{NETWORK, Where};
use file_work::is_in;
use file_work::network::{Address, Ask, Computer, Kind, Place, Say, State, Why};

use crate::commands::{About, AtlasCommand};
use crate::common::CommonCommand;
use crate::name_sheet::{NameSheet, Names};
use crate::window::{Atlas, Sheet};

pub mod page;

/// What is known of them.
pub struct Others {
    network: Network,
    places: Arc<[Place]>,
    /// The computers that share files, once somebody looked for them.
    computers: Option<Arc<[Computer]>>,
    /// The room on each place that said it, by its path.
    rooms: BTreeMap<String, Room>,
    /// Whether remote-files said how the places stand.
    is_told: bool,
}

impl Others {
    /// Those that `network` tells of. Nothing is known yet.
    #[must_use]
    pub fn new(network: Network) -> Others {
        let (places, rooms) = (Arc::default(), BTreeMap::new());
        Others { network, places, computers: None, rooms, is_told: false }
    }

    /// Who tells of them.
    #[must_use]
    pub fn network(&self) -> &Network {
        &self.network
    }

    /// The places there are: those that are kept, then those that are only
    /// connected to.
    #[must_use]
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// The place whose folder is `path`.
    #[must_use]
    pub fn place(&self, path: &str) -> Option<&Place> {
        self.places.iter().find(|place| place.path == path)
    }

    /// The place that `path` is on.
    #[must_use]
    pub fn place_of(&self, path: &str) -> Option<&Place> {
        self.places.iter().find(|place| is_in(path, &place.path))
    }

    /// The computers that share files, once somebody looked for them.
    #[must_use]
    pub fn computers(&self) -> Option<&[Computer]> {
        self.computers.as_deref()
    }

    /// The computer that is reached by the name `host`.
    #[must_use]
    pub fn computer(&self, host: &str) -> Option<&Computer> {
        self.computers()?.iter().find(|computer| computer.host == host)
    }

    /// The room on the place whose folder is `path`, if it said that.
    #[must_use]
    pub fn room(&self, path: &str) -> Option<Room> {
        self.rooms.get(path).copied()
    }

    /// Takes in which places are kept, and tells whether that changes any.
    pub fn kept(&mut self, kept: &[Place]) -> bool {
        let places = joined(kept, &self.places);
        let is_new = places != self.places;
        self.places = places;
        self.forget_rooms();
        is_new
    }

    /// Takes in how the places stand. Those that come back are to be asked
    /// for their room: all that are connected and did not say it, and the
    /// first time also those that somebody could not reach before Atlas began.
    pub fn stand(&mut self, places: Arc<[Place]>) -> Vec<String> {
        let is_first = !mem::replace(&mut self.is_told, true);
        self.places = places;
        self.forget_rooms();
        let is_to_ask = |place: &&Place| match place.state {
            State::Connected => !self.rooms.contains_key(&place.path),
            State::Unreachable => is_first,
            _ => false,
        };
        self.places.iter().filter(is_to_ask).map(|place| place.path.clone()).collect()
    }

    /// The folders of the places whose computers were asked something since
    /// the person signed in, whether they answered or not. Only asking again
    /// tells that one went off without a word, or that it is back.
    pub fn asked(&self) -> Vec<String> {
        let was_asked =
            |place: &&Place| matches!(place.state, State::Connected | State::Unreachable);
        self.places.iter().filter(was_asked).map(|place| place.path.clone()).collect()
    }

    /// Takes in which computers share files.
    pub fn found(&mut self, computers: Arc<[Computer]>) {
        self.computers = Some(computers);
    }

    /// Takes in the room on the place whose folder is `path`. One that does
    /// not say how large it is has nothing to show.
    pub fn told(&mut self, path: String, room: Option<Room>) {
        if let Some(room) = room.filter(|room| room.total > 0 && self.place(&path).is_some()) {
            self.rooms.insert(path, room);
        }
    }

    fn forget_rooms(&mut self) {
        let places = &self.places;
        let is_there = |path: &String| {
            places.iter().any(|place| place.path == *path && place.state == State::Connected)
        };
        self.rooms.retain(|path, _| is_there(path));
    }
}

/// `to`, where the folder that all places are in is the place Network.
#[must_use]
pub fn settled(to: Where) -> Where {
    match to {
        Where::Folder(path) if path == NETWORK => Where::Network,
        to => to,
    }
}

/// Whether `at` is Network, or in one of its places.
#[must_use]
pub fn is_at(at: &Where) -> bool {
    *at == Where::Network || at.path().is_some_and(|path| is_in(path, NETWORK))
}

/// What is done with a place, for what is said if it is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    /// It was kept, or got a name.
    Kept,
    /// It was left.
    Left,
    /// It was left and forgotten.
    Forgotten,
}

/// What is said of other computers.
#[derive(Clone, Debug, PartialEq)]
pub enum OnNetwork {
    /// How the places stand.
    Places(Arc<[Place]>),
    /// The computers that share files.
    Computers(Arc<[Computer]>),
    /// This was done with the place whose folder is this, or was not.
    Did(Done, String, Say),
}

impl Atlas {
    /// What tells a window of other computers, while it is at them.
    pub(crate) fn network_news(&self) -> impl Iterator<Item = Subscription<AtlasCommand>> {
        let common = self.common.get();
        let network = common.others().network();
        let at = |is_it: fn(&Where) -> bool| self.halves().iter().any(|pane| is_it(pane.place()));
        let places = at(is_at)
            .then(|| network.places(|places| AtlasCommand::Network(OnNetwork::Places(places))));
        let computers = at(|at| *at == Where::Network)
            .then(|| network.computers(|found| AtlasCommand::Network(OnNetwork::Computers(found))));
        places.into_iter().chain(computers)
    }

    /// Something was said of other computers.
    pub(crate) fn on_network(&mut self, said: OnNetwork, cx: &mut Cx<Atlas>) {
        match said {
            OnNetwork::Places(places) => {
                cx.send(&self.common, CommonCommand::Places(places));
            }
            OnNetwork::Computers(found) => {
                cx.send(&self.common, CommonCommand::Computers(found));
            }
            OnNetwork::Did(done, path, Say::Failed(why)) if why != Why::NoPlace => {
                self.trouble = Some(self.not_done(done, &path, &why));
            }
            OnNetwork::Did(Done::Kept, ..) => {}
            OnNetwork::Did(Done::Left | Done::Forgotten, path, _) => {
                self.leave(&[path], &Where::Network, cx);
            }
        }
    }

    fn not_done(&self, done: Done, path: &str, why: &Why) -> Text {
        let common = self.common.get();
        let name = common.places().words(path);
        let computer = common.others().place(path).map_or_default(|place| place.address.server());
        let why = match why {
            Why::Other(said) => Text::data(&format::file_name(said)),
            why => words::why(why, &computer).0,
        };
        match done {
            Done::Kept => t!("atlas-place-not-kept", place = name, why = why),
            Done::Left => t!("atlas-place-not-left", place = name, why = why),
            Done::Forgotten => t!("atlas-place-not-forgotten", place = name, why = why),
        }
    }

    /// The folder of the place on another computer that `about` is.
    pub(crate) fn place_of(&self, about: &About) -> Option<String> {
        let path = match about {
            About::Place(Where::Folder(path)) => path.clone(),
            About::Chosen if *self.used().place() == Where::Network => {
                self.used().chosen().first()?.to_string()
            }
            _ => return None,
        };
        self.common.get().others().place(&path).map(|place| place.path.clone())
    }

    /// Has remote-files do `ask`, which does `done` with the place `path`.
    fn ask_network(&self, done: Done, path: String, ask: Ask, cx: &mut Cx<Atlas>) {
        let network = self.common.get().others().network().clone();
        let said = move |say| AtlasCommand::Network(OnNetwork::Did(done, path, say));
        cx.spawn(async move { network.ask(ask).await }, said);
    }

    /// Leaves the place `about`. What is kept of it stays.
    pub(crate) fn leave_place(&self, path: String, cx: &mut Cx<Atlas>) {
        self.ask_network(Done::Left, path.clone(), Ask::Disconnect(path), cx);
    }

    /// Leaves the place `about` and forgets it.
    pub(crate) fn forget_place(&self, about: &About, cx: &mut Cx<Atlas>) {
        if let Some(path) = self.place_of(about) {
            self.ask_network(Done::Forgotten, path.clone(), Ask::Forget(path), cx);
        }
    }

    /// Has the place `about` there again after the next sign-in.
    pub(crate) fn keep_place(&self, about: &About, cx: &mut Cx<Atlas>) {
        if let Some(path) = self.place_of(about) {
            self.name_place(path, None, cx);
        }
    }

    /// Asks what the place `path` is to be called.
    pub(crate) fn ask_place_name(&mut self, path: String, cx: &mut Cx<Atlas>) {
        let name = cx.words(&self.common.get().places().words(&path));
        self.sheet = Some(Sheet::Name(NameSheet::new(Names::Place(path), name)));
        cx.focus(NameSheet::FIELD);
    }

    /// The place `path` is kept and called `name`, or by its own name.
    pub(crate) fn name_place(&self, path: String, name: Option<String>, cx: &mut Cx<Atlas>) {
        self.ask_network(Done::Kept, path.clone(), Ask::Keep { path, name }, cx);
    }

    /// Copies the address by which other computers know `about`.
    pub(crate) fn copy_address(&self, about: &About, cx: &mut Cx<Atlas>) {
        let address = self
            .place_of(about)
            .and_then(|path| Some(self.common.get().others().place(&path)?.address.clone()));
        if let Some(address) = address.or_else(|| self.computer_of(about)) {
            cx.copy(ClipboardData::text(address.to_string()));
        }
    }

    /// Where opening the computer leads that is chosen, if `about` is one.
    pub(crate) fn computer_of(&self, about: &About) -> Option<Address> {
        self.common.get().others().computer(&self.host_of(about)?).map(words::address)
    }

    /// The name of the computer that is chosen in Network, if `about` is
    /// what is chosen.
    fn host_of(&self, about: &About) -> Option<Name> {
        let is_network = *about == About::Chosen && *self.used().place() == Where::Network;
        self.used().chosen().first().filter(|_| is_network).cloned()
    }

    /// Where a terminal signs in to `about`, which is a place or a computer
    /// that lets people in by SSH.
    pub(crate) fn by_ssh(&self, about: &About) -> Option<Address> {
        let common = self.common.get();
        if let Some(path) = self.place_of(about) {
            let address = common.others().place(&path)?.address.clone();
            return (address.kind == Kind::Sftp).then_some(address);
        }
        let computer = common.others().computer(&self.host_of(about)?)?;
        words::by_ssh(computer)
    }
}

#[cfg(test)]
pub(crate) mod tests;
