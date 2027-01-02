// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs' windows: what Smithay keeps of the Wayland protocols
//! windowd speaks (ADR 0712), and the choices a protocol leaves to the
//! compositor.
//!
//! A program's window shows once the program has drawn it, in front of
//! the others and with the keyboard ([`crate::windows`] says where). A
//! click on a window brings it to the front and gives it the keyboard.
//! When the window with the keyboard goes, the one then in front has
//! it.
//!
//! A program may ask for its window to be maximized, restored or
//! minimized, which is done as the frame's buttons do it. It may ask
//! for the pointer to move or resize the window, or for the window's
//! menu, with the serial of a button it was told went down: those are
//! kept in [`Shell::asked`] for the window manager
//! ([`crate::manager`]). A program may ask for a window to fill a screen
//! with nothing around it, and to be as it was again (ADR 0728).
//!
//! A popup goes where its positioner asks, flipped, slid or made
//! smaller as far as the positioner lets it to lie on the screen most
//! of its window is on ([`Shell::place_popup`]). A window that is a
//! dialog of another stays in front of it and goes with it; a modal one
//! is fastened to it and holds its input ([`crate::windows`]'s
//! `dialogs`).
//!
//! A popup that asks for the keyboard and the pointer has them until it
//! goes. A press outside it and its program's other surfaces ends it,
//! and so does whatever gives the keyboard to another window: the
//! popup's program is told it is done, and the keyboard goes where it
//! was to go.
//!
//! Every window has windowd's frame, whatever its program asks: a
//! program that asks who draws the window's decorations
//! (xdg-decoration) is answered that the window server does. A program
//! may ask to draw a part of the title bar itself
//! ([`crate::titlebar`]); [`Shell::settle_bar`] says whether it does,
//! by the person's settings.
//!
//! A program is told when nobody can see its window, with the
//! toplevel's suspended state ([`Shell::settle_suspended`]), so that it
//! draws nothing meanwhile.
//!
//! Nothing here reaches the screens or a device. What a request of a
//! program changes is kept in [`Changed`] and [`Shell::lights`], which
//! the desktop reads after it has let the programs speak.

use std::borrow::Cow;
use std::time::Duration;

use settings_file::desktop::Switcher;
use smithay::backend::renderer::utils::{RendererSurfaceStateUserData, on_commit_buffer_handler};
use smithay::desktop::utils::{send_frames_surface_tree, with_surfaces_surface_tree};
use smithay::desktop::{
    PopupGrab, PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy,
    Window, find_popup_root_surface, get_popup_toplevel_coords,
};
use smithay::input::keyboard::LedState;
use smithay::input::pointer::{CursorImageStatus, Focus};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::{
    ResizeEdge, State, WmCapabilities, XdgToplevel,
};
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::{self, WlSurface};
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER, Serial};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes, SurfaceData,
    get_parent, is_sync_subsurface, with_states,
};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::fractional_scale::{FractionalScaleHandler, FractionalScaleManagerState};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::presentation::{
    PresentationFeedbackCachedState, PresentationFeedbackCallback, PresentationState,
};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::decoration::{XdgDecorationHandler, XdgDecorationState};
use smithay::wayland::shell::xdg::dialog::{XdgDialogHandler, XdgDialogState};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ShellClient, ToplevelSurface, XdgShellHandler, XdgShellState,
    XdgToplevelSurfaceData,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::single_pixel_buffer::SinglePixelBufferState;
use smithay::wayland::tablet_manager::TabletSeatHandler;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::xdg_foreign::XdgForeignState;
use smithay::wayland::xdg_activation::XdgActivationState;
use smithay::{
    delegate_compositor, delegate_cursor_shape, delegate_fractional_scale, delegate_output,
    delegate_presentation, delegate_seat, delegate_single_pixel_buffer, delegate_viewporter,
    delegate_xdg_decoration, delegate_xdg_dialog, delegate_xdg_shell,
};
use sysapi::time::monotonic_ns;
use window_frame::{Bar, Edge, Rect};

use crate::access;
use crate::activation::Forward;
use crate::added_launchers::{self, AddedLaunchers};
use crate::answers::Answers;
use crate::appearance::{self, Appearance};
use crate::capture::{self, Captures};
use crate::cards::Cards;
use crate::clients::{self, Kind, Peer};
use crate::clipboard::Clipboard;
use crate::consent::{self, Consents};
use crate::constraints::{self, Held};
use crate::drives::Drives;
use crate::find_window::{self, Finder};
use crate::frame_clock;
use crate::given_keys::GivenKeys;
use crate::global_shortcuts::{self, Shortcuts};
use crate::keys;
use crate::manager::Asked;
use crate::numbers::{self, Numbers};
use crate::permissions::{self, Permissions};
use crate::places::{self, Key, Places};
use crate::power::{self, Power};
use crate::presses::Acts;
use crate::reader::{self, Reader};
use crate::screen_picture;
use crate::session_protocol::Sessions;
use crate::settings::{Choice, TitleBars};
use crate::shake::Shaken;
use crate::shell_protocol::serials::Spent;
use crate::shell_protocol::{self, Desktopd};
use crate::shm::Files;
use crate::stamps::Stamps;
use crate::stuck::Stuck;
use crate::tabs_protocol;
use crate::taskbar_protocol;
use crate::tearing;
use crate::terminal_pane::{self, Terminals};
#[cfg(feature = "test-input")]
use crate::test_input::{self, TestInput};
use crate::text_input::TextInput;
use crate::titlebar::{self, TitleBar, Tone};
use crate::typed::Typed;
use crate::windows::desks::Desk;
use crate::windows::resize::answered;
use crate::windows::zones::Fills;
use crate::windows::{Known, PutBack, Windows, are_of_one_app, elevated};

/// The version of xdg-shell that has the toplevel's suspended state.
const SUSPENDED_SINCE: u32 = 6;

/// How many points wide or high a surface can be: more than any screen has
/// at any zoom, and few enough that places on it are always reckoned right.
const SURFACE_MOST: i32 = 65_535;

/// What the programs' requests changed since the desktop last looked.
#[derive(Clone, Copy, Debug, Default)]
pub struct Changed {
    /// What a screen shows: a window came, went, moved or was drawn
    /// anew.
    pub windows: bool,
    /// The picture the pointer shows.
    pub pointer: bool,
}

