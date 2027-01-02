// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The platform on windowd: windows through xdg-shell, frames in
//! shared memory or as one color, and the protocols of windowd's that
//! come with them (section 35.2 of the design).
//!
//! [`Wayland`] binds what windowd offers in one round trip. What it
//! needs of it is `wl_compositor`, `wl_shm` and `xdg_wm_base`; the
//! rest it uses where it is offered, and where it is not the window
//! does without: no viewporter or fractional scale is a window of
//! scale 1, no `wp_presentation` is no [`Event::Presented`], and so on.
//!
//! The connection's events are taken in object by object and kept, as
//! what they mean to the app ([`Event`]), in the order they came;
//! nothing here decides anything for the app. Where an event is told
//! out of that order is said where it is: the look and a window's frame
//! timing and hints come from objects of `window-protocols` that hear on
//! their own, and are told after the events read with them.
//!
//! A connection that ends takes all of its objects with it: the wait that
//! finds it gone says so and drops the [`Link`], and what the app asks
//! until the next one goes nowhere. [`Platform::reconnect`] begins a new
//! link, whose first round trips run in the app's own waits, so that an
//! app goes on working while windowd starts.
//!
//! The parts: `window` (a window's objects and scale), `popup` (a
//! popup's placement and grab), `present` (its
//! buffers and commits, on the render thread's own event queue once the
//! render thread takes them), `access` (its tree for the screen reader),
//! `seat` (the keyboard), `pointer`, `pointer_lock` (the pointer held for a
//! game), `clipboard`, `primary` (the
//! primary selection beside it), `text_input` (the input method), `person`
//! (what the person did last, and what is asked of them) and `desk`
//! (the desktop's panels, screens and windows, for desktopd alone). When
//! a window shows nothing or the wrong thing, look at the protocol
//! messages first: `WAYLAND_DEBUG=1` prints them.

mod access;
mod activation;
mod capture;
mod clipboard;
mod color;
mod desk;
mod drag;
mod every_key;
mod find_window;
mod foreign;
mod person;
mod pointer;
mod pointer_lock;
mod popup;
mod present;
mod primary;
mod seat;
mod terminal_pane;
mod text_input;
mod window;

use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io;
use std::mem;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use wayland_client::backend::{ReadEventsGuard, WaylandError};
use wayland_client::protocol::{
    wl_callback, wl_compositor, wl_region, wl_registry, wl_seat, wl_shm, wl_surface,
};
use wayland_client::{
    Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1;
use wayland_protocols::wp::input_timestamps::zv1::client::zwp_input_timestamps_manager_v1;
use wayland_protocols::wp::presentation_time::client::wp_presentation;
use wayland_protocols::wp::single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1;
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
use wayland_protocols::xdg::dialog::v1::client::{xdg_dialog_v1, xdg_wm_dialog_v1};
use wayland_protocols::xdg::foreign::zv2::client::{zxdg_exporter_v2, zxdg_importer_v2};
use wayland_protocols::xdg::shell::client::{xdg_positioner, xdg_wm_base};
use window_protocols::client::{
    AppActions, Captures, Drag as Hands, FindWindow, Global, GlobalShortcuts, Look as LookObject,
    NotSent, Permissions, Power as PowerObject, PowerTold, Session as SessionObject, SessionTold,
    ShortcutTold, Taskbar,
};
use window_protocols::frame_clock::clock;
use window_protocols::global_shortcuts::Reason;
use window_protocols::look::{self, reduce};
use window_protocols::session::object as session;

use self::pointer::Pointer;
use self::present::{Doors, Offered, WaylandPresenter};
use self::seat::{Device, Keyboard};
use self::window::Window;
use crate::shell::{PanelManner, PanelPlace, Pictured, ShellRequest};
use crate::{
    Claim, Clipboard, CursorShape, DragOut, DropEffect, Event, Frame, FrameAct, FrameTiming, Hints,
    Interest, Limits, Look, OverFrame, Placement, Platform, PlatformError, Presenter, Scheme,
    Shortcut, Size, Spots, Subpixel, TabAct, TextInputState, VerifyResult, Wait, Why, WindowAnswer,
    WindowColor, WindowId, WindowOptions, look_among,
};

/// What `CLOCK_MONOTONIC` is called in `wp_presentation.clock_id`.
const MONOTONIC: u32 = 1;

/// The platform of an app whose windows are windowd's.
#[derive(Debug)]
pub struct Wayland {
    /// The connection, from when it is made until it is found gone.
    link: Option<Link>,
    /// The number the next window is given, whichever link it is made on.
    next_window: u32,
}

/// One connection to the window server, with all that was made on it.
#[derive(Debug)]
struct Link {
    connection: Connection,
    queue: EventQueue<Told>,
    told: Told,
    /// The right to read the connection, taken by [`Platform::prepare`]
    /// for [`Platform::ready`] to read with or let go.
    reading: Option<ReadEventsGuard>,
    /// What the window server is yet to answer before windows open.
    stage: Stage,
    /// The presenter, while the UI thread presents: once the link is
    /// ready and until a render thread takes it ([`Platform::presenter`]).
    presenter: Option<WaylandPresenter>,
}

/// How far a new link is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// It was asked what it offers.
    Offers,
    /// It was asked which clock its presentation's times are of, and what
    /// the desktop's screens are, which it says in answer to the bindings.
    Clock,
    /// Windows can open.
    Ready,
}

/// What the window server offers, and what the app is to be told of
/// what it said.
#[derive(Debug, Default)]
struct Told {
    registry: Option<wl_registry::WlRegistry>,
    /// The window server answered all that was asked of it before the
    /// last round trip began ([`Link::ask_all`]).
    answered: bool,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    shell: Option<xdg_wm_base::XdgWmBase>,
    /// Where a dialog is told it is modal, when the window server
    /// offers it.
    dialogs: Option<xdg_wm_dialog_v1::XdgWmDialogV1>,
    /// What gives a window its name for other programs.
    exporter: Option<zxdg_exporter_v2::ZxdgExporterV2>,
    importer: Option<zxdg_importer_v2::ZxdgImporterV2>,
    activation: Option<xdg_activation_v1::XdgActivationV1>,
    /// The serial of the last press of a key or a button the app's
    /// windows were sent: what a popup's grab names.
    pressed: Option<u32>,
    /// The token of the last request to place a popup again.
    repositions: u32,
    seat: Option<wl_seat::WlSeat>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    fractions: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    single_pixels: Option<wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1>,
    presentation: Option<wp_presentation::WpPresentation>,
    /// The clock its times are of, once it said.
    presentation_clock: Option<u32>,
    input_times: Option<zwp_input_timestamps_manager_v1::ZwpInputTimestampsManagerV1>,
    cursor_shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    data: clipboard::Data,
    primary: primary::Data,
    drags: drag::Drags,
    text_input: text_input::TextInput,
    every_key: every_key::EveryKey,
    pointer_lock: pointer_lock::PointerLock,
    /// The number and version of the globals of Dukovo's own that a
    /// window asks for its object of.
    frame_clocks: Option<Global>,
    accessibility: Option<Global>,
    title_bars: Option<Global>,
    tab_bars: Option<Global>,
    /// The number of the global that knows windows again by their names.
    sessions: Option<u32>,
    /// What tells of the person's session, from a window server that
    /// offers it.
    session: Option<SessionObject>,
    /// The look, bound when the window server offered it, and how many
    /// of its batches were taken as events.
    look: Option<LookObject>,
    looked: u32,
    /// The global shortcuts, bound when the window server offered them.
    shortcuts: Option<GlobalShortcuts>,
    /// The permissions the app asks for while it runs, bound when the window
    /// server offered them.
    permissions: Option<Permissions>,
    /// What the app asks for captures of the screen through, bound when the
    /// window server offered it, and the captures that go on.
    captures: Option<Captures>,
    captured: Vec<(u32, Arc<capture::Link>)>,
    /// The colors that the person was asked to point at.
    colors: Vec<(u32, Arc<color::Link>)>,
    /// The panes that the system's Terminal shows in.
    panes: terminal_pane::Panes,
    /// What the person did last that was no event of the app's windows.
    did: person::Did,
    /// The machine's power, bound when the window server offered it.
    power: Option<PowerObject>,
    /// What says what the app's taskbar button shows, bound when the window
    /// server offered it.
    taskbar: Option<Taskbar>,
    /// What the app asks for actionsd through, bound when the window server
    /// offered it.
    app_actions: Option<AppActions>,
    /// What finds the windows of other programs' processes.
    finder: find_window::Finder,
    /// The desktop's objects, for the program the window server started as
    /// the desktop, and the screens, which it alone is told of.
    desk: Option<desk::Desk>,
    screens: desk::Screens,
    windows: BTreeMap<WindowId, Window>,
    /// Where the presenter finds the windows' surfaces.
    doors: Doors,
    /// The UI thread presents, so a configure is acknowledged as it
    /// comes, and the next frame presented is drawn for it.
    presenting: bool,
    keyboard: Keyboard,
    pointer: Pointer,
    events: VecDeque<Event>,
}

