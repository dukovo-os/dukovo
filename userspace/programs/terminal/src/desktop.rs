// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The connection to the window server: what it offers, and what it
//! tells the terminal.
//!
//! Wayland's events come object by object. They are taken in here and
//! kept, in the order they came, as what they mean to the terminal
//! ([`Heard`]): a window is to have a size, a key went down, the
//! clipboard has text. The terminal acts on them after the connection
//! is read, with all its state at hand, and nothing here decides
//! anything.
//!
//! A window's objects carry the number the terminal knows the window by
//! ([`Number`]), so that what is heard of them says which window it is
//! for.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use wayland_client::backend::ObjectId;
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use window_protocols::client::{Global, PaneTerminal, Taskbar, TypedEnter};
use window_protocols::drag::{CLIENT_KIND, FILES_KIND};

/// The number the terminal knows a window by.
pub type Number = u32;

/// The kinds of clipboard text the terminal gives and takes, the one
/// it would rather have first.
pub const TEXT_KINDS: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

/// What the pointer shows over a window of the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointing {
    /// The arrow: over the tabs and the scroll bar, and over the text
    /// of a program that takes the mouse itself.
    Arrow,
    /// The beam between letters: over text that can be selected.
    Beam,
}

/// What a window is asked to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// Its width and height in window units; 0 leaves one to the
    /// terminal.
    pub size: (i32, i32),
    /// Whether it is the window in front.
    pub active: bool,
}

/// One of the two rounds of asking the window server what it offers:
/// its globals come in the first, and what the seat has in the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Round(u8);

/// The round trip that a held key waits for before it repeats, by its
/// number.
#[derive(Clone, Copy, Debug)]
struct StillHeld(u32);

/// What the window server told the terminal.
#[derive(Debug)]
pub enum Heard {
    /// The window server said all it offers: windows may be made.
    Ready,
    /// The window is asked to be so, from its next drawing, which
    /// answers `serial`.
    Configure { window: Number, asked: Asked, serial: u32 },
    /// The person closed the window.
    Close(Number),
    /// The screen the window is on has this scale, in 120ths.
    Scale { window: Number, scale: u32 },
    /// The window's last drawing shows: the next may be sent.
    Shown(Number),
    /// The window server reads the buffer no more.
    Free { window: Number, buffer: u32 },
    /// The keyboard's layout, as xkbcommon's text, `size` bytes of the
    /// file.
    Layout { file: OwnedFd, size: u32 },
    /// How fast a held key repeats: times a second, and the
    /// milliseconds before the first.
    Repeat { rate: i32, delay: i32 },
    /// The keyboard is the window's, or no window's.
    Keys(Option<Number>),
    /// A key went down or up.
    Key { code: u32, pressed: bool, serial: u32 },
    /// The window server answered what [`Desktop::ask`] asked with this
    /// number.
    Answered(u32),
    /// The modifiers held, latched and locked, and the layout.
    Modifiers { held: u32, latched: u32, locked: u32, layout: u32 },
    /// The pointer came onto the window, at this place of it.
    Enter { window: Number, at: (f64, f64) },
    /// The pointer left.
    Leave,
    /// The pointer moved to this place of the window it is on.
    Motion { at: (f64, f64) },
    /// A button went down or up.
    Button { button: u32, pressed: bool, serial: u32, time: u32 },
    /// The wheel turned: `notches` 120ths of a notch down, or for a
    /// touchpad `slid` window units.
    Wheel { notches: i32, slid: f64 },
    /// Another program asks for the text the terminal copied, written
    /// to `to`: the kinds the terminal offers are the same bytes.
    Send { to: OwnedFd },
    /// Another program copied: the terminal's text is the clipboard's
    /// no more.
    Replaced,
    /// The person let go of a drag over the window, whose text
    /// [`Desktop::take_drop`] asks for.
    Dropped(Number),
}

/// What a person dropped on a window, until its text came. The program it
/// came from is told then that the terminal is done with it.
#[derive(Debug)]
pub struct Dropped {
    offer: wl_data_offer::WlDataOffer,
    /// Whether the text is the paths of files, a line for each.
    pub paths: bool,
}

impl Drop for Dropped {
    fn drop(&mut self) {
        self.offer.finish();
        self.offer.destroy();
    }
}

