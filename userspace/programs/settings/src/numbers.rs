// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Having each screen show its number (`dukovo_screens_v1`), over a
//! connection to the window server of its own, which is closed once the
//! server has the requests. Nothing here waits past a deadline, so a
//! window server that hangs leaves no thread behind.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use dukui::prelude::*;
use sysapi::poll::{PollFd, poll_until};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use window_protocols::client::ScreenNumbers;
use window_protocols::screens::SCREENS;

/// How long the window server has to take the requests.
pub const PATIENCE: Duration = Duration::from_secs(2);

/// What the window server said.
#[derive(Debug, Default)]
struct Heard {
    /// The global's number and version.
    screens: Option<(u32, u32)>,
    /// How many of the waits for the server are over.
    answered: u32,
}

impl Dispatch<WlRegistry, ()> for Heard {
    fn event(
        heard: &mut Heard,
        _registry: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Heard>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event
            && interface == SCREENS.name
        {
            heard.screens = Some((name, version));
        }
    }
}

impl Dispatch<WlCallback, ()> for Heard {
    fn event(
        heard: &mut Heard,
        _callback: &WlCallback,
        _event: wl_callback::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Heard>,
    ) {
        heard.answered += 1;
    }
}

/// Has each screen of `numbers`, a name and its number, show the number,
/// through the window server that listens at `socket`. This waits for the
/// server, `patience` at most.
///
/// # Errors
///
/// Why the numbers cannot be shown.
pub fn show(socket: &Path, numbers: &[(String, u32)], patience: Duration) -> Result<(), Text> {
    let deadline = Instant::now() + patience;
    let failed = |why: &dyn std::fmt::Display| Text::data(&why.to_string());
    let stream = UnixStream::connect(socket).map_err(|why| failed(&why))?;
    let connection = Connection::from_socket(stream).map_err(|why| failed(&why))?;
    let mut queue = connection.new_event_queue();
    let registry = connection.display().get_registry(&queue.handle(), ());
    let mut heard = Heard::default();
    wait(&connection, &mut queue, &mut heard, deadline)?;
    let global = heard.screens.ok_or_else(|| t!("numbers-unoffered"))?;
    let screens = ScreenNumbers::bind(&connection.backend(), &registry.id(), global)
        .map_err(|why| failed(&why))?;
    for (screen, number) in numbers {
        screens.show_number(screen, *number).map_err(|why| failed(&why))?;
    }
    screens.stop().map_err(|why| failed(&why))?;
    wait(&connection, &mut queue, &mut heard, deadline)
}

/// Waits until the window server has taken all that was sent, and no
/// longer than to `deadline`.
fn wait(
    connection: &Connection,
    queue: &mut EventQueue<Heard>,
    heard: &mut Heard,
    deadline: Instant,
) -> Result<(), Text> {
    let failed = |why: &dyn std::fmt::Display| Text::data(&why.to_string());
    let before = heard.answered;
    connection.display().sync(&queue.handle(), ());
    loop {
        queue.dispatch_pending(heard).map_err(|why| failed(&why))?;
        if heard.answered != before {
            return Ok(());
        }
        connection.flush().map_err(|why| failed(&why))?;
        // None while events that were read wait to be dispatched.
        let Some(guard) = connection.prepare_read() else { continue };
        let fd = guard.connection_fd();
        let ready = poll_until(&mut [PollFd::new(fd, libc::POLLIN)], Some(deadline))
            .map_err(|why| failed(&why))?;
        if ready == 0 {
            return Err(t!("window-server-silent"));
        }
        match guard.read() {
            Ok(_) => {}
            Err(WaylandError::Io(why)) if why.kind() == io::ErrorKind::WouldBlock => {}
            Err(why) => return Err(failed(&why)),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Read as _, Write as _};
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use super::*;

    /// The numbers a stand-in was asked to show.
    pub(crate) type Asked = Arc<Mutex<Vec<(String, u32)>>>;

    /// A window server at `socket` for one program: it offers the
    /// screens' numbers, answers every wait, and keeps what was asked.
    pub(crate) fn stand_in(socket: &Path) -> Asked {
        let listener = UnixListener::bind(socket).unwrap();
        let asked = Asked::default();
        let keeps = asked.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                serve(stream.unwrap(), &keeps);
            }
        });
        asked
    }

    fn word(bytes: &[u8]) -> u32 {
        u32::from_ne_bytes(bytes[..4].try_into().unwrap())
    }

    /// The event `opcode` of the object `object` with the words `args`.
    fn event(object: u32, opcode: u32, args: &[u8]) -> Vec<u8> {
        let size = 8 + args.len() as u32;
        let mut event = [object.to_ne_bytes(), (size << 16 | opcode).to_ne_bytes()].concat();
        event.extend_from_slice(args);
        event
    }

    fn serve(mut stream: UnixStream, asked: &Asked) {
        // `wl_display` is object 1.
        let (mut registry, mut screens) = (0, 0);
        let mut head = [0; 8];
        while stream.read_exact(&mut head).is_ok() {
            let (object, rest) = (word(&head), word(&head[4..]));
            let (opcode, size) = (rest & 0xffff, rest >> 16);
            let mut args = vec![0; size as usize - 8];
            stream.read_exact(&mut args).unwrap();
            if object == 1 && opcode == 1 {
                registry = word(&args);
                let name = b"dukovo_screens_v1\0";
                let mut global = 7_u32.to_ne_bytes().to_vec();
                global.extend((name.len() as u32).to_ne_bytes());
                global.extend(name);
                global.resize(global.len().next_multiple_of(4), 0);
                global.extend(1_u32.to_ne_bytes());
                stream.write_all(&event(registry, 0, &global)).unwrap();
            } else if object == 1 {
                // `sync`: done, and the callback's number is free again.
                let callback = word(&args);
                stream.write_all(&event(callback, 0, &[0; 4])).unwrap();
                stream.write_all(&event(1, 1, &callback.to_ne_bytes())).unwrap();
            } else if object == registry {
                // `bind`: the new object's number is the last word.
                screens = word(&args[args.len() - 4..]);
            } else if object == screens && opcode == 1 {
                let length = word(&args) as usize;
                let name = String::from_utf8(args[4..3 + length].to_vec()).unwrap();
                let number = word(&args[args.len() - 4..]);
                asked.lock().unwrap().push((name, number));
            }
        }
    }

    #[test]
    fn a_window_server_that_does_not_answer_is_given_up_on() {
        let socket = std::env::temp_dir().join(format!("settings-hung-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let numbers = [("virtio0/0".to_owned(), 1)];
        let started = Instant::now();
        let shown = show(&socket, &numbers, Duration::from_millis(50));
        assert!(shown.is_err());
        assert!(started.elapsed() >= Duration::from_millis(50));
        drop(listener);
        let _ = std::fs::remove_file(&socket);
    }
}