/// The state of the protocols, and the windows.
#[derive(Debug)]
pub struct Shell {
    compositor: CompositorState,
    xdg: XdgShellState,
    shm: ShmState,
    seats: SeatState<Shell>,
    /// Kept for as long as the screens' globals are offered.
    _outputs: OutputManagerState,
    /// Kept for as long as programs may ask who draws a window's
    /// decorations.
    _decorations: XdgDecorationState,
    /// Kept for as long as programs may say that a window is a modal
    /// dialog of its parent.
    _dialogs: XdgDialogState,
    /// The windows that programs let another's be a dialog of.
    pub(crate) foreign: XdgForeignState,
    _views: ViewporterState,
    /// Kept for as long as programs may make a buffer of one color,
    /// which a viewport shows at any size.
    _single_pixels: SinglePixelBufferState,
    _fractions: FractionalScaleManagerState,
    /// Kept for as long as programs may ask for a pointer by the name
    /// of its shape (ADR 0877).
    _shapes: CursorShapeManagerState,
    /// Kept for as long as programs may ask when their frames showed,
    /// and say that their frames need not wait for a beat.
    _presentation: PresentationState,
    _tearing: GlobalId,
    /// Kept for as long as programs may ask for the desktop's keys too.
    pub(crate) given_keys: GivenKeys,
    /// Kept for as long as programs may ask to hold the pointer, and
    /// for a mouse's own motion.
    _constraints: constraints::Offered,
    /// Kept for as long as programs may ask for a part of a title bar,
    /// and name their windows.
    _title_bars: GlobalId,
    _tabs: GlobalId,
    _session: GlobalId,
    /// Kept for as long as programs may say what their windows hold,
    /// and the desktop's screen reader may hear it.
    _accessibility: GlobalId,
    _reader: GlobalId,
    /// Kept for as long as programs may hear of the person's look.
    _look: GlobalId,
    /// Kept for as long as programs may hear of the machine's power.
    _power: GlobalId,
    /// Kept for as long as programs may number the screens.
    _screen_numbers: GlobalId,
    /// Kept for as long as programs may ask when their windows' frames
    /// must arrive.
    _frame_clocks: GlobalId,
    _global_shortcuts: GlobalId,
    /// Kept for as long as apps may add launchers to the menus.
    _added_launchers: GlobalId,
    _permissions: GlobalId,
    /// Kept for as long as apps may have a Terminal in their windows.
    _terminal_panes: GlobalId,
    /// Kept for as long as apps may capture a screen or a window.
    _capture: GlobalId,
    /// Kept for as long as actionsd may have the person asked.
    _consent: GlobalId,
    /// Kept for as long as desktopd may put its panels on the screens.
    _shell: GlobalId,
    /// Kept for as long as apps may ask for actionsd.
    _app_actions: GlobalId,
    /// Kept for as long as programs may show the window of another.
    _find_window: GlobalId,
    /// Kept for as long as tests may drive the desktop's input (ADR
    /// 1039).
    #[cfg(feature = "test-input")]
    _test_input: GlobalId,
    /// Where events of windowd's own protocols are sent from.
    pub display: DisplayHandle,
    popups: PopupManager,
    /// The popups that have the keyboard and the pointer, with the
    /// surface of the window they are of.
    grabbed: Option<(WlSurface, PopupGrab<Shell>)>,
    /// Whether every toplevel is told that it is `suspended`
    /// ([`Shell::suspend`]), which a toplevel that comes is too.
    suspended: bool,
    /// The windows a program has asked for and not yet drawn.
    waiting: Vec<Window>,
    /// The window the person works in: the one with the keyboard.
    active: Option<Window>,
    /// The one that they worked in as it went off the screen in its place,
    /// where no window had the keyboard since.
    worked_in: Option<Window>,
    /// Where on the desktop the keyboard on the screen is, while it shows.
    keyboard_cover: Option<Rectangle<i32, Logical>>,
    /// The one seat: every keyboard and pointer of the machine.
    pub seat: Seat<Shell>,
    /// The windows a program has drawn, and the screens.
    pub windows: Windows,
    /// What the programs asked of the window manager.
    pub asked: Vec<Asked>,
    /// What the pointer shows over a program's surface.
    pub pointer: CursorImageStatus,
    /// Which applications may draw a part of their title bars.
    pub title_bars: TitleBars,
    /// Which windows Alt+Tab goes through.
    pub switcher: Switcher,
    /// The applications the person chose that for from a window's menu,
    /// each with whether it may, until the choices are kept in the
    /// person's settings.
    pub chosen: Vec<(String, bool)>,
    /// What else the person chose in a window's menu, until it is kept in
    /// their settings.
    pub chose: Vec<Choice>,
    /// What the last shake of a window minimized.
    pub shook: Option<Shaken>,
    /// The counts that programs put on their taskbar buttons.
    pub badges: taskbar_protocol::Badges,
    /// Kept for as long as programs may say what their buttons show.
    _taskbar: GlobalId,
    /// The picture desktopd or a window's menu asked for, until the desktop
    /// next settles: one at a time, as the person asks.
    pub picture_asked: Option<screen_picture::Asked>,
    /// The programs' objects for the times of input events.
    pub stamps: Stamps,
    /// The files the programs' pixels are in.
    pub files: Files,
    /// The surface that holds the pointer, locked or confined, as the
    /// desktop last settled it.
    pub held: Option<Held>,
    /// Where the windows their programs named were.
    pub places: Places,
    /// What a program copied, for another to paste.
    pub clipboard: Clipboard,
    /// The tokens by which programs bring their windows forward.
    pub activation: XdgActivationState,
    /// The programs' text inputs, and the window they are entered for.
    pub text_input: TextInput,
    /// What the desktop's screen reader is told, and asks for.
    pub reader: Reader,
    /// What every program is told of the person's look.
    pub appearance: Appearance,
    /// What every program is told of the machine's power.
    pub power: Power,
    /// The numbers the screens show for a moment.
    pub numbers: Numbers,
    /// What the tests that drive the desktop asked for, and were told.
    #[cfg(feature = "test-input")]
    pub test_input: TestInput,
    /// The programs' session objects, and what is asked through them.
    pub sessions: Sessions,
    /// What actionsd has windowd do for the person's AI clients.
    pub consents: Consents,
    /// What desktopd, which draws the desktop's panels, has windowd do.
    pub desktopd: Desktopd,
    /// What the person's hands are in the middle of that drives its views.
    pub drives: Drives,
    /// The cards the person is asked with (ADR 1048).
    pub cards: Cards,
    /// Whether the person went to a window or another desktop, until the
    /// desktop takes the keyboard off a card for it.
    pub went_elsewhere: bool,
    /// The shortcuts that work from anywhere.
    pub shortcuts: Shortcuts,
    /// The launchers that apps add to the menus.
    pub added_launchers: AddedLaunchers,
    /// What apps may while they run, and the questions for it.
    pub permissions: Permissions,
    /// The Terminals in the apps' windows.
    pub terminals: Terminals,
    /// When the key went down last that goes into what lies in an app's
    /// window, where nothing did and the app was sent it.
    pub pane_key: Option<u64>,
    /// What apps capture.
    pub captures: Captures,
    /// Which shells the Enter the person pressed went to.
    pub typed: Typed,
    /// What finds the window that a process shows itself in.
    pub finder: Finder,
    /// What the person did by no event, as with the screen reader, that led
    /// to an administrator's work already.
    pub led_to_work: Spent,
    /// In which windows they did what may lead to one, and what ended the
    /// leases of the pages in them.
    pub acts: Acts,
    /// Which programs answer windowd.
    pub answers: Answers,
    /// The programs the person ended because they did not answer, until the
    /// session has them ended.
    pub ends: Vec<Stuck>,
    /// The paused programs that the person chose to have go on.
    pub go_ons: Vec<Stuck>,
    /// What changed.
    pub changed: Changed,
    /// The lock lights the keyboards are to show, when they changed.
    pub lights: Option<LedState>,
}

impl Shell {
    /// The protocols windowd speaks, offered on `display`, with a seat
    /// that has a pointer. The keyboard is added once its layout is
    /// known ([`crate::keys`]).
    pub fn new(display: &DisplayHandle) -> Shell {
        let mut seats = SeatState::new();
        let mut seat = seats.new_wl_seat(display, "seat0");
        seat.add_pointer();
        let does = [
            WmCapabilities::WindowMenu,
            WmCapabilities::Maximize,
            WmCapabilities::Minimize,
            WmCapabilities::Fullscreen,
        ];
        Shell {
            compositor: CompositorState::new_v6::<Shell>(display),
            xdg: XdgShellState::new_with_capabilities::<Shell>(display, does),
            shm: ShmState::new::<Shell>(display, Vec::new()),
            seats,
            _outputs: OutputManagerState::new_with_xdg_output::<Shell>(display),
            _decorations: XdgDecorationState::new::<Shell>(display),
            _dialogs: XdgDialogState::new::<Shell>(display),
            foreign: XdgForeignState::new::<Shell>(display),
            _views: ViewporterState::new::<Shell>(display),
            _single_pixels: SinglePixelBufferState::new::<Shell>(display),
            _fractions: FractionalScaleManagerState::new::<Shell>(display),
            _shapes: CursorShapeManagerState::new::<Shell>(display),
            // The times are the monotonic clock's, as the layer's are.
            _presentation: PresentationState::new::<Shell>(display, libc::CLOCK_MONOTONIC as u32),
            _tearing: tearing::offer(display),
            given_keys: GivenKeys::offer(display),
            _constraints: constraints::offer(display),
            _title_bars: titlebar::offer(display),
            _tabs: tabs_protocol::offer(display),
            _session: places::offer(display),
            _accessibility: access::offer(display),
            _reader: reader::offer(display),
            _look: appearance::offer(display),
            _power: power::offer(display),
            _screen_numbers: numbers::offer(display),
            _frame_clocks: frame_clock::offer(display),
            _global_shortcuts: global_shortcuts::offer(display),
            _added_launchers: added_launchers::offer(display),
            _permissions: permissions::offer(display),
            _terminal_panes: terminal_pane::offer(display),
            _capture: capture::offer(display),
            _consent: consent::offer(display),
            _shell: shell_protocol::offer(display),
            _app_actions: consent::wanted::offer(display),
            _find_window: find_window::offer(display),
            #[cfg(feature = "test-input")]
            _test_input: test_input::offer(display),
            appearance: Appearance::new(display),
            power: Power::new(display),
            numbers: Numbers::default(),
            #[cfg(feature = "test-input")]
            test_input: TestInput::new(display),
            reader: Reader::new(display),
            badges: taskbar_protocol::Badges::default(),
            _taskbar: taskbar_protocol::offer(display),
            stamps: Stamps::offer(display),
            files: Files::default(),
            held: None,
            places: Places::default(),
            clipboard: Clipboard::offer(display),
            activation: XdgActivationState::new::<Shell>(display),
            text_input: TextInput::offer(display),
            sessions: Sessions::new(display),
            consents: Consents::new(display),
            desktopd: Desktopd::new(display),
            drives: Drives::default(),
            cards: Cards::new(0),
            went_elsewhere: false,
            shortcuts: Shortcuts::new(display, keys::typing(keymap::DEFAULT)),
            added_launchers: AddedLaunchers::new(display),
            permissions: Permissions::new(display),
            terminals: Terminals::new(display),
            pane_key: None,
            captures: Captures::new(display),
            typed: Typed::new(display),
            finder: Finder::default(),
            led_to_work: Spent::default(),
            acts: Acts::default(),
            display: display.clone(),
            popups: PopupManager::default(),
            grabbed: None,
            suspended: false,
            waiting: Vec::new(),
            active: None,
            worked_in: None,
            keyboard_cover: None,
            seat,
            windows: Windows::default(),
            asked: Vec::new(),
            pointer: CursorImageStatus::default_named(),
            title_bars: TitleBars::default(),
            switcher: Switcher::default(),
            chosen: Vec::new(),
            chose: Vec::new(),
            shook: None,
            answers: Answers::default(),
            ends: Vec::new(),
            go_ons: Vec::new(),
            picture_asked: None,
            changed: Changed::default(),
            lights: None,
        }
    }

