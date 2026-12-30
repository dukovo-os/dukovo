// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs that draw windows: their connections, and who each
//! program is.
//!
//! windowd waits on each program's connection itself, beside the files
//! of the screens and the devices, and lets the one that wrote speak
//! (ADR 0717). So it keeps a copy of each connection's descriptor to
//! wait on, and lets go of it when the program is gone, so that a
//! program windowd ended for an error reads the end of its connection.
//!
//! Who a program is, is what the kernel says of its connection, never
//! what the program says (ADR 0840): the account it runs as, its
//! process, and the socket it came through. From them a program is one
//! of three [`Kind`]s for as long as it is connected, and what it may
//! do that another may not follows from its kind alone.

use std::io;
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use manifest::bundle::FromFolder;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Display, Resource};
use smithay::wayland::compositor::CompositorClientState;
use sysapi::kernel;

use crate::shell::Shell;

/// How many programs are connected at most: one more is turned away.
/// Each takes a place of the list windowd waits on.
pub const CLIENTS_MAX: usize = 256;

/// A bundle's program in its sandbox, as the runner that started it
/// named it (ADR 0841).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// The bundle's ID.
    pub id: String,
    /// Whether the person gave it `clipboard.read`.
    pub reads_clipboard: bool,
    /// Whether it was started for something that is not to bring it up,
    /// such as what an AI client asked of it: its windows open behind
    /// the one in front until the person has used one (ADR 1098).
    pub quiet: bool,
}

/// What a program is to the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// The person's own: it runs with all the person can reach, as a
    /// command typed in a shell does.
    Own,
    /// A bundle's program in its sandbox.
    App(Arc<App>),
    /// Root's, in a desktop that is not root's: its windows are kept
    /// apart from every other kind's (ADR 0843).
    Elevated,
}

impl Kind {
    /// The kind of a program of the account `user` in the desktop of
    /// the account `desktop_user`, which came through the socket of
    /// `app`'s runner, or through the person's own. `None` for an
    /// account that has no business in this desktop.
    ///
    /// Root's program is elevated through whichever socket it came: a
    /// sandbox's socket makes it no less root's. In root's own desktop
    /// every program is root's, and none is kept apart from the rest.
    fn of(user: u32, desktop_user: u32, app: Option<Arc<App>>) -> Option<Kind> {
        if user == 0 && desktop_user != 0 {
            Some(Kind::Elevated)
        } else if user == desktop_user {
            Some(app.map_or(Kind::Own, Kind::App))
        } else {
            None
        }
    }

    /// Whether the program is root's in a person's desktop.
    pub fn elevated(&self) -> bool {
        *self == Kind::Elevated
    }

    /// What the program's app is, if it runs from its developer's folder
    /// and is not an installed one (ADR 1244).
    pub fn developed(&self) -> Option<FromFolder> {
        let Kind::App(app) = self else { return None };
        FromFolder::of(&app.id)
    }
}

/// Who a program is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    /// The number of the account it runs as.
    pub user: u32,
    /// Its process.
    pub process: u64,
    /// What it is to the desktop.
    pub kind: Kind,
}

impl Who {
    /// Who connected `stream` in the desktop of the account
    /// `desktop_user`, through the socket of `app`'s runner or through
    /// the person's own.
    ///
    /// # Errors
    ///
    /// EACCES when the kernel does not say who it is, or says an
    /// account that is neither the desktop's nor root. The folder the
    /// sockets are in keeps such a program out already; a program is
    /// not taken in on the strength of a folder's mode alone.
    pub fn connected(
        stream: &UnixStream,
        desktop_user: u32,
        app: Option<Arc<App>>,
    ) -> io::Result<Who> {
        let refused = || io::Error::from_raw_os_error(libc::EACCES);
        let state = radix_abi::file::socket_state(&kernel::SYS, kernel::slot_of(stream))
            .map_err(|_| refused())?;
        let kind = Kind::of(state.user, desktop_user, app).ok_or_else(refused)?;
        Ok(Who { user: state.user, process: state.peer, kind })
    }
}