/// The window server is gone, as the connection says.
fn gone(error: WaylandError) -> PlatformError {
    use io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, UnexpectedEof};
    match error {
        WaylandError::Io(error)
            if matches!(
                error.kind(),
                BrokenPipe | ConnectionAborted | ConnectionReset | UnexpectedEof
            ) =>
        {
            PlatformError::Gone
        }
        WaylandError::Io(error) => PlatformError::Io(error),
        WaylandError::Protocol(_) => PlatformError::Gone,
    }
}

fn dispatching(error: DispatchError) -> PlatformError {
    match error {
        DispatchError::Backend(error) => gone(error),
        DispatchError::BadMessage { .. } => PlatformError::Gone,
    }
}

/// Begins a read of the connection for the thread that waits on `queue`,
/// and then tells `state` what was read for it before.
///
/// The read begins first because the UI thread and the render thread read
/// for each other: an event that the other one read after the queue was
/// emptied and before the read began would stay in the queue, with nothing
/// left on the connection to end this thread's wait. From when the read
/// has begun until this thread reads or lets it go, neither reads.
/// [`EventQueue::prepare_read`] does not look at what the queue holds.
fn begin_read<S>(
    queue: &mut EventQueue<S>,
    state: &mut S,
) -> Result<ReadEventsGuard, PlatformError> {
    loop {
        let reading = queue.prepare_read();
        queue.dispatch_pending(state).map_err(dispatching)?;
        if let Some(reading) = reading {
            return Ok(reading);
        }
    }
}

impl Wayland {
    /// Connects to the window server the environment names
    /// (`WAYLAND_DISPLAY`) and binds what it offers.
    ///
    /// # Errors
    ///
    /// When there is no window server to connect to, or it lacks what
    /// a window needs.
    pub fn connect() -> Result<Wayland, PlatformError> {
        Wayland::start(Connection::connect_to_env().map_err(|_| PlatformError::Gone)?)
    }

    /// Takes the window server on the other end of `stream`: the
    /// connection a test makes without an environment.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub fn from_socket(stream: UnixStream) -> Result<Wayland, PlatformError> {
        Wayland::start(Connection::from_socket(stream).map_err(|_| PlatformError::Gone)?)
    }

    /// Reconnects as [`Platform::reconnect`] does, to the window server on
    /// the other end of `stream`.
    ///
    /// # Errors
    ///
    /// When the window server is gone already.
    pub fn reconnect_to(&mut self, stream: UnixStream) -> Result<(), PlatformError> {
        let connection = Connection::from_socket(stream).map_err(|_| PlatformError::Gone)?;
        self.link = Some(Link::begin(connection)?);
        Ok(())
    }

    /// The platform on `connection`, once the window server said what it
    /// offers.
    fn start(connection: Connection) -> Result<Wayland, PlatformError> {
        let mut link = Link::begin(connection)?;
        while !link.proceed()? {
            link.queue.blocking_dispatch(&mut link.told).map_err(dispatching)?;
        }
        // What was told in the meantime has the look in it, for the first
        // window ([`Platform::look`]).
        link.gather()?;
        Ok(Wayland { link: Some(link), next_window: 1 })
    }

    /// Runs `wait`, a part of the UI thread's wait, on the link. A link
    /// that is found gone, or that could not be made ready, is dropped.
    fn waiting<T>(
        &mut self,
        otherwise: T,
        wait: impl FnOnce(&mut Link) -> Result<T, PlatformError>,
    ) -> Result<T, PlatformError> {
        let Some(link) = &mut self.link else { return Ok(otherwise) };
        let waited = wait(link);
        if matches!(waited, Err(PlatformError::Gone)) || waited.is_err() && !link.is_ready() {
            self.link = None;
        }
        waited
    }

    /// Runs `ask`, a request of the app's, on the link. With none it goes
    /// nowhere, as the windows it is of are to be opened again; and that
    /// the link is gone is for the next wait to say.
    fn ask(
        &mut self,
        ask: impl FnOnce(&mut Link) -> Result<(), PlatformError>,
    ) -> Result<(), PlatformError> {
        match self.link.as_mut().filter(|link| link.is_ready()).map(ask) {
            None | Some(Err(PlatformError::Gone)) => Ok(()),
            Some(asked) => asked,
        }
    }
}

impl Link {
    /// Asks the window server at the other end of `connection` what it
    /// offers. [`Link::proceed`] takes its answers.
    fn begin(connection: Connection) -> Result<Link, PlatformError> {
        let queue = connection.new_event_queue();
        let registry = connection.display().get_registry(&queue.handle(), ());
        let told = Told { registry: Some(registry), presenting: true, ..Told::default() };
        let mut link =
            Link { connection, queue, told, reading: None, stage: Stage::Offers, presenter: None };
        link.ask_all()?;
        Ok(link)
    }

    /// Whether windows can open on it.
    fn is_ready(&self) -> bool {
        self.stage == Stage::Ready
    }

    /// Begins a round trip: `told.answered` once the window server
    /// answered all it was asked until now.
    fn ask_all(&mut self) -> Result<(), PlatformError> {
        self.told.answered = false;
        self.connection.display().sync(&self.queue.handle(), ());
        self.flush().map(|_| ())
    }

    /// Goes on with a new link as far as the window server's answers let
    /// it, and checks that it offers what a window needs. Returns whether
    /// the link is ready.
    fn proceed(&mut self) -> Result<bool, PlatformError> {
        while !self.is_ready() && mem::take(&mut self.told.answered) {
            let told = &mut self.told;
            if self.stage == Stage::Offers {
                told.windowing()?;
                told.data.open(told.seat.as_ref(), &self.queue.handle());
                told.primary.open(told.seat.as_ref(), &self.queue.handle());
                told.text_input.open(told.seat.as_ref(), &self.queue.handle());
                if told.presentation.is_some() || told.desk.is_some() {
                    self.stage = Stage::Clock;
                    self.ask_all()?;
                    continue;
                }
            }
            self.present_here()?;
            self.stage = Stage::Ready;
            self.told.screens.listed = true;
        }
        Ok(self.is_ready())
    }

