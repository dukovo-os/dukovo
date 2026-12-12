// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's screen reader (desktop-reader(8), ADRs 0881 and 0883).
//!
//! The window server starts it while something reads the screens to
//! the person, and hands it its connection as an open descriptor. It
//! is no program a person runs: without that connection there is
//! nothing for it to read, since the window server offers the reader's
//! protocol on that connection alone.
//!
//! It speaks through the window server, which passes its words to
//! consoled(8) and so to readerd(8), and it never opens a sound device
//! or a braille display itself.
//!
//! - [`desk`] is what it knows of the desktop and what it says of it.
//! - [`keys`] is what its own keys do.
//! - [`sheet`] is the thing it is on as a page, for the review keys and
//!   for a braille display.
//! - [`wire`] is what it asks of the window server.
//!
//! When it says too much, too little or the wrong thing, start with the
//! kernel flag `reader-log`, which has readerd log each thing it is
//! given to say, and with the boot test `desktop-reader`, which reads
//! that log.

#![forbid(unsafe_code)]

mod desk;
mod keys;
mod sheet;
#[cfg(test)]
mod tests;
mod wire;

use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::Instant;

use reading::Typed;
use sysapi::poll::{PollFd, poll};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use window_protocols::accessibility::UPDATE_MOST;
use window_protocols::client::{Reader, Told};
use window_protocols::reader::{READER, Typed as Went};

use crate::desk::Desk;
use crate::wire::Wire;

/// What the registry says of the reader's protocol.
#[derive(Debug, Default)]
struct Offered {
    /// The global's number and version.
    reader: Option<(u32, u32)>,
}

impl Dispatch<WlRegistry, ()> for Offered {
    fn event(
        offered: &mut Offered,
        _registry: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Offered>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event
            && interface == READER.name
        {
            offered.reader = Some((name, version));
        }
    }
}

/// The update in the first `size` bytes of `file`, or nothing for one
/// that is not there whole: read, and never mapped, so that a file a
/// program cut short is a short read and no fault.
///
/// Only a file that holds the bytes by its own account is read. A
/// pipe or a terminal, which a read could wait on for as long as its
/// program liked, has no length, and the reader waits on no program.
fn update_in(file: &File, size: u32) -> Vec<u8> {
    let holds = file.metadata().is_ok_and(|about| about.len() >= u64::from(size));
    if size > UPDATE_MOST || !holds {
        return Vec::new();
    }
    let mut bytes = vec![0; size as usize];
    match file.read_exact_at(&mut bytes, 0) {
        Ok(()) => bytes,
        Err(_) => Vec::new(),
    }
}

/// Tells `desk` the thing the window server told, at `now`.
fn hear(desk: &mut Desk, told: Told, now: Instant, wire: &mut Wire) {
    match told {
        Told::Window { id, title, program, kind } => desk.window(id, title, program, kind),
        Told::WindowGone(id) => desk.gone(id),
        Told::Keyboard(id) => desk.keyboard(id),
        Told::Tree { window, file, size, serial } => {
            // The file is closed before the window server hears that
            // the update was read.
            let bytes = update_in(&File::from(file), size);
            desk.tree_update(window, serial, &bytes, now, wire);
        }
        Told::Key { code, shift } => desk.key(code, shift, wire),
        Told::Typed(went) => {
            let typed = match went {
                Went::Stop => Typed::Stop,
                Went::Character => Typed::Character,
                Went::Line => Typed::Line,
                Went::Other => Typed::Other,
            };
            desk.typed(typed, now, wire);
        }
        Told::Front(front) => desk.front(front),
        Told::TreePart { window, file, size } => {
            // The file is closed here, as a tree's is: its piece is
            // kept until the update's last piece comes.
            let bytes = update_in(&File::from(file), size);
            desk.tree_part(window, (size == 0 || !bytes.is_empty()).then_some(&bytes[..]));
        }
        Told::Speaks { window, version } => desk.speaks(window, version),
    }
}

/// The window server ended the connection, or is gone: the reader's
/// work is done.
struct Gone;

/// Sends what waits for the window server. Returns whether all of it
/// went: the rest goes once the connection takes more.
fn flush(queue: &EventQueue<Offered>) -> Result<bool, Gone> {
    match queue.flush() {
        Ok(()) => Ok(true),
        Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
        Err(_) => Err(Gone),
    }
}

/// Reads the desktop of the window server at the other end of
/// `connection`, until the window server ends the connection or is
/// gone, which is how a reader's work ends: the window server that is
/// started in its place starts a reader of its own.
///
/// # Errors
///
/// Why the reader could not start.
pub fn read_desktop(connection: UnixStream) -> Result<(), String> {
    let connection = Connection::from_socket(connection).map_err(|error| error.to_string())?;
    let mut queue = connection.new_event_queue();
    let registry = connection.display().get_registry(&queue.handle(), ());
    let mut offered = Offered::default();
    let unanswered = |error| format!("the window server does not answer: {error}");
    queue.roundtrip(&mut offered).map_err(unanswered)?;
    let global = offered.reader.ok_or("the window server does not offer the reader's protocol")?;
    let reader = Reader::bind(&connection.backend(), &registry.id(), global)
        .map_err(|_| "the window server is gone".to_owned())?;
    let mut wire = Wire::new(reader);
    let mut desk = Desk::default();
    // However the connection ends, the reader ends well.
    let Err(Gone) = read_on(&connection, &mut queue, &mut offered, &mut desk, &mut wire);
    Ok(())
}

/// Reads what the window server sends on `connection` and has `desk`
/// say it through `wire`, for as long as the connection lasts.
fn read_on(
    connection: &Connection,
    queue: &mut EventQueue<Offered>,
    offered: &mut Offered,
    desk: &mut Desk,
    wire: &mut Wire,
) -> Result<std::convert::Infallible, Gone> {
    loop {
        let sent = flush(queue)?;
        // The connection is read under a guard that is taken before
        // the wait, so that nothing that came is left unread.
        queue.dispatch_pending(offered).map_err(|_| Gone)?;
        let guard = queue.prepare_read();
        let now = Instant::now();
        let timeout = desk.due().map(|due| due.saturating_duration_since(now));
        let events = if sent { libc::POLLIN } else { libc::POLLIN | libc::POLLOUT };
        let mut fds = [PollFd::new(connection.as_fd(), events)];
        match poll(&mut fds, timeout) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(Gone),
        }
        if fds[0].revents() & libc::POLLIN != 0
            && let Some(guard) = guard
        {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return Err(Gone),
            }
        }
        queue.dispatch_pending(offered).map_err(|_| Gone)?;
        let now = Instant::now();
        for told in wire.reader().told() {
            hear(desk, told, now, wire);
        }
        desk.settle(now, wire);
        if wire.gone() {
            return Err(Gone);
        }
    }
}