/// What the program that made `surface` is to the desktop; `None` once
/// the program is gone.
pub fn kind_of(surface: &WlSurface) -> Option<Kind> {
    let client = surface.client()?;
    Some(Peer::of(&client).who.kind.clone())
}

/// What a program windowd started itself does for the desktop: each has a
/// protocol that no other program is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Serves {
    /// It reads the screens to the person ([`crate::reader`], ADR 0881).
    Reader,
    /// It is actionsd(8), which AI clients ask ([`crate::consent`], ADR
    /// 1048).
    Actions,
    /// It is desktopd(8), which draws the taskbar and the Super menu
    /// ([`crate::shell_protocol`], ADR 1202).
    Desktop,
}

/// What windowd keeps for a program.
#[derive(Debug)]
pub struct Peer {
    /// Who it is.
    pub who: Who,
    /// Its surfaces' state between its requests.
    pub compositor: CompositorClientState,
    /// What it does for the desktop, if windowd started it itself with
    /// this connection.
    serves: Option<Serves>,
    /// Whether it is gone: it closed its connection, or broke a
    /// protocol's rule.
    gone: AtomicBool,
    /// Whether the person has used a window of its, which may be closed by
    /// now.
    used: AtomicBool,
}

impl Peer {
    /// What windowd keeps for `client`, which it took in.
    ///
    /// # Panics
    ///
    /// If `client` is not one [`Clients::take_in`] took in: no other
    /// reaches the display.
    pub fn of(client: &Client) -> &Peer {
        client.get_data::<Peer>().expect("a client windowd did not take in")
    }

    /// What the program does for the desktop, if windowd started it.
    pub fn serves(&self) -> Option<Serves> {
        self.serves
    }

    /// The person uses a window of the program's.
    pub fn note_use(&self) {
        self.used.store(true, Ordering::Relaxed);
    }

    /// Whether the person has used a window of the program's since it
    /// connected.
    pub fn was_used(&self) -> bool {
        self.used.load(Ordering::Relaxed)
    }

    /// The ID of the bundle the program is in its sandbox, which no
    /// program chooses (ADR 0841): none for the person's own programs
    /// and root's.
    pub fn app(&self) -> Option<&str> {
        match &self.who.kind {
            Kind::App(app) => Some(&app.id),
            Kind::Own | Kind::Elevated => None,
        }
    }
}

impl ClientData for Peer {
    fn initialized(&self, _client: ClientId) {}

    fn disconnected(&self, _client: ClientId, _reason: DisconnectReason) {
        self.gone.store(true, Ordering::Release);
    }
}

/// One program's connection.
#[derive(Debug)]
struct Connection {
    /// windowd's copy of the descriptor, to wait on.
    waited_on: UnixStream,
    client: Client,
    peer: Arc<Peer>,
}

/// Every program's.
#[derive(Debug, Default)]
pub struct Clients {
    connections: Vec<Connection>,
}

impl Clients {
    /// Takes the program `who` in, which connected as `stream`.
    ///
    /// # Errors
    ///
    /// EMFILE when [`CLIENTS_MAX`] are connected or the process has no
    /// descriptor left, and what fcntl(2) fails with.
    pub fn take_in(
        &mut self,
        display: &Display<Shell>,
        stream: UnixStream,
        who: Who,
    ) -> io::Result<()> {
        self.take(display, stream, who, None)
    }

    /// Takes in a program of the desktop's own, which windowd started as
    /// `who` with the other end of `stream`: the one connection that is
    /// offered the protocol of what it `serves` as.
    ///
    /// # Errors
    ///
    /// As [`Clients::take_in`].
    pub fn take_in_started(
        &mut self,
        display: &Display<Shell>,
        stream: UnixStream,
        who: Who,
        serves: Serves,
    ) -> io::Result<()> {
        self.take(display, stream, who, Some(serves))
    }

