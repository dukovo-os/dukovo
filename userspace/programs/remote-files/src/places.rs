// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places on other computers: those the person keeps, written down for
//! the next time, and those they are only connected to now.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use file_work::network::{Address, Kept, KeptList, Place, State, Why};
use folder_server::{Followers, PlaceId, Tree};

use crate::connect::{Connector, Given, Opened, Way};
use crate::later::{Later, Standing};
use crate::secrets::password_of;

/// The most places there can be, and bytes of the file with those kept.
const PLACES_MAX: usize = 256;
const FILE_MAX: u64 = 1 << 20;

/// The file with the places that are kept.
#[derive(Clone, Debug)]
struct Written {
    path: PathBuf,
}

impl Written {
    fn read(&self) -> io::Result<KeptList> {
        let mut text = String::new();
        match File::open(&self.path) {
            Ok(file) => file.take(FILE_MAX).read_to_string(&mut text)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(KeptList::default()),
            Err(error) => return Err(error),
        };
        serde_json::from_str(&text).map_err(io::Error::from)
    }

    /// Makes `change` to what is written. Another server of the same person
    /// may do so too, while views of before authd(8) was started again last.
    fn change(&self, change: impl FnOnce(&mut Vec<Kept>)) -> io::Result<()> {
        let options = || {
            let mut options = OpenOptions::new();
            options.write(true).create(true).mode(0o600);
            options
        };
        let lock = options().truncate(false).open(self.path.with_extension("lock"))?;
        lock.lock()?;
        let mut list = self.read()?;
        change(&mut list.places);
        let new = self.path.with_extension("new");
        let mut file = options().truncate(true).open(&new)?;
        file.write_all(&serde_json::to_vec_pretty(&list)?)?;
        file.sync_all()?;
        fs::rename(new, &self.path)
    }
}

/// A place that is there.
struct Held {
    way: Way,
    path: String,
    id: PlaceId,
    standing: Standing,
    /// The folder there that is the person's home, once it is known.
    home: Option<Vec<String>>,
    /// What is written down of it, if it is kept.
    kept: Option<Kept>,
}

impl Held {
    /// Whether nobody chose it yet: its computer said that it shares this
    /// folder ([`Places::offer`]).
    fn is_offered(&self) -> bool {
        self.kept.is_none() && !self.standing.was_reached()
    }
}

/// All places. A clone has the same ones.
#[derive(Clone)]
pub struct Places {
    tree: Tree,
    connector: Connector,
    followers: Followers,
    written: Written,
    held: Arc<Mutex<Vec<Held>>>,
    /// How the person last signed in to each computer, whether or not a place
    /// is on it.
    computers: Arc<Mutex<Vec<Way>>>,
}

fn is_same_computer(one: &Address, other: &Address) -> bool {
    (one.kind, &one.host, one.port) == (other.kind, &other.host, other.port)
}

impl Places {
    /// Those written down in `folder`, which `tree` has from here on and
    /// `connector` connects to when somebody looks into them.
    #[must_use]
    pub fn new(tree: Tree, connector: Connector, folder: &Path) -> Places {
        let written = Written { path: folder.join("places.json") };
        let list = written.read().unwrap_or_else(|error| {
            // It stays as it is, and nothing is kept until it can be read.
            crate::report(&format!("the places that are kept cannot be read: {error}"));
            KeptList::default()
        });
        let places = Places {
            tree,
            connector,
            followers: Followers::new(),
            written,
            held: Arc::default(),
            computers: Arc::default(),
        };
        for kept in list.places.into_iter().take(PLACES_MAX) {
            let address = kept.address.clone();
            let way = Way { address, at: kept.at, is_guest: kept.is_guest };
            places.put(&mut places.held(), way, None, Some(kept));
        }
        places
    }

    fn held(&self) -> MutexGuard<'_, Vec<Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Those who follow which places there are.
    #[must_use]
    pub fn followers(&self) -> &Followers {
        &self.followers
    }

    /// The places as they are told: those that the person keeps or looked
    /// into.
    #[must_use]
    pub fn all(&self) -> Vec<Place> {
        let held = self.held();
        let place = |held: &Held| {
            let stands = held.standing.stands();
            Place {
                path: held.path.clone(),
                address: held.way.address.clone(),
                name: held.kept.as_ref().and_then(|kept| kept.name.clone()),
                is_kept: held.kept.is_some(),
                state: stands.state,
                protocol: stands.protocol,
                is_encrypted: stands.is_encrypted,
            }
        };
        held.iter().filter(|held| !held.is_offered()).map(place).collect()
    }