    /// Every xdg toplevel that is alive, drawn or not yet.
    pub fn toplevels(&self) -> Vec<ToplevelSurface> {
        self.xdg.toplevel_surfaces().iter().filter(|toplevel| toplevel.alive()).cloned().collect()
    }

    /// The title of the window whose own surface is `surface`: none
    /// while it is not drawn.
    pub fn title_of(&self, surface: &WlSurface) -> String {
        let framed =
            self.windows.of_surface(surface).and_then(|window| self.windows.framed(window));
        framed.map_or_default(|framed| framed.title().to_owned())
    }

    /// Whether a window there is, drawn or not yet, has `key`.
    pub fn has_key(&self, key: &Key) -> bool {
        let drawn = self.windows.by_use().into_iter().map(|framed| &framed.window);
        drawn.chain(&self.waiting).any(|window| places::key_of(window).as_ref() == Some(key))
    }

    /// Where the window `window`, which is known by a key, was before,
    /// and how much of that it is put back to: all of it if a window server
    /// that was started again awaits it (ADR 0848), and its desktop if a
    /// sign-in brings it.
    fn before(&self, window: &Window) -> Option<(places::Place, PutBack)> {
        let key = places::key_of(window)?;
        let back = if self.places.awaits(&key) {
            PutBack::Whole
        } else if self.comes_with_sign_in(window) {
            PutBack::ToDesk
        } else {
            PutBack::ToPlace
        };
        Some((self.places.of(&key)?.clone(), back))
    }

    /// The window whose own surface is `surface`, drawn or not yet.
    pub fn window_with(&self, surface: &WlSurface) -> Option<Window> {
        let waits = |window: &&Window| window.wl_surface().is_some_and(|its| *its == *surface);
        self.windows.of_surface(surface).or_else(|| self.waiting.iter().find(waits)).cloned()
    }

    /// The window that what `surface` shows is in: its own, that which it is a
    /// part of, or the one whose menu or list it is.
    pub fn window_around(&self, surface: &WlSurface) -> Option<Window> {
        let root = root_of(surface);
        let above = self.popups.find_popup(&root);
        let root = above.map_or(Some(root), |popup| find_popup_root_surface(&popup).ok())?;
        self.window_with(&root)
    }

    /// The window `toplevel` is the protocol's object of, drawn or not
    /// yet.
    pub fn window_of_toplevel(&self, toplevel: &XdgToplevel) -> Option<Window> {
        self.window_with(self.xdg.get_toplevel(toplevel)?.wl_surface())
    }

    /// Settles whose the title bar of `window` is: shared with its
    /// program if the program asks and the person's settings let its
    /// application, and windowd's whole otherwise. An elevated
    /// program's is always windowd's whole: what says that the window
    /// is elevated is drawn where no program draws (ADR 0843). So is that
    /// of a frame with a bar of tabs. A
    /// program that has that to hear is told, and asked to draw the
    /// window so: with the bar's rows more or fewer of its own, for the
    /// same frame.
    pub fn settle_bar(&mut self, window: &Window) {
        let Some(toplevel) = window.toplevel().filter(|toplevel| toplevel.alive()) else { return };
        let theme = *self.windows.theme();
        let tone = Tone::of(self.windows.dress());
        let lets = !elevated(window)
            && !self.has_tab_bar(window)
            && self.title_bars.lets(&app_of(toplevel));
        let mut bar = TitleBar::of(window);
        let shared = bar.asked() && lets;
        let wanted = if shared { Bar::Shared } else { Bar::Full };
        if !bar.owes(&theme, wanted, tone) {
            return;
        }
        let grows = match (bar.told(), wanted) {
            (Bar::Full, Bar::Shared) => theme.bar,
            (Bar::Shared, Bar::Full) => -theme.bar,
            _ => 0,
        };
        bar.tell(&self.display, &theme, wanted, tone);
        // The frame of a window whose program chose its size stays too: with
        // the whole bar over the rows it has drawn, the bar's among them, it
        // would reach past its area. One that has drawn nothing yet still
        // has its size to choose.
        let has_drawn_bar = bar.drawn().0 == Bar::Shared;
        let own = (has_drawn_bar && grows < 0).then(|| window.geometry().size);
        let own = own.filter(|size| !size.is_empty());
        toplevel.with_pending_state(|state| {
            state.size = state.size.or(own);
            if let Some(size) = &mut state.size {
                size.h = (size.h + grows).max(1);
            }
        });
        // A window with no configure yet has its first when its
        // program commits, after what it was told here.
        let serial = toplevel.is_initial_configure_sent().then(|| toplevel.send_configure());
        bar.sent(wanted, serial);
        drop(bar);
        self.windows.bar_told(window, grows);
    }

    /// Keeps `window` above the other windows, or not, as the person
    /// asks, and tells a program that hears it. One that is fastened to
    /// another stays with it: that one is kept there.
    pub fn keep_above(&mut self, window: &Window, above: bool) {
        self.keep_frame_above(&self.windows.holder(window), above);
        self.windows.restack();
        self.changed.windows = true;
    }

    /// Every tab of a frame is kept on top, or none is.
    fn keep_frame_above(&self, window: &Window, above: bool) {
        for tab in self.windows.tabs_of(window) {
            TitleBar::of(tab).keep_above(&self.display, above);
        }
    }

    /// The keyboard on the screen lies over `cover` of the desktop, or does
    /// not show. Nothing a program sends comes here.
    #[cfg_attr(not(test), expect(dead_code, reason = "the keyboard on the screen calls it"))]
    pub fn set_keyboard_cover(&mut self, cover: Option<Rectangle<i32, Logical>>) {
        self.keyboard_cover = cover;
        self.windows.set_keyboard(cover);
        self.changed.windows = true;
    }

    /// Tells each window what of it the keyboard on the screen covers. Only
    /// the window the person works in is told of any, and the one in a place
    /// of which that lies, which can name a place further up: what another
    /// hears would tell its program where on the screen it is.
    fn say_covered(&self) {
        let has = self.active.as_ref();
        let pane = has.and_then(|has| self.windows.pane_of(has));
        let holder = pane.and_then(|pane| self.windows.parent(pane));
        let worked_in: Vec<&Window> = has.into_iter().chain(holder).collect();
        for window in self.windows.all() {
            let framed = self.windows.framed(window).filter(|_| worked_in.contains(&window));
            let covered = self.keyboard_cover.zip(framed).and_then(|(cover, framed)| {
                let own = Rectangle::new(framed.geometry_at(), window.geometry().size);
                let over = own.intersection(cover).filter(|over| !over.is_empty())?;
                let from = over.loc - own.loc;
                Some([from.x, from.y, over.size.w, over.size.h])
            });
            TitleBar::of(window).say_covered(&self.display, covered.unwrap_or_default());
        }
    }

    /// Where the title of `window` lies from its corner, if that opens
    /// something and `at` is on it.
    pub fn title_pressed(&self, window: &Window, at: Point<f64, Logical>) -> Option<Rect> {
        let framed = self.windows.framed(window)?;
        let title = framed.title_at().filter(|title| title.to_f64().contains(at))?;
        let from = title.loc - framed.geometry_at();
        Some(Rect::new(from.x, from.y, title.size.w, title.size.h))
    }

    /// Tells the program of `window` that the person pressed its title, if
    /// that opens something and `at` is on it.
    pub fn press_title(&mut self, window: &Window, at: Point<f64, Logical>) {
        let Some(place) = self.title_pressed(window, at) else { return };
        TitleBar::of(window).say_pressed(&self.display, SERIAL_COUNTER.next_serial(), place);
    }