    fn take(
        &mut self,
        display: &Display<Shell>,
        stream: UnixStream,
        who: Who,
        serves: Option<Serves>,
    ) -> io::Result<()> {
        if self.connections.len() >= CLIENTS_MAX {
            return Err(io::Error::from_raw_os_error(libc::EMFILE));
        }
        stream.set_nonblocking(true)?;
        let waited_on = stream.try_clone()?;
        let peer = Arc::new(Peer {
            who,
            compositor: CompositorClientState::default(),
            serves,
            gone: AtomicBool::new(false),
            used: AtomicBool::new(false),
        });
        let client = display.handle().insert_client(stream, peer.clone())?;
        self.connections.push(Connection { waited_on, client, peer });
        Ok(())
    }

    /// Whether the program windowd started that `serves` as this is
    /// connected.
    pub fn serves(&self, serves: Serves) -> bool {
        self.connections.iter().any(|connection| connection.peer.serves == Some(serves))
    }

    /// Has the program windowd started that `serves` as this read the end
    /// of its connection, by which it knows that the desktop ends.
    pub fn hang_up(&self, serves: Serves) {
        let of = |connection: &&Connection| connection.peer.serves == Some(serves);
        for connection in self.connections.iter().filter(of) {
            // One that closed its end already has nothing to be told.
            let _ = connection.waited_on.shutdown(Shutdown::Write);
        }
    }

    /// What to wait on for each program, in an order that holds until
    /// one is taken in or [`Clients::let_go`] runs.
    pub fn waited_on(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.connections.iter().map(|connection| connection.waited_on.as_fd())
    }

    /// Lets each program speak whose place in [`Clients::waited_on`]
    /// `wrote` names.
    pub fn hear(
        &self,
        display: &mut Display<Shell>,
        shell: &mut Shell,
        wrote: impl IntoIterator<Item = usize>,
    ) {
        let backend = display.backend();
        for at in wrote {
            let Some(connection) = self.connections.get(at) else { continue };
            // What a program did wrong ends that program, and
            // [`Clients::let_go`] finds it gone.
            let _ = backend.dispatch_single_client(shell, connection.client.id());
        }
    }

    /// Lets go of the programs that are gone: their surfaces, and
    /// windowd's copies of their connections.
    pub fn let_go(&mut self, display: &mut Display<Shell>, shell: &mut Shell) {
        let backend = display.backend();
        self.connections.retain(|connection| {
            let gone = connection.peer.gone.load(Ordering::Acquire);
            if gone {
                // Its surfaces go with one more call, which finds no
                // request and tidies up.
                let _ = backend.dispatch_single_client(shell, connection.client.id());
            }
            !gone
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> Arc<App> {
        Arc::new(App { id: "org.example.notes".to_owned(), reads_clipboard: false, quiet: false })
    }

    #[test]
    fn a_program_s_kind_follows_from_its_account_and_its_socket() {
        assert_eq!(Kind::of(1000, 1000, None), Some(Kind::Own));
        assert_eq!(Kind::of(1000, 1000, Some(app())), Some(Kind::App(app())));
        assert_eq!(Kind::of(0, 1000, None), Some(Kind::Elevated));
        // Root's program is root's through a sandbox's socket too.
        assert_eq!(Kind::of(0, 1000, Some(app())), Some(Kind::Elevated));
    }

    #[test]
    fn in_root_s_desktop_no_program_is_elevated() {
        assert_eq!(Kind::of(0, 0, None), Some(Kind::Own));
        assert_eq!(Kind::of(0, 0, Some(app())), Some(Kind::App(app())));
    }

    #[test]
    fn another_account_has_no_kind() {
        assert_eq!(Kind::of(1001, 1000, None), None);
        assert_eq!(Kind::of(1001, 1000, Some(app())), None);
        assert_eq!(Kind::of(1000, 0, None), None);
    }
}