    /// The path of the place of `address` and the person's home there, if it
    /// is connected.
    #[must_use]
    pub fn stands(&self, address: &Address) -> Option<(String, Vec<String>)> {
        let held = self.held();
        let there = held.iter().find(|held| held.way.address.is_same_place(address))?;
        let is_connected = there.standing.stands().state == State::Connected;
        Some((there.path.clone(), there.home.clone().filter(|_| is_connected)?))
    }

    /// The way to the folder at `address`, with what is known of its computer
    /// from an earlier time.
    #[must_use]
    pub fn way(&self, address: &Address) -> Way {
        let known = {
            let held = self.held();
            let places = held.iter().map(|held| &held.way);
            let is_it = |way: &&Way| {
                let asked = &address.user;
                is_same_computer(&way.address, address)
                    && (asked.is_none() || *asked == way.address.user)
            };
            let is_same = |way: &&Way| way.address.folder == address.place().folder;
            let computers = self.computers.lock().unwrap_or_else(PoisonError::into_inner);
            let mut all = computers.iter().rev().chain(places.clone()).filter(is_it);
            places.clone().filter(is_it).find(is_same).or_else(|| all.next()).cloned()
        };
        let mut place = address.place();
        let Some(known) = known else { return Way { address: place, at: None, is_guest: false } };
        place.user = place.user.or(known.address.user);
        Way { address: place, ..known }
    }

    /// Puts the folders that a computer shares, at `addresses`, into its
    /// folder, to be connected to when somebody looks into them. Those it
    /// shared before and does not now are taken away.
    pub fn offer(&self, computer: &Address, addresses: &[Address]) {
        let ways: Vec<Way> = addresses.iter().map(|address| self.way(address)).collect();
        let mut held = self.held();
        let is_shared =
            |address: &Address| ways.iter().any(|way| way.address.is_same_place(address));
        held.retain(|held| {
            let address = &held.way.address;
            let is_over =
                held.is_offered() && is_same_computer(address, computer) && !is_shared(address);
            if is_over {
                self.tree.take_away(held.id);
            }
            !is_over
        });
        for way in ways.into_iter().take(PLACES_MAX) {
            let is_there = held.iter().any(|held| held.way.address.is_same_place(&way.address));
            if !is_there {
                self.put(&mut held, way, None, None);
            }
        }
    }

    /// The paths of the folders that are offered.
    #[cfg(test)]
    pub(crate) fn offered(&self) -> Vec<String> {
        let held = self.held();
        held.iter().filter(|held| held.is_offered()).map(|held| held.path.clone()).collect()
    }

    /// Remembers that the person signed in to a computer as `way` says.
    pub fn signed_in(&self, way: &Way) {
        let mut computers = self.computers.lock().unwrap_or_else(PoisonError::into_inner);
        computers.retain(|old| !is_same_computer(&old.address, &way.address));
        if computers.len() >= PLACES_MAX {
            computers.remove(0);
        }
        computers.push(way.clone());
    }

    /// Puts the place that `way` leads to into the folder, connected as
    /// `opened` or to be connected to later. Gives its path.
    fn put(
        &self,
        held: &mut Vec<Held>,
        way: Way,
        opened: Option<Opened>,
        kept: Option<Kept>,
    ) -> Option<String> {
        let names = way.address.names()?;
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let standing = Standing::new(self.followers.clone());
        let home = opened.as_ref().map(|opened| opened.home.clone());
        if let Some(opened) = opened {
            // A place that is new takes it.
            let _ = standing.hand(opened);
        }
        let (connector, its) = (self.connector.clone(), way.clone());
        let connect = Box::new(move || connector.open(&its, &Given::default()));
        let files = Later::new(self.connector.owner, standing.clone(), connect);
        let id = self.tree.put(&names, Box::new(files))?;
        let path = way.address.path()?;
        held.push(Held { way, path: path.clone(), id, standing, home, kept });
        Some(path)
    }