    /// Has every xdg toplevel have the `suspended` state, or not: the
    /// toplevels that are there are configured anew, and those that
    /// come are born with it. A program of version 5 or less of
    /// xdg_toplevel is told nothing of it (Smithay leaves the state out
    /// of its configures).
    ///
    /// This is the one place that says a window is not seen: the screen
    /// session's lock sets it (`Desktop::lock`), and so does whatever
    /// else hides every window from the person.
    pub fn suspend(&mut self, on: bool) {
        self.suspended = on;
        self.end_drag();
        self.panels_locked(on);
        for toplevel in self.xdg.toplevel_surfaces() {
            toplevel.with_pending_state(|state| {
                if on {
                    state.states.set(State::Suspended);
                } else {
                    state.states.unset(State::Suspended);
                }
            });
            // A window with no configure yet has its first when its
            // program commits, with the state it has now.
            if toplevel.is_initial_configure_sent() {
                toplevel.send_pending_configure();
            }
        }
    }

    /// For each xdg toplevel that is there, whether it is told that it
    /// is suspended.
    #[cfg(test)]
    pub fn suspended_toplevels(&self) -> Vec<bool> {
        let told = |toplevel: &ToplevelSurface| {
            toplevel.with_pending_state(|state| state.states.contains(State::Suspended))
                && !toplevel.has_pending_changes()
        };
        self.xdg.toplevel_surfaces().iter().map(told).collect()
    }

    /// Settles whose every window's title bar is: the person's
    /// settings changed.
    pub fn settle_bars(&mut self) {
        let drawn = self.windows.by_use().into_iter().map(|framed| framed.window.clone());
        let all: Vec<Window> = drawn.chain(self.waiting.iter().cloned()).collect();
        for window in &all {
            self.settle_bar(window);
        }
    }

    /// Tells the program of each window whether nobody can see the
    /// window, with the toplevel's suspended state ([`Windows::unseen`]
    /// says when). A program is told when that changes and not
    /// otherwise, and only one that speaks a version of xdg-shell that
    /// has the state: Smithay leaves the state out of what an older
    /// program is sent, but would still send it a configure for the
    /// change.
    pub fn settle_suspended(&mut self, in_front: bool) {
        self.panels_in_front(in_front);
        let unseen = self.windows.unseen(in_front);
        for framed in self.windows.by_use() {
            let Some(toplevel) = framed.window.toplevel().filter(|toplevel| toplevel.alive())
            else {
                continue;
            };
            if toplevel.xdg_toplevel().version() < SUSPENDED_SINCE {
                continue;
            }
            let suspended = unseen.contains(&framed.window);
            let changed = toplevel.with_pending_state(|state| {
                if suspended {
                    state.states.set(State::Suspended)
                } else {
                    state.states.unset(State::Suspended)
                }
            });
            if changed && toplevel.is_initial_configure_sent() {
                toplevel.send_pending_configure();
            }
        }
    }

    /// Tells the program of `window` that the window will likely be
    /// shown soon ([`frame_clock::about_to_show`]). Returns whether it
    /// did.
    pub fn hint_show(&self, window: &Window) -> bool {
        frame_clock::about_to_show(&self.display, window)
    }

    /// Tells the program of `window` that the show it was hinted of
    /// will not come ([`frame_clock::show_canceled`]).
    pub fn cancel_show(&self, window: &Window) {
        frame_clock::show_canceled(&self.display, window);
    }

    /// The window whose surface, or whose surface's ancestor, `surface`
    /// is, among those a program has drawn.
    fn window_of(&self, surface: &WlSurface) -> Option<Window> {
        self.windows.of_surface(&root_of(surface)).cloned()
    }

    /// The window of `toplevel`, if its program has drawn it.
    fn window(&self, toplevel: &ToplevelSurface) -> Option<Window> {
        self.windows.of_surface(toplevel.wl_surface()).cloned()
    }

    /// Where the pointer is.
    pub fn pointer_at(&self) -> Point<f64, Logical> {
        self.seat.get_pointer().map_or_default(|pointer| pointer.current_location())
    }

    /// The screen the person is on: the one with the window they work in, or
    /// with the pointer.
    pub fn present_screen(&self) -> Option<&Output> {
        let windows = &self.windows;
        let works_on = self.active().and_then(|window| windows.main_screen(window));
        let pointed = || windows.space.output_under(self.pointer_at()).next();
        works_on.or_else(pointed).or_else(|| windows.space.outputs().next())
    }

    /// The window the person works in.
    pub fn active(&self) -> Option<&Window> {
        self.active.as_ref()
    }

    /// Gives the keyboard to `window`, in front of the others, or to no
    /// window. A window that is minimized shows again. A window that
    /// has a modal dialog attached gives it to the dialog, which comes
    /// forward with it.
    pub fn focus(&mut self, window: Option<&Window>) {
        self.leave_panels(window.is_some());
        self.work_in(window);
    }

    /// The program of `surface` is told of a move of the pointer over it, and
    /// asked now and then whether it hears that.
    pub fn moved_over(&mut self, surface: &WlSurface) {
        if !self.answers.moved(surface) {
            return;
        }
        let program = surface.client().map(|client| client.id());
        let its = |top: &ToplevelSurface| top.wl_surface().client().map(|its| its.id()) == program;
        if let Some(toplevel) = self.toplevels().into_iter().find(its) {
            self.answers.ask(&toplevel);
        }
    }