/// The kind of text that a clipboard or a drag with `kinds` has.
fn text_of(kinds: &[String]) -> Option<&'static str> {
    TEXT_KINDS.into_iter().find(|kind| kinds.iter().any(|other| other == kind))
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
    pointer: Option<wl_pointer::WlPointer>,
    /// Pointers by the names of their shapes, the object the
    /// terminal's pointer is given a shape through, and the serial of
    /// the pointer's coming onto a window, which a shape is asked
    /// with.
    shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    shaped: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    entered: Option<u32>,
    /// Drawing at the screen's own pixels.
    pub viewporter: Option<wp_viewporter::WpViewporter>,
    /// The screen's scale.
    pub fractions: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    copies: Option<wl_data_device_manager::WlDataDeviceManager>,
    device: Option<wl_data_device::WlDataDevice>,
    /// The global that shares title bars, with the version the window
    /// server has of it, and the number of the one that knows windows
    /// again.
    pub title_bars: Option<Global>,
    /// See [`Told::title_bars`].
    pub names: Option<u32>,
    /// The global through which a program says what its windows hold,
    /// for a screen reader.
    pub describes: Option<Global>,
    /// The global through which a terminal the system started says
    /// which shell an Enter went to.
    typing: Option<Global>,
    /// The global through which a program says what its button on the
    /// taskbar shows.
    on_taskbar: Option<Global>,
    /// The global of a terminal that the window server had started for a
    /// place of an app's window.
    in_pane: Option<Global>,
    /// What was heard and is not yet acted on.
    pub heard: VecDeque<Heard>,
    /// What a window was asked to be since its last configure.
    asked: Vec<(Number, Asked)>,
    /// The wheel's turns since the pointer's last frame.
    wheel: (i32, f64),
    /// The offers the data device introduced, each with the kinds it
    /// has, and the one that is the clipboard.
    offers: Vec<(wl_data_offer::WlDataOffer, Vec<String>)>,
    clipboard: Option<wl_data_offer::WlDataOffer>,
    /// What a person drags over a window and can drop there, and the one
    /// that was dropped and is not yet asked for.
    dragged: Option<(Number, wl_data_offer::WlDataOffer)>,
    dropped: Option<wl_data_offer::WlDataOffer>,
    /// The text the terminal copied, while it is the clipboard's.
    source: Option<wl_data_source::WlDataSource>,
}

/// The connection and what comes over it.
#[derive(Debug)]
pub struct Desktop {
    /// The connection.
    pub connection: Connection,
    queue: EventQueue<Told>,
    /// The object that says which shell an Enter went to, from the first
    /// one after the window server offered it, which it may do once the
    /// terminal has started.
    typed: Option<TypedEnter>,
    /// What says what the terminal's taskbar button shows, once it was
    /// used.
    taskbar: Option<Taskbar>,
    /// What the window server and the terminal of a pane speak over, once
    /// that was looked for and is offered.
    pub pane: Option<PaneTerminal>,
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
    /// [`Heard::Ready`]: nothing here waits for a window server that is
    /// slow to answer, or that is not there to answer yet.
    ///
    /// # Errors
    ///
    /// When there is no window server to connect to.
    pub fn connect() -> io::Result<Desktop> {
        let connection = Connection::connect_to_env().map_err(gone)?;
        let queue = connection.new_event_queue();
        let handle = queue.handle();
        let registry = connection.display().get_registry(&handle, ());
        connection.display().sync(&handle, Round(1));
        let told = Told { registry: Some(registry), ..Told::default() };
        Ok(Desktop { connection, queue, typed: None, taskbar: None, pane: None, told })
    }

    /// Takes what the window server offers into use, once it said all
    /// of it ([`Heard::Ready`]).
    ///
    /// # Errors
    ///
    /// When it does not offer what a window takes.
    pub fn ready(&mut self) -> io::Result<()> {
        let told = &mut self.told;
        let missing = [
            ("wl_compositor", told.compositor.is_none()),
            ("wl_shm", told.shm.is_none()),
            ("xdg_wm_base", told.shell.is_none()),
            ("wl_seat", told.seat.is_none()),
        ];
        if let Some((name, _)) = missing.iter().find(|(_, missing)| *missing) {
            return Err(gone(format!("it offers no {name}")));
        }
        if let (Some(copies), Some(seat)) = (&told.copies, &told.seat) {
            told.device = Some(copies.get_data_device(seat, &self.queue.handle(), ()));
        }
        Ok(())
    }

    /// Asks the window server to say when it has told all that it knows
    /// now: [`Heard::Answered`] with `number`.
    pub fn ask(&self, number: u32) {
        self.connection.display().sync(&self.queue.handle(), StillHeld(number));
    }