    /// Has the place that `way` leads to go on with `opened`, and puts it
    /// into the folder if it is not there. `is_other` when it was signed in
    /// to in another way than before. Gives its path.
    ///
    /// # Errors
    ///
    /// When there are too many.
    pub fn connected(&self, way: Way, opened: Opened, is_other: bool) -> Result<String, Why> {
        let mut held = self.held();
        let same = held.iter().position(|held| held.way.address.is_same_place(&way.address));
        let mut kept = None;
        let mut opened = opened;
        if let Some(at) = same {
            let there = &mut held[at];
            let home = opened.home.clone();
            match there.standing.hand(opened) {
                Ok(()) => {
                    there.home = Some(home);
                    there.way = way;
                    return Ok(there.path.clone());
                }
                // What it has comes back by itself.
                Err(mut unused) if !is_other => {
                    unused.files.end();
                    return Ok(there.path.clone());
                }
                Err(unused) => opened = unused,
            }
            let old = held.remove(at);
            self.tree.take_away(old.id);
            kept = old.kept;
        } else if held.iter().filter(|held| !held.is_offered()).count() >= PLACES_MAX {
            opened.files.end();
            return Err(Why::Other(format!("there are {PLACES_MAX} places already")));
        }
        let path = self.put(&mut held, way, Some(opened), kept);
        drop(held);
        self.followers.changed();
        path.ok_or(Why::NoPlace)
    }

    /// The name by which the place at `path` is kept, none for its own. None
    /// at all if it is not kept.
    #[must_use]
    pub fn kept_as(&self, path: &str) -> Option<Option<String>> {
        let held = self.held();
        held.iter().find(|held| held.path == path)?.kept.as_ref().map(|kept| kept.name.clone())
    }

    /// Keeps the place at `path` with the way it is reached by now, shown by
    /// `name` if that is any.
    ///
    /// # Errors
    ///
    /// When there is none, or it cannot be written down.
    pub fn keep(&self, path: &str, name: Option<String>) -> Result<(), Why> {
        // authd is asked before the others have to wait for this.
        let way = self.held().iter().find(|held| held.path == path).map(|held| held.way.clone());
        let Way { address, is_guest, .. } = way.ok_or(Why::NoPlace)?;
        let signs_in = !is_guest && address.user.is_some();
        let has_password =
            signs_in.then(|| self.connector.secrets.is_kept(&password_of(&address))).flatten();
        let mut held = self.held();
        let there = held.iter_mut().find(|held| held.path == path).ok_or(Why::NoPlace)?;
        let name = name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
        let Way { address, at, is_guest } = there.way.clone();
        let kept = Kept { address, at, is_guest, has_password, name };
        if there.kept.as_ref() == Some(&kept) {
            return Ok(());
        }
        let written = self.written.change(|list| {
            let is_it = |old: &Kept| old.address.is_same_place(&kept.address);
            match list.iter_mut().find(|old| is_it(old)) {
                Some(old) => *old = kept.clone(),
                None => list.push(kept.clone()),
            }
        });
        written.map_err(|error| Why::Other(format!("it cannot be written down: {error}")))?;
        there.kept = Some(kept);
        drop(held);
        self.followers.changed();
        Ok(())
    }

    /// Leaves the place at `path`: what is open there ends. One that is kept
    /// stays, to be connected to at the next look.
    ///
    /// # Errors
    ///
    /// When there is none.
    pub fn disconnect(&self, path: &str) -> Result<(), Why> {
        let mut held = self.held();
        let at = held.iter().position(|held| held.path == path).ok_or(Why::NoPlace)?;
        let old = held.remove(at);
        self.tree.take_away(old.id);
        if old.kept.is_some() && self.put(&mut held, old.way, None, old.kept).is_some() {
            // It stays where it was in the list.
            held[at..].rotate_right(1);
        }
        drop(held);
        self.followers.changed();
        Ok(())
    }

    /// Leaves the place at `path` and forgets it, with the password if no
    /// other place has it.
    ///
    /// # Errors
    ///
    /// When there is none, or what is written down stays.
    pub fn forget(&self, path: &str) -> Result<(), Why> {
        let mut held = self.held();
        let at = held.iter().position(|held| held.path == path).ok_or(Why::NoPlace)?;
        let address = held[at].way.address.clone();
        if held[at].kept.is_some() {
            let written = self.written.change(|list| {
                list.retain(|kept| !kept.address.is_same_place(&address));
            });
            written.map_err(|error| Why::Other(format!("it stays written down: {error}")))?;
        }
        let old = held.remove(at);
        self.tree.take_away(old.id);
        let name = password_of(&address);
        let is_used = held.iter().any(|held| password_of(&held.way.address) == name);
        drop(held);
        if address.user.is_some() && !is_used {
            self.connector.secrets.forget(&name);
        }
        self.followers.changed();
        Ok(())
    }

    /// Whether something would be lost if this program ended: a place that is
    /// not written down.
    #[must_use]
    pub fn has_passing(&self) -> bool {
        self.held().iter().any(|held| held.kept.is_none() && !held.is_offered())
    }
}
