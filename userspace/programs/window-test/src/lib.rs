// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Wayland program for the window server's tests (windowd(1)): it
//! shows one window whose pixels are a test pattern
//! ([`display_pattern::pattern`]), and keeps what the window server
//! tells it, in the order it was told, for a test to ask about.
//!
//! windowd's own tests run a [`Client`] against a desktop in the same
//! process, over a socket pair. The desktop boot tests run the
//! `window-test` program, which is a [`Client`] that says in the log
//! what the screen then shows and what reached it.

#![forbid(unsafe_code)]

mod across;
mod activation;
mod appearance;
mod asks;
mod clipboard;
mod described;
mod desktop_shell;
mod dialogs;
mod paced;
pub mod panels;
mod power;
mod primary;
mod screen_numbers;
mod tabs;
mod text_input;

use std::collections::VecDeque;
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use display_pattern::pattern;
use sysapi::memory::MemoryFile;
pub use wayland_client::backend::ObjectId;
use wayland_client::backend::WaylandError;
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region,
    wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_subcompositor, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
pub use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as PointerShape;
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::input_timestamps::zv1::client::{
    zwp_input_timestamps_manager_v1, zwp_input_timestamps_v1,
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1, zwp_keyboard_shortcuts_inhibitor_v1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_confined_pointer_v1, zwp_locked_pointer_v1, zwp_pointer_constraints_v1,
};
use wayland_protocols::wp::presentation_time::client::{wp_presentation, wp_presentation_feedback};
use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1, zwp_relative_pointer_v1,
};
use wayland_protocols::wp::single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1;
use wayland_protocols::wp::tearing_control::v1::client::{
    wp_tearing_control_manager_v1, wp_tearing_control_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
pub use wayland_protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;
use wayland_protocols::xdg::shell::client::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};
use window_protocols::client;

pub use across::Picture;
pub use appearance::{LookSaid, WindowColor};
pub use clipboard::{KINDS, Takes};
pub use described::ReaderTold;
pub use dialogs::{Area, Surface};
pub use paced::{Paced, Timing};
pub use power::{PowerState, PowerTold};
pub use tabs::{TabOf, TabTold};
pub use text_input::{ContentHint, ContentPurpose, TextSent};
pub use window_protocols::accessibility::{Action, Spot};
pub use window_protocols::client::Asked;
pub use window_protocols::client::DragTold;
pub use window_protocols::client::{BarSaid, ToneSaid};
pub use window_protocols::title_bar::{Mode, Scheme};

/// How a test's failure is told.
pub type Outcome<T = ()> = Result<T, String>;

/// The colour of the desktop where no window is, as red, green and blue
/// (windowd(1)).
pub const DESKTOP: [u8; 3] = [0x12, 0x16, 0x1e];

/// One thing the window server told the program.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// The key or pointer event that comes next happened at this time
    /// on the monotonic clock, in nanoseconds. Told to a program that
    /// asked for the times ([`Client::ask_times`]).
    At(u64),
    /// The window has the keyboard, or no longer has it.
    Keyboard(bool),
    /// A key of this Linux code went down or up.
    Key {
        /// The code.
        code: u32,
        /// Whether it went down.
        pressed: bool,
    },
    /// The pointer came onto the window at this place of it.
    Enter(f64, f64),
    /// The pointer left the window.
    Leave,
    /// The pointer moved to this place of the window.
    Motion(f64, f64),
    /// A button of this Linux code went down or up.
    Button {
        /// The code.
        code: u32,
        /// Whether it went down.
        pressed: bool,
    },
    /// The wheel turned this many 120ths of a notch, down or right.
    Wheel {
        /// Whether it is the horizontal wheel.
        horizontal: bool,
        /// How far.
        turned: i32,
    },
    /// Fingers or a pointing stick scrolled this far, in the surface's
    /// pixels, down or right. A wheel's scrolling is [`Heard::Wheel`].
    Scroll {
        /// Whether along the horizontal axis.
        horizontal: bool,
        /// How far.
        by: f64,
    },
    /// The scrolling of fingers or a pointing stick stopped along an
    /// axis.
    ScrollStop {
        /// Whether the horizontal axis.
        horizontal: bool,
    },
    /// A frame with the window's last commit was shown, at this time in
    /// milliseconds.
    Frame(u32),
    /// The window is, or is no longer, the one the person works in.
    Active(bool),
    /// The person asked for the window to close.
    Close,
    /// The window server asked for the window's own pixels to be of
    /// another size, where 0 leaves a side to the program, or for the
    /// window to be drawn maximized or no longer.
    Size {
        /// The width.
        width: i32,
        /// The height.
        height: i32,
        /// Whether the window is to be drawn maximized.
        maximized: bool,
    },
    /// The window server asked for the window to be drawn full screen,
    /// or no longer. The size to draw it at follows ([`Heard::Size`]).
    Full(bool),
    /// The window server snapped the window to a side of its screen or
    /// to a part of one, or the window is no longer snapped. The size
    /// to draw it at follows ([`Heard::Size`]).
    Snapped(bool),
    /// A commit the program asked about ([`Client::ask_shown`]) showed
    /// on a screen.
    Shown {
        /// The time from one beat of the screen to the next, in
        /// nanoseconds, or 0 if the screen has no steady beat.
        beat_ns: u32,
        /// The number of the beat it showed at.
        beat: u64,
        /// Whether it showed at a beat, and not at once.
        at_beat: bool,
        /// Whether the screen showed the program's pixels from where
        /// the program drew them.
        from_own: bool,
    },
    /// A commit the program asked about never showed.
    NotShown,
    /// Nobody can see the window, or can again (`xdg_toplevel`'s
    /// suspended state). Told to a program that speaks version 6 of
    /// `xdg_wm_base` ([`Client::speak_xdg_shell_of`]).
    Suspended(bool),
    /// The window holds the pointer where it is ([`Client::lock`]), or
    /// no longer.
    Locked(bool),
    /// The window holds the pointer to itself ([`Client::confine`]), or
    /// no longer.
    Confined(bool),
    /// A mouse moved ([`Client::hear_mouse`]).
    Mouse {
        /// How far the pointer goes for it, right and down, in
        /// 256ths of a pixel.
        by: (i32, i32),
        /// The mouse's own counts, in 256ths.
        counts: (i32, i32),
    },
    /// The popup is done: the person went elsewhere.
    PopupDone,
    /// The window server said who draws the window's frame: itself, or
    /// the program.
    Decorated {
        /// Whether the window server does.
        by_server: bool,
    },
    /// The program, whose window has the keyboard, was told what the
    /// clipboard holds ([`Client::use_clipboard`]): the kinds of data,
    /// or `None` for an empty clipboard.
    Clipboard(Option<Vec<String>>),
    /// As [`Heard::Clipboard`], told to the program as one that watches
    /// the clipboard ([`Client::watch`]).
    Watched(Option<Vec<String>>),
    /// What the program copied is in the clipboard no longer, or never
    /// was; or what it dragged was not taken.
    CopyOver,
    /// A drag of the program's came onto one of its surfaces, at this
    /// place of it ([`Client::drag_came_onto`] says which).
    DragEnter(f64, f64),
    /// The drag moved to this place of the surface it is over.
    DragMotion(f64, f64),
    /// The drag left the surface it was over.
    DragLeave,
    /// The drag was dropped on the surface it is over, which took it
    /// and finished with it.
    Dropped,
    /// What the program dragged was dropped where it was taken.
    DropPerformed,
    /// The surface it was dropped on finished with it.
    DragFinished,
    /// The program, whose window has the keyboard, was told what is
    /// selected ([`Client::use_primary_selection`]): the kinds of data,
    /// or `None` if nothing is.
    Primary(Option<Vec<String>>),
    /// What the program selected is not selected any longer, or never
    /// was.
    PrimaryOver,
    /// The text input was entered for the program's window (`true`), or
    /// left ([`Client::use_text_input`]).
    TextInput(bool),
    /// An input method sent the text input something.
    Text(TextSent),
}

/// How a window is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Open {
    /// The program asks for the window to be maximized from the first.
    pub maximized: bool,
    /// The program asks for a part of the window's title bar before the
    /// window is first configured.
    pub shares_bar: bool,
    /// The program says before the window is first configured that it draws
    /// no part of the title bar.
    pub keeps_bar: bool,
    /// The program says how it would have the window decorated before
    /// the window is first configured, as a toolkit does.
    pub decoration: Option<Decoration>,
    /// The program gives the window this name before the window is
    /// first configured, for the window server to know it again by
    /// ([`Client::name`]).
    pub name: Option<&'static str>,
}

/// How a program would have its window decorated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoration {
    /// By itself.
    Own,
    /// By the window server.
    Servers,
    /// As the window server likes.
    Either,
}

/// Which of the program's surfaces a configure is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Window,
    Popup,
    /// The dialog of this number.
    Dialog(usize),
    /// The window of this number that may be a tab.
    Tab(usize),
}

/// A screen the window server told of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    /// Its name.
    pub name: String,
    /// The width of its mode, in pixels.
    pub width: u32,
    /// The height.
    pub height: u32,
    /// Where its left edge is on the desktop.
    pub x: i32,
    /// Where its top edge is.
    pub y: i32,
    /// The whole zoom a program is to draw for it at.
    pub scale: i32,
    /// How many quarters, counter-clockwise, the protocol says a
    /// program's picture is turned by to undo the screen's turn.
    pub turned: u32,
}