    /// Makes the presenter, which the UI thread has until a render thread
    /// takes it.
    fn present_here(&mut self) -> Result<(), PlatformError> {
        let told = &self.told;
        let (compositor, _, shm) = told.windowing()?;
        let whole = compositor.create_region(&self.queue.handle(), ());
        whole.add(0, 0, i32::MAX, i32::MAX);
        let offered = Offered {
            shm: shm.clone(),
            whole,
            single_pixels: told.single_pixels.clone(),
            presentation: told
                .presentation
                .clone()
                .filter(|_| told.presentation_clock == Some(MONOTONIC)),
            sealing: Cell::new(
                told.frame_clocks.is_some_and(|(_, version)| version >= clock::SINCE_HINTS),
            ),
        };
        let presenter = WaylandPresenter::new(&self.connection, Arc::clone(&told.doors), offered);
        self.presenter = Some(presenter);
        Ok(())
    }

    /// Goes on with a link the app asked for with
    /// [`Platform::reconnect`], and tells it once windows can open: before
    /// all else the window server said, which is of the new link.
    fn go_on(&mut self) -> Result<(), PlatformError> {
        if !self.is_ready() && self.proceed()? {
            self.told.events.push_front(Event::Connected);
        }
        Ok(())
    }

    /// Sends what the app asked of the window server. Returns whether
    /// all of it went: with the connection full, the rest goes when it
    /// can be written.
    fn flush(&self) -> Result<bool, PlatformError> {
        match self.queue.flush() {
            Ok(()) => Ok(true),
            Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(error) => Err(gone(error)),
        }
    }

    /// Tells of the look, of the frames' timing and of hints when the
    /// objects that hear them heard news, and, while the UI thread
    /// presents, of what the presenter heard.
    fn gather(&mut self) -> Result<(), PlatformError> {
        let told = &mut self.told;
        if let Some(presenter) = &mut self.presenter {
            presenter.dispatch()?;
            told.events.extend(presenter.events());
        }
        // What an object heard is taken only once it heard another
        // batch, which is seldom: this runs after every wait.
        if let Some(object) = told.look.as_ref().filter(|object| object.batches() != told.looked) {
            let said = object.said();
            told.looked = said.batches;
            let tokens = tokens_or_built_in(object.tokens());
            let mut look = look_of(&said, tokens);
            // A file that does not read leaves the app its own keys.
            look.app_keys = keys_of(&object.app_keys().ok().flatten().unwrap_or_default());
            told.events.push_back(Event::Look(look));
        }
        if let Some(session) = &told.session {
            told.events.extend(session.told().into_iter().map(session_event));
        }
        for (window, shown) in &mut told.windows {
            let Some(clock) = shown.clock.as_ref().filter(|clock| clock.heard() != shown.heard)
            else {
                continue;
            };
            let said = clock.said();
            shown.heard = said.batches.wrapping_add(said.hinted).wrapping_add(said.canceled);
            if said.batches != shown.timed
                && let Some(timing) = said.timing
            {
                let timing = FrameTiming {
                    refresh: (timing.refresh_ns != 0)
                        .then(|| Duration::from_nanos(timing.refresh_ns.into())),
                    lead: Duration::from_nanos(timing.lead_ns.into()),
                    variable: said.variable(),
                    screen: said.screen,
                };
                told.events.push_back(Event::Timing { window: *window, timing });
            }
            shown.timed = said.batches;
            // Of hints that came together, the last one says.
            if (said.hinted, said.canceled) != shown.hints {
                shown.hints = (said.hinted, said.canceled);
                let hint = if said.foretold { Event::AboutToShow } else { Event::ShowCanceled };
                put_hint(&mut told.events, *window, hint(*window));
            }
        }
        if let Some(object) = &told.shortcuts {
            let heard = object.told();
            // The key went to no window of the app's.
            let pressed = |told: &ShortcutTold| {
                matches!(told, ShortcutTold::Pressed(_) | ShortcutTold::Run(_))
            };
            let pressed = heard.iter().any(pressed);
            told.events.extend(heard.into_iter().map(shortcut_of).map(Event::Shortcut));
            if pressed {
                told.person_acted();
            }
        }
        told.hear_permissions();
        told.hear_captures();
        told.hear_colors();
        told.hear_panes();
        if let Some(object) = &told.power {
            told.events.extend(object.told().into_iter().map(power_event));
        }
        told.hear_above();
        told.hear_covered();
        told.hear_tabs();
        told.hear_title_presses();
        told.hear_readers();
        told.hear_desk();
        told.hear_found();
        told.hear_drag();
        Ok(())
    }

    /// Gets ready for the UI thread to wait, as [`Platform::prepare`] says.
    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        self.reading = None;
        let reading = begin_read(&mut self.queue, &mut self.told)?;
        self.go_on()?;
        self.gather()?;
        let sent = self.flush()?;
        if self.is_ready() && !self.told.events.is_empty() {
            return Ok(Interest::Nothing);
        }
        self.reading = Some(reading);
        Ok(if sent { Interest::Read } else { Interest::ReadWrite })
    }

    /// Reads what came, as [`Platform::ready`] says.
    fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError> {
        if writable {
            self.flush()?;
        }
        let reading = self.reading.take();
        if readable && let Some(reading) = reading {
            match reading.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(gone(error)),
            }
        }
        self.queue.dispatch_pending(&mut self.told).map_err(dispatching)?;
        self.go_on()?;
        self.gather()?;
        let now = Instant::now();
        self.told.repeat_key(now);
        if let Some(asked) = self.told.keyboard.asks(now) {
            self.connection.display().sync(&self.queue.handle(), StillHeld(asked));
        }
        Ok(())
    }
}

/// Puts `hint`, of `window`, in turn among the events not yet taken. The
/// frame clock's events are gathered after those of the queue that came
/// in the same read, so a hint that came before the configure that shows
/// the window again goes before it: the window makes its spare buffer
/// while hidden, before its first frame is drawn.
fn put_hint(events: &mut VecDeque<Event>, window: WindowId, hint: Event) {
    let configure = |event: &Event, suspended: bool| {
        matches!(event, Event::Configure { window: its, state, .. }
            if *its == window && state.suspended == suspended)
    };
    // Only a configure after the last that hid it can show it.
    let hidden = events.iter().rposition(|event| configure(event, true)).map_or(0, |at| at + 1);
    match events.iter().skip(hidden).position(|event| configure(event, false)) {
        Some(at) => events.insert(hidden + at, hint),
        None => events.push_back(hint),
    }
}

/// The table of tokens that came, or the empty one, which has every
/// token's built-in value, when there is none or its file cannot be
/// read: a program draws with what it has built in then
/// (dukovo-look(7)), and keeps running.
fn tokens_or_built_in(read: io::Result<Option<Vec<u8>>>) -> Vec<u8> {
    read.ok().flatten().unwrap_or_default()
}

