// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The connection to the window server: what it offers, and what it
//! tells the game.
//!
//! Wayland's events come object by object. They are taken in here and
//! kept, in the order they came, as what they mean to the game
//! ([`Came`]): the window is to have a size, a key went down, the
//! frame showed. The window acts on them after the connection is read,
//! with all its state at hand, and nothing here decides anything. A
//! game has one window, so its objects carry no number: what is heard
//! of them is the window's.
//!
//! The connection is the terminal's (`terminal/src/desktop.rs`) with the
//! protocols a game takes beside it: pointer constraints and relative
//! pointer (ADR 0728) and the choice of who draws the window's frame.
//! A game does not use the clipboard, and it ignores the keyboard's
//! layout and its repeat, which it handles itself.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};

use wayland_client::backend::ObjectId;
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_locked_pointer_v1, zwp_pointer_constraints_v1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1, zwp_relative_pointer_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use window_protocols::client::Global;

/// The newest version of `xdg_wm_base` the game speaks: the first that
/// tells a window it is suspended.
const SHELL_VERSION: u32 = 6;

/// What a window is asked to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// Its width and height in window units; 0 leaves one to the
    /// game.
    pub size: (i32, i32),
    /// Whether it fills its screen.
    pub full: bool,
    /// Whether it is not shown, as when it is minimized: the window
    /// server shows no frames of it then.
    pub suspended: bool,
}

/// One of the two rounds of asking the window server what it offers:
/// its globals come in the first, and what the seat has in the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Round(u8);

/// What a frame callback is the user data of: the window server shows
/// the picture it was asked with.
#[derive(Clone, Copy, Debug)]
pub struct Frame;

/// What the window server told the game.
#[derive(Clone, Copy, Debug)]
pub enum Came {
    /// The window server said all it offers: the window may be made.
    Ready,
    /// The window is asked to be so, from its next drawing, which
    /// answers `serial`.
    Configure { asked: Asked, serial: u32 },
    /// The person closed the window.
    Close,
    /// The screen the window is on has this scale, in 120ths.
    Scale(u32),
    /// The window's last drawing shows: the next may be sent.
    Shown,
    /// The window server reads the buffer no more.
    Free(u32),
    /// The keyboard is the window's, or is no more.
    Keyboard(bool),
    /// A key, by its evdev code, went down or up.
    Key { code: u32, down: bool },
    /// The pointer came onto the window, at this place of it.
    Entered((f64, f64)),
    /// The pointer left.
    Left,
    /// The pointer moved to this place of the window.
    Moved((f64, f64)),
    /// A button, by its evdev code, went down or up.
    Button { button: u32, down: bool },
    /// The mouse moved by this much, as the mouse made it.
    Mouse((f64, f64)),
    /// The window server holds the pointer to the window, or does not
    /// any more.
    Held(bool),
}

/// What the window server offers, bound, and what was heard.
#[derive(Debug, Default)]
pub struct Told {
    registry: Option<wl_registry::WlRegistry>,
    /// Surfaces.
    pub compositor: Option<wl_compositor::WlCompositor>,
    /// Buffers of shared memory.
    pub shm: Option<wl_shm::WlShm>,
    /// Windows.
    pub shell: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// The seat's pointer.
    pub pointer: Option<wl_pointer::WlPointer>,
    /// Pointers by the names of their shapes, the object the game's
    /// pointer is given a shape through, and the serial of the
    /// pointer's coming onto the window, which a shape is asked with.
    shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    shaped: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    entered: Option<u32>,
    /// Drawing at the screen's own pixels.
    pub viewporter: Option<wp_viewporter::WpViewporter>,
    /// The screen's scale.
    pub fractions: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    /// Who draws the window's frame.
    pub decorations: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    /// Holding the pointer to the window.
    pub constraints: Option<zwp_pointer_constraints_v1::ZwpPointerConstraintsV1>,
    /// The mouse's own motion.
    pub mice: Option<zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1>,
    /// The global that shares title bars, with the version the window
    /// server has of it, and the number of the one that knows windows
    /// again.
    pub title_bars: Option<Global>,
    /// See [`Told::title_bars`].
    pub names: Option<u32>,
    /// The global through which a program says what its windows hold,
    /// for a screen reader.
    pub describes: Option<Global>,
    /// What was heard and is not yet acted on.
    pub heard: VecDeque<Came>,
    /// What the window was asked to be since its last configure.
    asked: Option<Asked>,
}