/// What the window server offers and has said.
#[derive(Debug, Default)]
struct Told {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    shell: Option<xdg_wm_base::XdgWmBase>,
    /// The number of the global that offers windows, and the version
    /// the window server has of it.
    shell_global: Option<(u32, u32)>,
    /// The registry, and the title bar manager's global with the
    /// version the window server has of it.
    registry: Option<wl_registry::WlRegistry>,
    title_bars: Option<client::Global>,
    /// The tabs' manager's global, and what the window server told of each
    /// window that may be a tab.
    tab_bars: Option<client::Global>,
    tabs: Vec<tabs::TabTold>,
    taskbar: Option<client::Global>,
    /// The global a terminal says where Enter went through, if the
    /// window server offers it to the program.
    typed: Option<client::Global>,
    /// The global that finds the window of a process, which the window
    /// server offers to the person's own programs.
    finds: Option<client::Global>,
    across: across::Kept,
    /// The global actionsd asks the person through, which the window
    /// server offers to none but the one it started.
    consent: Option<client::Global>,
    /// The global desktopd draws the desktop through, which the window
    /// server offers to none but the one it started.
    desk: Option<client::Global>,
    /// The global an app asks for actionsd through.
    app_actions: Option<client::Global>,
    /// The global an app asks for permissions through.
    permissions: Option<client::Global>,
    /// The global an app has a Terminal in its window by.
    terminal_panes: Option<client::Global>,
    /// The global of the Terminal in an app's window.
    pane_terminal: Option<client::Global>,
    /// The global an app captures through.
    captures: Option<client::Global>,
    /// The global an app proposes shortcuts through.
    shortcuts: Option<client::Global>,
    /// The global an app adds launchers through.
    launchers: Option<client::Global>,
    /// The global through which a program says what its windows hold,
    /// and the screen reader's, which only the reader is offered.
    describes: Option<client::Global>,
    reads: Option<client::Global>,
    /// The global that tells a program the person's look.
    looks: Option<client::Global>,
    /// The global that tells a program the machine's power.
    powers: Option<client::Global>,
    /// The global that shows a number on a screen.
    screen_numbers: Option<client::Global>,
    /// The global that gives a window its frame clock.
    clocks: Option<client::Global>,
    /// The number of the global that names windows.
    names: Option<u32>,
    decorations: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    times: Option<zwp_input_timestamps_manager_v1::ZwpInputTimestampsManagerV1>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    /// What lays a surface over a part of another.
    parts: Option<wl_subcompositor::WlSubcompositor>,
    fractions: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    presentation: Option<wp_presentation::WpPresentation>,
    tearing: Option<wp_tearing_control_manager_v1::WpTearingControlManagerV1>,
    constraints: Option<zwp_pointer_constraints_v1::ZwpPointerConstraintsV1>,
    keys: Option<zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1>,
    mice: Option<zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1>,
    shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    colors: Option<wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1>,
    /// The whole zoom each surface was last told to draw at
    /// (`wl_surface.preferred_buffer_scale`).
    zooms: Vec<(wl_surface::WlSurface, i32)>,
    /// The zoom the window was last told to draw at, in 120ths
    /// (`wp_fractional_scale_v1.preferred_scale`).
    fraction: Option<u32>,
    /// The objects that tell the times of the keys and of the pointer,
    /// once the program asked for them.
    told_times: Vec<zwp_input_timestamps_v1::ZwpInputTimestampsV1>,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    /// Each screen, by the number of its global.
    screens: Vec<(u32, Screen)>,
    /// Each screen's object, by the same number.
    outputs: Vec<(u32, wl_output::WlOutput)>,
    /// Whether the window server last asked for the window to be full
    /// screen.
    full: bool,
    /// Whether the window server last said the window is snapped.
    snapped: bool,
    /// Whether the window server last said nobody can see the window.
    suspended: bool,
    /// The bytes of the keyboard's layout, once it came.
    layout_bytes: Option<u32>,
    /// How long a held key waits and how often it repeats, once told.
    repeat: Option<(i32, i32)>,
    /// The serial of the configure the window is to answer.
    configured: Option<u32>,
    /// How many configures the window server sent the window.
    configures: u32,
    /// The serial of the configure the popup is to answer.
    popup_configured: Option<u32>,
    /// The size the window server last asked for, and whether it asked
    /// for the window to be maximized.
    asked: (i32, i32, bool),
    /// The serial of the last press of a button.
    pressed: Option<u32>,
    /// The serial of the last key or button event, which a copy answers
    /// to.
    input_serial: Option<u32>,
    /// The serial of the last press of a key.
    key_press: Option<u32>,
    /// The modifiers the window server last said are down, and the last key
    /// that went down with those that were then.
    modifiers: u32,
    pressed_with: Option<(u32, u32)>,
    /// How many times the window server gave a buffer back
    /// (`wl_buffer.release`).
    given_back: u32,
    active: bool,
    /// The serial of the pointer's last coming onto the window.
    entered: Option<u32>,
    /// Whether the pointer's frame under way scrolls without notches:
    /// fingers' or a pointing stick's.
    smooth: bool,
    /// Whether the last source a pointer's frame named was fingers.
    finger: bool,
    /// The surface the program has the pointer show over the window. A
    /// pointer shows what it was given until it leaves, so the program
    /// gives it again each time the pointer comes onto the window.
    pointer_surface: Option<wl_surface::WlSurface>,
    /// The clipboard's objects, and what the program copied.
    clipboard: clipboard::Kept,
    /// The primary selection's objects.
    primary: primary::Kept,
    /// The text input's object, and what it was sent.
    text_input: text_input::Kept,
    /// The interface of each global the window server offers the
    /// program.
    offered: Vec<String>,
    /// What the program was told of its dialogs and its menu.
    dialogs: dialogs::Kept,
    /// The tokens the program is given to bring its window forward by.
    activation: activation::Kept,
    heard: VecDeque<Heard>,
}

/// The window: its surface, and the roles that make it one.
#[derive(Debug)]
struct Window {
    surface: wl_surface::WlSurface,
    role: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    /// The object the program says with how it would be decorated.
    decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
    /// The window's title bar object, while the program asks for a
    /// part of the bar.
    bar: Option<client::TitleBar>,
    /// The window's accessible object, while the program says what
    /// the window holds.
    accessible: Option<client::Accessible>,
    /// The window's frame clock, once the program asked for it.
    clock: Option<client::FrameClock>,
    /// The buffer that shows, and its pixels' file.
    shown: Option<(wl_buffer::WlBuffer, File)>,
    /// The width and height of the buffer that shows, or of the area
    /// a buffer of one color is shown over.
    size: (u32, u32),
    /// The buffer of one color that shows, in the place of `shown`.
    color: Option<wl_buffer::WlBuffer>,
    /// A second buffer of that size, which the window is drawn into
    /// while the first shows ([`Client::repaint`]).
    spare: Option<(wl_buffer::WlBuffer, File)>,
    /// The object the window is told its zoom in 120ths through.
    _fraction: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
    /// The object the program says with which part of its buffer
    /// shows, at which size.
    view: Option<wp_viewport::WpViewport>,
    /// The object the program says with that the window's frames need
    /// not wait for the screen's beat.
    tearing: Option<wp_tearing_control_v1::WpTearingControlV1>,
    /// The object the program has the desktop's keys through too.
    keys: Option<zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1>,
}

/// How a buffer's pixels are a window's points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// As many pixels across and down a point as this
    /// (`wl_surface.set_buffer_scale`).
    Zoomed(i32),
    /// The whole buffer shows this many points wide and tall
    /// (`wp_viewport.set_destination`).
    Viewed(i32, i32),
}

/// A popup of the window, with the buffer it shows and its pixels'
/// file.
#[derive(Debug)]
struct Popup {
    surface: wl_surface::WlSurface,
    role: xdg_surface::XdgSurface,
    popup: xdg_popup::XdgPopup,
    shown: (wl_buffer::WlBuffer, File),
}

/// The program.
#[derive(Debug)]
pub struct Client {
    connection: Connection,
    queue: EventQueue<Told>,
    told: Told,
    window: Option<Window>,
    popup: Option<Popup>,
    /// Whether a popup lets the window server slide it up or down.
    popup_slides: bool,
    /// The dialogs, by their numbers.
    dialogs: Vec<dialogs::Dialog>,
    /// The windows that may be tabs, by their numbers.
    tabs: Vec<tabs::TabWindow>,
    /// The pointer's picture over the window, and its pixels' file.
    pointer_shown: Option<(wl_surface::WlSurface, wl_buffer::WlBuffer, File)>,
    /// Whether the buffers say how much each pixel covers, and if so,
    /// whether the window says it hides everything under it all the
    /// same.
    covers: Option<bool>,
    /// Whether the program asks, with the window's next commit, to be
    /// told when that shows.
    asks_shown: bool,
    /// The object the window holds the pointer with, where it is or to
    /// itself.
    holds: Option<Holds>,
    /// The object the program hears the mice's own motion through.
    mouse: Option<zwp_relative_pointer_v1::ZwpRelativePointerV1>,
    /// The screen reader's object, for a program that is the reader.
    reader: Option<client::Reader>,
    /// The object the program hears the person's look through.
    look: Option<client::Look>,
    /// The object the program hears of the machine's power through.
    power: Option<client::Power>,
    /// What the program has in the place of desktopd.
    desk: panels::Kept,
}

/// The object a window holds the pointer with.
#[derive(Debug)]
enum Holds {
    Locked(zwp_locked_pointer_v1::ZwpLockedPointerV1),
    Confined(zwp_confined_pointer_v1::ZwpConfinedPointerV1),
}

impl Client {
    /// A program on the connection `stream` to a window server.
    ///
    /// # Errors
    ///
    /// When the window server does not offer what a window takes.
    pub fn on(stream: UnixStream) -> Outcome<Client> {
        let connection = Connection::from_socket(stream).map_err(|err| err.to_string())?;
        Client::start(&connection)
    }

    /// A program on the window server the environment names
    /// (WAYLAND_DISPLAY).
    ///
    /// # Errors
    ///
    /// When there is none, or it does not offer what a window takes.
    pub fn of_environment() -> Outcome<Client> {
        let connection = Connection::connect_to_env();
        Client::start(&connection.map_err(|err| format!("no window server: {err}"))?)
    }

    fn start(connection: &Connection) -> Outcome<Client> {
        let mut queue = connection.new_event_queue();
        let handle = queue.handle();
        let registry = connection.display().get_registry(&handle, ());
        let mut told = Told { registry: Some(registry), ..Told::default() };
        // What is offered, and then what each thing offered says of
        // itself: a screen's mode, the seat's keyboard and pointer.
        for _ in 0..3 {
            queue.roundtrip(&mut told).map_err(|err| format!("the window server: {err}"))?;
        }
        let missing = [
            ("wl_compositor", told.compositor.is_none()),
            ("wl_shm", told.shm.is_none()),
            ("xdg_wm_base", told.shell.is_none()),
            ("wl_seat", told.seat.is_none()),
        ];
        if let Some((name, _)) = missing.iter().find(|(_, missing)| *missing) {
            return Err(format!("the window server offers no {name}"));
        }
        let connection = connection.clone();
        let (window, popup, pointer_shown) = (None, None, None);
        let (covers, asks_shown) = (None, false);
        let (holds, mouse, reader, look) = (None, None, None, None);
        Ok(Client {
            connection,
            queue,
            told,
            window,
            popup,
            popup_slides: false,
            dialogs: Vec::new(),
            tabs: Vec::new(),
            pointer_shown,
            covers,
            asks_shown,
            holds,
            mouse,
            reader,
            look,
            power: None,
            desk: panels::Kept::default(),
        })
    }

    /// The screens.
    pub fn screens(&self) -> Vec<Screen> {
        self.told.screens.iter().map(|(_, screen)| screen.clone()).collect()
    }

    /// The bytes of the keyboard's layout, if the window server sent
    /// one.
    pub fn layout_bytes(&self) -> Option<u32> {
        self.told.layout_bytes
    }

    /// How long a held key waits before it repeats, in milliseconds,
    /// and how many times a second it repeats, if told.
    pub fn repeat(&self) -> Option<(i32, i32)> {
        self.told.repeat
    }