/// What the window server told of a shortcut, as the app is told it.
fn shortcut_of(told: ShortcutTold) -> Shortcut {
    match told {
        ShortcutTold::Accepted { command, key } | ShortcutTold::Changed { command, key } => {
            Shortcut::Has { command, key }
        }
        ShortcutTold::Refused { command, reason } => {
            let why = match reason {
                Reason::InvalidKey => Why::InvalidKey,
                Reason::Types => Why::Types,
                Reason::Kept => Why::Kept,
                Reason::Taken => Why::Taken,
                Reason::Declined => Why::Declined,
                Reason::NoApp => Why::Unavailable,
            };
            Shortcut::Lacks { command, why }
        }
        ShortcutTold::Pressed(command) => Shortcut::Pressed(command),
        ShortcutTold::Released(command) => Shortcut::Released(command),
        ShortcutTold::Run(command) => Shortcut::Run(command),
    }
}

/// What the window server told of the session, as the app is told it.
fn session_event(told: SessionTold) -> Event {
    match told {
        SessionTold::SigningOut { serial, forced } => Event::SigningOut { serial, forced },
        SessionTold::SignOutCanceled { serial } => Event::SignOutCanceled { serial },
        SessionTold::Updated { version } => Event::Updated { version },
        SessionTold::Verified { id, result, reason } => Event::Verified {
            id,
            result: match result {
                session::YES => VerifyResult::Yes,
                session::CANCELED => VerifyResult::Canceled,
                _ => VerifyResult::Unavailable(reason),
            },
        },
    }
}

/// What the window server told of the machine's power, as the app is told
/// it.
fn power_event(told: PowerTold) -> Event {
    match told {
        PowerTold::State(state) => {
            Event::Power { on_battery: state.on_battery, saving: state.saving }
        }
        PowerTold::Sleep => Event::Sleep,
        // The app's own clocks say how long it was.
        PowerTold::Wake(_) => Event::Wake,
    }
}

/// The keys of the file `bytes`: a line for each command, its ID and each of
/// its keys after a tab (dukovo-look(7)).
fn keys_of(bytes: &[u8]) -> Vec<(String, Vec<String>)> {
    let Ok(text) = std::str::from_utf8(bytes) else { return Vec::new() };
    let line = |line: &str| {
        let mut parts = line.split('\t');
        let command = parts.next().filter(|command| !command.is_empty())?;
        Some((command.to_owned(), parts.map(str::to_owned).collect()))
    };
    text.lines().filter_map(line).collect()
}

/// The look as the app has it, with the table of tokens that came with
/// it.
fn look_of(said: &window_protocols::client::LookSaid, tokens: Vec<u8>) -> Look {
    let [_, red, green, blue] = said.window_color.rgb.to_be_bytes();
    Look {
        tokens,
        scheme: match said.scheme {
            look::Scheme::Dark => Scheme::Dark,
            look::Scheme::Light => Scheme::Light,
            look::Scheme::HighContrast => Scheme::HighContrast,
        },
        window_color: WindowColor {
            rgb: [red, green, blue],
            // From 15 to 85, as the protocol has it.
            intensity: u8::try_from(said.window_color.intensity).unwrap_or(u8::MAX),
        },
        text_size: said.text_size,
        reduce_motion: said.reduce & reduce::MOTION != 0,
        reduce_transparency: said.reduce & reduce::TRANSPARENCY != 0,
        reading_time: said.reading_time,
        logical_cursor: said.logical_cursor,
        languages: said.languages.clone(),
        formats: said.formats.clone(),
        measurement: said.measurement,
        temperature: said.temperature,
        subpixels: said
            .subpixels
            .iter()
            .map(|(output, order)| (output.protocol_id(), subpixel_of(*order)))
            .collect(),
        app_keys: Vec::new(),
    }
}

/// The platform's name for the subpixel order the window server told.
const fn subpixel_of(order: look::Subpixel) -> Subpixel {
    match order {
        look::Subpixel::None => Subpixel::None,
        look::Subpixel::HorizontalRgb => Subpixel::HorizontalRgb,
        look::Subpixel::HorizontalBgr => Subpixel::HorizontalBgr,
        look::Subpixel::VerticalRgb => Subpixel::VerticalRgb,
        look::Subpixel::VerticalBgr => Subpixel::VerticalBgr,
    }
}