/// The connection and what comes over it.
#[derive(Debug)]
pub struct Desktop {
    /// The connection.
    pub connection: Connection,
    queue: EventQueue<Told>,
    /// What the window server offers and said.
    pub told: Told,
}

/// An error of the connection as an I/O error: the window server is
/// gone, or broke the protocol.
fn gone(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, format!("the window server: {error}"))
}

impl Desktop {
    /// Connects to the window server the environment names
    /// (`WAYLAND_DISPLAY`) and asks what it offers. The answer comes as
    /// everything does, when the connection is read, and ends with
    /// [`Came::Ready`]: nothing here waits for a window server that is
    /// slow to answer, or that is not there to answer yet.
    ///
    /// # Errors
    ///
    /// When there is no window server to connect to: `NotFound` when
    /// the environment names none, `ConnectionRefused` when the socket
    /// it names does not answer.
    pub fn connect() -> io::Result<Desktop> {
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "WAYLAND_DISPLAY is not set, so there is no desktop to open a window on",
            ));
        }
        let connection = Connection::connect_to_env().map_err(|error| {
            io::Error::new(
                io::ErrorKind::ConnectionRefused,
                format!("the window server does not answer: {error}"),
            )
        })?;
        let queue = connection.new_event_queue();
        let handle = queue.handle();
        let registry = connection.display().get_registry(&handle, ());
        connection.display().sync(&handle, Round(1));
        let told = Told { registry: Some(registry), ..Told::default() };
        Ok(Desktop { connection, queue, told })
    }

    /// A connection to nobody, for the tests of what a window does with
    /// what it hears: nothing it asks goes anywhere.
    #[cfg(test)]
    pub fn silent() -> Desktop {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let queue = connection.new_event_queue();
        Desktop { connection, queue, told: Told::default() }
    }

    /// Takes what the window server offers into use, once it said all
    /// of it ([`Came::Ready`]).
    ///
    /// # Errors
    ///
    /// When it does not offer what a window takes.
    pub fn ready(&self) -> io::Result<()> {
        let told = &self.told;
        let missing = [
            ("wl_compositor", told.compositor.is_none()),
            ("wl_shm", told.shm.is_none()),
            ("xdg_wm_base", told.shell.is_none()),
            ("wl_seat", told.seat.is_none()),
        ];
        match missing.iter().find(|(_, missing)| *missing) {
            Some((name, _)) => Err(gone(format!("it offers no {name}"))),
            None => Ok(()),
        }
    }

    /// The connection, to wait on.
    pub fn waited(&self) -> BorrowedFd<'_> {
        self.connection.as_fd()
    }

    /// What makes the window's objects hear.
    pub fn handle(&self) -> QueueHandle<Told> {
        self.queue.handle()
    }

    /// The registry, to bind a global of Dukovo's own protocols from.
    pub fn registry(&self) -> Option<ObjectId> {
        self.told.registry.as_ref().map(Proxy::id)
    }

    /// Sends what the game asked of the window server. Returns whether
    /// all of it went: when the connection takes no more, the rest goes
    /// with a later flush, once the connection can be written.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn flush(&self) -> io::Result<bool> {
        match self.queue.flush() {
            Ok(()) => Ok(true),
            Err(wayland_client::backend::WaylandError::Io(error))
                if error.kind() == io::ErrorKind::WouldBlock =>
            {
                Ok(false)
            }
            Err(error) => Err(gone(error)),
        }
    }

    /// Takes in what the window server sent, if `readable` says the
    /// connection has something, and leaves it in [`Told::heard`].
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn read(&mut self, readable: bool) -> io::Result<()> {
        if readable && let Some(reading) = self.queue.prepare_read() {
            match reading.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(error))
                    if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(gone(error)),
            }
        }
        self.queue.dispatch_pending(&mut self.told).map_err(gone)?;
        Ok(())
    }

    /// Has the window server show no pointer over the window: the
    /// window gives it no picture.
    pub fn hide_pointer(&self) {
        if let (Some(pointer), Some(entered)) = (&self.told.pointer, self.told.entered) {
            pointer.set_cursor(entered, None, 0, 0);
        }
    }

    /// Has the window server show its arrow over the window again. A
    /// window server that has no pointers by name shows it when the
    /// pointer next comes onto the window.
    pub fn show_pointer(&mut self) {
        let told = &mut self.told;
        let (Some(shapes), Some(pointer), Some(entered)) =
            (&told.shapes, &told.pointer, told.entered)
        else {
            return;
        };
        let handle = self.queue.handle();
        let shaped = told.shaped.get_or_insert_with(|| shapes.get_pointer(pointer, &handle, ()));
        shaped.set_shape(entered, wp_cursor_shape_device_v1::Shape::Default);
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for Told {
    fn event(
        told: &mut Told,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        let wl_registry::Event::Global { name, interface, version } = event else { return };
        match interface.as_str() {
            "wl_compositor" => {
                told.compositor = Some(registry.bind(name, version.min(6), handle, ()));
            }
            "wl_shm" => told.shm = Some(registry.bind(name, 1, handle, ())),
            "xdg_wm_base" => {
                told.shell = Some(registry.bind(name, version.min(SHELL_VERSION), handle, ()));
            }
            "wl_seat" => told.seat = Some(registry.bind(name, version.min(8), handle, ())),
            "wp_viewporter" => told.viewporter = Some(registry.bind(name, 1, handle, ())),
            "wp_cursor_shape_manager_v1" => {
                told.shapes = Some(registry.bind(name, 1, handle, ()));
            }
            "wp_fractional_scale_manager_v1" => {
                told.fractions = Some(registry.bind(name, 1, handle, ()));
            }
            "zxdg_decoration_manager_v1" => {
                told.decorations = Some(registry.bind(name, 1, handle, ()));
            }
            "zwp_pointer_constraints_v1" => {
                told.constraints = Some(registry.bind(name, 1, handle, ()));
            }
            "zwp_relative_pointer_manager_v1" => {
                told.mice = Some(registry.bind(name, 1, handle, ()));
            }
            "dukovo_title_bar_manager_v1" => told.title_bars = Some((name, version)),
            "dukovo_session_manager_v1" => told.names = Some(name),
            "dukovo_accessibility_manager_v1" => told.describes = Some((name, version)),
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Told {
    fn event(
        told: &mut Told,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        (): &(),
        _connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else {
            return;
        };
        if has.contains(wl_seat::Capability::Keyboard) && told.keyboard.is_none() {
            told.keyboard = Some(seat.get_keyboard(handle, ()));
        }
        if has.contains(wl_seat::Capability::Pointer) && told.pointer.is_none() {
            told.pointer = Some(seat.get_pointer(handle, ()));
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Told {
    fn event(
        told: &mut Told,
        _keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let came = match event {
            wl_keyboard::Event::Enter { .. } => Came::Keyboard(true),
            wl_keyboard::Event::Leave { .. } => Came::Keyboard(false),
            wl_keyboard::Event::Key { key, state, .. } => {
                Came::Key { code: key, down: state == WEnum::Value(wl_keyboard::KeyState::Pressed) }
            }
            // The keymap's descriptor is closed unread, with the event: a
            // key is read by its place, and no layout is needed for
            // that. A held key is the game's to handle, so the repeat
            // is not heard either.
            _ => return,
        };
        told.heard.push_back(came);
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Told {
    fn event(
        told: &mut Told,
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let came = match event {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                told.entered = Some(serial);
                Came::Entered((surface_x, surface_y))
            }
            wl_pointer::Event::Leave { .. } => {
                told.entered = None;
                Came::Left
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                Came::Moved((surface_x, surface_y))
            }
            wl_pointer::Event::Button { button, state, .. } => Came::Button {
                button,
                down: state == WEnum::Value(wl_pointer::ButtonState::Pressed),
            },
            _ => return,
        };
        told.heard.push_back(came);
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Told {
    fn event(
        _told: &mut Told,
        shell: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Told {
    fn event(
        told: &mut Told,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                let has = |state: xdg_toplevel::State| {
                    states
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|other| u32::from_ne_bytes(*other) == state as u32)
                };
                told.asked = Some(Asked {
                    size: (width, height),
                    full: has(xdg_toplevel::State::Fullscreen),
                    suspended: has(xdg_toplevel::State::Suspended),
                });
            }
            xdg_toplevel::Event::Close => told.heard.push_back(Came::Close),
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Told {
    fn event(
        told: &mut Told,
        _surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let xdg_surface::Event::Configure { serial } = event else { return };
        let asked = told.asked.take().unwrap_or_default();
        told.heard.push_back(Came::Configure { asked, serial });
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Told {
    fn event(
        told: &mut Told,
        _fraction: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            told.heard.push_back(Came::Scale(scale));
        }
    }
}

impl Dispatch<wl_callback::WlCallback, Round> for Told {
    fn event(
        told: &mut Told,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        round: &Round,
        connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        let wl_callback::Event::Done { .. } = event else { return };
        if *round == Round(1) {
            connection.display().sync(handle, Round(2));
        } else {
            told.heard.push_back(Came::Ready);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, Frame> for Told {
    fn event(
        told: &mut Told,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _frame: &Frame,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            told.heard.push_back(Came::Shown);
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, u32> for Told {
    fn event(
        told: &mut Told,
        _buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        buffer: &u32,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_buffer::Event::Release = event {
            told.heard.push_back(Came::Free(*buffer));
        }
    }
}

impl Dispatch<zwp_locked_pointer_v1::ZwpLockedPointerV1, ()> for Told {
    fn event(
        told: &mut Told,
        _locked: &zwp_locked_pointer_v1::ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            zwp_locked_pointer_v1::Event::Locked => told.heard.push_back(Came::Held(true)),
            zwp_locked_pointer_v1::Event::Unlocked => told.heard.push_back(Came::Held(false)),
            _ => {}
        }
    }
}

impl Dispatch<zwp_relative_pointer_v1::ZwpRelativePointerV1, ()> for Told {
    fn event(
        told: &mut Told,
        _mouse: &zwp_relative_pointer_v1::ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx_unaccel, dy_unaccel, .. } = event
        {
            told.heard.push_back(Came::Mouse((dx_unaccel, dy_unaccel)));
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for Told {
    fn event(
        _told: &mut Told,
        _surface: &wl_surface::WlSurface,
        _event: wl_surface::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // Which screens the surface is on: the scale comes on its own.
    }
}

delegate_noop!(Told: wl_compositor::WlCompositor);
delegate_noop!(Told: wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Told: wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);
delegate_noop!(Told: ignore wl_shm::WlShm);
delegate_noop!(Told: wl_shm_pool::WlShmPool);
delegate_noop!(Told: wp_viewporter::WpViewporter);
delegate_noop!(Told: wp_viewport::WpViewport);
delegate_noop!(Told: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
delegate_noop!(Told: zwp_pointer_constraints_v1::ZwpPointerConstraintsV1);
delegate_noop!(Told: zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1);
delegate_noop!(Told: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);
// The window server's answer to who draws the frame changes nothing a
// game does: it draws no frame of its own.
delegate_noop!(Told: ignore zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1);