    /// Has `window` be the one the person works in, as [`Shell::focus`]
    /// does, but leaves the keyboard with a panel of the desktop's that
    /// has it: `window` has it once the panel does no more.
    pub fn work_in(&mut self, window: Option<&Window>) {
        // The frame it is a tab of shows it, and not another in its place.
        if let Some(window) = window {
            self.turn_to_tab(window);
        }
        let keys = window.map(|window| self.windows.keys_for(window));
        let window = keys.as_ref();
        let panel = self.panel_with_keys().cloned();
        match &panel {
            Some(panel) => self.end_popups_but(Some(panel)),
            None => self.end_popups(window),
        }
        if let Some(window) = window {
            taskbar_protocol::seen(window);
            self.windows.unminimize(window);
            self.windows.used(window);
            if let Some(toplevel) = window.toplevel() {
                self.answers.ask(toplevel);
            }
        }
        // Each window is told here whether it is the one the person
        // works in, and only when that changed.
        for other in self.windows.by_use() {
            let Some(toplevel) = other.window.toplevel() else { continue };
            if other.window.set_activated(window == Some(&other.window)) {
                toplevel.send_pending_configure();
            }
        }
        let surface = window.and_then(|window| window.wl_surface().map(Cow::into_owned));
        if let Some(keyboard) = self.seat.get_keyboard().filter(|_| panel.is_none()) {
            keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
        self.active = window.cloned();
        self.worked_in = None;
        self.changed.windows = true;
    }

    /// The popups that have the keyboard and the pointer are done,
    /// unless they are of `keep`: the keyboard is to go elsewhere, or a
    /// key of windowd's was pressed.
    pub fn end_popups(&mut self, keep: Option<&Window>) {
        let keep = keep.and_then(|window| window.wl_surface().map(Cow::into_owned));
        self.end_popups_but(keep.as_ref());
    }

    /// As [`Shell::end_popups`], unless they are of `root`, the surface of
    /// a panel.
    pub fn end_popups_of(&mut self, root: &WlSurface) {
        if self.grabbed.as_ref().is_some_and(|(of, _)| of == root) {
            self.end_popups_but(None);
        }
    }

    /// Whether a popup that the person opened, as a menu, waits for them.
    pub fn has_popups(&self) -> bool {
        self.grabbed.as_ref().is_some_and(|(_, grab)| !grab.has_ended())
    }

    /// As [`Shell::end_popups`], where `keep` is the surface of a window
    /// or of a panel.
    pub fn end_popups_but(&mut self, keep: Option<&WlSurface>) {
        let Some((root, mut grab)) = self.grabbed.take() else { return };
        if grab.has_ended() {
            return;
        }
        if keep == Some(&root) {
            self.grabbed = Some((root, grab));
            return;
        }
        grab.ungrab(PopupUngrabStrategy::All);
        let (serial, before) = (grab.serial(), grab.previous_serial());
        let next = SERIAL_COUNTER.next_serial();
        if let Some(pointer) = self.seat.get_pointer()
            && (pointer.has_grab(serial) || before.is_some_and(|before| pointer.has_grab(before)))
        {
            // The pointer's grab takes the keyboard's with it, and the
            // keyboard is the popups' window's again.
            pointer.unset_grab(self, next, now_ms());
        }
        if let Some(keyboard) = self.seat.get_keyboard()
            && self.holds_keyboard(&grab)
        {
            keyboard.unset_grab(self);
            let to = self.after_popups_of(root);
            keyboard.set_focus(self, to, next);
        }
    }

    /// Whether the keyboard goes by `grab`, a grab of popups.
    fn holds_keyboard(&self, grab: &PopupGrab<Shell>) -> bool {
        self.seat.get_keyboard().is_some_and(|keyboard| {
            keyboard.has_grab(grab.serial())
                || grab.previous_serial().is_some_and(|before| keyboard.has_grab(before))
        })
    }

    /// The keyboard goes from the popups that their program destroyed to the
    /// one that is under them, or once there is none, to whom it is for after
    /// them.
    fn settle_popups(&mut self) {
        self.popups.cleanup();
        let Some((root, grab)) = self.grabbed.take() else { return };
        let had_keys = self.holds_keyboard(&grab);
        if grab.has_ended() {
            self.popups_ended(root, had_keys);
            return;
        }
        let top = grab.current_grab().filter(|_| had_keys);
        self.grabbed = Some((root, grab));
        if let Some(keyboard) = self.seat.get_keyboard()
            && top.is_some()
            && keyboard.current_focus() != top
        {
            keyboard.set_focus(self, top, SERIAL_COUNTER.next_serial());
        }
    }

    /// The popups of `windows` are done: the windows go where nothing
    /// reaches them.
    pub fn close_popups(&mut self, windows: &[Window]) {
        let roots = windows.iter().filter_map(|window| window.wl_surface().map(Cow::into_owned));
        for root in roots {
            self.end_popups_of(&root);
            let popups: Vec<PopupKind> =
                PopupManager::popups_for_surface(&root).map(|(popup, _)| popup).collect();
            for popup in &popups {
                // A window that is gone has none any more.
                let _ = PopupManager::dismiss_popup(&root, popup);
            }
        }
    }

    /// Gives the keyboard to the window in front, if the window that
    /// had it is off the screens.
    pub fn pass_on(&mut self) {
        if let Some(had) = self.active.clone().filter(|had| !self.windows.showing(had)) {
            let next = self.next_after(&had);
            self.work_in(next.as_ref());
        }
        self.changed.windows = true;
    }

    /// The window that has the keyboard after `went`. Where an app has one in
    /// a place of its window, the person goes on in the one of the two that
    /// they worked in last; but what goes by the app's own doing does not lead
    /// what they type for it into the place.
    fn next_after(&self, went: &Window) -> Option<Window> {
        let next = self.windows.next_for_keys()?;
        let is_its_own = went
            .wl_surface()
            .zip(next.wl_surface())
            .is_none_or(|(went, next)| are_of_one_app(&went, &next));
        Some(if is_its_own { next } else { self.windows.comes_back_to(&next) })
    }

    /// Gives the keyboard to the modal dialog attached to the window
    /// that has it, if one is now.
    fn keys_to_dialog(&mut self) {
        let Some(active) = self.active.clone() else { return };
        if self.windows.keys_for(&active) != active {
            self.work_in(Some(&active));
        }
    }

    /// What lies in places of other windows lies where their apps named, if
    /// `let_go`: while a button is down in one it stays where it is. A window
    /// whose place is too small to show it loses the keyboard, and no window
    /// has it until the person goes to one: the app whose place it is made it
    /// small, and is not to hear what they go on typing.
    pub fn settle_panes(&mut self, let_go: bool) {
        if let_go {
            self.windows.let_panes_go();
        }
        let active = self.active.clone();
        if let Some(active) = active.filter(|active| self.windows.is_put_away(active)) {
            self.work_in(None);
            self.worked_in = Some(active);
        }
    }

    /// Whether the person worked in `window`, which lies in a place, or in a
    /// dialog of it, as it went off the screen, and in no window since.
    pub fn worked_last_in(&self, window: &Window) -> bool {
        let pane = self.worked_in.as_ref().and_then(|last| self.windows.pane_of(last));
        self.active.is_none() && pane == Some(window)
    }

    /// Whether the keyboard can go between the window the person works in and
    /// what lies in a place of it.
    pub fn can_cross_pane(&self) -> bool {
        let Some(active) = self.active() else { return false };
        self.windows.pane_of(active).or_else(|| self.windows.pane_in(active)).is_some()
    }

    /// Takes the keyboard from the window the person works in to what lies in
    /// a place of it, or from there back. On the way back that goes off the
    /// screen if it `closes`.
    pub fn cross_pane(&mut self, closes: bool) {
        let Some(active) = self.active().cloned() else { return };
        let to = match self.windows.pane_of(&active).cloned() {
            Some(pane) if closes => return self.close_frame(&pane),
            Some(pane) => self.windows.parent(&pane).cloned(),
            None => self.windows.pane_in(&active).cloned(),
        };
        if let Some(to) = to {
            self.focus(Some(&to));
            self.went_to(&to);
        }
    }

    /// Whether the person works in a place of a window of the app of
    /// `surface`, which is then not to take the keyboard from there.
    pub fn works_in_pane_of(&self, surface: &WlSurface) -> bool {
        self.active.as_ref().is_some_and(|active| self.windows.works_in_pane_of(active, surface))
    }

    /// Where `popup`, which its positioner places as `positioner` has
    /// it, goes: as the positioner asks, flipped, slid or resized as
    /// it lets, to lie in the work area of the screen most of its window
    /// is on, or of its panel's. The place is from its parent's corner, as the
    /// program reckons it. A popup of a window that has not shown yet goes as
    /// asked. One of the window the person works in is clear of the keyboard on
    /// the screen; that of another would tell its program where the keyboard
    /// is.
    fn place_popup(
        &self,
        popup: &PopupSurface,
        positioner: &PositionerState,
    ) -> Rectangle<i32, Logical> {
        let popup = PopupKind::Xdg(popup.clone());
        let held = find_popup_root_surface(&popup).ok().and_then(|root| {
            if let Some(room) = self.room_of_panel(&root) {
                return Some(room);
            }
            let window = self.windows.of_surface(&root)?;
            let screen = self.windows.main_screen(window)?;
            let on = (screen.name(), self.windows.space.output_geometry(screen)?);
            let framed = self.windows.framed(window)?;
            // One of a full-screen window may lie over the panels, as
            // its window does.
            let full = framed.fills() == Fills::Screen;
            let mut area = if full { on.1 } else { self.windows.work_of(&on) };
            if self.active.as_ref() == Some(window) {
                area = self.windows.clear_of_keyboard(area);
            }
            let at = framed.geometry_at() + get_popup_toplevel_coords(&popup);
            area = self.windows.clear_of_panes(window, area, at + positioner.anchor_rect.loc);
            Some((framed.geometry_at(), area))
        });
        let Some((corner, mut area)) = held else { return positioner.get_geometry() };
        area.loc -= corner + get_popup_toplevel_coords(&popup);
        positioner.get_unconstrained_geometry(area)
    }

    /// The window `toplevel` is a dialog of: the one its program named
    /// its parent, or that one's parent if it has not shown or went,
    /// and so on.
    fn parent_of(&self, toplevel: &ToplevelSurface) -> Option<Window> {
        let mut parent = toplevel.parent();
        while let Some(surface) = parent {
            if let Some(window) = self.windows.of_surface(&surface) {
                return Some(window.clone());
            }
            if !surface.is_alive() {
                return None;
            }
            parent = with_states(&surface, |states| {
                let role = states.data_map.get::<XdgToplevelSurfaceData>()?;
                role.lock().ok()?.parent.clone()
            });
        }
        None
    }

    /// Changes the desktops of the screen the pointer is on as
    /// `change` says, with the window the person works in for `along`
    /// (ADR 0726).
    pub fn desk(&mut self, change: Desk, along: bool) {
        let Some(screen) = self.windows.screen_name_at(self.pointer_at()) else { return };
        let along = self.active.clone().filter(|_| along);
        self.change_desks(&screen, change, along.as_ref());
    }

    /// Changes the desktops of the screen named `screen` as `change` says,
    /// with the window `along` ([`Windows::desk`]). Where another shows
    /// then, the window last used there has the keyboard. If there is none,
    /// the window that had the keyboard keeps it if it still shows, on
    /// another screen.
    pub fn change_desks(&mut self, screen: &str, change: Desk, along: Option<&Window>) {
        if self.turn_desks(screen, change, along) {
            self.went_elsewhere = true;
            let last = self.windows.last_used_on(screen);
            let still = self.active.clone().filter(|window| self.windows.showing(window));
            self.focus(last.or(still).as_ref());
        }
    }

    /// Has the desktop at `desk` of the screen named `screen` show, if the
    /// screen has it. The keyboard stays where it is.
    pub fn show_desk(&mut self, screen: &str, desk: usize) {
        self.turn_desks(screen, Desk::Show(desk), None);
    }

    /// Changes the desktops of the screen named `screen` as
    /// [`Shell::change_desks`] does, and leaves the keyboard where it is.
    /// Returns whether another one shows there.
    ///
    /// Every other screen then goes to the same place in its own row, or to
    /// its last if it has fewer, where the person has them go together
    /// (windowd.json(5), `windows.desktops_together`). Whatever has another
    /// desktop show comes through here, so that none goes alone.
    fn turn_desks(&mut self, screen: &str, change: Desk, along: Option<&Window>) -> bool {
        let turned = self.turn_one(screen, change, along);
        if turned && self.windows.together {
            let place = self.windows.desks().row(screen).shown();
            for (other, _) in self.windows.screens() {
                if other != screen {
                    let nearest = self.windows.desks().row(&other).nearest(place);
                    self.turn_one(&other, Desk::Show(nearest), None);
                }
            }
        }
        turned
    }

    /// Changes the desktops of the one screen `screen`. Returns whether
    /// another shows there.
    fn turn_one(&mut self, screen: &str, change: Desk, along: Option<&Window>) -> bool {
        let count = self.windows.desks().row(screen).count();
        let Some((moved, turned)) = self.windows.desk(screen, change, along) else { return false };
        self.desktopd.wallpapers.desks_moved(screen, count, moved);
        self.changed.windows = true;
        turned
    }

    /// Takes `window` off the screens, with its dialogs: an attached
    /// dialog, with its window. If one had the keyboard, the window
    /// then in front has it.
    pub fn minimize(&mut self, window: &Window) {
        self.windows.minimize(window);
        self.pass_on();
    }

    /// A program drew `surface` for the first time, if it is a window
    /// that waits: the window shows.
    fn show(&mut self, surface: &WlSurface) {
        let waits = |window: &Window| window.wl_surface().is_some_and(|its| *its == *surface);
        let Some(at) = self.waiting.iter().position(waits) else { return };
        let Some(toplevel) = self.waiting[at].toplevel().cloned() else { return };
        if !toplevel.is_initial_configure_sent() {
            // The program draws its first frame for the screen the
            // window shows on: the one it was on, for a window that is
            // known again, as large and of the shape it was.
            let window = self.waiting[at].clone();
            self.settle_bar(&window);
            let bar = TitleBar::of(&window).told();
            let pointer = self.pointer_at();
            let before = self.before(&window);
            let place = before.as_ref().map(|(place, _)| place);
            let as_tab = self.ask_as_tab(&window, &toplevel, place, bar);
            let on = match (as_tab, before) {
                (Some(on), _) => on,
                (None, Some((place, back))) => {
                    let known = Known { place: &place, back };
                    let has_parent = self.parent_of(&toplevel).is_some();
                    let shape = Windows::shape_of(&self.waiting[at], has_parent);
                    self.windows.ask_as_before(&toplevel, known, pointer, shape, bar)
                }
                (None, None) => {
                    let room = self.windows.room(pointer, bar);
                    toplevel.with_pending_state(|state| state.bounds = Some(room));
                    pointer
                }
            };
            self.windows.tell_at(surface, on);
            toplevel.send_configure();
            if let Some(launcher) = self.belongs(surface).launcher() {
                self.windows.expect_icon(&launcher, on);
            }
            return;
        }
        self.waiting[at].on_commit();
        let size = self.waiting[at].geometry().size;
        if size.w == 0 || size.h == 0 {
            // No buffer yet: the program answered the configure alone.
            return;
        }
        let window = self.waiting.remove(at);
        let before = self.before(&window);
        let known = before.as_ref().map(|(place, back)| Known { place, back: *back });
        let parent = self.parent_of(&toplevel);
        if let Some(Known { place, .. }) = known {
            if place.above {
                TitleBar::of(&window).keep_above(&self.display, true);
            }
            if place.everywhere {
                Windows::begins_everywhere(&window);
            }
        }
        self.windows.show(window.clone(), self.pointer_at(), known, parent);
        if let Some(goes_in) = self.terminal_shows(&window) {
            if goes_in {
                self.focus(Some(&window));
                self.went_to(&window);
            } else {
                self.keep_in_front();
            }
            self.changed.windows = true;
            return;
        }
        let in_front = self.show_as_tab(&window, known).unwrap_or(true);
        // A window that is put back where the person is not, or
        // minimized, leaves the keyboard where it is, and so does one
        // that is kept above while the person works in another. One that no
        // input of theirs asked for shows behind theirs, and so does the
        // first of a program that is not to come up, unless the person asked
        // for it since. While a card has the keyboard every other does: the
        // window that had it has it back.
        let asked = self.first_shows(&window);
        let behind = match (self.waits_there(&window), asked) {
            _ if self.works_in_pane_of(surface) => true,
            _ if self.cards.takes_keys() && self.active.is_some() => true,
            (Some(waits), _) => waits,
            (None, Some(asked)) => asked == Forward::Behind,
            (None, None) => self.is_of_quiet(&window) && !self.windows.is_of_used(&window),
        };
        if behind {
            self.keep_in_front();
        } else if in_front
            && self.windows.frame_shows(&window)
            && self.windows.takes_keys_as_it_shows(&window, self.active.as_ref())
        {
            self.works_in_or_after_a_menu(&window, asked == Some(Forward::Chosen));
        }
        self.changed.windows = true;
    }

    /// The window of `toplevel`, if `serial` is that of a button's press
    /// its program was told of and the button is still down, with the
    /// button's Linux code. The pointer is the program's no longer.
    fn pressed_on(&mut self, toplevel: &ToplevelSurface, serial: Serial) -> Option<(Window, u16)> {
        let pointer = self.seat.get_pointer()?;
        if !pointer.has_grab(serial) {
            return None;
        }
        let start = pointer.grab_start_data()?;
        let (pressed, _) = start.focus?;
        if !pressed.id().same_client_as(&toplevel.wl_surface().id()) {
            return None;
        }
        let window = self.window(toplevel)?;
        // The desktop tells the program next that the pointer left.
        pointer.unset_grab(self, serial, now_ms());
        Some((window, start.button as u16))
    }

    /// Tidies what the programs' requests left: windows and popups that
    /// went.
    pub fn refresh(&mut self) {
        self.go_to_dropped();
        self.windows.refresh();
        self.refresh_panels();
        self.settle_popups();
        self.say_covered();
        if self.active.as_ref().is_some_and(|active| self.windows.framed(active).is_none()) {
            self.active = None;
        }
        let gone =
            matches!(&self.pointer, CursorImageStatus::Surface(surface) if !surface.is_alive());
        if gone {
            self.pointer = CursorImageStatus::default_named();
            self.changed.pointer = true;
        }
        // Smithay says when a surface gets the keyboard
        // (`focus_changed`) and not when none has it any more.
        let with = self.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        self.clipboard.keyboard_with(with.as_ref().and_then(Resource::client).as_ref());
        self.text_input.focus_changed(with.as_ref());
        self.given_keys.keyboard_with(&self.seat, with.as_ref());
    }

    /// Whether `surface` is the picture the pointer shows.
    fn is_pointer(&self, surface: &WlSurface) -> bool {
        matches!(&self.pointer, CursorImageStatus::Surface(shown) if shown == surface)
    }

    /// The surfaces that are drawn at the pointer: its own picture, where a
    /// program gave it, and what is dragged.
    fn at_the_pointer(&self) -> impl Iterator<Item = &WlSurface> {
        let own = match &self.pointer {
            CursorImageStatus::Surface(surface) => Some(surface),
            _ => None,
        };
        own.into_iter().chain(self.clipboard.drag_picture().map(|(surface, _)| surface))
    }

    /// The windows that show on `screen`, each once: on the first of
    /// the screens it is on, or for one that only a view of the desktop's
    /// shows, on its own. So is a tab that has yet to draw itself as its
    /// frame is by now, though it does not show.
    fn windows_on<'a>(&'a self, screen: &'a Output) -> impl Iterator<Item = &'a Window> {
        let space = &self.windows.space;
        let first = move |window: &&Window| {
            space.outputs_for_element(window).first().is_some_and(|its| its == screen)
        };
        let viewed = self.windows.opened().iter().filter(move |framed| {
            framed.screen() == screen.name()
                && space.element_location(&framed.window).is_none()
                && (self.windows.in_a_view(framed) || framed.catches_up())
        });
        space.elements().filter(first).chain(viewed.map(|framed| &framed.window))
    }

    /// Whether a program with a window on `screen` waits to hear that a
    /// frame was shown, or when. windowd itself does while windows move: a
    /// frame that moves none by a whole pixel is followed by the next at the
    /// next beat, and not at once.
    pub fn owes_frame(&self, screen: &Output) -> bool {
        let panels = self.desktopd.surfaces.owe_frame(screen);
        let mut owed = false;
        let mut look = |_: &WlSurface, states: &SurfaceData| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            owed |= !attributes.current().frame_callbacks.is_empty();
            let mut asked = states.cached_state.get::<PresentationFeedbackCachedState>();
            owed |= !asked.current().callbacks.is_empty();
        };
        if let Some((picture, _)) = self.clipboard.drag_picture() {
            with_surfaces_surface_tree(picture, &mut look);
        }
        self.windows_on(screen).for_each(|window| window.with_surfaces(&mut look));
        panels || self.windows.views.go_on() || owed
    }

