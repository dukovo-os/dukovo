// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The devices that are plugged in, each with its worker, and the
//! connections, each with its thread.

use std::collections::BTreeMap;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use sysapi::wake::Poke;

use super::connection::{self, Connection, Times};
use super::people::Who;
use super::worker::{Around, Device, Devices, STACK, lock};

/// The most connections at once, of one user but root, and of all users but
/// root, for whom the rest is kept: a person who signs in asks through it.
const CONNECTIONS_MAX: usize = 64;
const CONNECTIONS_USER: usize = 8;
const CONNECTIONS_USERS: usize = 48;

/// The most devices that are looked after. More are no person's keys.
const DEVICES_MAX: usize = 32;

/// How long the workers have to take the cards' power as keysd ends.
const LEAVING: Duration = Duration::from_secs(3);

/// The most lines a minute that the log has of one user, so that no program
/// fills it. The others' lines stay.
const LINES_MAX: u32 = 60;
const LINES_FOR: Duration = Duration::from_secs(60);

/// What is plugged in.
#[derive(Default)]
struct Plugs {
    devices: Devices,
    /// How often that changed.
    changes: u64,
    /// Who is woken when it does.
    wait: Vec<Weak<Poke>>,
}

/// keysd, without what it listens on.
pub struct Server {
    around: Around,
    times: Times,
    plugs: Mutex<Plugs>,
    /// The connections of each user.
    clients: Mutex<BTreeMap<u32, usize>>,
    /// The lines for the log of each user, since when.
    lines: Mutex<BTreeMap<u32, (Instant, u32)>>,
    /// Every worker holds a copy of the one end, and the other tells that
    /// none is left.
    alive: Mutex<Option<Sender<()>>>,
    ended: Mutex<Receiver<()>>,
}

/// A connection that is counted until this is dropped.
struct Counted {
    server: Arc<Server>,
    user: u32,
}

impl Counted {
    /// Counts one more of `user`'s, if there is room.
    fn new(server: &Arc<Server>, user: u32) -> Option<Counted> {
        let mut clients = lock(&server.clients);
        let all: usize = clients.values().sum();
        let own = clients.get(&user).copied().unwrap_or(0);
        let others = all - clients.get(&0).copied().unwrap_or(0);
        let room = user == 0 || (own < CONNECTIONS_USER && others < CONNECTIONS_USERS);
        if all >= CONNECTIONS_MAX || !room {
            return None;
        }
        clients.insert(user, own + 1);
        Some(Counted { server: Arc::clone(server), user })
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        let mut clients = lock(&self.server.clients);
        if let Some(own) = clients.get_mut(&self.user) {
            *own -= 1;
            if *own == 0 {
                clients.remove(&self.user);
            }
        }
    }
}

impl Server {
    pub fn new(around: Around, times: Times) -> Arc<Server> {
        let (alive, ended) = mpsc::channel();
        Arc::new(Server {
            around,
            times,
            plugs: Mutex::default(),
            clients: Mutex::default(),
            lines: Mutex::default(),
            alive: Mutex::new(Some(alive)),
            ended: Mutex::new(ended),
        })
    }

    pub fn around(&self) -> &Around {
        &self.around
    }

    pub fn times(&self) -> Times {
        self.times
    }

    /// Looks which devices are plugged in, starts a worker for each that
    /// came and ends those of the ones that went.
    pub fn look(&self) {
        let Some(alive) = lock(&self.alive).clone() else { return };
        let listed = match self.around.bus.list() {
            Ok(listed) => listed,
            Err(err) => {
                eprintln!("keysd: cannot list the security keys and card readers: {err}");
                return;
            }
        };
        let mut plugs = lock(&self.plugs);
        let before = plugs.devices.len();
        plugs.devices.retain(|_, device| {
            let stays = listed.contains(&device.plugged);
            if !stays {
                eprintln!("keysd: {} was unplugged", device.plugged.name);
                device.leave();
            }
            stays
        });
        let mut changed = plugs.devices.len() != before;
        for plugged in listed {
            if plugs.devices.len() >= DEVICES_MAX || plugs.devices.contains_key(&plugged.name) {
                continue;
            }
            let name = plugged.name.clone();
            match Device::start(plugged, self.around.clone(), alive.clone()) {
                Ok(device) => {
                    eprintln!("keysd: {name} was plugged in");
                    plugs.devices.insert(name, device);
                    changed = true;
                }
                Err(err) => eprintln!("keysd: {name} is not looked after: {err}"),
            }
        }
        if changed {
            plugs.changes += 1;
            plugs.wait.retain(|poke| poke.upgrade().inspect(|poke| poke.wake()).is_some());
        }
    }

    /// Has each card be locked whose person is no longer at the computer.
    pub fn people_changed(&self) {
        lock(&self.plugs).devices.values().for_each(|device| device.nudge());
    }

    /// The devices as they are, and how often they changed until now.
    pub fn devices(&self) -> (Vec<Arc<Device>>, u64) {
        let plugs = lock(&self.plugs);
        (plugs.devices.values().cloned().collect(), plugs.changes)
    }

    /// Wakes `poke` whenever a device comes or goes, as long as it is there.
    pub fn tell(&self, poke: &Arc<Poke>) {
        let mut plugs = lock(&self.plugs);
        plugs.wait.retain(|poke| poke.strong_count() > 0);
        plugs.wait.push(Arc::downgrade(poke));
    }

    /// Serves `who` on `stream`, on a thread of its own.
    pub fn take(self: &Arc<Server>, stream: UnixStream, who: Who) {
        let Some(counted) = Counted::new(self, who.user) else {
            connection::turn_away(&stream);
            return;
        };
        let served =
            thread::Builder::new().stack_size(STACK).spawn(move || {
                match Connection::new(&counted.server, stream, who) {
                    Ok(mut connection) => connection.serve(),
                    Err(err) => eprintln!("keysd: a connection of user {}: {err}", who.user),
                }
            });
        if let Err(err) = served {
            eprintln!("keysd: no thread for a connection: {err}");
        }
    }

    /// Writes `line`, about something `user` asked for, to the log.
    pub fn log(&self, user: u32, line: &str) {
        let count = {
            let mut lines = lock(&self.lines);
            let (since, count) = lines.entry(user).or_insert((Instant::now(), 0));
            if since.elapsed() > LINES_FOR {
                (*since, *count) = (Instant::now(), 0);
            }
            *count = count.saturating_add(1);
            *count
        };
        if count <= LINES_MAX || user == 0 {
            eprintln!("keysd: {line}");
        } else if count == LINES_MAX + 1 {
            eprintln!("keysd: user {user} asks so often that the next minute is not written down");
        }
    }

    /// Ends the workers, each of which takes its card's power, and waits
    /// for them a while.
    pub fn stop(&self) {
        drop(lock(&self.alive).take());
        lock(&self.plugs).devices.values().for_each(|device| device.leave());
        // Nothing is ever sent: it ends with the last worker, or the time.
        let _ = lock(&self.ended).recv_timeout(LEAVING);
    }
}