impl Platform for Wayland {
    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        self.waiting(Interest::Read, Link::prepare)
    }

    fn wait(&self) -> Wait<'_> {
        self.link.as_ref().map_or(Wait::Waker, |link| Wait::For(link.connection.as_fd()))
    }

    fn deadline(&self) -> Option<Instant> {
        self.link.as_ref()?.told.keyboard.due()
    }

    fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError> {
        self.waiting((), |link| link.ready(readable, writable))
    }

    fn events(&mut self) -> Vec<Event> {
        let link = self.link.as_mut().filter(|link| link.is_ready());
        link.map_or_else(Vec::new, |link| link.told.events.drain(..).collect())
    }

    fn look(&self) -> Option<&Look> {
        self.link.as_ref().and_then(|link| look_among(&link.told.events))
    }

    fn reconnect(&mut self) -> Result<(), PlatformError> {
        self.link = None;
        let connection = Connection::connect_to_env().map_err(|_| PlatformError::Gone)?;
        self.link = Some(Link::begin(connection)?);
        Ok(())
    }

    fn open(&mut self, options: &WindowOptions) -> Result<WindowId, PlatformError> {
        let window = WindowId(self.next_window);
        self.ask(|link| {
            let (handle, backend) = (link.queue.handle(), link.connection.backend());
            link.told.open_window(window, options, &handle, &backend)
        })?;
        self.next_window += 1;
        Ok(window)
    }

    fn close(&mut self, window: WindowId) {
        let Some(link) = &mut self.link else { return };
        if let Some(presenter) = &mut link.presenter {
            presenter.forget(window);
        }
        let told = &mut link.told;
        let gets_keyboard = told.close_with_keyboard(window);
        if told.pointer.over == Some(window) {
            told.pointer.over = None;
        }
        told.text_input.forget(window);
        told.every_key.forget(window);
        told.pointer_lock.forget(window);
        told.close_window(window);
        // The window server has read that the window is gone once it answers
        // this, and has said who has the keyboard then.
        told.keyboard.after_popup = gets_keyboard
            .map(|parent| (parent, link.connection.display().sync(&link.queue.handle(), Settles)))
            .or(told.keyboard.after_popup.take());
    }

    fn set_title(&mut self, window: WindowId, title: &str) -> Result<(), PlatformError> {
        self.ask(|link| link.told.retitle(window, title))
    }

    fn unsaved(&mut self, serial: u32, window: WindowId) {
        // A window that is gone holds nothing back, and a connection that
        // is, no sign-out.
        let _ = self.ask(|link| {
            let surface = link.told.windows.get(&window).map(|shown| shown.surface.id());
            if let Some((session, surface)) = link.told.session.as_ref().zip(surface) {
                session.unsaved(serial, &surface).map_err(access::not_sent)?;
            }
            Ok(())
        });
    }

    fn verify_person(
        &mut self,
        window: WindowId,
        id: u32,
        reason: &str,
        within_ms: u32,
    ) -> Result<(), PlatformError> {
        self.ask(|link| {
            let surface = link.told.windows.get(&window).map(|shown| shown.surface.id());
            let Some((session, surface)) = link.told.session.as_ref().zip(surface) else {
                return Err(PlatformError::Gone);
            };
            session.verify_person(id, &surface, reason, within_ms).map_err(access::not_sent)?;
            link.flush().map(drop)
        })
    }

    fn person_serial(&mut self) -> u32 {
        self.link.as_ref().map_or(0, |link| link.told.person_serial())
    }

    fn ask_permission(&mut self, permission: &str, reason: &str) -> Result<(), PlatformError> {
        self.ask(|link| link.told.ask_permission(permission, reason))
    }

    fn capture(
        &mut self,
        id: u32,
        wants: &crate::capture::Wants,
    ) -> Result<Arc<dyn crate::capture::Link>, PlatformError> {
        let link = self.link.as_mut().filter(|link| link.is_ready()).ok_or(PlatformError::Gone)?;
        let backend = link.connection.backend();
        link.told.capture(id, wants, backend)
    }

    fn shows_terminals(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.told.panes.offered.is_some())
    }

    fn open_pane(
        &mut self,
        pane: u32,
        window: WindowId,
        folder: &str,
        open: &File,
    ) -> Result<Arc<dyn crate::terminal_pane::Link>, PlatformError> {
        let link = self.link.as_mut().filter(|link| link.is_ready()).ok_or(PlatformError::Gone)?;
        let backend = link.connection.backend();
        link.told.open_pane(pane, window, (folder, open), &backend)
    }

    fn line_in_pane(&mut self, pane: u32, number: u32, line: &str) -> Result<(), PlatformError> {
        let link = self.link.as_ref().ok_or(PlatformError::Gone)?;
        link.told.line_in_pane(pane, number, line)
    }

    fn take_pane_back(&mut self, pane: u32) -> Result<(), PlatformError> {
        let link = self.link.as_ref().ok_or(PlatformError::Gone)?;
        link.told.take_pane_back(pane)
    }

    fn picks_colors(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.told.captures.is_some())
    }

    fn pick_color(
        &mut self,
        id: u32,
        window: WindowId,
        reason: &str,
    ) -> Result<Arc<dyn crate::capture::Link>, PlatformError> {
        let link = self.link.as_mut().filter(|link| link.is_ready()).ok_or(PlatformError::Gone)?;
        let backend = link.connection.backend();
        link.told.pick_color(id, window, reason, backend)
    }

    fn signed_out(&mut self, serial: u32) {
        // As for `unsaved`: there is no one to tell.
        let _ = self.ask(|link| {
            if let Some(session) = &link.told.session {
                session.done(serial).map_err(access::not_sent)?;
            }
            link.flush().map(drop)
        });
    }

    fn find_window(&mut self, process: u64, answer: WindowAnswer) -> Result<(), PlatformError> {
        self.ask(|link| link.told.find_window(process, answer))
    }

    fn show_window_of(&mut self, process: u64) -> Result<(), PlatformError> {
        self.ask(|link| link.told.show_window_of(process))
    }

    fn wants_service(&mut self) {
        // As for `unsaved`: with no window server there is no one to ask.
        let _ = self.ask(|link| {
            if let Some(actions) = &link.told.app_actions {
                actions.wants_service().map_err(access::not_sent)?;
            }
            link.flush().map(drop)
        });
    }

    fn surface(&self, window: WindowId) -> Option<u32> {
        let shown = self.link.as_ref()?.told.windows.get(&window)?;
        Some(shown.surface.id().protocol_id())
    }

    fn set_name(&mut self, window: WindowId, name: &str) -> Result<(), PlatformError> {
        self.ask(|link| {
            let backend = link.connection.backend();
            link.told.name(window, name, &backend)
        })
    }

    fn resize(&mut self, window: WindowId, size: Size) -> Result<(), PlatformError> {
        self.ask(|link| link.told.refit(window, size))
    }

    fn reposition(&mut self, window: WindowId, placement: &Placement) -> Result<(), PlatformError> {
        self.ask(|link| link.told.replace(window, placement, &link.queue.handle()))
    }

    fn set_cursor(&mut self, window: WindowId, shape: CursorShape) -> Result<(), PlatformError> {
        self.ask(|link| link.told.reshape(window, shape))
    }

    fn present(&mut self, window: WindowId, frame: &Frame<'_>) -> Result<bool, PlatformError> {
        let Some(link) = &mut self.link else { return Ok(false) };
        let presenter = link.presenter.as_mut().ok_or(PlatformError::PresenterTaken)?;
        link.told.present_frame(window, frame, presenter)
    }

    fn access(
        &mut self,
        window: WindowId,
        update: accesskit::TreeUpdate,
    ) -> Result<(), PlatformError> {
        self.ask(|link| link.told.send_tree(window, update))
    }

    fn clipboard(&self) -> Arc<dyn Clipboard> {
        match &self.link {
            Some(link) => link.told.data.handle(&link.connection),
            None => Arc::new(crate::clipboard::Lacking),
        }
    }

    fn primary_selection(&self) -> Option<Arc<dyn Clipboard>> {
        let link = self.link.as_ref()?;
        link.told.primary.handle(&link.connection)
    }

    fn set_text_input(
        &mut self,
        window: WindowId,
        state: Option<&TextInputState>,
    ) -> Result<(), PlatformError> {
        self.ask(|link| link.told.set_text_input(window, state))
    }

    fn hold_keys(&mut self, window: WindowId, holds: bool) -> Result<(), PlatformError> {
        self.ask(|link| link.told.hold_keys(window, holds, &link.queue.handle()))
    }

    fn holds_pointers(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.told.pointer_lock.is_offered())
    }

    fn hold_pointer(&mut self, window: WindowId, holds: bool) -> Result<(), PlatformError> {
        self.ask(|link| {
            let display = link.connection.display();
            link.told.hold_pointer(window, holds, &display, &link.queue.handle())
        })
    }

    fn set_limits(&mut self, window: WindowId, limits: Limits) -> Result<(), PlatformError> {
        self.ask(|link| link.told.limit(window, limits))
    }

    fn set_above(&mut self, window: WindowId, above: bool) -> Result<(), PlatformError> {
        self.ask(|link| link.told.keep_above(window, above))
    }

    fn set_hints(&mut self, window: WindowId, hints: Hints) -> Result<(), PlatformError> {
        self.ask(|link| link.told.hint(window, hints))
    }

    fn act_on_tabs(&mut self, window: WindowId, act: TabAct) -> Result<(), PlatformError> {
        self.ask(|link| link.told.ask_of_tabs(window, act))
    }

    fn share_title_bar(&mut self, window: WindowId, share: bool) -> Result<(), PlatformError> {
        self.ask(|link| link.told.share_bar(window, share))
    }

    fn set_over_frame(&mut self, window: WindowId, over: OverFrame) -> Result<(), PlatformError> {
        self.ask(|link| link.told.draw_over_frame(window, over))
    }

    fn act_on_frame(&mut self, window: WindowId, act: FrameAct) -> Result<(), PlatformError> {
        self.ask(|link| link.told.act_on_frame(window, act))
    }

    fn set_progress(&mut self, window: WindowId, done: Option<f64>) -> Result<(), PlatformError> {
        self.ask(|link| link.told.show_progress(window, done))
    }

    fn set_badge(&mut self, count: u32) -> Result<(), PlatformError> {
        self.ask(|link| link.told.count_on_button(count))
    }

    fn request_attention(&mut self, window: WindowId) -> Result<(), PlatformError> {
        self.ask(|link| link.told.ask_for_person(window))
    }

    fn set_full_screen(&mut self, window: WindowId, full: bool) -> Result<(), PlatformError> {
        self.ask(|link| link.told.fill(window, full))
    }

    fn press_token(&mut self) -> Option<Receiver<String>> {
        let mut given = None;
        let asked = self.ask(|link| {
            given = link.told.press_token(&link.queue.handle());
            Ok(())
        });
        asked.ok().and(given)
    }

    fn activate(&mut self, window: WindowId, claim: Claim) -> Result<(), PlatformError> {
        self.ask(|link| {
            if let Some(panel) = link.told.windows.get(&window).and_then(Window::panel) {
                return link.told.give_keyboard(panel, &claim);
            }
            let (window_of, _) = link.told.toplevel_window(window)?;
            let handle = link.queue.handle();
            if link.told.bring_forward(window, &window_of.surface, claim, &handle) {
                Ok(())
            } else {
                Err(PlatformError::Lacks("xdg_activation_v1"))
            }
        })
    }

    fn export(&mut self, window: WindowId) -> Result<(), PlatformError> {
        self.ask(|link| {
            let handle = link.queue.handle();
            link.told.export(window, &handle)
        })
    }

    fn set_spots(&mut self, window: WindowId, spots: &Spots) -> Result<(), PlatformError> {
        self.ask(|link| link.told.set_spots(window, spots))
    }

    fn set_pictures(
        &mut self,
        window: WindowId,
        pictures: &[Pictured],
    ) -> Result<(), PlatformError> {
        self.ask(|link| link.told.set_pictures(window, pictures))
    }

    fn propose_shortcut(
        &mut self,
        command: &str,
        label: &str,
        key: &str,
    ) -> Result<(), PlatformError> {
        self.ask(|link| link.told.propose(command, label, key))
    }

    fn is_desktop(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.told.desk.is_some())
    }

    fn ask_shell(&mut self, request: &ShellRequest, by_person: bool) -> Result<(), PlatformError> {
        self.ask(|link| link.told.ask_shell(request, by_person))
    }

    fn place_panel(&mut self, window: WindowId, place: PanelPlace) -> Result<(), PlatformError> {
        self.ask(|link| link.told.place_panel(window, place))
    }

    fn set_manner(&mut self, window: WindowId, manner: PanelManner) -> Result<(), PlatformError> {
        self.ask(|link| link.told.set_manner(window, manner))
    }

    fn leave_keyboard(&mut self, window: WindowId) -> Result<(), PlatformError> {
        self.ask(|link| link.told.leave_keyboard(window))
    }

    fn presenter(&mut self) -> Result<Box<dyn Presenter>, PlatformError> {
        let link = self.link.as_mut().ok_or(PlatformError::Gone)?;
        let presenter = link.presenter.take().ok_or(PlatformError::PresenterTaken)?;
        link.told.presenting = false;
        Ok(Box::new(presenter))
    }

    fn start_drag(&mut self, window: WindowId, out: DragOut) -> Result<(), PlatformError> {
        let Some(link) = &mut self.link else { return Err(PlatformError::NoWindow(window)) };
        link.told.start_drag(window, out)?;
        clipboard::flush(&link.connection)
    }

    fn set_drop(&mut self, effect: Option<DropEffect>) {
        let Some(link) = &mut self.link else { return };
        if link.told.drags.set_drop(effect) {
            // A connection that is gone is told at the next turn of the
            // loop.
            let _ = clipboard::flush(&link.connection);
        }
    }

    fn end_drag(&mut self) {
        let Some(link) = &mut self.link else { return };
        link.told.drags.end();
        // A connection that is gone is told at the next turn of the loop.
        let _ = clipboard::flush(&link.connection);
    }
}