    /// Takes what the programs asked to be told of when the frame that
    /// is handed over for `screen` shows: of every surface of the
    /// windows on it and of the pointer's, or of `only` alone while
    /// that surface is all the screen shows.
    pub fn feedback(
        &self,
        screen: &Output,
        only: Option<&WlSurface>,
    ) -> Vec<PresentationFeedbackCallback> {
        let mut taken = Vec::new();
        let mut take = |_: &WlSurface, states: &SurfaceData| {
            let mut asked = states.cached_state.get::<PresentationFeedbackCachedState>();
            taken.append(&mut asked.current().callbacks);
        };
        if let Some(only) = only {
            with_surfaces_surface_tree(only, &mut take);
            return taken;
        }
        for window in self.windows_on(screen) {
            window.with_surfaces(&mut take);
        }
        self.desktopd.surfaces.with_surfaces(screen, &mut take);
        for surface in self.at_the_pointer() {
            with_surfaces_surface_tree(surface, &mut take);
        }
        taken
    }

    /// A frame showed on `screen` at `time` on the monotonic clock: the
    /// programs with a window on it, and the one whose surface the
    /// pointer shows, are told, and draw their next.
    pub fn frame_shown(&self, screen: &Output, time: Duration) {
        for window in self.windows_on(screen) {
            window.send_frame(screen, time, None, |_, _| Some(screen.clone()));
        }
        self.desktopd.surfaces.frame_shown(screen, time);
        for surface in self.at_the_pointer() {
            send_frames_surface_tree(surface, screen, time, None, |_, _| Some(screen.clone()));
        }
    }
}