    /// The interface of each global the window server offers the
    /// program, in the order it told of them.
    pub fn offered(&self) -> Vec<String> {
        self.told.offered.clone()
    }

    /// Whether the pointer's frames that last named a source said it was
    /// fingers.
    pub fn scrolled_by_fingers(&self) -> bool {
        self.told.finger
    }

    /// Whether the seat has a keyboard, and whether it has a pointer.
    pub fn has(&self) -> (bool, bool) {
        (self.told.keyboard.is_some(), self.told.pointer.is_some())
    }

    /// Waits up to `patience` for the seat to have a keyboard and a
    /// pointer. A window server that finds its devices after it starts
    /// has neither at first.
    ///
    /// # Errors
    ///
    /// When one is still missing then, or the window server is gone.
    pub fn await_seat(&mut self, patience: Duration) -> Outcome {
        let until = Instant::now() + patience;
        while self.has() != (true, true) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("the seat's keyboard and pointer: {:?}", self.has()));
            }
            self.turn(left.min(Duration::from_millis(100)))?;
        }
        self.sent()
    }

    /// Sends what is to be sent and takes what has come, for up to
    /// `patience` if nothing has.
    fn turn(&mut self, patience: Duration) -> Outcome {
        let gone = |err: &dyn core::fmt::Display| format!("the window server: {err}");
        self.queue.flush().map_err(|err| gone(&err))?;
        if let Some(reading) = self.queue.prepare_read() {
            let came = sysapi::poll::wait_readable(reading.connection_fd(), patience);
            if came.map_err(|err| gone(&err))? {
                match reading.read() {
                    Ok(_) => {}
                    // All that came was for the connection itself, as
                    // that an object's number is free again: nothing
                    // for the program, which is not the server gone.
                    Err(WaylandError::Io(err)) if err.kind() == ErrorKind::WouldBlock => {}
                    Err(err) => return Err(gone(&err)),
                }
            }
        }
        self.queue.dispatch_pending(&mut self.told).map_err(|err| gone(&err))?;
        // What the program answered while it took that in, as the
        // pointer's picture when the pointer came onto the window.
        self.queue.flush().map_err(|err| gone(&err))
    }

    /// Asks for the window, which shows once it is drawn
    /// ([`Client::show`]), and waits for the window server's answer.
    /// A window that is asked for maximized is answered with the size
    /// to draw it ([`Heard::Size`]); one that asks for a part of its
    /// title bar, with whose the bar is ([`Client::bar`]).
    ///
    /// # Errors
    ///
    /// When the window server is gone or does not answer.
    pub fn open(&mut self, how: Open) -> Outcome {
        let handle = self.queue.handle();
        let (Some(compositor), Some(shell)) = (&self.told.compositor, &self.told.shell) else {
            return Err("the window server offers no windows".into());
        };
        let surface = compositor.create_surface(&handle, ());
        let role = shell.get_xdg_surface(&surface, &handle, Role::Window);
        let toplevel = role.get_toplevel(&handle, ());
        let fraction = self.told.fractions.as_ref();
        let fraction = fraction.map(|all| all.get_fractional_scale(&surface, &handle, ()));
        toplevel.set_title("window-test".into());
        toplevel.set_app_id("org.dukovo.window-test".into());
        if how.maximized {
            toplevel.set_maximized();
        }
        let window = Window {
            surface,
            role,
            toplevel,
            decoration: None,
            bar: None,
            accessible: None,
            clock: None,
            shown: None,
            size: (0, 0),
            color: None,
            spare: None,
            _fraction: fraction,
            view: None,
            tearing: None,
            keys: None,
        };
        self.window = Some(window);
        if how.shares_bar || how.keeps_bar {
            self.share_bar()?;
        }
        if how.keeps_bar {
            self.window()?.bar.as_ref().ok_or("no title bar")?.keep_full()?;
        }
        if let Some(decoration) = how.decoration {
            self.decorate(decoration)?;
        }
        if let Some(name) = how.name {
            self.name(name)?;
        }
        // A commit with no buffer asks for the first configure.
        self.window()?.surface.commit();
        let until = Instant::now() + Duration::from_secs(10);
        while self.told.configured.is_none() {
            if Instant::now() >= until {
                return Err("the window server did not configure the window".into());
            }
            self.turn(Duration::from_millis(100))?;
        }
        Ok(())
    }

    /// Shows the window, `width` by `height`, with the pattern of
    /// `seed` from its top left corner, or draws an open window anew.
    /// Returns once the window server has all of it; the window is
    /// then told of the frame that shows it ([`Heard::Frame`]).
    ///
    /// # Errors
    ///
    /// When the window server is gone or does not answer.
    pub fn show(&mut self, (width, height): (u32, u32), seed: u32) -> Outcome {
        self.show_pixels((width, height), &Client::pattern((width, height), seed))
    }

    /// As [`Client::show`], before the program answers the size it was last
    /// told, as one does whose picture was on its way already. The next
    /// `show` answers it.
    ///
    /// # Errors
    ///
    /// As [`Client::show`].
    pub fn show_unanswered(&mut self, size: (u32, u32), seed: u32) -> Outcome {
        let told = self.told.configured.take();
        let shown = self.show(size, seed);
        self.told.configured = self.told.configured.or(told);
        shown
    }

    /// As [`Client::show`], with every pixel of one `shade` of grey:
    /// a picture that costs next to nothing to make, for a program that
    /// measures what showing it costs.
    ///
    /// # Errors
    ///
    /// As [`Client::show`].
    pub fn show_plain(&mut self, (width, height): (u32, u32), shade: u8) -> Outcome {
        self.show_pixels((width, height), &vec![shade; width as usize * 4 * height as usize])
    }

    /// As [`Client::show`], with a buffer of `width` by `height`
    /// pixels that are the window's points as `drawn` says: for a
    /// screen that is zoomed, or a picture shown at another size than
    /// its own.
    ///
    /// # Errors
    ///
    /// As [`Client::show`], and when the window server does not offer
    /// what `drawn` needs.
    pub fn show_as(&mut self, (width, height): (u32, u32), seed: u32, drawn: Drawn) -> Outcome {
        self.show_pixels_as((width, height), &Client::pattern((width, height), seed), Some(drawn))
    }

    /// From now on the program's buffers say how much each pixel covers
    /// (`wl_shm`'s `argb8888`), and the window says of its whole
    /// surface that it hides what is under it, if `hides_all`, or says
    /// nothing of the kind.
    pub fn cover(&mut self, hides_all: bool) {
        self.covers = Some(hides_all);
    }

    /// Says of the `width` by `height` points of `surface` what
    /// [`Client::cover`] was told, if it was told anything.
    fn say_cover(&self, surface: &wl_surface::WlSurface, (width, height): (u32, u32)) {
        let (Some(hides_all), Some(compositor)) = (self.covers, &self.told.compositor) else {
            return;
        };
        let region = compositor.create_region(&self.queue.handle(), ());
        if hides_all {
            region.add(0, 0, width as i32, height as i32);
        }
        surface.set_opaque_region(Some(&region));
        region.destroy();
    }

    /// With the window's next commit, the program asks to be told when
    /// that commit shows ([`Heard::Shown`]) or that it never did
    /// ([`Heard::NotShown`]).
    pub fn ask_shown(&mut self) {
        self.asks_shown = true;
    }

    /// Asks about the commit of `surface` that comes next, if
    /// [`Client::ask_shown`] said to.
    fn ask_about(&mut self, surface: &wl_surface::WlSurface) -> Outcome {
        if !core::mem::take(&mut self.asks_shown) {
            return Ok(());
        }
        let Some(presentation) = &self.told.presentation else {
            return Err("the window server offers no wp_presentation".into());
        };
        presentation.feedback(surface, &self.queue.handle(), ());
        Ok(())
    }

    /// Says that the window's frames need not wait for the screen's
    /// beat, if `at_once`, or that they do again. It holds from the
    /// window's next commit on.
    ///
    /// # Errors
    ///
    /// When no window shows, or the window server does not offer
    /// `wp_tearing_control_manager_v1`.
    pub fn tear(&mut self, at_once: bool) -> Outcome {
        use wp_tearing_control_v1::PresentationHint;
        let handle = self.queue.handle();
        let Some(tearing) = &self.told.tearing else {
            return Err("the window server offers no wp_tearing_control_manager_v1".into());
        };
        let Some(window) = &mut self.window else { return Err("no window".into()) };
        let control = window
            .tearing
            .get_or_insert_with(|| tearing.get_tearing_control(&window.surface, &handle, ()));
        control.set_presentation_hint(if at_once {
            PresentationHint::Async
        } else {
            PresentationHint::Vsync
        });
        Ok(())
    }

    /// Asks for the desktop's keys too while the window has the keyboard,
    /// if `whole`, or gives them back.
    ///
    /// # Errors
    ///
    /// When no window shows, the seat has not come, or the window server
    /// does not offer `zwp_keyboard_shortcuts_inhibit_manager_v1`.
    pub fn have_every_key(&mut self, whole: bool) -> Outcome {
        let handle = self.queue.handle();
        let Some(keys) = &self.told.keys else {
            return Err("no zwp_keyboard_shortcuts_inhibit_manager_v1 is offered".into());
        };
        let Some(seat) = &self.told.seat else { return Err("no seat yet".into()) };
        let Some(window) = &mut self.window else { return Err("no window".into()) };
        if let Some(had) = window.keys.take() {
            had.destroy();
        }
        window.keys = whole.then(|| keys.inhibit_shortcuts(&window.surface, seat, &handle, ()));
        self.queue.flush().map_err(|err| format!("the window server: {err}"))
    }

    /// Asks for the pointer to stay where it is while it is over the
    /// window and the window is the one the person works in
    /// ([`Heard::Locked`]): until it first leaves, or, if `lasting`,
    /// each time it comes back.
    ///
    /// # Errors
    ///
    /// When no window shows, the pointer has not come, or the window
    /// server does not offer `zwp_pointer_constraints_v1`.
    pub fn lock(&mut self, lasting: bool) -> Outcome {
        self.hold(lasting, None, true)
    }

    /// Asks for the pointer to stay on the window, or on the part
    /// `region` of it (x, y, width, height), as [`Client::lock`] asks
    /// for it to stay where it is ([`Heard::Confined`]).
    ///
    /// # Errors
    ///
    /// As [`Client::lock`].
    pub fn confine(&mut self, lasting: bool, region: Option<(i32, i32, i32, i32)>) -> Outcome {
        self.hold(lasting, region, false)
    }

    /// Asks for the pointer to be held: locked, or confined to `region`
    /// of the window.
    fn hold(
        &mut self,
        lasting: bool,
        region: Option<(i32, i32, i32, i32)>,
        locked: bool,
    ) -> Outcome {
        use zwp_pointer_constraints_v1::Lifetime;
        let handle = self.queue.handle();
        let (Some(constraints), Some(compositor)) = (&self.told.constraints, &self.told.compositor)
        else {
            return Err("the window server offers no zwp_pointer_constraints_v1".into());
        };
        let Some(pointer) = &self.told.pointer else { return Err("no pointer yet".into()) };
        let Some(window) = &self.window else { return Err("no window".into()) };
        let region = region.map(|(x, y, width, height)| {
            let region = compositor.create_region(&handle, ());
            region.add(x, y, width, height);
            region
        });
        let lifetime = if lasting { Lifetime::Persistent } else { Lifetime::Oneshot };
        let (surface, region) = (&window.surface, region.as_ref());
        self.holds = Some(if locked {
            Holds::Locked(constraints.lock_pointer(surface, pointer, region, lifetime, &handle, ()))
        } else {
            let confined =
                constraints.confine_pointer(surface, pointer, region, lifetime, &handle, ());
            Holds::Confined(confined)
        });
        if let Some(region) = region {
            region.destroy();
        }
        self.queue.flush().map_err(|err| format!("the window server: {err}"))
    }

    /// Asks for the pointer to be held a second time, which a window
    /// may not: the window server refuses it, and the program is
    /// disconnected.
    ///
    /// # Errors
    ///
    /// When the window server refuses, as it should.
    pub fn lock_again(&mut self) -> Outcome {
        let had = self.holds.take();
        self.lock(true)?;
        self.holds = had;
        self.sent()
    }

    /// Lets go of the pointer. A window that held it where it was says
    /// first where it would have it, if `hint` names a place of the
    /// window.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn let_go(&mut self, hint: Option<(f64, f64)>) -> Outcome {
        match self.holds.take() {
            Some(Holds::Locked(locked)) => {
                if let (Some((x, y)), Some(window)) = (hint, &self.window) {
                    locked.set_cursor_position_hint(x, y);
                    // Where the pointer would be is the window's state,
                    // and holds from its next commit.
                    window.surface.commit();
                }
                locked.destroy();
            }
            Some(Holds::Confined(confined)) => confined.destroy(),
            None => {}
        }
        self.queue.flush().map_err(|err| format!("the window server: {err}"))
    }

    /// Asks to hear every motion of a mouse while the pointer is on the
    /// window, as the mouse made it ([`Heard::Mouse`]).
    ///
    /// # Errors
    ///
    /// When the pointer has not come, or the window server does not
    /// offer `zwp_relative_pointer_manager_v1`.
    pub fn hear_mouse(&mut self) -> Outcome {
        let handle = self.queue.handle();
        let (Some(mice), Some(pointer)) = (&self.told.mice, &self.told.pointer) else {
            return Err("no pointer, or no zwp_relative_pointer_manager_v1".into());
        };
        self.mouse = Some(mice.get_relative_pointer(pointer, &handle, ()));
        self.queue.flush().map_err(|err| format!("the window server: {err}"))
    }

    /// Asks the window server to show its own pointer of `shape` while
    /// the pointer is on the program's window (`wp_cursor_shape_v1`).
    ///
    /// # Errors
    ///
    /// When the pointer has not come to the window, or the window
    /// server does not offer `wp_cursor_shape_manager_v1`.
    pub fn point_as(&mut self, shape: wp_cursor_shape_device_v1::Shape) -> Outcome {
        let handle = self.queue.handle();
        let (Some(shapes), Some(pointer), Some(entered)) =
            (&self.told.shapes, &self.told.pointer, self.told.entered)
        else {
            return Err("no pointer on the window, or no wp_cursor_shape_manager_v1".into());
        };
        let device = shapes.get_pointer(pointer, &handle, ());
        device.set_shape(entered, shape);
        device.destroy();
        self.queue.flush().map_err(|err| format!("the window server: {err}"))
    }

    /// Asks for a second object to say the same with, which a window
    /// may not have: the window server refuses it, and the program is
    /// disconnected.
    ///
    /// # Errors
    ///
    /// When the window server refuses, as it should.
    pub fn tear_again(&mut self) -> Outcome {
        let handle = self.queue.handle();
        let (Some(tearing), Some(window)) = (&self.told.tearing, &self.window) else {
            return Err("no window, or no wp_tearing_control_manager_v1".into());
        };
        let _second = tearing.get_tearing_control(&window.surface, &handle, ());
        self.sent()
    }

    /// The zoom the window was last told to draw at: the whole number
    /// (`wl_surface.preferred_buffer_scale`) and the 120ths
    /// (`wp_fractional_scale_v1`), each if it was told.
    pub fn zoom(&self) -> (Option<i32>, Option<u32>) {
        let whole = self.window.as_ref().and_then(|window| {
            let told = self.told.zooms.iter().find(|(surface, _)| *surface == window.surface);
            told.map(|(_, whole)| *whole)
        });
        (whole, self.told.fraction)
    }

    /// Shows the window with `pixels`, `width` by `height` of them, a
    /// pixel a point: each is blue, green, red and, after
    /// [`Client::cover`], how much it covers.
    ///
    /// # Errors
    ///
    /// As [`Client::show`].
    pub fn show_pixels(&mut self, size: (u32, u32), pixels: &[u8]) -> Outcome {
        self.show_pixels_as(size, pixels, None)
    }

    /// Shows the window with `pixels`, `width` by `height` of them,
    /// which are its points as `drawn` says, or as they were for
    /// `None`.
    fn show_pixels_as(
        &mut self,
        (width, height): (u32, u32),
        pixels: &[u8],
        drawn: Option<Drawn>,
    ) -> Outcome {
        if self.window.is_none() {
            self.open(Open::default())?;
        }
        let handle = self.queue.handle();
        let shown = self.buffer((width, height), pixels)?;
        if let (Some(window), None) = (&self.window, drawn) {
            self.say_cover(&window.surface, (width, height));
        }
        if let Some(surface) = self.window.as_ref().map(|window| window.surface.clone()) {
            self.ask_about(&surface)?;
        }
        let Some(window) = &mut self.window else { return Err("no window".into()) };
        if let Some(serial) = self.told.configured.take() {
            window.role.ack_configure(serial);
        }
        match drawn {
            Some(Drawn::Zoomed(zoom)) => window.surface.set_buffer_scale(zoom),
            Some(Drawn::Viewed(wide, tall)) => {
                let Some(viewporter) = &self.told.viewporter else {
                    return Err("the window server offers no wp_viewporter".into());
                };
                let view = window
                    .view
                    .get_or_insert_with(|| viewporter.get_viewport(&window.surface, &handle, ()));
                view.set_destination(wide, tall);
            }
            None => {}
        }
        window.surface.attach(Some(&shown.0), 0, 0);
        window.surface.damage_buffer(0, 0, width as i32, height as i32);
        window.surface.frame(&handle, ());
        window.surface.commit();
        // The buffer before is let go only now, when it shows no more,
        // and a spare of another size with it.
        if let Some((before, _)) = window.shown.replace(shown) {
            before.destroy();
        }
        if let Some((spare, _)) = window.spare.take() {
            spare.destroy();
        }
        if let Some(color) = window.color.take() {
            color.destroy();
        }
        window.size = (width, height);
        self.queue.roundtrip(&mut self.told).map_err(|err| format!("the window server: {err}"))?;
        Ok(())
    }

    /// Shows the window as one color: a buffer of one pixel, `red`,
    /// `green`, `blue` and how much it covers, as 8 bits each, which the
    /// window server shows `width` by `height` points large
    /// (`wp_single_pixel_buffer_v1`, `wp_viewport.set_destination`).
    /// Returns once the window server has all of it; the window is then
    /// told of the frame that shows it ([`Heard::Frame`]).
    ///
    /// # Errors
    ///
    /// When the window server does not offer what it takes, or is gone.
    pub fn show_color(&mut self, (width, height): (u32, u32), rgba: [u8; 4]) -> Outcome {
        if self.window.is_none() {
            self.open(Open::default())?;
        }
        let handle = self.queue.handle();
        let (Some(colors), Some(viewporter)) = (&self.told.colors, &self.told.viewporter) else {
            return Err("the window server offers no wp_single_pixel_buffer_v1".into());
        };
        // The protocol takes each part as a 32-bit value that is its
        // fraction of the whole.
        let [red, green, blue, cover] = rgba.map(|part| u32::from(part) * 0x0101_0101);
        let buffer = colors.create_u32_rgba_buffer(red, green, blue, cover, &handle, ());
        let Some(window) = &mut self.window else { return Err("no window".into()) };
        if let Some(serial) = self.told.configured.take() {
            window.role.ack_configure(serial);
        }
        let view = window
            .view
            .get_or_insert_with(|| viewporter.get_viewport(&window.surface, &handle, ()));
        view.set_destination(width as i32, height as i32);
        window.surface.attach(Some(&buffer), 0, 0);
        window.surface.damage_buffer(0, 0, 1, 1);
        window.surface.frame(&handle, ());
        window.surface.commit();
        if let Some(before) = window.color.replace(buffer) {
            before.destroy();
        }
        if let Some((before, _)) = window.shown.take() {
            before.destroy();
        }
        window.size = (width, height);
        self.sent()
    }

    /// Draws the window anew at the size it shows, every pixel of one
    /// `shade` of grey, as a program draws frame after frame: into the
    /// one of two buffers that does not show, which then shows in the
    /// other's place. Returns once the frame is sent; the window is
    /// then told of the frame that shows it ([`Heard::Frame`]).
    ///
    /// # Errors
    ///
    /// When no window shows, or the window server is gone.
    pub fn repaint(&mut self, shade: u8) -> Outcome {
        let handle = self.queue.handle();
        let Some(window) = &self.window else { return Err("no window".into()) };
        let (width, height) = window.size;
        let pixels = vec![shade; width as usize * 4 * height as usize];
        let spare = match self.window.as_mut().and_then(|window| window.spare.take()) {
            Some(spare) => {
                let failed = |err: std::io::Error| format!("the window's pixels: {err}");
                spare.1.write_all_at(&pixels, 0).map_err(failed)?;
                spare
            }
            None => self.buffer((width, height), &pixels)?,
        };
        if let Some(surface) = self.window.as_ref().map(|window| window.surface.clone()) {
            self.ask_about(&surface)?;
        }
        let Some(window) = &mut self.window else { return Err("no window".into()) };
        window.surface.attach(Some(&spare.0), 0, 0);
        window.surface.damage_buffer(0, 0, width as i32, height as i32);
        window.surface.frame(&handle, ());
        window.surface.commit();
        window.spare = window.shown.replace(spare);
        self.queue.flush().map_err(|err| format!("the window server: {err}"))
    }

    /// Sends what the program asked and waits until the window server
    /// has all of it.
    fn sent(&mut self) -> Outcome {
        let gone = |err| format!("the window server: {err}");
        self.queue.roundtrip(&mut self.told).map(|_| ()).map_err(gone)
    }

    /// Waits until the program has read what the window server had to
    /// say of everything there is now: a screen that came since has
    /// said its mode and its place.
    ///
    /// # Errors
    ///
    /// If the window server is gone.
    pub fn caught_up(&mut self) -> Outcome {
        // What is offered now, and then what each new thing says of
        // itself.
        self.sent()?;
        self.sent()
    }

    /// The window, if it shows.
    fn window(&self) -> Outcome<&Window> {
        self.window.as_ref().ok_or_else(|| "no window".into())
    }

    /// The seat, and the serial of the last press of a button the
    /// program was told of.
    fn pressed(&self) -> Outcome<(&wl_seat::WlSeat, u32)> {
        let seat = self.told.seat.as_ref().ok_or("the window server offers no wl_seat")?;
        Ok((seat, self.told.pressed.ok_or("no button was pressed on the window")?))
    }

    /// Gives the window the title `title`.
    ///
    /// # Errors
    ///
    /// When no window shows, or the window server is gone.
    pub fn title(&mut self, title: &str) -> Outcome {
        self.window()?.toplevel.set_title(title.into());
        self.sent()
    }

    /// Asks the window server to have the pointer move the window, as a
    /// program does when a button goes down on a title bar of its own.
    ///
    /// # Errors
    ///
    /// When no button was pressed on the window, or the window server
    /// is gone.
    pub fn ask_move(&mut self) -> Outcome {
        let (seat, serial) = self.pressed()?;
        self.window()?.toplevel._move(seat, serial);
        self.sent()
    }

    /// Asks the window server to have the pointer resize the window by
    /// `edge`.
    ///
    /// # Errors
    ///
    /// As [`Client::ask_move`].
    pub fn ask_resize(&mut self, edge: ResizeEdge) -> Outcome {
        let (seat, serial) = self.pressed()?;
        self.window()?.toplevel.resize(seat, serial, edge);
        self.sent()
    }

    /// Asks the window server for the window's menu at (`x`, `y`) of
    /// the window.
    ///
    /// # Errors
    ///
    /// As [`Client::ask_move`].
    pub fn ask_menu(&mut self, x: i32, y: i32) -> Outcome {
        let (seat, serial) = self.pressed()?;
        self.window()?.toplevel.show_window_menu(seat, serial, x, y);
        self.sent()
    }

    /// Has the program speak `xdg_wm_base` as one written for its
    /// version `version` does, whatever the window server offers: the
    /// window it opens from here on is told what that version has. The
    /// program is told a window is suspended ([`Heard::Suspended`]) from
    /// version 6.
    ///
    /// # Errors
    ///
    /// When the window server offers no windows, or is gone.
    pub fn speak_xdg_shell_of(&mut self, version: u32) -> Outcome {
        let (Some(registry), Some((name, has))) = (&self.told.registry, self.told.shell_global)
        else {
            return Err("the window server offers no windows".into());
        };
        let handle = self.queue.handle();
        self.told.shell = Some(registry.bind(name, has.min(version), &handle, ()));
        self.sent()
    }

    /// Has the program speak the title bar's protocol as one written
    /// for its version `version` does, whatever the window server
    /// offers: the title bar objects it asks for from here on are of
    /// that version at most.
    pub fn speak_title_bars_of(&mut self, version: u32) {
        if let Some((_, has)) = &mut self.told.title_bars {
            *has = (*has).min(version);
        }
    }

    /// Asks the window server for a part of the window's title bar. The
    /// window server says whose the bar then is ([`Client::bar`]), and
    /// with a shared bar the program draws the window the bar's rows
    /// higher, from the answer to the configure that follows.
    ///
    /// # Errors
    ///
    /// When there is no window, the window server does not offer title
    /// bars to share, or it is gone.
    pub fn share_bar(&mut self) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.title_bars) else {
            return Err("the window server offers no title bars to share".into());
        };
        let toplevel = self.window()?.toplevel.id();
        let bar = client::TitleBar::of(&backend, &registry.id(), global, &toplevel)?;
        if let Some(window) = &mut self.window {
            window.bar = Some(bar);
        }
        self.sent()
    }

    /// Says of the window what `say` does, through the title bar object,
    /// which draws no part of the bar, and commits the window.
    ///
    /// # Errors
    ///
    /// When there is no window, the window server offers no title bars,
    /// or it is gone.
    pub fn hint(
        &mut self,
        say: impl FnOnce(&client::TitleBar) -> Result<(), client::NotSent>,
    ) -> Outcome {
        if self.window()?.bar.is_none() {
            self.share_bar()?;
            self.window()?.bar.as_ref().ok_or("no title bar")?.keep_full()?;
        }
        let window = self.window()?;
        say(window.bar.as_ref().ok_or("no title bar")?)?;
        window.surface.commit();
        self.sent()
    }

    /// Says of the window what `say` does, through the taskbar's global,
    /// naming the window by its toplevel.
    ///
    /// # Errors
    ///
    /// When there is no window, the window server offers no taskbar, or it
    /// is gone.
    pub fn on_taskbar(
        &mut self,
        say: impl FnOnce(&client::Taskbar, &ObjectId) -> Result<(), client::NotSent>,
    ) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.taskbar) else {
            return Err("the window server offers no taskbar".into());
        };
        let taskbar = client::Taskbar::bind(&backend, &registry.id(), global)?;
        let toplevel = self.window()?.toplevel.id();
        say(&taskbar, &toplevel)?;
        self.sent()
    }

    /// Whether the window server last said the window is kept above, once
    /// the program has all the window server sent.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn above(&mut self) -> Outcome<Option<bool>> {
        self.sent()?;
        Ok(self.window.as_ref().and_then(|window| window.bar.as_ref()?.above()))
    }

    /// What the window server last said covers the window, from its
    /// corner.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn covered(&mut self) -> Outcome<Option<(i32, i32, i32, i32)>> {
        self.sent()?;
        Ok(self.window.as_ref().and_then(|window| window.bar.as_ref()?.covered()))
    }

    /// Gives the window the name `name`, which the window server knows
    /// it again by: a window of that name shows where the last one was.
    ///
    /// # Errors
    ///
    /// When there is no window, the window server does not offer to
    /// know windows again, or it refuses the name.
    pub fn name(&mut self, name: &str) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.names) else {
            return Err("the window server offers no names for windows".into());
        };
        let toplevel = self.window()?.toplevel.id();
        client::name_window(&backend, &registry.id(), global, &toplevel, name)?;
        self.sent()
    }

    /// What the window server last said of the tone of the window's
    /// title bar, if the program asks for a part of the bar, once the
    /// program has all the window server sent.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn tone(&mut self) -> Outcome<Option<ToneSaid>> {
        self.sent()?;
        Ok(self.window.as_ref().and_then(|window| window.bar.as_ref()?.tone()))
    }

    /// What the window server last said of the window's title bar, if
    /// the program asks for a part of it, once the program has all the
    /// window server sent.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn bar(&mut self) -> Outcome<Option<BarSaid>> {
        self.sent()?;
        Ok(self.window.as_ref().and_then(|window| window.bar.as_ref()?.said()))
    }

    /// Names the part of the title bar the program draws, as its left
    /// edge, its top, its width and its height from the window's
    /// corner. It is the window's when the window is next drawn
    /// ([`Client::show`]).
    ///
    /// # Errors
    ///
    /// When the program has not asked for a part of the bar, or the
    /// window server is gone.
    pub fn region(&mut self, region: (i32, i32, i32, i32)) -> Outcome {
        let bar = self.window()?.bar.as_ref().ok_or("the program shares no title bar")?;
        bar.region(region)?;
        self.sent()
    }

    /// Draws no part of the bar, or asks for one again (`share`).
    ///
    /// # Errors
    ///
    /// As [`Client::region`].
    pub fn share(&mut self, share: bool) -> Outcome {
        let bar = self.window()?.bar.as_ref().ok_or("the program shares no title bar")?;
        if share {
            bar.share()?;
        } else {
            bar.keep_full()?;
        }
        self.sent()
    }

    /// Has the frame go on under the first `rows` rows below the bar,
    /// from the window's next commit.
    ///
    /// # Errors
    ///
    /// As [`Client::region`].
    pub fn glass(&mut self, rows: u32) -> Outcome {
        let bar = self.window()?.bar.as_ref().ok_or("the program shares no title bar")?;
        bar.glass(rows)?;
        self.sent()
    }

    /// Gives the title bar back to the window server, which then asks
    /// for the window to be drawn under its full bar.
    ///
    /// # Errors
    ///
    /// As [`Client::region`].
    pub fn give_bar_back(&mut self) -> Outcome {
        let bar = self.window.as_mut().and_then(|window| window.bar.take());
        bar.ok_or("the program shares no title bar")?.give_back()?;
        self.sent()
    }

    /// Says how the program would have its window decorated. The
    /// window server answers who draws the frame ([`Heard::Decorated`]).
    ///
    /// # Errors
    ///
    /// When there is no window, the window server does not offer the
    /// choice, or it is gone.
    pub fn decorate(&mut self, how: Decoration) -> Outcome {
        let handle = self.queue.handle();
        let Some(decorations) = &self.told.decorations else {
            return Err("the window server offers no choice of decorations".into());
        };
        let window = self.window.as_mut().ok_or("no window")?;
        let decoration = window.decoration.get_or_insert_with(|| {
            decorations.get_toplevel_decoration(&window.toplevel, &handle, ())
        });
        match how {
            Decoration::Own => decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ClientSide),
            Decoration::Servers => {
                decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
            }
            Decoration::Either => decoration.unset_mode(),
        }
        self.sent()
    }

    /// Asks the window server for the time of each key and pointer
    /// event to the nanosecond, which is then told before the event
    /// ([`Heard::At`]).
    ///
    /// # Errors
    ///
    /// When the window server does not tell the times, or is gone.
    pub fn ask_times(&mut self) -> Outcome {
        let handle = self.queue.handle();
        let times = self.told.times.as_ref().ok_or("the window server tells no times")?;
        let keyboard = self.told.keyboard.as_ref().ok_or("no keyboard")?;
        let pointer = self.told.pointer.as_ref().ok_or("no pointer")?;
        self.told.told_times = vec![
            times.get_keyboard_timestamps(keyboard, &handle, ()),
            times.get_pointer_timestamps(pointer, &handle, ()),
        ];
        self.sent()
    }

    /// Whether the window server tells the times of input events
    /// ([`Client::ask_times`]).
    pub fn tells_times(&self) -> bool {
        self.told.times.is_some()
    }

    /// Asks the window server to maximize the window, or to restore it.
    /// The window server then asks for a size ([`Heard::Size`]).
    ///
    /// # Errors
    ///
    /// When no window shows, or the window server is gone.
    pub fn maximize(&mut self, maximized: bool) -> Outcome {
        let toplevel = &self.window()?.toplevel;
        if maximized {
            toplevel.set_maximized();
        } else {
            toplevel.unset_maximized();
        }
        self.sent()
    }

    /// Asks the window server to show the window full screen, on the
    /// screen named `on` or on the one the window server chooses, or
    /// for `full` false to show it as it was before. The window server
    /// then says so ([`Heard::Full`]) and asks for a size
    /// ([`Heard::Size`]). The window may be one that is open and not
    /// yet drawn.
    ///
    /// # Errors
    ///
    /// When there is no window or no screen of that name, or the
    /// window server is gone.
    pub fn full(&mut self, full: bool, on: Option<&str>) -> Outcome {
        let toplevel = &self.window()?.toplevel;
        let screen = match on {
            None => None,
            Some(name) => {
                let named = self.told.screens.iter().find(|(_, screen)| screen.name == name);
                let global = named.ok_or("no screen of that name")?.0;
                self.told.outputs.iter().find(|(other, _)| *other == global).map(|found| &found.1)
            }
        };
        if full {
            toplevel.set_fullscreen(screen);
        } else {
            toplevel.unset_fullscreen();
        }
        self.sent()
    }

    /// Asks the window server to minimize the window.
    ///
    /// # Errors
    ///
    /// When no window shows, or the window server is gone.
    pub fn minimize(&mut self) -> Outcome {
        self.window()?.toplevel.set_minimized();
        self.sent()
    }

    /// Shows a popup of the window, `width` by `height` with the
    /// pattern of `seed`, with its top left corner at (`x`, `y`) of the
    /// window. With `grabs` it asks for the keyboard and the pointer,
    /// as a menu does, with the serial of the last press of a button.
    /// The program hears [`Heard::PopupDone`] when the window server
    /// ends it.
    ///
    /// # Errors
    ///
    /// When no window shows, no button was pressed for a popup that
    /// grabs, or the window server ends the popup before it shows, is gone
    /// or does not answer.
    pub fn popup(
        &mut self,
        (width, height): (u32, u32),
        (x, y): (i32, i32),
        seed: u32,
        grabs: bool,
    ) -> Outcome {
        self.popup_drawn_after((width, height), (x, y), seed, grabs, || ())
    }

    /// Shows a popup as [`Client::popup`] does, whose pixels come once
    /// `waits` returns: until then the window server has it and has told
    /// its place, and there is nothing to see of it.
    ///
    /// # Errors
    ///
    /// As [`Client::popup`].
    pub fn popup_drawn_after(
        &mut self,
        (width, height): (u32, u32),
        (x, y): (i32, i32),
        seed: u32,
        grabs: bool,
        waits: impl FnOnce(),
    ) -> Outcome {
        let handle = self.queue.handle();
        let (Some(compositor), Some(shell)) = (&self.told.compositor, &self.told.shell) else {
            return Err("the window server offers no windows".into());
        };
        let places = shell.create_positioner(&handle, ());
        places.set_size(width as i32, height as i32);
        places.set_anchor_rect(x, y, 1, 1);
        places.set_anchor(xdg_positioner::Anchor::TopLeft);
        places.set_gravity(xdg_positioner::Gravity::BottomRight);
        if self.popup_slides {
            places.set_constraint_adjustment(xdg_positioner::ConstraintAdjustment::SlideY);
        }
        let surface = compositor.create_surface(&handle, ());
        let role = shell.get_xdg_surface(&surface, &handle, Role::Popup);
        let popup = role.get_popup(Some(&self.window()?.role), &places, &handle, ());
        places.destroy();
        if grabs {
            let (seat, serial) = self.pressed()?;
            popup.grab(seat, serial);
        }
        surface.commit();
        let until = Instant::now() + Duration::from_secs(10);
        while self.told.popup_configured.is_none() {
            if self.told.heard.contains(&Heard::PopupDone) {
                return Err("the window server ended the popup before it showed".into());
            }
            if Instant::now() >= until {
                return Err("the window server did not configure the popup".into());
            }
            self.turn(Duration::from_millis(100))?;
        }
        waits();
        let shown = self.buffer((width, height), &Client::pattern((width, height), seed))?;
        if let Some(serial) = self.told.popup_configured.take() {
            role.ack_configure(serial);
        }
        surface.attach(Some(&shown.0), 0, 0);
        surface.damage_buffer(0, 0, width as i32, height as i32);
        surface.commit();
        self.close_popup();
        self.popup = Some(Popup { surface, role, popup, shown });
        self.sent()
    }

    /// Lets the window server slide the popups that open from here on up or
    /// down, to where they show whole.
    pub fn slide_popups(&mut self) {
        self.popup_slides = true;
    }

    /// Takes the popup away, if one shows.
    fn close_popup(&mut self) {
        if let Some(Popup { surface, role, popup, shown }) = self.popup.take() {
            popup.destroy();
            role.destroy();
            surface.destroy();
            shown.0.destroy();
        }
    }

    /// Takes the popup away, as a program does that was told it is
    /// done, or whose person chose from it.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn end_popup(&mut self) -> Outcome {
        self.close_popup();
        self.sent()
    }

    /// Has the pointer go through the popup to what lies under it.
    ///
    /// # Errors
    ///
    /// When no popup shows, or the window server is gone.
    pub fn popup_lets_the_pointer_through(&mut self) -> Outcome {
        let compositor = self.told.compositor.as_ref();
        let compositor = compositor.ok_or("the window server offers no windows")?;
        let nothing = compositor.create_region(&self.queue.handle(), ());
        let surface = &self.popup.as_ref().ok_or("no popup shows")?.surface;
        surface.set_input_region(Some(&nothing));
        surface.commit();
        nothing.destroy();
        self.sent()
    }

    /// Commits the window with nothing new and asks to be told of the
    /// next frame, as a program does that draws when it is its turn.
    ///
    /// # Errors
    ///
    /// When no window shows, or the window server is gone.
    pub fn ask_frame(&mut self) -> Outcome {
        let handle = self.queue.handle();
        if let Some(surface) = self.window.as_ref().map(|window| window.surface.clone()) {
            self.ask_about(&surface)?;
        }
        let Some(window) = &self.window else { return Err("no window".into()) };
        window.surface.frame(&handle, ());
        window.surface.commit();
        self.turn(Duration::ZERO)
    }

    /// Gives the pointer, which is over the window, a picture of the
    /// program's own: a square of `side` pixels with the pattern of
    /// `seed`, whose top left corner is where the pointer points.
    ///
    /// # Errors
    ///
    /// When the pointer has not come onto the window, or the window
    /// server is gone.
    pub fn point_with(&mut self, side: u32, seed: u32) -> Outcome {
        let handle = self.queue.handle();
        let (Some(compositor), Some(pointer), Some(entered)) =
            (&self.told.compositor, &self.told.pointer, self.told.entered)
        else {
            return Err("the pointer is not over the window".into());
        };
        let surface = compositor.create_surface(&handle, ());
        pointer.set_cursor(entered, Some(&surface), 0, 0);
        let (buffer, file) = self.buffer((side, side), &Client::pattern((side, side), seed))?;
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, side as i32, side as i32);
        surface.commit();
        // A picture the pointer showed before is let go.
        self.told.pointer_surface = Some(surface.clone());
        if let Some((before, pixels, _)) = self.pointer_shown.replace((surface, buffer, file)) {
            before.destroy();
            pixels.destroy();
        }
        self.queue.roundtrip(&mut self.told).map_err(|err| format!("the window server: {err}"))?;
        Ok(())
    }

    /// Shows a window whose pixels' file the program then cuts short,
    /// as a program does that breaks, or that wants the window server
    /// to read memory that is not there. Returns once the window server
    /// has let the program go, which it does when it finds the pixels
    /// gone.
    ///
    /// # Errors
    ///
    /// When the window server keeps the program for ten seconds.
    pub fn cut_short(&mut self, (width, height): (u32, u32)) -> Outcome {
        let handle = self.queue.handle();
        let (Some(compositor), Some(shell)) = (&self.told.compositor, &self.told.shell) else {
            return Err("the window server offers no windows".into());
        };
        let surface = compositor.create_surface(&handle, ());
        let role = shell.get_xdg_surface(&surface, &handle, Role::Window);
        role.get_toplevel(&handle, ());
        surface.commit();
        let until = Instant::now() + Duration::from_secs(10);
        while self.told.configured.is_none() {
            if Instant::now() >= until {
                return Err("the window server did not configure the second window".into());
            }
            self.turn(Duration::from_millis(100))?;
        }
        let (buffer, file) = self.buffer((width, height), &Client::pattern((width, height), 0))?;
        // Once the round trip is made the window server has the pool,
        // mapped at its whole length.
        self.queue.roundtrip(&mut self.told).map_err(|err| format!("the window server: {err}"))?;
        file.set_len(0).map_err(|err| format!("cutting the pixels' file short: {err}"))?;
        if let Some(serial) = self.told.configured.take() {
            role.ack_configure(serial);
        }
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width as i32, height as i32);
        surface.commit();
        while Instant::now() < until {
            if self.turn(Duration::from_millis(100)).is_err() {
                return Ok(());
            }
        }
        Err("the window server kept a program whose pixels' file was cut short".into())
    }

    /// The pixels of the pattern of `seed`, `width` by `height`.
    fn pattern((width, height): (u32, u32), seed: u32) -> Vec<u8> {
        let row_bytes = width as usize * 4;
        let mut pixels = vec![0u8; row_bytes * height as usize];
        pattern::paint(seed, (0, 0), width, row_bytes, &mut pixels);
        pixels
    }

    /// A buffer of `width` by `height` with `pixels`, and the file its
    /// pixels are in.
    fn buffer(
        &mut self,
        (width, height): (u32, u32),
        pixels: &[u8],
    ) -> Outcome<(wl_buffer::WlBuffer, File)> {
        let failed = |err: std::io::Error| format!("the window's pixels: {err}");
        let row_bytes = width as usize * 4;
        // The pixels are written, not mapped: the window server maps
        // the file, and this program needs them no more.
        let memory: OwnedFd = MemoryFile::new().and_then(MemoryFile::into_fd).map_err(failed)?;
        let mut file = File::from(memory);
        file.write_all(pixels).map_err(failed)?;
        let handle = self.queue.handle();
        let Some(shm) = &self.told.shm else {
            return Err("the window server offers no wl_shm".into());
        };
        let pool = shm.create_pool(file.as_fd(), pixels.len() as i32, &handle, ());
        let format = match self.covers {
            Some(_) => wl_shm::Format::Argb8888,
            None => wl_shm::Format::Xrgb8888,
        };
        let stride = row_bytes as i32;
        let buffer =
            pool.create_buffer(0, width as i32, height as i32, stride, format, &handle, ());
        pool.destroy();
        Ok((buffer, file))
    }

    /// The next thing the window server told the program, waiting up to
    /// `patience` for one.
    ///
    /// # Errors
    ///
    /// When nothing came in that time, or the window server is gone.
    pub fn heard(&mut self, patience: Duration) -> Outcome<Heard> {
        let until = Instant::now() + patience;
        loop {
            if let Some(heard) = self.told.heard.pop_front() {
                return Ok(heard);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("the window server said nothing in {patience:?}"));
            }
            self.turn(left.min(Duration::from_millis(100)))?;
        }
    }

    /// Takes in what the window server has sent, waiting up to
    /// `patience` for something: for a program that waits on what the
    /// client keeps, as the keys' repeat, and not on something heard.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn listen(&mut self, patience: Duration) -> Outcome {
        self.turn(patience)
    }

    /// As [`Client::heard`], with `None` when nothing came in that
    /// time: for a program that listens for more than one of its
    /// windows.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn heard_within(&mut self, patience: Duration) -> Outcome<Option<Heard>> {
        if self.told.heard.is_empty() {
            self.turn(patience)?;
        }
        Ok(self.told.heard.pop_front())
    }

    /// The serial of the last key or button event the program was sent,
    /// a press or a release, which a copy and a selection answer to.
    pub fn input_serial(&self) -> Option<u32> {
        self.told.input_serial
    }

    /// The serial of the last press of a key the program was sent, once
    /// the program has all the window server sent.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn key_press(&mut self) -> Outcome<Option<u32>> {
        self.sent()?;
        Ok(self.told.key_press)
    }

    /// Says, as a terminal does, that the Enter of the key event
    /// `serial` went to the pseudo-terminal of the number `terminal`.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the program
    /// `dukovo_typed_v1`, or the connection is gone.
    pub fn say_entered(&mut self, serial: u32, terminal: u64) -> Outcome {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.typed) else {
            return Err("the window server offers no dukovo_typed_v1".to_owned());
        };
        let backend = self.connection.backend();
        let typed = client::TypedEnter::bind(&backend, &registry.id(), global)?;
        typed.entered(serial, terminal)?;
        self.sent()
    }

    /// What finds the window of a process, bound anew.
    fn finder(&self) -> Outcome<client::FindWindow> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.finds) else {
            return Err("the window server offers no dukovo_find_window_v1".to_owned());
        };
        Ok(client::FindWindow::bind(&self.connection.backend(), &registry.id(), global)?)
    }

    /// Whether each of `processes` has a window to show, as the window
    /// server answers in turn.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the program
    /// `dukovo_find_window_v1`, or the connection is gone.
    pub fn have_windows(&mut self, processes: &[u64]) -> Outcome<Vec<client::Found>> {
        let finder = self.finder()?;
        for &process in processes {
            finder.find(process)?;
        }
        self.sent()?;
        Ok(finder.found())
    }

    /// Has the window server show the window of `process`, by the input
    /// event of `serial`.
    ///
    /// # Errors
    ///
    /// As [`Client::have_windows`].
    pub fn show_window_of(&mut self, process: u64, serial: u32) -> Outcome {
        self.finder()?.show(process, serial)?;
        self.sent()
    }

    /// Everything the window server has told the program and no test
    /// has asked about, in the order it came, without waiting for more.
    pub fn take_heard(&mut self) -> Vec<Heard> {
        self.told.heard.drain(..).collect()
    }

    /// Waits up to `patience` for the first thing `wanted` takes, and
    /// takes it out of what the program heard. What came before it
    /// stays, for [`Client::heard`].
    ///
    /// # Errors
    ///
    /// When none came in that time, or the window server is gone.
    pub fn wait<T>(
        &mut self,
        patience: Duration,
        mut wanted: impl FnMut(&Heard) -> Option<T>,
    ) -> Outcome<T> {
        let until = Instant::now() + patience;
        let mut looked_at = 0;
        loop {
            while let Some(heard) = self.told.heard.get(looked_at) {
                if let Some(found) = wanted(heard) {
                    self.told.heard.remove(looked_at);
                    return Ok(found);
                }
                looked_at += 1;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let heard = &self.told.heard;
                return Err(format!(
                    "the window server did not say it in {patience:?}; it said {heard:?}"
                ));
            }
            self.turn(left.min(Duration::from_millis(100)))?;
        }
    }

    /// The size the window server last asked for the window's own
    /// pixels to be, where 0 leaves a side to the program, and whether
    /// it asked for the window to be drawn maximized.
    pub fn asked(&self) -> (i32, i32, bool) {
        self.told.asked
    }

    /// Takes the window away, as a program does that closes it and
    /// goes on running: the program may ask for another.
    ///
    /// # Errors
    ///
    /// When there is no window, or the window server is gone.
    pub fn close_window(&mut self) -> Outcome {
        let Some(window) = self.window.take() else { return Err("no window".into()) };
        if let Some(decoration) = window.decoration {
            decoration.destroy();
        }
        if let Some(bar) = window.bar {
            bar.give_back()?;
        }
        window.toplevel.destroy();
        window.role.destroy();
        window.surface.destroy();
        for (buffer, _) in window.shown.into_iter().chain(window.spare) {
            buffer.destroy();
        }
        if let Some(color) = window.color {
            color.destroy();
        }
        // The next window is told everything anew.
        (self.told.asked, self.told.configured) = ((0, 0, false), None);
        (self.told.active, self.told.full, self.told.snapped) = (false, false, false);
        (self.told.suspended, self.told.configures) = (false, 0);
        (self.holds, self.told.heard) = (None, VecDeque::new());
        self.sent()
    }

    /// How many times the window server configured the window since it
    /// was opened: how often it asked the program to draw it anew or
    /// told it of a change.
    pub fn configures(&self) -> u32 {
        self.told.configures
    }

    /// Whether the window is the one the person works in, as the window
    /// server last said.
    pub fn active(&self) -> bool {
        self.told.active
    }

    /// How many times the window server has given a buffer back to the
    /// program to draw in again, of those the program still has.
    pub fn given_back(&self) -> u32 {
        self.told.given_back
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
        if let wl_registry::Event::Global { interface, .. } = &event {
            told.offered.push(interface.clone());
        }
        match event {
            wl_registry::Event::Global { name, interface, version } => match interface.as_str() {
                "dukovo_typed_v1" => told.typed = Some((name, version)),
                "dukovo_find_window_v1" => told.finds = Some((name, version)),
                "dukovo_drag_v1" => told.across.hands = Some((name, version)),
                "zxdg_exporter_v2" => {
                    told.across.exporter = Some(registry.bind(name, 1, handle, ()));
                }
                "zxdg_importer_v2" => {
                    told.across.importer = Some(registry.bind(name, 1, handle, ()));
                }
                "dukovo_consent_v1" => told.consent = Some((name, version)),
                "dukovo_shell_manager_v1" => told.desk = Some((name, version)),
                "wl_subcompositor" => told.parts = Some(registry.bind(name, 1, handle, ())),
                "dukovo_app_actions_v1" => told.app_actions = Some((name, version)),
                "dukovo_permissions_v1" => told.permissions = Some((name, version)),
                "dukovo_terminal_panes_v1" => told.terminal_panes = Some((name, version)),
                "dukovo_pane_terminal_v1" => told.pane_terminal = Some((name, version)),
                "dukovo_capture_v1" => told.captures = Some((name, version)),
                "dukovo_global_shortcuts_v1" => told.shortcuts = Some((name, version)),
                "dukovo_launchers_v1" => told.launchers = Some((name, version)),
                "wl_compositor" => {
                    told.compositor = Some(registry.bind(name, version.min(6), handle, ()));
                }
                "wl_shm" => told.shm = Some(registry.bind(name, 1, handle, ())),
                "xdg_wm_base" => {
                    told.shell = Some(registry.bind(name, version.min(2), handle, ()));
                    told.shell_global = Some((name, version));
                }
                "wl_seat" => told.seat = Some(registry.bind(name, version.min(8), handle, ())),
                "zxdg_decoration_manager_v1" => {
                    told.decorations = Some(registry.bind(name, 1, handle, ()));
                }
                "wl_data_device_manager" => {
                    told.clipboard.copies = Some(registry.bind(name, version.min(3), handle, ()));
                }
                "ext_data_control_manager_v1" => {
                    told.clipboard.watching = Some(registry.bind(name, 1, handle, ()));
                }
                "zwp_primary_selection_device_manager_v1" => {
                    told.primary.manager = Some(registry.bind(name, 1, handle, ()));
                }
                "zwp_text_input_manager_v3" => {
                    told.text_input.manager = Some(registry.bind(name, 1, handle, ()));
                }
                "xdg_activation_v1" => {
                    told.activation.manager = Some(registry.bind(name, 1, handle, ()));
                }
                "xdg_wm_dialog_v1" => {
                    told.dialogs.manager = Some(registry.bind(name, 1, handle, ()));
                }
                "dukovo_title_bar_manager_v1" => told.title_bars = Some((name, version)),
                "dukovo_tabs_manager_v1" => told.tab_bars = Some((name, version)),
                "dukovo_taskbar_v1" => told.taskbar = Some((name, version)),
                "dukovo_session_manager_v1" => told.names = Some(name),
                "dukovo_accessibility_manager_v1" => told.describes = Some((name, version)),
                "dukovo_reader_v1" => told.reads = Some((name, version)),
                "dukovo_look_v1" => told.looks = Some((name, version)),
                "dukovo_power_v1" => told.powers = Some((name, version)),
                "dukovo_screens_v1" => told.screen_numbers = Some((name, version)),
                "dukovo_frame_clock_manager_v1" => told.clocks = Some((name, version)),
                "zwp_input_timestamps_manager_v1" => {
                    told.times = Some(registry.bind(name, 1, handle, ()));
                }
                "wp_viewporter" => told.viewporter = Some(registry.bind(name, 1, handle, ())),
                "wp_presentation" => told.presentation = Some(registry.bind(name, 1, handle, ())),
                "zwp_pointer_constraints_v1" => {
                    told.constraints = Some(registry.bind(name, 1, handle, ()));
                }
                "zwp_relative_pointer_manager_v1" => {
                    told.mice = Some(registry.bind(name, 1, handle, ()));
                }
                "wp_cursor_shape_manager_v1" => {
                    told.shapes = Some(registry.bind(name, 1, handle, ()));
                }
                "wp_single_pixel_buffer_manager_v1" => {
                    told.colors = Some(registry.bind(name, 1, handle, ()));
                }
                "zwp_keyboard_shortcuts_inhibit_manager_v1" => {
                    told.keys = Some(registry.bind(name, 1, handle, ()));
                }
                "wp_tearing_control_manager_v1" => {
                    told.tearing = Some(registry.bind(name, 1, handle, ()));
                }
                "wp_fractional_scale_manager_v1" => {
                    told.fractions = Some(registry.bind(name, 1, handle, ()));
                }
                "wl_output" => {
                    told.outputs.push((name, registry.bind(name, version.min(4), handle, name)));
                    told.screens.push((name, Screen::default()));
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                told.screens.retain(|(screen, _)| *screen != name);
                told.outputs.retain(|(screen, _)| *screen != name);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for Told {
    fn event(
        told: &mut Told,
        _output: &wl_output::WlOutput,
        event: wl_output::Event,
        global: &u32,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let Some((_, screen)) = told.screens.iter_mut().find(|(name, _)| name == global) else {
            return;
        };
        match event {
            wl_output::Event::Geometry { x, y, transform, .. } => {
                (screen.x, screen.y) = (x, y);
                screen.turned = match transform {
                    WEnum::Value(wl_output::Transform::_90) => 1,
                    WEnum::Value(wl_output::Transform::_180) => 2,
                    WEnum::Value(wl_output::Transform::_270) => 3,
                    _ => 0,
                };
            }
            wl_output::Event::Scale { factor } => screen.scale = factor,
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. }
                if flags.contains(wl_output::Mode::Current) =>
            {
                (screen.width, screen.height) = (width as u32, height as u32);
            }
            wl_output::Event::Name { name } => screen.name = name,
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
        match event {
            wl_keyboard::Event::Keymap { size, .. } => told.layout_bytes = Some(size),
            wl_keyboard::Event::RepeatInfo { rate, delay } => told.repeat = Some((delay, rate)),
            wl_keyboard::Event::Enter { surface, .. } => {
                told.dialogs.keyboard = Some(surface);
                told.heard.push_back(Heard::Keyboard(true));
            }
            wl_keyboard::Event::Leave { .. } => {
                told.dialogs.keyboard = None;
                told.heard.push_back(Heard::Keyboard(false));
            }
            wl_keyboard::Event::Key { serial, key, state, .. } => {
                told.input_serial = Some(serial);
                let pressed = state == WEnum::Value(wl_keyboard::KeyState::Pressed);
                if pressed {
                    told.key_press = Some(serial);
                    told.pressed_with = Some((key, told.modifiers));
                }
                told.heard.push_back(Heard::Key { code: key, pressed });
            }
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                told.modifiers = mods_depressed;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Told {
    fn event(
        told: &mut Told,
        pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let heard = match event {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                told.entered = Some(serial);
                if let Some(shown) = &told.pointer_surface {
                    pointer.set_cursor(serial, Some(shown), 0, 0);
                }
                Heard::Enter(surface_x, surface_y)
            }
            wl_pointer::Event::Leave { .. } => Heard::Leave,
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                Heard::Motion(surface_x, surface_y)
            }
            wl_pointer::Event::Button { serial, button, state, .. } => {
                let pressed = state == WEnum::Value(wl_pointer::ButtonState::Pressed);
                told.input_serial = Some(serial);
                if pressed {
                    told.pressed = Some(serial);
                }
                Heard::Button { code: button, pressed }
            }
            wl_pointer::Event::AxisValue120 { axis, value120 } => {
                let horizontal = axis == WEnum::Value(wl_pointer::Axis::HorizontalScroll);
                Heard::Wheel { horizontal, turned: value120 }
            }
            wl_pointer::Event::AxisSource { axis_source } => {
                use wl_pointer::AxisSource::{Continuous, Finger};
                told.smooth = matches!(axis_source, WEnum::Value(Finger | Continuous));
                told.finger = axis_source == WEnum::Value(Finger);
                return;
            }
            wl_pointer::Event::Axis { axis, value, .. } if told.smooth => {
                let horizontal = axis == WEnum::Value(wl_pointer::Axis::HorizontalScroll);
                Heard::Scroll { horizontal, by: value }
            }
            wl_pointer::Event::AxisStop { axis, .. } => {
                let horizontal = axis == WEnum::Value(wl_pointer::Axis::HorizontalScroll);
                Heard::ScrollStop { horizontal }
            }
            wl_pointer::Event::Frame => {
                told.smooth = false;
                return;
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

impl Dispatch<xdg_surface::XdgSurface, Role> for Told {
    fn event(
        told: &mut Told,
        _role: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        role: &Role,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            match role {
                Role::Window => {
                    told.configured = Some(serial);
                    told.configures += 1;
                }
                Role::Popup => told.popup_configured = Some(serial),
                Role::Dialog(number) => dialogs::configured(told, *number, serial),
                Role::Tab(number) => tabs::configured(told, *number, serial),
            }
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, ()> for Told {
    fn event(
        told: &mut Told,
        _popup: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        dialogs::popup_told(told, &event);
        if let xdg_popup::Event::PopupDone = event {
            told.heard.push_back(Heard::PopupDone);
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
                    let (states, _) = states.as_chunks::<4>();
                    states.iter().any(|other| u32::from_ne_bytes(*other) == state as u32)
                };
                let active = has(xdg_toplevel::State::Activated);
                if active != told.active {
                    told.active = active;
                    told.heard.push_back(Heard::Active(active));
                }
                let full = has(xdg_toplevel::State::Fullscreen);
                if full != told.full {
                    told.full = full;
                    told.heard.push_back(Heard::Full(full));
                }
                use xdg_toplevel::State::{TiledBottom, TiledLeft, TiledRight, TiledTop};
                let snapped = [TiledLeft, TiledRight, TiledTop, TiledBottom].into_iter().any(has);
                if snapped != told.snapped {
                    told.snapped = snapped;
                    told.heard.push_back(Heard::Snapped(snapped));
                }
                let suspended = has(xdg_toplevel::State::Suspended);
                if suspended != told.suspended {
                    told.suspended = suspended;
                    told.heard.push_back(Heard::Suspended(suspended));
                }
                let asked = (width, height, has(xdg_toplevel::State::Maximized));
                if asked != told.asked {
                    told.asked = asked;
                    told.heard.push_back(Heard::Size { width, height, maximized: asked.2 });
                }
            }
            xdg_toplevel::Event::Close => told.heard.push_back(Heard::Close),
            _ => {}
        }
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for Told {
    fn event(
        told: &mut Told,
        _decoration: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
            let by_server = mode == WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ServerSide);
            told.heard.push_back(Heard::Decorated { by_server });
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
        if let wl_callback::Event::Done { callback_data } = event {
            told.heard.push_back(Heard::Frame(callback_data));
        }
    }
}

impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, ()> for Told {
    fn event(
        told: &mut Told,
        _feedback: &wp_presentation_feedback::WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        use wp_presentation_feedback::{Event, Kind};
        match event {
            Event::Presented { refresh, seq_hi, seq_lo, flags, .. } => {
                let flags = flags.into_result().unwrap_or(Kind::empty());
                told.heard.push_back(Heard::Shown {
                    beat_ns: refresh,
                    beat: u64::from(seq_hi) << 32 | u64::from(seq_lo),
                    at_beat: flags.contains(Kind::Vsync),
                    from_own: flags.contains(Kind::ZeroCopy),
                });
            }
            Event::Discarded => told.heard.push_back(Heard::NotShown),
            // Which screen it showed on.
            _ => {}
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
        use zwp_locked_pointer_v1::Event;
        match event {
            Event::Locked => told.heard.push_back(Heard::Locked(true)),
            Event::Unlocked => told.heard.push_back(Heard::Locked(false)),
            _ => {}
        }
    }
}

impl Dispatch<zwp_confined_pointer_v1::ZwpConfinedPointerV1, ()> for Told {
    fn event(
        told: &mut Told,
        _confined: &zwp_confined_pointer_v1::ZwpConfinedPointerV1,
        event: zwp_confined_pointer_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        use zwp_confined_pointer_v1::Event;
        match event {
            Event::Confined => told.heard.push_back(Heard::Confined(true)),
            Event::Unconfined => told.heard.push_back(Heard::Confined(false)),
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
        if let zwp_relative_pointer_v1::Event::RelativeMotion {
            dx,
            dy,
            dx_unaccel,
            dy_unaccel,
            ..
        } = event
        {
            let part = |pixels: f64| (pixels * 256.0).round() as i32;
            told.heard.push_back(Heard::Mouse {
                by: (part(dx), part(dy)),
                counts: (part(dx_unaccel), part(dy_unaccel)),
            });
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for Told {
    fn event(
        told: &mut Told,
        _buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_buffer::Event::Release = event {
            told.given_back += 1;
        }
    }
}

impl Dispatch<zwp_input_timestamps_v1::ZwpInputTimestampsV1, ()> for Told {
    fn event(
        told: &mut Told,
        _times: &zwp_input_timestamps_v1::ZwpInputTimestampsV1,
        event: zwp_input_timestamps_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let zwp_input_timestamps_v1::Event::Timestamp { tv_sec_hi, tv_sec_lo, tv_nsec } = event {
            let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
            told.heard.push_back(Heard::At(seconds * 1_000_000_000 + u64::from(tv_nsec)));
        }
    }
}

delegate_noop!(Told: wl_compositor::WlCompositor);
delegate_noop!(Told: wl_region::WlRegion);
delegate_noop!(Told: ignore wp_presentation::WpPresentation);
delegate_noop!(Told: wp_tearing_control_manager_v1::WpTearingControlManagerV1);
delegate_noop!(Told: wp_tearing_control_v1::WpTearingControlV1);
delegate_noop!(Told: zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1);
delegate_noop!(Told: ignore zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1);
delegate_noop!(Told: zwp_pointer_constraints_v1::ZwpPointerConstraintsV1);
delegate_noop!(Told: zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1);
delegate_noop!(Told: wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Told: wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1);
delegate_noop!(Told: wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);
delegate_noop!(Told: xdg_positioner::XdgPositioner);
delegate_noop!(Told: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);
delegate_noop!(Told: zwp_input_timestamps_manager_v1::ZwpInputTimestampsManagerV1);
delegate_noop!(Told: ignore wl_shm::WlShm);
delegate_noop!(Told: wl_shm_pool::WlShmPool);
delegate_noop!(Told: wp_viewporter::WpViewporter);
delegate_noop!(Told: wp_viewport::WpViewport);
delegate_noop!(Told: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);

impl Dispatch<wl_surface::WlSurface, ()> for Told {
    fn event(
        told: &mut Told,
        surface: &wl_surface::WlSurface,
        event: wl_surface::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let wl_surface::Event::PreferredBufferScale { factor } = event else { return };
        told.zooms.retain(|(other, _)| other != surface);
        told.zooms.push((surface.clone(), factor));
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
            told.fraction = Some(scale);
        }
    }
}