impl Told {
    /// Proposes `key` as the global shortcut of the command `command`.
    fn propose(&mut self, command: &str, label: &str, key: &str) -> Result<(), PlatformError> {
        let Some(object) = &self.shortcuts else {
            let (command, why) = (command.to_owned(), Why::Unavailable);
            self.events.push_back(Event::Shortcut(Shortcut::Lacks { command, why }));
            return Ok(());
        };
        match object.propose(command, label, key) {
            Ok(()) => Ok(()),
            Err(NotSent::Gone) => Err(PlatformError::Gone),
            // A text the protocol cannot carry is a shortcut that cannot
            // be had.
            Err(NotSent::TooLong | NotSent::ZeroByte | NotSent::Older) => {
                let (command, why) = (command.to_owned(), Why::InvalidKey);
                self.events.push_back(Event::Shortcut(Shortcut::Lacks { command, why }));
                Ok(())
            }
        }
    }

    /// What a window needs of the window server.
    fn windowing(
        &self,
    ) -> Result<
        (&wl_compositor::WlCompositor, &xdg_wm_base::XdgWmBase, &wl_shm::WlShm),
        PlatformError,
    > {
        let compositor = self.compositor.as_ref().ok_or(PlatformError::Lacks("wl_compositor"))?;
        let shell = self.shell.as_ref().ok_or(PlatformError::Lacks("xdg_wm_base"))?;
        let shm = self.shm.as_ref().ok_or(PlatformError::Lacks("wl_shm"))?;
        Ok((compositor, shell, shm))
    }

    /// Takes the keyboard in use or lets it go as the seat has one.
    fn follow_keyboard(&mut self, has: bool, handle: &QueueHandle<Told>) {
        let Some(seat) = self.seat.clone() else { return };
        if has && self.keyboard.object.is_none() {
            let keyboard = seat.get_keyboard(handle, ());
            let times = self.input_times.as_ref();
            self.keyboard.times = times
                .map(|times| times.get_keyboard_timestamps(&keyboard, handle, Device::Keyboard));
            self.keyboard.object = Some(keyboard);
        } else if !has && let Some(keyboard) = self.keyboard.object.take() {
            self.lose_keyboard();
            if let Some(times) = self.keyboard.times.take() {
                times.destroy();
            }
            if keyboard.version() >= 3 {
                keyboard.release();
            }
        }
    }