/// The time now as the protocols carry it: the monotonic clock's, in
/// milliseconds, the low 32 bits.
fn now_ms() -> u32 {
    (monotonic_ns() / 1_000_000) as u32
}

/// The surface at the top of `surface`'s tree: a window's own, for one
/// of its subsurfaces.
pub fn root_of(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

/// The name of the application `toplevel` is a window of: its bundle's
/// ID for an app's, which no program chooses (ADR 0841), and otherwise
/// the name its program gave, or none.
pub fn app_of(toplevel: &ToplevelSurface) -> String {
    if let Some(Kind::App(app)) = clients::kind_of(toplevel.wl_surface()) {
        return app.id.clone();
    }
    with_states(toplevel.wl_surface(), |states| {
        let role = states.data_map.get::<XdgToplevelSurfaceData>();
        role.and_then(|role| role.lock().ok()?.app_id.clone()).unwrap_or_default()
    })
}

/// The edge of a frame a program names with `edges`.
fn edge_of(edges: ResizeEdge) -> Option<Edge> {
    Some(match edges {
        ResizeEdge::Top => Edge::Top,
        ResizeEdge::Bottom => Edge::Bottom,
        ResizeEdge::Left => Edge::Left,
        ResizeEdge::Right => Edge::Right,
        ResizeEdge::TopLeft => Edge::TopLeft,
        ResizeEdge::TopRight => Edge::TopRight,
        ResizeEdge::BottomLeft => Edge::BottomLeft,
        ResizeEdge::BottomRight => Edge::BottomRight,
        _ => return None,
    })
}

/// The first surface of the tree of `surface` that says it is larger than
/// one can be, if any does.
fn vast_one_of(surface: &WlSurface) -> Option<WlSurface> {
    let mut vast = None;
    with_surfaces_surface_tree(surface, |surface, states| {
        let state = states.data_map.get::<RendererSurfaceStateUserData>();
        let size = state.and_then(|state| state.lock().ok()?.surface_size());
        if size.is_some_and(|size| size.w.max(size.h) > SURFACE_MOST) {
            vast.get_or_insert_with(|| surface.clone());
        }
    });
    vast
}

impl CompositorHandler for Shell {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // Every client is one windowd took in itself, with its state.
        &Peer::of(client).compositor
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Shell>(surface);
        if is_sync_subsurface(surface) {
            // It shows with its parent's next commit.
            return;
        }
        if let Some(vast) = vast_one_of(surface) {
            let said = format!("a surface is more than {SURFACE_MOST} points wide or high");
            vast.post_error(wl_surface::Error::InvalidSize, said);
            return;
        }
        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
        {
            let positioner = popup.with_pending_state(|state| state.positioner);
            let placed = self.place_popup(&popup, &positioner);
            popup.with_pending_state(|state| state.geometry = placed);
            match find_popup_root_surface(&PopupKind::Xdg(popup.clone())) {
                Ok(root) if self.tell_of_panel(surface, &root) => {}
                _ => self.windows.tell_at(surface, self.pointer_at()),
            }
            // A popup that was destroyed meanwhile has nobody to
            // configure.
            let _ = popup.send_configure();
        }
        let mut applied = None;
        if let Some(window) = self.window_with(surface)
            && let Some(toplevel) = window.toplevel()
        {
            let said = TitleBar::of(&window).committed(&self.display, answered(toplevel));
            applied = Some((window.clone(), said));
        }
        if let Some(window) = self.window_of(surface) {
            window.on_commit();
            self.windows.committed(&window);
            if let Some(own) = window.wl_surface() {
                self.captures.committed(&own.id());
            }
        }
        self.show(surface);
        self.terminal_places_named(surface);
        self.panel_committed(surface);
        if let Some((window, applied)) = applied {
            if applied.aspect {
                self.windows.reshape(&window);
            }
            if applied.above {
                let above = TitleBar::of(&window).above();
                self.keep_frame_above(&window, above);
                self.windows.restack();
            }
        }
        self.clipboard.picture_drawn(surface);
        self.changed.pointer |= self.is_pointer(surface);
        self.changed.windows = true;
    }
}

impl BufferHandler for Shell {
    fn buffer_destroyed(&mut self, buffer: &WlBuffer) {
        self.files.forget(buffer);
    }
}

impl ShmHandler for Shell {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl XdgShellHandler for Shell {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg
    }

    fn client_pong(&mut self, client: ShellClient) {
        self.answers.answered(&client);
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        if self.suspended {
            surface.with_pending_state(|state| {
                state.states.set(State::Suspended);
            });
        }
        self.waiting.push(Window::new_wayland_window(surface));
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let is = |window: &Window| window.toplevel().is_some_and(|its| *its == surface);
        self.waiting.retain(|window| !is(window));
        taskbar_protocol::window_gone(self, &surface);
        let Some(window) = self.window(&surface) else { return };
        // The window it was a dialog of has the keyboard again, if it
        // had it.
        // Else the tab that shows in its place has.
        let parent = self.windows.parent(&window).cloned();
        let parent = parent.or_else(|| self.next_tab(&window));
        // One that ends in a place of an app's may do so as the person types:
        // no window has the keyboard until they go to one.
        let in_pane = self.windows.in_pane(&window);
        self.windows.gone(&window);
        self.worked_in.take_if(|last| *last == window);
        if self.active.as_ref() == Some(&window) {
            self.active = None;
            let to = parent.filter(|parent| self.windows.showing(parent));
            let to = to.or_else(|| self.next_after(&window)).filter(|_| !in_pane);
            self.work_in(to.as_ref());
        }
        self.changed.windows = true;
    }