    /// The connection, to wait on.
    pub fn waited(&self) -> BorrowedFd<'_> {
        self.connection.as_fd()
    }

    /// What makes a window's objects hear.
    pub fn handle(&self) -> QueueHandle<Told> {
        self.queue.handle()
    }

    /// The registry, to bind a global of Dukovo's own protocols from.
    pub fn registry(&self) -> Option<ObjectId> {
        self.told.registry.as_ref().map(Proxy::id)
    }

    /// Sends what the terminal asked of the window server. Returns
    /// whether all of it went: when the connection takes no more, the
    /// rest goes with a later flush, once the connection can be
    /// written.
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

    /// Asks for the clipboard's text, written to `to`, which is the
    /// writing program's from then on: the terminal's own hold on it is
    /// let go, so that the text ends when that program is done. Whether
    /// there is any text to ask for.
    pub fn paste(&self, to: OwnedFd) -> bool {
        let Some(offer) = &self.told.clipboard else { return false };
        let Some(kind) = text_of(self.told.kinds_of(offer)) else { return false };
        offer.receive(kind.to_owned(), to.as_fd());
        drop(to);
        true
    }

    /// Which text the clipboard holds, if an AI client put it there: the
    /// window server alone says so ([`CLIENT_KIND`]).
    pub fn of_client(&self) -> Option<ObjectId> {
        let offer = self.told.clipboard.as_ref()?;
        let marked = self.told.kinds_of(offer).iter().any(|kind| kind == CLIENT_KIND);
        marked.then(|| offer.id())
    }

    /// Asks for the name of the client that put the clipboard's text there,
    /// written to `to` as [`Desktop::paste`] says.
    pub fn whose(&self, to: OwnedFd) {
        if let Some(offer) = &self.told.clipboard {
            offer.receive(CLIENT_KIND.to_owned(), to.as_fd());
        }
        drop(to);
    }

    /// Asks for the text of what was dropped last, written to `to` as
    /// [`Desktop::paste`] says.
    pub fn take_drop(&mut self, to: OwnedFd) -> Option<Dropped> {
        let offer = self.told.dropped.take()?;
        let at = self.told.offers.iter().position(|(other, _)| *other == offer)?;
        let (offer, kinds) = self.told.offers.swap_remove(at);
        let paths = kinds.iter().any(|kind| kind == FILES_KIND);
        let dropped = Dropped { offer, paths };
        dropped.offer.receive(text_of(&kinds)?.to_owned(), to.as_fd());
        drop(to);
        Some(dropped)
    }

    /// Tells the window server, where it wants to know, that the Enter
    /// of the key event `serial` goes to the shell on the
    /// pseudo-terminal of the file number `terminal`.
    pub fn entered(&mut self, serial: u32, terminal: u64) {
        if self.typed.is_none()
            && let (Some(global), Some(registry)) = (self.told.typing, &self.told.registry)
        {
            let backend = self.connection.backend();
            self.typed = TypedEnter::bind(&backend, &registry.id(), global).ok();
        }
        let Some(typed) = &self.typed else { return };
        // A window server that is gone takes no word of the line, which
        // then is not one the person is known to have typed. The loop
        // finds the loss when it next reads or flushes.
        if typed.entered(serial, terminal).is_ok() {
            let _ = self.flush();
        }
    }

    /// What says what the terminal's button on the taskbar shows, bound at
    /// its first use; none where the window server has no taskbar to tell.
    pub fn taskbar(&mut self) -> Option<&Taskbar> {
        if self.taskbar.is_none()
            && let (Some(global), Some(registry)) = (self.told.on_taskbar, &self.told.registry)
        {
            let backend = self.connection.backend();
            self.taskbar = Taskbar::bind(&backend, &registry.id(), global).ok();
        }
        self.taskbar.as_ref()
    }

    /// Binds [`Desktop::pane`] where the window server offers it, which it
    /// may do once the terminal runs.
    pub fn look_for_pane(&mut self) {
        if self.pane.is_none()
            && let (Some(global), Some(registry)) = (self.told.in_pane, &self.told.registry)
        {
            let backend = self.connection.backend();
            self.pane = PaneTerminal::bind(&backend, &registry.id(), global).ok();
        }
    }

    /// Lets the person move the window `toplevel` with the pointer, as
    /// the title bar does: `serial` is that of the button that went
    /// down.
    pub fn drag(&self, toplevel: &xdg_toplevel::XdgToplevel, serial: u32) {
        if let Some(seat) = &self.told.seat {
            toplevel._move(seat, serial);
        }
    }

    /// Asks the window server to show its pointer of the shape
    /// `pointing` while the pointer is on a window of the terminal
    /// (`wp_cursor_shape_v1`). A window server that has no pointers by
    /// name shows its arrow, as before.
    pub fn point_as(&mut self, pointing: Pointing) {
        let told = &mut self.told;
        let (Some(shapes), Some(pointer), Some(entered)) =
            (&told.shapes, &told.pointer, told.entered)
        else {
            return;
        };
        let handle = self.queue.handle();
        let shaped = told.shaped.get_or_insert_with(|| shapes.get_pointer(pointer, &handle, ()));
        let shape = match pointing {
            Pointing::Arrow => wp_cursor_shape_device_v1::Shape::Default,
            Pointing::Beam => wp_cursor_shape_device_v1::Shape::Text,
        };
        shaped.set_shape(entered, shape);
    }

    /// Makes the terminal's text the clipboard's: the window server
    /// asks for it when a program pastes ([`Heard::Send`]). `serial` is
    /// that of the key or the button that copied.
    pub fn copy(&mut self, serial: u32) {
        let (Some(copies), Some(device)) = (&self.told.copies, &self.told.device) else {
            return;
        };
        let source = copies.create_data_source(&self.queue.handle(), ());
        for kind in TEXT_KINDS {
            source.offer(kind.to_owned());
        }
        device.set_selection(Some(&source), serial);
        if let Some(before) = self.told.source.replace(source) {
            before.destroy();
        }
    }
}