    /// Takes the pointer in use or lets it go as the seat has one.
    fn follow_pointer(&mut self, has: bool, handle: &QueueHandle<Told>) {
        let Some(seat) = self.seat.clone() else { return };
        if has && self.pointer.object.is_none() {
            let pointer = seat.get_pointer(handle, ());
            let times = self.input_times.as_ref();
            self.pointer.times =
                times.map(|times| times.get_pointer_timestamps(&pointer, handle, Device::Pointer));
            let shapes = self.cursor_shapes.as_ref();
            self.pointer.device = shapes.map(|shapes| shapes.get_pointer(&pointer, handle, ()));
            self.pointer.object = Some(pointer);
        } else if !has && let Some(pointer) = self.pointer.object.take() {
            self.pointer.over = None;
            self.lose_hold();
            if let Some(times) = self.pointer.times.take() {
                times.destroy();
            }
            if let Some(device) = self.pointer.device.take() {
                device.destroy();
            }
            if pointer.version() >= 3 {
                pointer.release();
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for Told {
    fn event(
        told: &mut Told,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        (): &(),
        connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        let (name, interface, version) = match event {
            wl_registry::Event::Global { name, interface, version } => (name, interface, version),
            wl_registry::Event::GlobalRemove { name } => return told.screen_gone(name),
            _ => return,
        };
        match interface.as_str() {
            "wl_compositor" => {
                told.compositor = Some(registry.bind(name, version.min(6), handle, ()));
            }
            "wl_shm" => told.shm = Some(registry.bind(name, 1, handle, ())),
            // Version 6 has `suspended`.
            "xdg_wm_base" => told.shell = Some(registry.bind(name, version.min(6), handle, ())),
            "xdg_activation_v1" => told.activation = Some(registry.bind(name, 1, handle, ())),
            "xdg_wm_dialog_v1" => told.dialogs = Some(registry.bind(name, 1, handle, ())),
            "zxdg_exporter_v2" => told.exporter = Some(registry.bind(name, 1, handle, ())),
            "zxdg_importer_v2" => told.importer = Some(registry.bind(name, 1, handle, ())),
            // Version 8 has `axis_value120`.
            "wl_seat" => told.seat = Some(registry.bind(name, version.min(8), handle, ())),
            "wp_viewporter" => told.viewporter = Some(registry.bind(name, 1, handle, ())),
            "wp_fractional_scale_manager_v1" => {
                told.fractions = Some(registry.bind(name, 1, handle, ()));
            }
            "wp_single_pixel_buffer_manager_v1" => {
                told.single_pixels = Some(registry.bind(name, 1, handle, ()));
            }
            "wp_presentation" => told.presentation = Some(registry.bind(name, 1, handle, ())),
            "zwp_input_timestamps_manager_v1" => {
                told.input_times = Some(registry.bind(name, 1, handle, ()));
            }
            "wp_cursor_shape_manager_v1" => {
                told.cursor_shapes = Some(registry.bind(name, 1, handle, ()));
            }
            "wl_data_device_manager" => {
                let version = version.min(clipboard::MANAGER_VERSION);
                told.data.manager = Some(registry.bind(name, version, handle, ()));
            }
            "zwp_primary_selection_device_manager_v1" => {
                told.primary.manager = Some(registry.bind(name, 1, handle, ()));
            }
            // Version 2 only moves where the cursor rectangle applies.
            "zwp_keyboard_shortcuts_inhibit_manager_v1" => {
                told.every_key.manager = Some(registry.bind(name, 1, handle, ()));
            }
            "zwp_pointer_constraints_v1" => {
                told.pointer_lock.constraints = Some(registry.bind(name, 1, handle, ()));
            }
            "zwp_relative_pointer_manager_v1" => {
                told.pointer_lock.motions = Some(registry.bind(name, 1, handle, ()));
            }
            "zwp_text_input_manager_v3" => {
                told.text_input.manager = Some(registry.bind(name, 1, handle, ()));
            }
            "dukovo_frame_clock_manager_v1" => told.frame_clocks = Some((name, version)),
            "dukovo_accessibility_manager_v1" => told.accessibility = Some((name, version)),
            "dukovo_session_manager_v1" => {
                told.sessions = Some(name);
                // A window server with version 1 names windows alone.
                let global = (name, version);
                told.session =
                    SessionObject::bind(&connection.backend(), &registry.id(), global).ok();
            }
            "dukovo_title_bar_manager_v1" => told.title_bars = Some((name, version)),
            "dukovo_tabs_manager_v1" => told.tab_bars = Some((name, version)),
            "dukovo_taskbar_v1" => {
                let global = (name, version);
                told.taskbar = Taskbar::bind(&connection.backend(), &registry.id(), global).ok();
            }
            // A connection that is gone is found when it is read: a
            // look that could not be asked for is not a failure of its
            // own.
            "dukovo_global_shortcuts_v1" => {
                let global = (name, version);
                told.shortcuts =
                    GlobalShortcuts::bind(&connection.backend(), &registry.id(), global).ok();
            }
            "dukovo_permissions_v1" => {
                let global = (name, version);
                told.permissions =
                    Permissions::bind(&connection.backend(), &registry.id(), global).ok();
            }
            "dukovo_capture_v1" => {
                let global = (name, version);
                told.captures = Captures::bind(&connection.backend(), &registry.id(), global).ok();
            }
            // Bound with the first pane: most apps have none.
            "dukovo_terminal_panes_v1" => told.panes.offered = Some((name, version)),
            "dukovo_power_v1" => {
                let global = (name, version);
                told.power = PowerObject::bind(&connection.backend(), &registry.id(), global).ok();
            }
            "dukovo_drag_v1" => {
                let global = (name, version);
                told.drags.hands = Hands::bind(&connection.backend(), &registry.id(), global).ok();
            }
            "dukovo_app_actions_v1" => {
                let global = (name, version);
                told.app_actions =
                    AppActions::bind(&connection.backend(), &registry.id(), global).ok();
            }
            "dukovo_find_window_v1" => {
                let global = (name, version);
                told.finder.object =
                    FindWindow::bind(&connection.backend(), &registry.id(), global).ok();
            }
            // On the desktop's connection alone, which is told of the
            // screens too. Those are bound once all of the three are there.
            "dukovo_shell_manager_v1" => {
                let global = (name, version);
                told.desk = desk::Desk::bind(&connection.backend(), registry, global).ok();
                told.bind_screens(handle);
            }
            "zxdg_output_manager_v1" => {
                told.screens_told_by(registry.bind(name, version.min(3), handle, ()));
                told.bind_screens(handle);
            }
            "wl_output" => {
                told.screen_offered((name, version));
                told.bind_screens(handle);
            }
            "dukovo_look_v1" => {
                let global = (name, version);
                told.look = LookObject::bind(&connection.backend(), &registry.id(), global).ok();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Told {
    fn event(
        told: &mut Told,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            told.answered = true;
        }
    }
}

/// A round trip after which it is known where the keyboard went
/// ([`Told::keyboard_settled`]).
#[derive(Debug)]
struct Settles;

impl Dispatch<wl_callback::WlCallback, Settles> for Told {
    fn event(
        told: &mut Told,
        callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _: &Settles,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            told.keyboard_settled(callback);
        }
    }
}

/// A round trip that the held key waits for before it is pressed again, by
/// its number ([`seat::Keyboard::asks`]).
#[derive(Debug)]
struct StillHeld(u32);

impl Dispatch<wl_callback::WlCallback, StillHeld> for Told {
    fn event(
        told: &mut Told,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        StillHeld(asked): &StillHeld,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            told.keyboard.answered(*asked);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Told {
    fn event(
        told: &mut Told,
        _seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        (): &(),
        _connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else {
            return;
        };
        told.follow_keyboard(has.contains(wl_seat::Capability::Keyboard), handle);
        told.follow_pointer(has.contains(wl_seat::Capability::Pointer), handle);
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

impl Dispatch<wp_presentation::WpPresentation, ()> for Told {
    fn event(
        told: &mut Told,
        _presentation: &wp_presentation::WpPresentation,
        event: wp_presentation::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            told.presentation_clock = Some(clk_id);
        }
    }
}

impl Dispatch<wl_surface::WlSurface, WindowId> for Told {
    fn event(
        _told: &mut Told,
        _surface: &wl_surface::WlSurface,
        _event: wl_surface::Event,
        _window: &WindowId,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // Which screens the surface is on: the scale comes on its own.
    }
}

delegate_noop!(Told: wl_compositor::WlCompositor);
delegate_noop!(Told: wl_region::WlRegion);
delegate_noop!(Told: xdg_positioner::XdgPositioner);
delegate_noop!(Told: xdg_wm_dialog_v1::XdgWmDialogV1);
delegate_noop!(Told: xdg_dialog_v1::XdgDialogV1);
delegate_noop!(Told: ignore wl_shm::WlShm);
delegate_noop!(Told: wp_viewporter::WpViewporter);
delegate_noop!(Told: wp_viewport::WpViewport);
delegate_noop!(Told: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
delegate_noop!(Told: wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1);
delegate_noop!(Told: zwp_input_timestamps_manager_v1::ZwpInputTimestampsManagerV1);
delegate_noop!(Told: wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Told: wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::os::fd::OwnedFd;
    use std::sync::mpsc;
    use std::thread;

    use super::*;
    use crate::WindowState;
    use wayland_client::backend::protocol::Message;
    use wayland_client::backend::{Backend, ObjectData, ObjectId};
    use wayland_client::protocol::wl_display;

    /// How many answers a thread's queue gave it.
    struct Answers(u32);

    impl Dispatch<wl_callback::WlCallback, ()> for Answers {
        fn event(
            answers: &mut Answers,
            _: &wl_callback::WlCallback,
            _: wl_callback::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Answers>,
        ) {
            answers.0 += 1;
        }
    }

    /// Says that its answer is being read, and holds that read up.
    struct HoldsUp(mpsc::Sender<()>);

    impl ObjectData for HoldsUp {
        fn event(
            self: Arc<Self>,
            _: &Backend,
            _: Message<ObjectId, OwnedFd>,
        ) -> Option<Arc<dyn ObjectData>> {
            self.0.send(()).unwrap();
            // Far longer than a thread takes to begin a read, and nothing
            // says when it waits for this one.
            thread::sleep(Duration::from_millis(200));
            None
        }

        fn destroyed(&self, _: ObjectId) {}
    }

    /// The other thread reads this one's answer just as this one begins to
    /// wait. It hears it then: nothing on the connection would wake it.
    #[test]
    fn what_the_other_thread_reads_as_a_wait_begins_is_told_before_the_wait() {
        let (ours, mut server) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let mut queue = connection.new_event_queue();
        let (held, holds) = mpsc::channel();
        let ask = wl_display::Request::Sync {};
        connection.send_request(&connection.display(), ask, Some(Arc::new(HoldsUp(held)))).unwrap();
        connection.display().sync(&queue.handle(), ());
        connection.flush().unwrap();

        // Each request is the display's number, its length and kind, and
        // the number of the callback, which `done` answers.
        let mut asked = [0; 24];
        server.read_exact(&mut asked).unwrap();
        let done = |request: usize| {
            let kind = (12_u32 << 16).to_ne_bytes();
            [&asked[request * 12 + 8..][..4], &kind, &[0; 4]].concat()
        };
        let other = connection.prepare_read().unwrap();
        server.write_all(&[done(0), done(1)].concat()).unwrap();
        let other = thread::spawn(move || other.read());
        holds.recv().unwrap();

        let mut answers = Answers(0);
        let _reading = begin_read(&mut queue, &mut answers).unwrap();
        assert_eq!(answers.0, 1, "the answer is in the queue, and the thread waits");
        assert_eq!(other.join().unwrap().unwrap(), 2);
    }

    #[test]
    fn what_the_window_server_tells_of_a_shortcut_is_told_to_the_app() {
        let key = || "Ctrl+Alt+M".to_owned();
        let mute = || "mute".to_owned();
        for told in [
            ShortcutTold::Accepted { command: mute(), key: key() },
            ShortcutTold::Changed { command: mute(), key: key() },
        ] {
            assert_eq!(shortcut_of(told), Shortcut::Has { command: mute(), key: key() });
        }
        let refused = |reason| shortcut_of(ShortcutTold::Refused { command: mute(), reason });
        assert_eq!(refused(Reason::Taken), Shortcut::Lacks { command: mute(), why: Why::Taken });
        assert_eq!(
            refused(Reason::NoApp),
            Shortcut::Lacks { command: mute(), why: Why::Unavailable }
        );
        assert_eq!(shortcut_of(ShortcutTold::Pressed(mute())), Shortcut::Pressed(mute()));
        assert_eq!(shortcut_of(ShortcutTold::Released(mute())), Shortcut::Released(mute()));
    }

    #[test]
    fn a_tokens_file_that_cannot_be_read_leaves_the_built_in_tokens() {
        let unreadable = Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        assert_eq!(tokens_or_built_in(unreadable), Vec::<u8>::new());
        assert_eq!(tokens_or_built_in(Ok(None)), Vec::<u8>::new());
        assert_eq!(
            tokens_or_built_in(Ok(Some(b"dukovo-tokens 1\n".to_vec()))),
            b"dukovo-tokens 1\n"
        );
    }

    #[test]
    fn the_formats_and_the_units_reach_the_app_as_the_window_server_tells_them() {
        let said = window_protocols::client::LookSaid {
            formats: "en-US-u-hc-h12-fw-sun".into(),
            measurement: look::Measurement::Us,
            temperature: look::Temperature::Fahrenheit,
            ..Default::default()
        };
        let look = look_of(&said, Vec::new());
        assert_eq!(look.formats, "en-US-u-hc-h12-fw-sun");
        assert_eq!(look.measurement, look::Measurement::Us);
        assert_eq!(look.temperature, look::Temperature::Fahrenheit);
    }

    #[test]
    fn each_order_the_window_server_tells_is_kept_for_its_output() {
        let mut said = window_protocols::client::LookSaid::default();
        said.subpixels.push((ObjectId::null(), look::Subpixel::VerticalBgr));
        let look = look_of(&said, Vec::new());
        assert_eq!(look.subpixel(0), Some(Subpixel::VerticalBgr));
        assert_eq!(look.subpixel(7), None);
        let orders = [
            (look::Subpixel::None, Subpixel::None),
            (look::Subpixel::HorizontalRgb, Subpixel::HorizontalRgb),
            (look::Subpixel::HorizontalBgr, Subpixel::HorizontalBgr),
            (look::Subpixel::VerticalRgb, Subpixel::VerticalRgb),
            (look::Subpixel::VerticalBgr, Subpixel::VerticalBgr),
        ];
        for (told, kept) in orders {
            assert_eq!(subpixel_of(told), kept);
        }
    }

    #[test]
    fn a_hint_heard_with_the_configure_that_shows_its_window_goes_before_it() {
        let (window, other) = (WindowId(1), WindowId(2));
        let configure = |window, suspended| Event::Configure {
            window,
            size: None,
            state: WindowState { suspended, ..WindowState::default() },
            scale: 1.0,
            serial: Some(7),
        };
        let mut events = VecDeque::from([configure(other, false), configure(window, false)]);
        put_hint(&mut events, window, Event::AboutToShow(window));
        assert_eq!(events[1], Event::AboutToShow(window));
        // A hint for a window that the same read hid comes after the hide.
        let mut events = VecDeque::from([configure(window, true)]);
        put_hint(&mut events, window, Event::AboutToShow(window));
        assert_eq!(events[1], Event::AboutToShow(window));
        // Hidden, hinted and shown in one read: the hint between.
        let mut events = VecDeque::from([configure(window, true), configure(window, false)]);
        put_hint(&mut events, window, Event::ShowCanceled(window));
        assert_eq!(events[1], Event::ShowCanceled(window));
    }
}