    fn parent_changed(&mut self, surface: ToplevelSurface) {
        let Some(window) = self.window(&surface) else { return };
        let parent = self.parent_of(&surface);
        self.windows.set_parent(&window, parent);
        self.keys_to_dialog();
        self.changed.windows = true;
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.desktopd.owners_changed();
        if let Some(window) = self.window_with(surface.wl_surface()) {
            self.settle_bar(&window);
            // It may go no longer with the tabs of its frame.
            self.changed.windows = true;
        }
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window(&surface) {
            self.windows.retitled(&window);
            self.changed.windows = true;
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: WlSeat, serial: Serial) {
        if let Some((window, code)) = self.pressed_on(&surface, serial) {
            self.asked.push(Asked::Move(window, code));
        }
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _seat: WlSeat,
        serial: Serial,
        edges: ResizeEdge,
    ) {
        let Some(edge) = edge_of(edges) else { return };
        if let Some((window, code)) = self.pressed_on(&surface, serial) {
            self.asked.push(Asked::Resize(window, edge, code));
        }
    }

    fn show_window_menu(
        &mut self,
        surface: ToplevelSurface,
        _seat: WlSeat,
        serial: Serial,
        location: Point<i32, Logical>,
    ) {
        // A program may ask with a key's serial as well. With that of
        // a button that is still down, the pointer is the program's no
        // longer.
        let _ = self.pressed_on(&surface, serial);
        let Some(window) = self.window(&surface) else { return };
        let Some(framed) = self.windows.framed(&window) else { return };
        let at = framed.geometry_at() + location;
        self.asked.push(Asked::Menu(window, at));
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        match self.window(&surface) {
            // A window that is fastened to another is not maximized, and that
            // one is not for its program to maximize.
            Some(window) if self.windows.fastened(&window) => {}
            Some(window) => self.windows.maximize(&window),
            // A window that has not shown yet shows maximized.
            None => {
                let bar = self.window_with(surface.wl_surface());
                let bar = bar.map_or(Bar::Full, |window| TitleBar::of(&window).told());
                let size = self.windows.filling(self.pointer_at(), bar);
                surface.with_pending_state(|state| {
                    state.states.set(State::Maximized);
                    state.size = Some(size);
                });
            }
        }
        // The protocol has the program wait for an answer, whether or
        // not anything changed.
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        match self.window(&surface) {
            Some(window) if self.windows.fastened(&window) => {}
            Some(window) => self.windows.unmaximize(&window),
            None => surface.with_pending_state(|state| {
                state.states.unset(State::Maximized);
                state.size = None;
            }),
        }
        if surface.is_initial_configure_sent() {
            surface.send_pending_configure();
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        let named = output.as_ref().and_then(Output::from_resource).map(|screen| screen.name());
        match self.window(&surface) {
            Some(window) if self.windows.fastened(&window) => {}
            Some(window) => self.windows.full(&window, named.as_deref()),
            // A window that has not shown yet shows full screen, on the
            // screen its program named or the one the pointer is on.
            None => {
                let screens = self.windows.screens();
                let on = named.as_ref().and_then(|name| {
                    screens.iter().find(|(screen, _)| screen == name).map(|(_, area)| *area)
                });
                let size = on.unwrap_or_else(|| self.windows.screen_at(self.pointer_at())).size;
                if let Some(window) = self.window_with(surface.wl_surface()) {
                    Windows::full_when_shown(&window, named);
                }
                surface.with_pending_state(|state| {
                    state.states.set(State::Fullscreen);
                    state.size = Some(size);
                });
            }
        }
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
        self.changed.windows = true;
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        match self.window(&surface) {
            Some(window) => self.windows.unfull(&window),
            None => surface.with_pending_state(|state| {
                state.states.unset(State::Fullscreen);
                if !state.states.contains(State::Maximized) {
                    state.size = None;
                }
            }),
        }
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
        self.changed.windows = true;
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        // The window that another lies in a place of is not for that one's
        // program to put away, nor for its own while the person types there:
        // the keys would go to the next window.
        if let Some(window) = self.window(&surface)
            && !self.windows.in_pane(&window)
            && !self.works_in_pane_of(surface.wl_surface())
        {
            self.minimize(&window);
        }
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        // A popup whose parent is gone already is tracked by nothing,
        // and shows nowhere.
        let _ = self.popups.track_popup(PopupKind::Xdg(surface));
    }

    fn popup_destroyed(&mut self, _surface: PopupSurface) {
        // What it was drawn over shows, whether or not its program takes
        // its buffer away first.
        self.changed.windows = true;
        // At once, and not as the desktop settles: a program that asks for a
        // round trip next takes what it hears before the answer for all that
        // is said of its keyboard.
        self.settle_popups();
    }

    fn grab(&mut self, surface: PopupSurface, _seat: WlSeat, serial: Serial) {
        let popup = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&popup) else { return };
        let seat = self.seat.clone();
        let Ok(mut grab) = self.popups.grab_popup(root.clone(), popup, &seat, serial) else {
            return;
        };
        // The keyboard and the pointer are the popup's unless another
        // has them that is not a popup under this one, or the person does not
        // type to its own program: a popup opens in answer to something they
        // did there, or on one of the desktop's panels. A popup that may not
        // have them is told it is done.
        let has = seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        let is_its_own = has.is_some_and(|has| has.id().same_client_as(&root.id()));
        if !is_its_own && self.room_of_panel(&root).is_none() {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        let before = grab.previous_serial().unwrap_or(serial);
        // One that the same press opened over another, as the menu beside a
        // line that the pointer rests on, goes by that one's grab, which has
        // both. Another in its place would take the keyboard from them, as a
        // pointer's grab does when it ends.
        let goes_on = self.grabbed.as_ref().is_some_and(|(of, under)| {
            *of == root && under.serial() == serial && !under.has_ended()
        });
        if let Some(keyboard) = seat.get_keyboard() {
            let under = keyboard.has_grab(serial) || keyboard.has_grab(before);
            if keyboard.is_grabbed() && !under {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            keyboard.set_focus(self, grab.current_grab(), serial);
            if !(goes_on && keyboard.has_grab(serial)) {
                keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
            }
        }
        if let Some(pointer) = seat.get_pointer() {
            let under = pointer.has_grab(serial) || pointer.has_grab(before);
            if pointer.is_grabbed() && !under {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            if !(goes_on && pointer.has_grab(serial)) {
                pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
            }
        }
        self.grabbed = Some((root, grab));
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        let placed = self.place_popup(&surface, &positioner);
        surface.with_pending_state(|state| {
            state.geometry = placed;
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
    }
}

impl XdgDialogHandler for Shell {
    fn modal_changed(&mut self, toplevel: ToplevelSurface, _modal: bool) {
        // A window that has not shown yet is attached or not when it
        // shows.
        let Some(window) = self.window(&toplevel) else { return };
        self.windows.committed(&window);
        self.keys_to_dialog();
        self.changed.windows = true;
    }
}

impl SeatHandler for Shell {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Shell> {
        &mut self.seats
    }

    fn cursor_image(&mut self, _seat: &Seat<Shell>, image: CursorImageStatus) {
        // Asked for again whenever the pointer comes to another
        // program's surface, mostly for what it shows already.
        self.changed.pointer |= image != self.pointer;
        if let CursorImageStatus::Surface(surface) = &image {
            self.windows.tell_at(surface, self.pointer_at());
        }
        self.pointer = image;
    }

    fn led_state_changed(&mut self, _seat: &Seat<Shell>, lights: LedState) {
        self.lights = Some(lights);
    }

    fn focus_changed(&mut self, seat: &Seat<Shell>, with: Option<&WlSurface>) {
        // The keyboard is locked while this runs: it is not to be
        // asked who has it.
        self.clipboard.keyboard_with(with.and_then(Resource::client).as_ref());
        self.text_input.focus_changed(with);
        self.given_keys.keyboard_with(seat, with);
    }
}

impl OutputHandler for Shell {
    fn output_bound(&mut self, output: Output, wl_output: WlOutput) {
        self.appearance.output_bound(&output, &wl_output);
        self.desktopd.windows.output_bound();
    }
}

impl XdgDecorationHandler for Shell {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        answer_decoration(&toplevel);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: Mode) {
        answer_decoration(&toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        answer_decoration(&toplevel);
    }
}

/// Answers the program of `toplevel`, which said how it would have the
/// window decorated, or that it can leave that to the window server:
/// whatever it asks, the frame is windowd's (ADR 0719). The protocol
/// has the program wait for a configure, which for a window that has
/// had none yet is its first.
fn answer_decoration(toplevel: &ToplevelSurface) {
    toplevel.with_pending_state(|state| state.decoration_mode = Some(Mode::ServerSide));
    if toplevel.is_initial_configure_sent() {
        toplevel.send_configure();
    }
}

delegate_compositor!(Shell);
delegate_xdg_shell!(Shell);
delegate_seat!(Shell);
delegate_output!(Shell);
delegate_xdg_decoration!(Shell);
delegate_xdg_dialog!(Shell);
delegate_viewporter!(Shell);
delegate_single_pixel_buffer!(Shell);
delegate_presentation!(Shell);
delegate_fractional_scale!(Shell);
delegate_cursor_shape!(Shell);

// `wp_cursor_shape_v1` gives a pen's tool a shape too, and Smithay
// asks for this to tell of it. No pen is offered to programs yet
// (docs/deferred.md), so nothing is ever told.
impl TabletSeatHandler for Shell {}

impl FractionalScaleHandler for Shell {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        match self.window_of(&surface) {
            Some(window) => self.windows.tell(&window),
            None if self.tell_of_panel(&surface, &root_of(&surface)) => {}
            // A window to come, a popup or a pointer's picture: where
            // the pointer is is where it shows.
            None => self.windows.tell_at(&surface, self.pointer_at()),
        }
    }
}