impl Told {
    /// The window whose surface `surface` is.
    fn window_of(surface: &wl_surface::WlSurface) -> Option<Number> {
        surface.data::<Number>().copied()
    }

    /// The kinds that `offer` has.
    fn kinds_of(&self, offer: &wl_data_offer::WlDataOffer) -> &[String] {
        let known = self.offers.iter().find(|(other, _)| other == offer);
        known.map_or(&[], |(_, kinds)| kinds)
    }

    /// Lets go of the offers that are neither the clipboard nor a drag that
    /// can still be dropped.
    fn keep_only_what_counts(&mut self) {
        let dragged = self.dragged.as_ref().map(|(_, offer)| offer);
        let counts = [self.clipboard.clone(), dragged.cloned(), self.dropped.clone()];
        self.offers.retain(|(offer, _)| {
            let kept = counts.iter().flatten().any(|counts| counts == offer);
            if !kept {
                offer.destroy();
            }
            kept
        });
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
            "xdg_wm_base" => told.shell = Some(registry.bind(name, version.min(2), handle, ())),
            "wl_seat" => told.seat = Some(registry.bind(name, version.min(8), handle, ())),
            "wl_data_device_manager" => {
                told.copies = Some(registry.bind(name, version.min(3), handle, ()));
            }
            "wp_viewporter" => told.viewporter = Some(registry.bind(name, 1, handle, ())),
            "wp_cursor_shape_manager_v1" => {
                told.shapes = Some(registry.bind(name, 1, handle, ()));
            }
            "wp_fractional_scale_manager_v1" => {
                told.fractions = Some(registry.bind(name, 1, handle, ()));
            }
            "dukovo_title_bar_manager_v1" => told.title_bars = Some((name, version)),
            "dukovo_session_manager_v1" => told.names = Some(name),
            "dukovo_accessibility_manager_v1" => told.describes = Some((name, version)),
            "dukovo_typed_v1" => told.typing = Some((name, version)),
            "dukovo_taskbar_v1" => told.on_taskbar = Some((name, version)),
            "dukovo_pane_terminal_v1" => told.in_pane = Some((name, version)),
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
        let heard = match event {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => Heard::Layout { file: fd, size },
            wl_keyboard::Event::RepeatInfo { rate, delay } => Heard::Repeat { rate, delay },
            wl_keyboard::Event::Enter { surface, .. } => Heard::Keys(Told::window_of(&surface)),
            wl_keyboard::Event::Leave { .. } => Heard::Keys(None),
            wl_keyboard::Event::Key { serial, key, state, .. } => Heard::Key {
                code: key,
                pressed: state == WEnum::Value(wl_keyboard::KeyState::Pressed),
                serial,
            },
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => Heard::Modifiers {
                held: mods_depressed,
                latched: mods_latched,
                locked: mods_locked,
                layout: group,
            },
            _ => return,
        };
        told.heard.push_back(heard);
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
        let heard = match event {
            wl_pointer::Event::Enter { serial, surface, surface_x, surface_y } => {
                told.entered = Some(serial);
                match Told::window_of(&surface) {
                    Some(window) => Heard::Enter { window, at: (surface_x, surface_y) },
                    None => return,
                }
            }
            wl_pointer::Event::Leave { .. } => Heard::Leave,
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                Heard::Motion { at: (surface_x, surface_y) }
            }
            wl_pointer::Event::Button { serial, time, button, state } => Heard::Button {
                button,
                pressed: state == WEnum::Value(wl_pointer::ButtonState::Pressed),
                serial,
                time,
            },
            // The wheel's turns are told together when the pointer's
            // frame ends: a notch comes as both of these.
            wl_pointer::Event::AxisValue120 {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value120,
            } => {
                told.wheel.0 += value120;
                return;
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => {
                told.wheel.1 += value;
                return;
            }
            wl_pointer::Event::Frame => {
                let (notches, slid) = std::mem::take(&mut told.wheel);
                if notches == 0 && slid == 0.0 {
                    return;
                }
                // A wheel's notch is told in both ways: its 120ths win.
                Heard::Wheel { notches, slid: if notches == 0 { slid } else { 0.0 } }
            }
            _ => return,
        };
        told.heard.push_back(heard);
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

impl Dispatch<xdg_toplevel::XdgToplevel, Number> for Told {
    fn event(
        told: &mut Told,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        window: &Number,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                let active = states.as_chunks::<4>().0.iter().any(|state| {
                    u32::from_ne_bytes(*state) == xdg_toplevel::State::Activated as u32
                });
                told.asked.retain(|(other, _)| other != window);
                told.asked.push((*window, Asked { size: (width, height), active }));
            }
            xdg_toplevel::Event::Close => told.heard.push_back(Heard::Close(*window)),
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, Number> for Told {
    fn event(
        told: &mut Told,
        _surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        window: &Number,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let xdg_surface::Event::Configure { serial } = event else { return };
        let at = told.asked.iter().position(|(other, _)| other == window);
        let asked = at.map_or_default(|at| told.asked.swap_remove(at).1);
        told.heard.push_back(Heard::Configure { window: *window, asked, serial });
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, Number> for Told {
    fn event(
        told: &mut Told,
        _fraction: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        window: &Number,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            told.heard.push_back(Heard::Scale { window: *window, scale });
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
            told.heard.push_back(Heard::Ready);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, StillHeld> for Told {
    fn event(
        told: &mut Told,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        StillHeld(number): &StillHeld,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            told.heard.push_back(Heard::Answered(*number));
        }
    }
}

impl Dispatch<wl_callback::WlCallback, Number> for Told {
    fn event(
        told: &mut Told,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        window: &Number,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            told.heard.push_back(Heard::Shown(*window));
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, (Number, u32)> for Told {
    fn event(
        told: &mut Told,
        _buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        (window, buffer): &(Number, u32),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_buffer::Event::Release = event {
            told.heard.push_back(Heard::Free { window: *window, buffer: *buffer });
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Told {
    fn event(
        told: &mut Told,
        _device: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => told.offers.push((id, Vec::new())),
            wl_data_device::Event::Selection { id } => {
                told.clipboard = id;
                told.keep_only_what_counts();
            }
            // Text can be dropped anywhere on a window: it is typed in the
            // tab in front.
            wl_data_device::Event::Enter { serial, surface, id: Some(offer), .. } => {
                let kind = text_of(told.kinds_of(&offer));
                offer.accept(serial, kind.map(str::to_owned));
                let copies = match kind {
                    Some(_) => wl_data_device_manager::DndAction::Copy,
                    None => wl_data_device_manager::DndAction::None,
                };
                offer.set_actions(copies, copies);
                told.dragged =
                    Told::window_of(&surface).filter(|_| kind.is_some()).zip(Some(offer));
                told.keep_only_what_counts();
            }
            wl_data_device::Event::Leave => {
                told.dragged = None;
                told.keep_only_what_counts();
            }
            wl_data_device::Event::Drop => {
                if let Some((window, offer)) = told.dragged.take() {
                    told.dropped = Some(offer);
                    told.heard.push_back(Heard::Dropped(window));
                }
                told.keep_only_what_counts();
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(Told, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for Told {
    fn event(
        told: &mut Told,
        offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && let Some((_, kinds)) = told.offers.iter_mut().find(|(other, _)| other == offer)
        {
            kinds.push(mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Told {
    fn event(
        told: &mut Told,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } if told.source.as_ref() == Some(source) => {
                told.heard.push_back(Heard::Send { to: fd });
            }
            wl_data_source::Event::Cancelled => {
                source.destroy();
                if told.source.as_ref() == Some(source) {
                    told.source = None;
                    told.heard.push_back(Heard::Replaced);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_surface::WlSurface, Number> for Told {
    fn event(
        _told: &mut Told,
        _surface: &wl_surface::WlSurface,
        _event: wl_surface::Event,
        _window: &Number,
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
delegate_noop!(Told: wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(Told: wp_viewporter::WpViewporter);
delegate_noop!(Told: wp_viewport::WpViewport);
delegate_noop!(Told: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
