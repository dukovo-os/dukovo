// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window host: an app's windows on any platform, windowd's or the one
//! with no screen that tests drive, from the platform's events to the
//! frames the render thread draws (section 35.1 of the design).
//!
//! [`AppHost`] holds the app's windows and runs its loop (`windows`), and
//! [`Common`] what every window shares, the platform and the runtime among
//! it. A [`WindowHost`] is one window: its tree, its view, its input and
//! its frames, and the rest of this describes it.
//!
//! The host handles the platform's events one at a time (`input`): a
//! pointer's goes to the widgets under it, or to those its press went to;
//! a key goes to the widget with the focus, then to a command shown in
//! the window whose shortcut it is; the input method's text goes to the
//! focused text control (`text_input`). When an event's widgets send
//! commands, a batch of the runtime runs them before the next event is
//! looked at, and the window's view is shown again, laid out before the
//! next pointer event is hit-tested; so a second click lands on what the
//! first left in place. What a widget asked beyond its commands, such as
//! a copy or a paste, is carried out after its event (`effects`).
//!
//! Then, once for everything that came, a frame is planned (`plan`): at
//! once after input when no frame waits to show, else a latch lead before
//! the next refresh. The frame is the view laid out at the window's size,
//! painted into one scene with the damage the window tree counted, and
//! handed to the render thread with the configure it answers.
//!
//! The person's look becomes the window's environment (`look`). The
//! host's clock is given to it, and nothing in it knows which platform it
//! has, so `TestApp` runs an app through it on the platform with no screen,
//! the same each time. When a window shows something wrong, compare the
//! window tree's places with its view; when frames come late, read the
//! render thread's frame timeline beside `plan`.

pub(crate) mod beside;
mod capture;
mod chooser;
#[cfg_attr(not(any(target_os = "linux", target_os = "radix")), path = "host/elsewhere/clock.rs")]
mod clock;
mod connection;
mod deferred;
mod desktop;
mod dock;
mod drag;
mod effects;
mod emoji;
pub(crate) mod first;
mod first_click;
mod from_settings;
mod guard;
#[cfg(test)]
mod guard_list_tests;
#[cfg(test)]
mod guard_popup_tests;
#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod hold_tests;
mod input;
mod inspecting;
pub(crate) mod keys;
#[cfg(test)]
mod list_coast_tests;
mod lists;
mod long_press;
pub(crate) mod look;
mod loops;
mod memory;
mod menus;
#[cfg(test)]
mod motion_tests;
#[cfg_attr(not(any(target_os = "linux", target_os = "radix")), path = "host/elsewhere/network.rs")]
mod network;
mod notices;
mod notifications;
mod opening;
mod other_way;
mod palette;
mod pan;
mod past;
mod permissions;
#[cfg(any(test, feature = "shell"))]
mod pictures;
mod plan;
mod playing;
mod pointed;
mod pointer_lock;
pub(crate) mod popup;
mod power;
mod quit_window;
mod quitting;
mod recorded;
mod saving;
#[cfg(test)]
mod scroll_tests;
mod service;
#[cfg(test)]
mod service_tests;
mod session;
mod shortcuts;
mod showing;
mod sizes;
mod spots;
mod strain;
mod surfaces;
mod tabs;
mod taskbar;
mod terminal_pane;
#[cfg(test)]
mod terminal_pane_tests;
#[cfg(test)]
mod tests;
mod text_input;
mod tips;
mod title_bar;
mod verify;
#[cfg(all(test, feature = "testing"))]
mod verify_tests;
mod waits;
mod web;
mod windows;

use std::mem;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dukui_platform::terminal_pane::Placed;
use dukui_platform::{
    Area, CursorShape, Event, EventLoop, Hints, Key, Look, Named, Platform, PlatformError,
    PointerKind, Role, Size, WindowId, WindowOptions, WindowState,
};
use dukui_render::damage::Damage;
use dukui_render::geometry;
use dukui_render::scene::Scene;

use self::guard::{By, Guard};
use crate::CommandState;
use crate::app;
#[cfg(feature = "testing")]
use crate::chain::DialogKind;
use crate::command::Route;
use crate::element::{Act, Kind, Node};
#[cfg(feature = "testing")]
use crate::feedback::Feedback;
use crate::ids::InstanceId;
use crate::inspector::Switches;
use crate::inspector::record::{SystemValue, Via};
use crate::keep::Here;
use crate::launch::single::{Serving, Waiting};
use crate::layout::Point;
use crate::log;
#[cfg(feature = "testing")]
use crate::render::Record;
use crate::render::{Frame, Layering, Note, RenderThread, Report};
use crate::runtime::Runtime;
use crate::runtime::frames::FramePace;
use crate::system::{self, WindowTraits};
use crate::time::FrameTime;
use crate::window::{FirstClick, WindowId as PublicId, WindowSpec};
#[cfg(feature = "testing")]
use crate::window_tree::env::Direction;
use crate::window_tree::env::{CommandStates, Shared};
use crate::window_tree::window_mods::WindowMods;
use crate::window_tree::{NodeRef, WindowTree};
use plan::Planner;
use sizes::Sizes;

pub(crate) use beside::{Beside, News};
#[cfg(test)]
pub(crate) use deferred::REBUILDS;
pub(crate) use desktop::MakePanel;
pub(crate) use drag::START as DRAG_START;
#[cfg(feature = "testing")]
pub(crate) use input::LONG_PRESS;
pub(crate) use notices::Answer as NoticeAnswer;
pub(crate) use opening::{MadeWindow, Opens, OwnWindow, OwnWindows};
pub(crate) use other_way::Lone;
#[cfg(test)]
pub(crate) use pointed::Pointed;
use title_bar::FrameTold;
pub(crate) use title_bar::TitleAct;

/// The components of the windows that are DukUI's own and not the app's.
pub(crate) const OWN_WINDOWS: [fn() -> std::any::TypeId; 2] = [
    std::any::TypeId::of::<quit_window::QuitWindow>,
    std::any::TypeId::of::<crate::inspector::Inspector>,
];

/// What every window of an app shares: the connection to the window
/// server, the runtime its components run in, the loop that waits for
/// both, the text and pictures, the one render thread, the clock and the
/// person's look.
pub(crate) struct Common<P: Platform> {
    platform: P,
    runtime: Runtime,
    event_loop: EventLoop,
    look: Look,
    shared: Shared,
    render: RenderThread,
    /// What the render thread reported, which the UI thread reads.
    reports: Arc<Mutex<Vec<Report>>>,
    /// The monotonic clock, in nanoseconds.
    clock: fn() -> u64,
    /// What a window's commands asked of the app as a whole, which the
    /// app host carries out once the window's event is handled.
    asks: Vec<windows::AppAsk>,
    /// How many batches ran a command, by which each window knows whether
    /// one ran since it last asked its commands' states.
    batches: u64,
    /// Which of them was the last that ran a client's command.
    client_ran: u64,
    /// Which was the last that ran a client's `view` command.
    client_viewed: u64,
    /// The drag that windowd carries: one of the app's that left the window
    /// it began in, or another program's over a window of the app's.
    drag: Option<drag::AppDrag>,
    /// What DukUI tells the person of the app.
    notices: notices::Notices,
    /// The way to notifyd, in a running app.
    outbox: Option<crate::notification::Outbox>,
    /// How many of the app's windows are open.
    open_windows: usize,
    /// Whether `app.new-window` opens another window of the app.
    new_window: bool,
    /// Whether the app has a Preferences window, which `app.preferences`
    /// opens.
    preferences: bool,
    /// The root of the inspector's window, while it is open.
    inspector: Option<InstanceId>,
    /// The step of the app's past that its windows show, when that is all
    /// it does.
    past: Option<past::PastShown>,
    /// What the inspector's switches are turned to.
    switches: Switches,
    /// The machine as it is under them.
    machine: inspecting::Machine,
    /// What the source of the last drag that ended was told, which a test
    /// reads.
    #[cfg(feature = "testing")]
    drag_told: Option<Option<crate::drag::DropOperation>>,
    /// The sounds and haptics the app asked for, in order, which
    /// `TestApp` reads.
    #[cfg(feature = "testing")]
    feedback: Vec<Feedback>,
}

/// An app's windows on the platform `P`, served by one loop: the platform's
/// events go to the window they name, and one batch of the runtime runs
/// between them for every window (section 7.4 of the design).
pub(crate) struct AppHost<P: Platform> {
    app: Common<P>,
    /// The open windows, in the order they opened.
    windows: Vec<WindowHost>,
    /// What every window opens with: the app's ID and its opening title.
    options: WindowOptions,
    /// The windows the app described in `main`, which its own commands
    /// open.
    own: Option<OwnWindows>,
    /// What the desktop has beside other apps, for desktopd(8).
    desktop: Option<desktop::Desktop>,
    /// What the window server was told of the app's taskbar button.
    told_taskbar: taskbar::Told,
    /// What it keeps to save its windows.
    saving: saving::Saving,
    /// While there is no window server: since when, and when to look for
    /// it again.
    away: Option<connection::Away>,
    /// The wall clock and the time zone, watched while the app runs.
    clock: clock::ClockWatch,
    /// How long none of the windows has been seen.
    unseen: memory::Unseen,
    /// The battery's charge, once the app runs.
    charge: power::ChargeWatch,
    /// The machine's heat and memory, looked at when the app is awake.
    strain: strain::Strain,
    /// The machine's network, for the app to hear of.
    network: network::NetworkWatch,
    /// The session's end, and a restart.
    session: session::Session,
    /// Once the windows are gone, what the app waits for.
    leaving: Option<quitting::Leaving>,
    /// What brings the requests of the launches after this one, and the
    /// service.
    serving: Option<Serving>,
    /// The launches that end once these windows are closed.
    waiting: Vec<(Vec<PublicId>, Waiting)>,
    /// The service AI clients use the app through.
    service: service::Service,
    /// The commands from the app's page in Settings that wait for who takes
    /// them.
    wanted: Vec<from_settings::Wanted>,
    /// Who is told of the app's first frame, until it is drawn.
    first: Option<first::First>,
    /// The inspector, while it is open.
    inspecting: Option<inspecting::Inspecting>,
    /// Who shows the app as it was, for the inspector's line of time.
    beside: Option<Box<dyn Beside>>,
    /// How far an app that shows its past was played, until its windows
    /// show.
    past_played: Option<crate::recording::Played>,
    /// When the hidden windows' views were last read for what they say
    /// of their windows, which is at most once a second (section 7.3).
    peeked: u64,
    /// The window a test drives: the first open until it names another.
    #[cfg(feature = "testing")]
    selected: Option<PublicId>,
    /// The animation clock of a test's first window. Those after it have
    /// that window's.
    #[cfg(feature = "testing")]
    motion_clock: Option<u64>,
    /// The windows that closed, the last closed last, which a test still
    /// reads.
    #[cfg(feature = "testing")]
    closed: Vec<WindowHost>,
}

/// One window of an app: its tree, its view, its input and its frames.
pub(crate) struct WindowHost {
    id: WindowId,
    /// The window's ID for the app's code.
    public: PublicId,
    /// The window it belongs to, for an `.owned()` window.
    owner: Option<PublicId>,
    /// The lasting name windowd knows it by, unless it is private.
    named: Option<String>,
    /// What the window's view last said about the window (section 7.3).
    mods: WindowMods,
    /// What windowd was last told to show of the window beside its
    /// content.
    hints: Hints,
    /// What windowd was last told the window draws over its frame.
    told_frame: FrameTold,
    /// The sizes its options ask for.
    sizes: Sizes,
    /// What it is on its screen, for a panel of the desktop's.
    panel: Option<desktop::Placed>,
    /// Whether windowd was last asked to show the window full screen.
    full_screen: bool,
    /// Whether it had the keyboard as the last connection ended.
    had_keyboard: bool,
    /// What the press that gives it the keyboard does.
    first_click: FirstClick,
    /// The page of Help that says what the window does.
    help: Option<String>,
    /// What it knows of the keyboard, for that press.
    keyboard: first_click::Keyboard,
    /// The window's size class and idiom, which its views and layout read.
    traits: WindowTraits,
    /// What the window server last said covers the window, in its points.
    covered: Area,
    /// The windows it shares a frame with.
    tabs: tabs::Tabs,
    /// The window's root component.
    root: InstanceId,
    /// What the window is saved as.
    lasting: saving::Lasting,
    /// The sizes of its splits, and the arrangement of its command bars,
    /// which the windows of its kind share.
    here: Here,
    tree: WindowTree,
    /// The window's whole view as last shown: the window tree's paths are
    /// its paths.
    view: Option<Rc<Node>>,
    /// The commands the view holds, each with what its `command_state`
    /// answered when last asked.
    states: Rc<Vec<(Act, CommandState)>>,
    /// How many of the app's batches had run a command when the window
    /// last asked those states.
    asked: u64,
    /// What keeps a press from what a client has just put under it.
    guard: Guard,
    /// What the render thread holds of the lists' layers.
    layering: Layering,
    /// The window's own pixels as last handed over.
    base: Option<Drawn>,
    /// Whether the window's lists draw into layers of their own, which the
    /// render thread composes.
    layered: bool,
    /// Whether a list describes more rows beside its view in the next frame.
    lists_go_on: bool,
    /// The selections typing to find made in the window's lists, each with
    /// its list's path, which the next layout sends.
    found: Vec<(Vec<usize>, Act)>,
    /// The window's size in points and its scale, as last configured.
    size: Size,
    /// The size it has while it fills no part of the screen, without the
    /// rows of a shared title bar.
    unfilled: Size,
    scale: f64,
    state: WindowState,
    /// Whether the window server configured the window yet: xdg-shell
    /// lets no frame be committed before the first configure, which also
    /// gives the window its size (section 39.1).
    configured: bool,
    /// The size changed since the last frame.
    resized: bool,
    /// When, on the frames' clock, the window drew its first frame.
    drawn: Option<u64>,
    /// The configure the next frame answers.
    configure: Option<u32>,
    /// When the earliest configure that gave the window another size, and
    /// that no frame answers yet, came.
    resized_at: Option<u64>,
    /// Until when the window, a panel that goes to another edge of its
    /// screen, waits to hear how large it is there: its view for the new
    /// edge is not drawn as large as it was at the old one.
    turns_until: Option<u64>,
    /// The app's ID, which its dialogs' windows say too.
    app_id: String,
    /// The window's title, which its tree gives the screen reader too.
    title: String,
    /// The title the window opened with, which it keeps while the app's
    /// messages do not name the app in the person's languages.
    opened_title: String,
    /// Whether a screen reader listens to the window's tree.
    reader: bool,
    pointer: input::Pointer,
    /// The pointer held for a game's view.
    pointer_lock: pointer_lock::Hold,
    keys: keys::Keys,
    /// The command palette and the shortcuts window, while one is open.
    palette: palette::Palette,
    /// The tooltips and hover cards, and the details a card opens.
    tips: tips::Tips,
    /// The emoji and symbols picker, while it is open.
    emoji: emoji::Emoji,
    /// The surfaces of their own the window's widgets show.
    surfaces: surfaces::Surfaces,
    /// Where the focus goes back to once a surface that took it closed:
    /// nowhere when it was nowhere.
    focus_back: Option<Option<NodeRef>>,
    /// The element whose hover card a menu's Show Details chose, to open
    /// once the menus have closed.
    details_chosen: Option<Vec<usize>>,
    /// The root's child whose surface the pointer event being handled is
    /// over, if it is over one.
    pointer_layer: Option<usize>,
    /// What is typed into the focused control other than by its keys.
    typing: text_input::Typing,
    /// Where the platform was last told the focus and the text cursor
    /// are, for a magnifier, and on which of the window's surfaces.
    spots: (WindowId, dukui_platform::Spots),
    /// The pictures of windows and desktops that the platform was last told
    /// the window shows, which only a panel has.
    #[cfg(any(test, feature = "shell"))]
    pictures: Vec<dukui_platform::shell::Pictured>,
    /// The pastes the widgets asked for that are still being read.
    pastes: Vec<effects::Paste>,
    /// The files being looked at for the widgets that show them.
    looks: Vec<effects::Look>,
    /// The files that docd is asked to show in their folders.
    showing: Vec<showing::Showing>,
    opening: Vec<showing::Opening>,
    /// The color from the screen that a widget waits for.
    color_asked: Option<effects::ColorAsk>,
    /// Its places for the system's Terminal.
    panes: terminal_pane::Panes,
    /// The drag under way, and the drops waiting for their data.
    drag: drag::Drag,
    /// The pan under way.
    pan: pan::Pan,
    /// The bar at the window's foot and the question a `confirm` command
    /// asks.
    dock: dock::Dock,
    /// The focus is placed once the view next lays out: on the first stop
    /// when this is true, as the window first shows.
    focus_due: Option<bool>,
    /// The window shows nothing that takes the focus, as one does whose file
    /// is still being read, so the first stop that comes is given it.
    focus_waits: bool,
    /// The page stacks that showed another page, which move the focus
    /// into it once the view next lays out (`Effect::FocusPage`).
    pages_due: Vec<effects::PageShown>,
    planner: Planner,
    /// The frames a second what moves by itself shows at most, as the
    /// render thread was last told.
    rate: Option<u32>,
    /// When the next frame starts to be built, once one is wanted.
    due: Option<u64>,
    /// Whether that frame only goes on with a motion, at its beat.
    eased: bool,
    /// When the last frame was to show.
    drawn_for: Option<u64>,
    /// What the inspector has the window do.
    inspected: inspecting::Inspected,
    /// The next frame of the animations its components draw themselves:
    /// when it starts to be built, and when it is to show.
    animation: Option<(u64, u64)>,
    /// When the last one was to show, until they rest.
    animated: Option<u64>,
    /// When the earliest input the next frame answers came.
    input: Option<u64>,
    /// When, on the frames' clock, the person last did something in the
    /// window: a client's call that would change what it shows waits for
    /// them (section 43.4).
    person: Option<u64>,
    /// How far its frames are, for the answers to clients' calls.
    shown: service::Shown,
    /// When the window opened, on the app's monotonic clock, from which the
    /// time a widget's event carries is counted.
    started: Duration,
    /// When its widgets were last told the time, on its own clock.
    ticked: Duration,
    open: bool,
    /// The reading direction a test sets over the one the person's first
    /// language gives.
    #[cfg(feature = "testing")]
    direction: Option<Direction>,
    /// The scene of the last frame handed over, which `TestApp` draws
    /// again on the scalar path for its golden images, and when it was
    /// built, by which `TestApp` times it.
    #[cfg(feature = "testing")]
    last_frame: Option<(Arc<Scene>, (u64, u64))>,
    /// The animation clock a test sets, which element motions are drawn
    /// at in place of the frames' clock.
    #[cfg(feature = "testing")]
    motion_clock: Option<u64>,
    /// The loops of a test's games, which run at that clock.
    #[cfg(feature = "testing")]
    test_loops: loops::TestLoops,
    /// The games' views that went and whose loops have a last frame to
    /// draw.
    games_gone: Vec<loops::Gone>,
    /// The frames handed over, each with the window or surface it is of,
    /// while a test keeps them to hand to a render thread of its own.
    #[cfg(test)]
    handed: Option<Vec<(WindowId, Frame)>>,
}

impl WindowHost {
    /// Opens the window `public` of `app` showing the component `root`, as
    /// `spec` asks with what `base` gives every window of the app, and
    /// belonging to `owner` if it is given, `full` screen or not: the first
    /// frame is drawn once the window server configures it.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(crate) fn open<P: Platform>(
        app: &mut Common<P>,
        public: PublicId,
        root: InstanceId,
        owner: Option<(PublicId, WindowId)>,
        (base, spec): (&WindowOptions, &WindowSpec),
        full: bool,
    ) -> Result<WindowHost, PlatformError> {
        let started = app.runtime.steady();
        let mut tree = WindowTree::new(look::env(&app.look, 1.0, &mut app.shared));
        if spec.panel.is_some() || spec.over.is_some() {
            tree.clear_ground();
        }
        let sizes = Sizes::of(spec, base.size);
        let text_size = tree.env().text_size;
        let size = sizes.first(text_size, app.platform.window_most());
        let title = base.title.clone();
        let hints = windows::hints_of(spec);
        let panel = spec.panel.as_deref().copied().map(desktop::Placed::opening);
        let id = app.platform.open(&WindowOptions {
            size,
            limits: sizes.limits(text_size),
            role: match (panel, owner) {
                (Some(panel), _) => Role::Panel(panel.first()),
                (None, Some((_, parent))) => Role::Dialog { parent, modal: false },
                (None, None) => base.role,
            },
            above: spec.keep_above,
            hints,
            over: spec.over.clone(),
            ..base.clone()
        })?;
        // F11 and Escape lead out of it.
        if full && let Err(error) = app.platform.set_full_screen(id, true) {
            log::info(format_args!("the window could not open full screen: {error}"));
        }
        let owner = owner.map(|(owner, _)| owner);
        let mut host = WindowHost {
            id,
            public,
            root,
            owner,
            named: base.name.clone(),
            mods: WindowMods::default(),
            hints,
            told_frame: FrameTold::default(),
            sizes,
            panel,
            full_screen: full,
            had_keyboard: false,
            first_click: spec.first_click,
            help: spec.help.clone(),
            keyboard: first_click::Keyboard::default(),
            traits: WindowTraits::PLAIN,
            covered: Area::default(),
            tabs: tabs::Tabs::of(base.tabs.clone()),
            lasting: saving::Lasting::default(),
            here: Here::default(),
            tree,
            view: None,
            states: Rc::default(),
            asked: app.batches,
            guard: if spec.over.is_some() { Guard::over_another() } else { Guard::default() },
            layering: Layering::default(),
            base: None,
            layered: true,
            lists_go_on: false,
            found: Vec::new(),
            size,
            unfilled: size,
            scale: 1.0,
            state: WindowState::default(),
            configured: false,
            resized: true,
            drawn: None,
            configure: None,
            resized_at: None,
            turns_until: None,
            app_id: base.app_id.clone(),
            opened_title: title.clone(),
            title,
            reader: false,
            pointer: input::Pointer::default(),
            pointer_lock: pointer_lock::Hold::default(),
            keys: keys::Keys::default(),
            palette: palette::Palette::default(),
            tips: tips::Tips::default(),
            emoji: emoji::Emoji::default(),
            surfaces: surfaces::Surfaces::default(),
            focus_back: None,
            details_chosen: None,
            pointer_layer: None,
            typing: text_input::Typing::default(),
            spots: (id, dukui_platform::Spots::default()),
            #[cfg(any(test, feature = "shell"))]
            pictures: Vec::new(),
            pastes: Vec::new(),
            looks: Vec::new(),
            showing: Vec::new(),
            opening: Vec::new(),
            color_asked: None,
            panes: terminal_pane::Panes::default(),
            drag: drag::Drag::default(),
            pan: pan::Pan::default(),
            dock: dock::Dock::default(),
            focus_due: None,
            focus_waits: false,
            pages_due: Vec::new(),
            planner: Planner::default(),
            rate: None,
            due: None,
            eased: false,
            drawn_for: None,
            inspected: inspecting::Inspected::default(),
            animation: None,
            animated: None,
            input: None,
            person: None,
            shown: service::Shown::default(),
            started,
            ticked: Duration::ZERO,
            open: true,
            #[cfg(feature = "testing")]
            direction: None,
            #[cfg(feature = "testing")]
            last_frame: None,
            #[cfg(feature = "testing")]
            motion_clock: None,
            #[cfg(feature = "testing")]
            test_loops: loops::TestLoops::default(),
            games_gone: Vec::new(),
            #[cfg(test)]
            handed: None,
        };
        host.retheme(app);
        Ok(host)
    }

    /// How long the loop may sleep for the window: until its next frame is
    /// due, a slow click renames a list's row, a tooltip shows or hides,
    /// a drag's rest springs, a finger has been held for long enough, the
    /// bar at its foot goes, or a widget's timer ends, which each need a
    /// batch to run with no event to bring one.
    pub(crate) fn wake_in<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        now: u64,
    ) -> Option<Duration> {
        let until = |due: u64| Duration::from_nanos(due.saturating_sub(now));
        let frame = self.due.map(until);
        let animation = self.animation.map(|(start, _)| until(start));
        let slow_click = self.slow_click_due().map(until);
        let tipped = self.tip_now(app);
        let tip = self.tips_due().map(|due| Duration::from_nanos(due.saturating_sub(tipped)));
        let flash = self.flash_due().map(until);
        let bar = self.bar_left(app);
        let drag = self.drag_due().map(|due| Duration::from_nanos(due.saturating_sub(tipped)));
        let touch = self.touch_due().map(|due| Duration::from_nanos(due.saturating_sub(tipped)));
        let widgets = self.widgets_due_in(app);
        [frame, animation, slow_click, tip, drag, touch, bar, widgets, flash]
            .into_iter()
            .flatten()
            .min()
    }

    /// The window's own clock: the time since it opened.
    fn age<P: Platform>(&self, app: &Common<P>) -> Duration {
        app.runtime.steady().saturating_sub(self.started)
    }

    /// Starts the window's turn: a view this turn shows starts its changes
    /// from what shows now, not from the time of the last frame, which in
    /// an idle window may be long ago.
    pub(crate) fn begin_turn<P: Platform>(&mut self, app: &mut Common<P>, woke: u64) {
        self.tree.set_time(self.age(app));
        self.tree.set_motion_time(self.motion_time(woke));
        let rate = system::power().frame_rate();
        if std::mem::replace(&mut self.rate, rate) != rate {
            app.render.note(Note::Rate(self.id, rate));
        }
    }

    /// Hands the batch about to run what the window received outside
    /// input: pastes read, files looked at, drops' data, pictures decoded.
    pub(crate) fn before_batch<P: Platform>(&mut self, app: &mut Common<P>) {
        self.keyboard_settled(app);
        if self.open {
            self.deliver_pastes(app);
            self.deliver_looks(app);
            self.end_showing(app);
            self.deliver_drops(app);
            self.animate(app);
        }
    }

    /// Hands the animations the components draw themselves the frame that
    /// is to be built now, if one is.
    fn animate<P: Platform>(&mut self, app: &mut Common<P>) {
        let now = (app.clock)();
        let Some((_, shows)) = self.animation.take_if(|(start, _)| *start <= now) else { return };
        self.animated = Some(shows);
        app.runtime.queue_frame(self.root, FrameTime::at(shows));
    }

    /// Plans the next frame of those animations, from `now`, while there
    /// are any. A test's animation clock brings theirs.
    fn plan_animation<P: Platform>(&mut self, app: &mut Common<P>, now: u64) {
        #[cfg(feature = "testing")]
        if self.motion_clock.is_some() {
            return;
        }
        let most = match app.runtime.frame_pace(self.root) {
            FramePace::ByItself if self.open => self.rate,
            FramePace::WithInput if self.open => None,
            _ => {
                (self.animation, self.animated) = (None, None);
                return;
            }
        };
        if self.animation.is_none() {
            self.planner.heard(&app.render.timeline(self.id));
            self.animation = Some(self.planner.animation(now, self.animated, most));
        }
    }

    /// Shows what the batch changed of the window, and carries out what
    /// its widgets asked.
    pub(crate) fn after_batch<P: Platform>(&mut self, app: &mut Common<P>) {
        if self.open {
            self.show_view(app);
            // A widget given a new view may ask the reader to say something.
            self.carry_out_effects(app);
        }
    }

    /// Ends the window's turn at `now`: its timers, its motions, and its
    /// frame if it is due; then what the reader, the input method and a
    /// magnifier are told.
    pub(crate) fn end_turn<P: Platform>(&mut self, app: &mut Common<P>, now: u64) {
        self.deliver_web_news(app);
        self.rename_slow_clicks(now);
        let tipped = self.tip_now(app);
        // An editor's word has its card once the app has said what it is.
        if self.answer_about(app) {
            self.lay_out(app);
        }
        self.tick_tips(app, tipped);
        self.tick_drag(app, tipped);
        self.tick_touch(app, tipped);
        self.tick_widgets(app);
        self.retire_bar(app);
        self.end_flash(now);
        // A list or a scroll the render thread moves is followed at each
        // frame, which lays it out again where the motion has it.
        self.tree.follow_lists(now);
        self.tree.follow_scrolls(now);
        // An element's motion drawn on the UI thread is drawn again at
        // each frame until it arrives.
        self.tree.set_motion_time(self.motion_time(now));
        self.send_settled(app);
        self.plan_frame(app, now);
        if self.due.is_some_and(|due| due <= now) {
            self.draw(app, now);
            self.send_settled(app);
            // Laying the frame out puts the focus where a new view asked,
            // and what the focus leaving a widget ends may change the view
            // again.
            self.focus_moved(app);
            self.plan_frame(app, now);
        }
        // Laying out may have closed the menu that held the pointer.
        self.hover_again(app);
        self.plan_frame(app, now);
        self.plan_animation(app, now);
        if self.due.is_none() {
            // Input that changed nothing is answered by no frame.
            self.input = None;
        }
        self.describe(app);
        self.tell_text_input(app);
        self.tell_held_keys(app);
        self.tell_held_pointer(app);
        self.tell_spots(app);
        #[cfg(any(test, feature = "shell"))]
        self.tell_pictures(app);
    }

    /// Plans the next frame, from `now`, if the window wants one and none
    /// is planned.
    ///
    /// A frame that only goes on with a motion waits for its beat: the
    /// refresh after the last frame's, or a later one while what moves by
    /// itself shows fewer frames. The last frame may show sooner than it was
    /// planned for, and a second one for its refresh would draw the same.
    /// A frame that answers the person or the window server is built at
    /// once in its place.
    fn plan_frame<P: Platform>(&mut self, app: &mut Common<P>, now: u64) {
        let answers = self.input.is_some() || self.resized || self.configure.is_some();
        let eases = !answers && self.motion_runs();
        let planned = self.due.is_some() && (eases || !self.eased);
        if planned || !self.wants_frame() {
            return;
        }
        self.planner.heard(&app.render.timeline(self.id));
        let turned = self.turns_until.filter(|until| *until > now).unwrap_or(0);
        let soonest = self.planner.start(now).max(turned);
        self.due = Some(if eases {
            soonest.max(self.planner.animation(now, self.drawn_for, self.rate).0)
        } else {
            soonest
        });
        self.eased = eases;
    }

    /// Handles one of the platform's events for the window, then what its
    /// widgets asked beyond their commands, and what the focus leaving a
    /// widget ends.
    pub(crate) fn handle<P: Platform>(&mut self, app: &mut Common<P>, event: Event) {
        if self.passes_over(app, &event) {
            return;
        }
        if let Some(event) = self.surface_event(app, event) {
            self.handle_event(app, event);
        }
        self.pointer_layer = None;
        self.carry_out_effects(app);
        self.focus_moved(app);
        self.guard.arrives(None);
    }

    fn handle_event<P: Platform>(&mut self, app: &mut Common<P>, event: Event) {
        app.runtime.arrives_by(Via::App);
        if is_the_person_s(&event) {
            self.person = Some((app.clock)());
        }
        match event {
            Event::Configure { size, state, scale, serial, .. } => {
                self.configured(app, size, state, scale, serial);
            }
            Event::Room { size, .. } => {
                if self.sizes.room.replace(size) != Some(size) {
                    self.size_again(app);
                }
            }
            // A panel's screen is gone, whatever its Close command does.
            Event::Close(_) if self.panel.is_some() => self.close(app),
            Event::Close(_) | Event::Dismissed { .. } => {
                app.runtime.arrives_by(Via::Window);
                self.ask_close(app);
            }
            Event::Key(key) => {
                let is_escape = key.key == Key::Named(Named::Escape);
                self.guard.arrives(Some(if is_escape { By::Escape } else { By::Key }));
                self.input.get_or_insert(nanos(key.time));
                if key.pressed {
                    app.runtime.person_input();
                    self.pointer_lock.person_pressed();
                }
                self.key(app, &key);
            }
            Event::Pointer(pointer) => {
                let text_size = self.tree.env().text_size;
                let at = Point::new(pointer.x / text_size, pointer.y / text_size);
                self.guard.arrives(Some(By::Press(self.pointer.came_down(at))));
                self.input.get_or_insert(nanos(pointer.time));
                if matches!(pointer.kind, PointerKind::Button { pressed: true, .. }) {
                    app.runtime.person_input();
                    self.pointer_lock.person_pressed();
                }
                if !self.picks(app, &pointer) {
                    self.pointer(app, &pointer);
                }
            }
            Event::Motion(motion) => {
                self.input.get_or_insert(nanos(motion.time));
                self.pointer_motion(app, &motion);
            }
            Event::PointerHold { hold, .. } => self.pointer_hold(app, hold),
            Event::Timing { timing, .. } => {
                self.planner.timed(&timing);
                self.pointer.lead = timing.lead;
                app.render.note(Note::Timing(self.id, timing));
            }
            Event::TreeWanted { wanted, .. } => {
                self.reader = wanted;
                if wanted {
                    self.tree.restart_access();
                }
            }
            Event::Act { request, .. } => {
                app.runtime.person_input();
                self.guard.arrives(Some(By::Reader));
                self.find_before_press(app, None);
                self.lay_out(app);
                app.runtime.arrives_by(Via::Reader);
                self.reader_opens(app, &request);
                if !self.list_act(app, &request) {
                    let dispatched = self.tree.perform(&request);
                    self.send(app, &dispatched.sent);
                }
            }
            Event::TextInput { event, .. } => {
                app.runtime.person_input();
                self.text_input(app, event);
            }
            Event::Exported { handle, .. } => self.exported(app, handle),
            Event::NewTab(_) => app.asks.push(windows::AppAsk::NewTab(self.public)),
            Event::Tabs { place, .. } => self.tabs.place = place,
            Event::AboutToShow(_) => app.render.note(Note::AboutToShow(self.id)),
            Event::ShowCanceled(_) => app.render.note(Note::ShowCanceled(self.id)),
            Event::Focus { focused: false, .. } => self.keyboard_left(app),
            // The app host takes what no one window owns.
            Event::Connected
            | Event::Look(_)
            | Event::KeyPrints(_)
            | Event::Clipboard(_)
            | Event::Drag { .. }
            | Event::DragEnded(_)
            | Event::Shortcut(_)
            | Event::Permission(_)
            | Event::SigningOut { .. }
            | Event::SignOutCanceled { .. }
            | Event::Updated { .. }
            | Event::Verified { .. }
            | Event::Capture { .. }
            | Event::Pane { .. }
            | Event::ColorPicked { .. }
            | Event::Power { .. }
            | Event::Sleep
            | Event::Wake
            | Event::ScreensChanged
            | Event::Shell(_) => {}
            // The frames' presentation and buffers go to the render
            // thread, which took the presenter.
            Event::Focus { focused: true, .. }
            | Event::Presented { .. }
            | Event::Discarded { .. }
            | Event::Free(_)
            | Event::Placed { .. }
            | Event::TitlePressed { .. }
            | Event::Covered { .. } => {}
        }
    }

    /// The window server has the window be `size`, `state` and `scale`.
    fn configured<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        size: Option<Size>,
        state: WindowState,
        scale: f64,
        serial: Option<u32>,
    ) {
        self.configured = true;
        // windowd has no size for a window that opened full screen to go back
        // to, and leaves it to the app.
        let is_back = size.is_none() && fills(self.state) && !fills(state);
        let (frame, rows) = (self.frame(), if is_back { 0 } else { self.bar_rows() });
        if let Some(size) = size.or(is_back.then_some(self.unfilled))
            && size != self.size
        {
            self.size = size;
            self.resized = true;
            self.resized_at.get_or_insert((app.clock)());
            if self.turns_until.take().is_some() {
                self.due = None;
            }
            self.sync_window_traits(app);
        }
        if scale != self.scale {
            self.scale = scale;
            self.retheme(app);
        }
        if self.pixels().is_none() {
            let Size { width, height } = self.size.pixels(scale);
            log::info(format_args!("a window of {width} by {height} pixels cannot be drawn"));
        }
        if state.suspended != self.state.suspended {
            self.cancel_pan(app);
            app.runtime.set_hidden(self.root, state.suspended);
            self.tree.set_hidden(state.suspended);
        }
        self.full_screen_changed(app, state.fullscreen);
        self.state = state;
        if self.frame() != frame {
            if size.is_none() {
                // The size is the app's own, of which a shared title bar's
                // rows are none.
                self.size.height = (self.size.height + self.bar_rows()).saturating_sub(rows);
            }
            // Laying out says whether the content fits, which nothing else
            // of the window may ask for.
            self.resized = true;
            self.frame_changed(app);
        }
        if !fills(state) {
            let height = self.size.height.saturating_sub(self.bar_rows());
            self.unfilled = Size { height, ..self.size };
        }
        self.keep_dialogs_within_room(app);
        app.render.note(Note::State(self.id, state, serial));
        // A hidden window's configure is answered by the render thread at
        // once, since no frame is drawn for it.
        if state.suspended {
            self.resized_at = None;
        } else {
            self.configure = serial.or(self.configure);
        }
    }

    /// Gives the window tree the environment of the look and the scale.
    fn retheme<P: Platform>(&mut self, app: &mut Common<P>) {
        let translations = Rc::clone(&app.shared.translations);
        if let Some(name) = app::name_in(&translations) {
            app.runtime.set_app_name(name);
        }
        let settings = crate::system::accessibility();
        let mut env = self.env_now(app);
        if let Some(direction) = self.switched(app).and_then(Switches::direction) {
            env.direction = direction;
        }
        if !Rc::ptr_eq(&translations, &app.shared.translations)
            || settings != crate::system::accessibility()
        {
            // A view may have read `system::locale()` or
            // `system::accessibility()`.
            app.runtime.system_changed(SystemValue::Look);
        }
        #[cfg(feature = "testing")]
        {
            env.direction = self.direction.unwrap_or(env.direction);
        }
        env.set_command_states(answers(&self.states));
        let resized = env.text_size != self.tree.env().text_size;
        if resized {
            // What is in the hand is no longer under the pointer.
            self.cancel_pan(app);
        }
        self.tree.set_env(env);
        if resized {
            self.size_again(app);
        }
        self.sync_window_traits(app);
        // The new environment has no access keys, and the labels they
        // come from may read differently in the person's languages.
        self.keys.access_due = true;
        self.retitle(app);
    }

    /// Titles the window with the app's name in the person's languages,
    /// which the look gives, or as it opened when they do not name it.
    fn retitle<P: Platform>(&mut self, app: &mut Common<P>) {
        let title = match &self.mods.title {
            Some(title) => self.tree.env().text(title),
            // The app's name says nothing of one panel among many.
            None if self.panel.is_some() => String::new(),
            None => {
                app::name_in(&app.shared.translations).unwrap_or_else(|| self.opened_title.clone())
            }
        };
        let title = match app.past_in(self.root) {
            Some(past) => self.tree.env().text(&past.title(&title)),
            None => title,
        };
        if title == self.title {
            return;
        }
        if let Err(error) = app.platform.set_title(self.id, &title) {
            log::info(format_args!("the window could not be titled {title}: {error}"));
        }
        self.title = title;
    }

    /// The person closed the window, or the window it belongs to closed.
    fn close<P: Platform>(&mut self, app: &mut Common<P>) {
        self.games_leave(app);
        self.cancel_pan(app);
        app.runtime.note_close(self.root);
        self.end(app);
    }

    /// The window closes: it and its components end.
    fn end<P: Platform>(&mut self, app: &mut Common<P>) {
        self.close_surfaces(app);
        // A drag windowd has over the window goes on without it.
        let given = self.give_drag(app);
        if let Some(drag) = &mut app.drag
            && given.is_some()
        {
            drag.session = given;
        }
        app.runtime.drop_verify_asks(self.root);
        app.runtime.drop_capture_asks(self.root);
        app.runtime.terminals_of_closed(self.root);
        self.color_asked = None;
        app.runtime.close_root(self.root);
        app.platform.close(self.id);
        app.render.note(Note::Closed(self.id));
        self.open = false;
        self.due = None;
    }

    /// Shows the window's view again if a component of it was viewed, or
    /// if a command it holds answers `command_state` otherwise than when
    /// last asked, so that its control shows the answer (section 9.3).
    /// The commands are asked only when a component was viewed or a
    /// batch ran something, whichever window's event it was for, as
    /// nothing else changes their answers.
    fn show_view<P: Platform>(&mut self, app: &mut Common<P>) {
        self.show_rebuilt(app);
        // What `cx.focus`, `cx.reveal` and `cx.scroll_to` name may be there
        // only once a deferred view is built after the layout: they wait for
        // that layout, which this asks for where the view came out the same.
        if app.runtime.names_asked(self.root) {
            self.tree.relayout_at(&[]);
        }
        self.edit_rows(app);
        self.open_emoji_asks(app);
        self.send_verify_asks(app);
        self.send_capture_asks(app);
        self.send_pane_asks(app);
        self.ask_permission(app);
        if app.runtime.has_plans() {
            app.runtime.send_plans(app.platform.person_serial());
        }
        self.deliver_chosen(app);
    }

    /// Has the screen reader say what `cx.announce` was given for the
    /// window.
    fn say_announced<P: Platform>(&mut self, app: &mut Common<P>) {
        for text in app.runtime.take_announcements(self.root) {
            let words = self.tree.env().text(&text);
            self.say_for_app(app, words);
        }
    }

    /// Shows the views the batch rebuilt, if any, with what they ask
    /// of the window.
    fn show_rebuilt<P: Platform>(&mut self, app: &mut Common<P>) {
        let had = mem::replace(&mut self.asked, app.batches);
        let ran = had != app.batches;
        self.propose_shortcuts(app);
        // The speakers and the haptic actuators play these from Phases 32
        // and 31; until then a test is the only one that reads them.
        let feedback = app.runtime.take_feedback();
        #[cfg(feature = "testing")]
        app.feedback.extend(feedback);
        #[cfg(not(feature = "testing"))]
        drop(feedback);
        for (link, by) in app.runtime.take_links(self.root) {
            self.open_outside(app, link, &by);
        }
        self.show_in_folders(app);
        self.say_announced(app);
        let by_client = app.client_ran > had;
        let bar_changed = self.take_bar(app);
        if bar_changed && by_client {
            self.guard.bar_changed(guard::now(app));
        }
        self.ask_for_chooser(app);
        let dock_changed = bar_changed | self.take_dialogs(app);
        let taken = app.runtime.take_window_view(self.root);
        if taken.is_none() && !ran && !dock_changed {
            return;
        }
        if taken.is_none()
            && !dock_changed
            && let Some(view) = self.view.clone()
            && same_states(&self.ask_states(app, &view), &self.states)
        {
            return;
        }
        if taken.is_some()
            && by_client
            && let Some(view) = &self.view
        {
            let views = app.client_viewed > had;
            self.guard.changed(&self.tree, view, views, guard::now(app));
        }
        let Some(shown) = taken.or_else(|| self.app_view()) else { return };
        let view = self.stacked(app, &shown, true);
        let first = self.view.is_none();
        self.show_whole(app, view);
        self.keys.access_due = true;
        self.focus_due = Some(self.focus_due.unwrap_or(false) || first);
        self.apply_mods(app, first);
    }

    /// Has the window's tree show `view`, the whole stack with its rows
    /// and deferred views built, its controls as what `command_state`
    /// answers now for the commands in it: those of a row that scrolls
    /// into sight, of a page or of a dialog are first asked here.
    fn show_whole<P: Platform>(&mut self, app: &mut Common<P>, view: Rc<Node>) {
        let states = self.ask_states(app, &view);
        if !same_states(&states, &self.states) {
            self.states = Rc::new(states);
            self.tree.set_command_states(answers(&self.states));
        }
        let games = self.tree.games();
        self.tree.show(&view);
        let before = self.view.replace(view);
        self.games_went(app, games, before);
    }

    /// What `command_state` answers now for each command `view` holds.
    fn ask_states<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
    ) -> Vec<(Act, CommandState)> {
        let mut held = Vec::new();
        held_commands(view, &mut Vec::new(), &mut held);
        let mut standards = Vec::new();
        held_standards(view, &mut standards);
        let steps = standards.into_iter().map(|standard| {
            let act = Act::new(Rc::new(standard), Route::Own);
            (act, self.undo_state(app, standard == crate::Standard::Redo))
        });
        let steps: Vec<_> = steps.collect();
        held.into_iter()
            .map(|(path, act)| {
                let state = if act.route == Route::Standard {
                    // Where nothing around it is, the key says why not.
                    menus::offered_around(view, &path, &act)
                        .map_or_else(CommandState::available, |(path, act)| {
                            app.runtime.act_state(self.root, view, path, act)
                        })
                } else {
                    app.runtime.act_state(self.root, view, &path, &act)
                };
                (act, state)
            })
            .chain(steps)
            .collect()
    }

    /// Lays the window out, if something changed its layout or its size.
    fn lay_out<P: Platform>(&mut self, app: &mut Common<P>) {
        let _marked = crate::marks::layout();
        let text_size = self.tree.env().text_size;
        let logical = |points: u32| f64::from(points) / text_size;
        let size = geometry::Size::new(logical(self.size.width), logical(self.size.height));
        self.tree.set_covered(logical(windows::covered_at_foot(self.covered, self.size.height)));
        self.find_in_lists(app);
        self.engage_lists();
        self.tree.step_lists();
        self.tree.begin_laying();
        let mut relaid = self.tree.layout(size);
        // Deferred views whose room changed their class are built again
        // before their lists are filled; only a layout that ran gives one
        // another room.
        if relaid {
            self.rebuild_deferred(app, size);
        }
        self.reveal_rows(app);
        self.scroll_named(app);
        self.tree.reveal_parts();
        self.tree.lift_focus();
        // Lists scrolled to rows they lack are filled and laid out again,
        // and the commands they send run, before the frame shows.
        let mut refilled = false;
        for _ in 0..lists::REFILLS {
            if self.tree.lists_ask()
                && let Some(view) = self.view.clone()
            {
                let filled = self.fill_rows(app, &view, false);
                self.show_whole(app, filled);
                refilled = true;
            }
            self.send_list_commands(app);
            if !self.tree.needs_layout() {
                break;
            }
            relaid |= self.tree.layout(size);
            self.tree.reveal_parts();
        }
        // Among other rows, what has the keyboard in one of them has another
        // place, and whatever stands at its old one is not what the person
        // types into.
        if refilled {
            self.refocus();
        }
        self.lists_go_on = self.tree.lists_go_on();
        if self.show_named_menus(app) {
            relaid |= self.tree.layout(size);
        }
        // Menus that wait for the window's answer to their standard
        // commands, or for a component's method, get it.
        if self.answer_menus(app) {
            relaid |= self.tree.layout(size);
        }
        // The palette that waits for a query's choices gets them.
        if self.choices_arrived(app) {
            relaid |= self.tree.layout(size);
        }
        // Fields that list suggestions get the component's method's answer.
        if self.answer_suggestions(app) {
            relaid |= self.tree.layout(size);
        }
        // A surface a widget shows is laid out in the window to learn its
        // size, then opened.
        if self.sync_surfaces(app) {
            self.tell_focus_within(app);
            relaid |= self.tree.layout(size);
        }
        self.tree.laid(relaid);
        // A row whose renaming began has its field once it is filled, and the
        // menu it was chosen in is closed by now.
        self.focus_fields();
        self.open_surfaces(app);
        self.give_focus_back();
        self.return_lent_keyboard(app);
        self.behind_dialog(app);
        self.run_chosen_details(app);
        // What shows may have changed, and access keys go only to the
        // buttons that show.
        if (relaid || std::mem::take(&mut self.keys.access_due))
            && let Some(view) = self.view.clone()
        {
            self.keys.access_due = false;
            self.assign_access_keys(&view);
        }
        // What had the focus may be placed no more, as a strip isn't that
        // became a combo box.
        if relaid {
            self.focus_due.get_or_insert(false);
        }
        if let Some(first) = self.focus_due.take() {
            #[cfg(feature = "testing")]
            self.note_lost_focus(app);
            self.place_focus(app, first);
        }
        // Where the focus is now is what the command is about.
        self.run_chosen_standard(app);
        // A page's controls take the focus once they are laid out.
        self.focus_pages();
        if let Some(view) = &self.view {
            self.guard.laid_out(&self.tree, view);
        }
        self.picture_named(app);
        self.tell_frame(app);
    }

    /// Notes for a test the names that `cx.focus` gave and nothing shown
    /// has, before `place_focus` takes them.
    #[cfg(feature = "testing")]
    fn note_lost_focus<P: Platform>(&self, app: &mut Common<P>) {
        let Some(view) = &self.view else { return };
        for (instance, name) in app.runtime.focus_asks(self.root) {
            if keys::named_path(view, self.root, instance, &name, &mut Vec::new()).is_none() {
                app.runtime.note_lost_focus(instance, &name);
            }
        }
    }

    /// The window's size in device pixels, if a frame of it can be drawn:
    /// none is empty, nor wider or taller than the renderer's 65,535.
    fn pixels(&self) -> Option<(u16, u16)> {
        let pixels = self.size.pixels(self.scale);
        let side = |pixels: u32| u16::try_from(pixels).ok().filter(|side| *side > 0);
        Some((side(pixels.width)?, side(pixels.height)?))
    }

    /// Whether the window looks different from its last frame, or a
    /// configure waits for an answer, once it was configured.
    fn wants_frame(&self) -> bool {
        self.open
            && self.configured
            && !self.state.suspended
            && self.pixels().is_some()
            && (self.resized
                || self.configure.is_some()
                || self.tree.needs_layout()
                || self.tree.needs_paint()
                || self.tree.hand_moved()
                || self.surfaces_due()
                || self.lists_go_on
                || self.panes.due
                || self.panes.moving
                || self.motion_runs())
    }

    /// The time the window's element motions are drawn for, from the
    /// frames' clock at `now`: a test's animation clock in its place, while
    /// a test sets one.
    #[cfg_attr(
        not(feature = "testing"),
        expect(clippy::unused_self, reason = "a test's animation clock is a field of the host")
    )]
    fn motion_time(&self, now: u64) -> u64 {
        #[cfg(feature = "testing")]
        if let Some(time) = self.motion_clock {
            return time;
        }
        now
    }

    /// Whether an element that moves at the window's top level is lifted
    /// into a layer of its own, which the render thread moves: while the
    /// render thread composes the window's layers, and not while a test's
    /// animation clock draws motions flat.
    fn lifting(&self) -> bool {
        #[cfg(feature = "testing")]
        if self.motion_clock.is_some() {
            return false;
        }
        self.layered
    }

    /// Whether an element's motion runs on its own, so the window draws
    /// it at each refresh: a lifted element's layer the render thread
    /// moves alone. A test's animation clock moves only when the test
    /// moves it.
    fn motion_runs(&self) -> bool {
        #[cfg(feature = "testing")]
        if self.motion_clock.is_some() {
            return false;
        }
        self.tree.moving()
    }

    /// Records the window's scene. One that a test looks at is drawn anew:
    /// what is drawn again has none of its words
    /// (`Scene::words`).
    fn paint(&mut self) -> Scene {
        #[cfg(feature = "testing")]
        if !self.layered {
            return self.tree.paint_anew();
        }
        self.tree.paint()
    }

    /// Builds the window's frame, begun at `start`, and hands it to the
    /// render thread.
    fn draw<P: Platform>(&mut self, app: &mut Common<P>, start: u64) {
        self.due = None;
        let Some((width, height)) = self.pixels() else { return };
        // Each frame shows its motions at the time it is to show.
        let shows = self.planner.shows(start);
        self.drawn_for = Some(shows);
        self.tree.set_motion_time(self.motion_time(shows));
        self.lay_out(app);
        self.focus_came(app);
        let laid_out = (app.clock)();
        let panes = self.place_panes(app);
        let layered = self.tree.set_layered(self.layered);
        let lifting = self.tree.set_lifting(self.lifting());
        if !self.resized
            && self.configure.is_none()
            && !(layered || lifting || self.surfaces_due())
            && let Some(moves) = self.tree.take_hand_moves()
        {
            self.draw_hand_moves(app, ((width, height), start, shows), (&moves, panes));
            return;
        }
        let painting = crate::marks::paint();
        let scene = Arc::new(self.paint());
        // Taken after the paint, which counts where an element left the
        // window's scene for a layer of its own or came back to it.
        let damaged = self.tree.take_damage();
        let marked = self.tree.take_marked();
        let drawn = Drawn { size: (width, height), scene: Arc::clone(&scene) };
        let last = self.base.replace(drawn.clone()).filter(|_| !damaged.anew());
        let damage = drawn.changes_from(last.as_ref());
        let changes =
            self.layering.changes(self.tree.take_scroll_layers(), self.tree.take_element_layers());
        let end = (app.clock)();
        drop(painting);
        #[cfg(feature = "testing")]
        {
            self.last_frame = Some((Arc::clone(&scene), (start, end)));
        }
        let mut frame = Frame::new((width, height), self.scale, (start, end));
        let flashes = self.flashes().then(|| damage.clone());
        frame.base = Some((scene, damage));
        frame.changes = changes;
        frame.panes = panes;
        frame.configure = self.configure.take();
        frame.input = self.input.take();
        frame.configured = self.resized_at.take();
        frame.serial = self.layering.frame();
        frame.tells = self.shown.handed(frame.serial);
        frame.marks = marked && !damaged.window();
        self.resized = false;
        if self.drawn.is_none() {
            self.drawn = Some((app.clock)());
            self.guard.first_drawn(guard::now(app));
        }
        #[cfg(feature = "testing")]
        self.handing(self.id, &frame);
        app.render.put(self.id, frame);
        self.draw_surfaces(app, (start, end), &damaged);
        self.planner.built((start, end), shows);
        if let Some(record) = app.runtime.recorder_mut() {
            record.framed(self.root, (start, end), laid_out);
        }
        if let Some(damage) = flashes {
            self.flash(damage.as_ref(), end);
        }
    }

    /// Hands the render thread a frame of `size` pixels, begun at `start` and
    /// to be shown at `shows`, in which only the layers in the person's hand
    /// moved, to `moves`: the window and what each layer shows are as they
    /// were.
    fn draw_hand_moves<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        (size, start, shows): ((u16, u16), u64, u64),
        (moves, panes): (&[(u64, [f64; 2])], Vec<Placed>),
    ) {
        let changes = self.layering.hold(moves);
        let end = (app.clock)();
        let mut frame = Frame::new(size, self.scale, (start, end));
        frame.changes = changes;
        frame.panes = panes;
        frame.input = self.input.take();
        frame.serial = self.layering.frame();
        frame.tells = self.shown.handed(frame.serial);
        #[cfg(feature = "testing")]
        self.handing(self.id, &frame);
        app.render.put(self.id, frame);
        self.planner.built((start, end), shows);
    }

    /// Sends what the elements say that have come to rest.
    fn send_settled<P: Platform>(&mut self, app: &mut Common<P>) {
        let (sent, view) = (self.tree.take_settled(), self.view.clone());
        let Some(view) = view.filter(|_| !sent.is_empty()) else { return };
        for (path, act) in &sent {
            app.runtime.send_act(self.root, &view, path, act, crate::Origin::App);
        }
        self.run_batch(app);
    }

    /// Hands the screen reader what changed of the window's tree, while
    /// one listens: the whole tree first. The tree is described as last
    /// laid out, so a window waiting for its frame is described once that
    /// frame is built.
    fn describe<P: Platform>(&mut self, app: &mut Common<P>) {
        if !self.open || self.tree.needs_layout() {
            return;
        }
        self.read_layers();
        if self.reader
            && let Some(update) = self.tree.access(&self.title)
            && let Err(error) = app.platform.access(self.id, update)
        {
            log::info(format_args!("the screen reader could not be told of the window: {error}"));
        }
        self.describe_dialogs(app);
    }

    /// Takes what the render thread reported of one of the window's
    /// surfaces: motions that arrived, and rows its scroll layers want.
    pub(crate) fn reported<P: Platform>(&mut self, app: &mut Common<P>, report: Report) {
        match report {
            Report::Settled { frame, arrived, .. } => {
                for arrived in arrived {
                    self.scroll_settled(arrived, frame);
                    // An element's layer that arrived is painted flat
                    // again in the frame that removes it.
                    if let Some(serial) =
                        self.layering.element_arrived(arrived.layer, arrived.property, frame)
                    {
                        self.tree.element_arrived(serial);
                    }
                }
            }
            Report::Wants(_, wanted) => {
                for (layer, _) in wanted {
                    self.scroll_wants(app, layer);
                }
            }
            Report::Sent(_, views) => {
                for view in views {
                    self.loop_sent(app, view);
                }
            }
            Report::Drawn(_, frame) => self.shown.drawn = self.shown.drawn.max(frame),
            Report::Failed(_, why) => {
                log::info(format_args!("the window's frame could not be drawn: {why}"));
            }
            // No hidden window waits on its spare buffer, and the app host
            // takes the reports of the render thread as a whole.
            Report::Spare(..) | Report::Weighed(_) | Report::Gone => {}
        }
    }

    /// Has the pointer show as `shape` over the window, or over the
    /// surface it is over; while a game's view holds it, as nothing.
    fn set_cursor<P: Platform>(&mut self, app: &mut Common<P>, shape: CursorShape) {
        self.pointer_lock.shape = shape;
        let held = self.pointer_lock.holder().is_some();
        let shape = if held { CursorShape::Hidden } else { shape };
        let window = self.pointer_window();
        if self.pointer.cursor.replace((window, shape)) == Some((window, shape)) {
            return;
        }
        if let Err(error) = app.platform.set_cursor(window, shape) {
            log::info(format_args!("the pointer's shape could not be set: {error}"));
        }
    }
}

/// What `TestApp` reads of the app it drives, and the little it sets that
/// no platform event carries: everything else reaches the windows through
/// the platform's events and [`AppHost::turn`], as it does on windowd.
#[cfg(feature = "testing")]
impl<P: Platform> AppHost<P> {
    /// The platform, which a test pushes events into and reads the screen
    /// reader's tree from.
    pub(crate) fn platform(&self) -> &P {
        &self.app.platform
    }

    /// The platform, to push the person's input and the system's changes
    /// into as its events.
    pub(crate) fn platform_mut(&mut self) -> &mut P {
        &mut self.app.platform
    }

    /// The app's runtime, which a test asks whether work is left.
    pub(crate) fn runtime(&self) -> &Runtime {
        &self.app.runtime
    }

    /// The app's runtime, which a test's `run` sends a command through.
    pub(crate) fn runtime_mut(&mut self) -> &mut Runtime {
        &mut self.app.runtime
    }

    /// The work still going on off the UI thread that a window will hear
    /// of: the app's tasks, the pastes being read, the files looked at, the
    /// drops waiting for their data, the pictures being decoded and what
    /// widgets asked the pool for.
    pub(crate) fn tasks_left(&self) -> usize {
        let left = |window: &WindowHost| {
            let looked = window.looks_left() + window.showing_left();
            window.pastes_left() + looked + window.drag.waiting()
        };
        let windows: usize = self.windows.iter().map(left).sum();
        let asked = self.app.shared.pictures.pending() + crate::pool::ask::waiting();
        self.app.runtime.tasks_left() + windows + asked
    }

    /// When the next frame of any window starts to be built, if one is
    /// wanted.
    pub(crate) fn due(&self) -> Option<u64> {
        self.windows.iter().filter(|window| window.open).filter_map(|window| window.due).min()
    }

    /// Whether the app goes on: a window of it is open, it stays without
    /// one, or it is the desktop.
    pub(crate) fn is_running(&self) -> bool {
        let is_seen = self.windows.iter().any(|window| window.open);
        is_seen || self.is_desktop() || self.goes_on_unseen()
    }

    /// The open windows, in the order they opened.
    pub(crate) fn windows(&self) -> &[WindowHost] {
        &self.windows
    }

    /// Has the elements' motions run on a test's animation clock, which
    /// reads 0, in the open windows and in those that open from now on.
    pub(crate) fn start_motion_clock(&mut self) {
        self.motion_clock = Some(0);
        for window in &mut self.windows {
            window.set_motion_clock(0);
        }
    }

    /// Has the test drive the window at `index` among the open windows.
    pub(crate) fn select(&mut self, index: usize) {
        let Some(window) = self.windows.get(index) else {
            panic!("the app has {} windows open", self.windows.len());
        };
        self.selected = Some(window.public);
    }

    /// Runs `standard` in the window the test drives, as the person does.
    ///
    /// # Errors
    ///
    /// When it cannot run there now: why.
    pub(crate) fn run_standard(&mut self, standard: crate::Standard) -> Result<(), String> {
        let driven = self.driven();
        let window = self.windows.get_mut(driven).ok_or("the app has no window open")?;
        window.enter();
        window.run_standard(&mut self.app, standard)
    }

    /// The place among the open windows of the one the test drives: the
    /// first, until the test names one, and once the one it named closed.
    fn driven(&self) -> usize {
        self.windows
            .iter()
            .position(|window| Some(window.public) == self.selected)
            .unwrap_or_default()
    }

    /// The window the test drives: once every window closed, the last
    /// that closed.
    pub(crate) fn shown(&self) -> &WindowHost {
        let shown = self.windows.get(self.driven()).or_else(|| self.closed.last());
        shown.expect("the app opened a window")
    }

    /// When the last motion of the window that the test drives ends, if one
    /// runs, on frames `step` apart. Those of a window that closed go no
    /// further.
    pub(crate) fn motions_end(&self, step: u64) -> Option<u64> {
        self.windows.get(self.driven())?.tree().motions_end(step)
    }

    /// Runs `seek` on the window the test drives and what the app's
    /// windows share, for a test that looks for a row.
    #[cfg(feature = "testing")]
    pub(crate) fn seeking<R>(
        &mut self,
        seek: impl FnOnce(&mut WindowHost, &mut Common<P>) -> R,
    ) -> Option<R> {
        let driven = self.driven();
        let window = self.windows.get_mut(driven)?;
        window.enter();
        Some(seek(window, &mut self.app))
    }

    /// The window the test drives, to set what it keeps for a test.
    pub(crate) fn shown_mut(&mut self) -> &mut WindowHost {
        let driven = self.driven();
        let shown = self.windows.get_mut(driven).or_else(|| self.closed.last_mut());
        shown.expect("the app opened a window")
    }

    /// The names of the driven window's undo steps, or of its redo steps
    /// when `redo`, the next first.
    pub(crate) fn undo_names(&self, redo: bool) -> Vec<String> {
        self.shown().undo_names(&self.app, redo)
    }

    /// What the driven window's Undo, or Redo, would undo, as its menu
    /// item reads.
    pub(crate) fn undo_label(&self, redo: bool) -> String {
        self.shown().undo_label(&self.app, redo)
    }

    /// Opens the details of the element at `path` of the driven window.
    pub(crate) fn show_details(&mut self, path: &[usize]) -> bool {
        let (window, app) = self.split();
        window.show_details(app, path)
    }

    /// A finger touches, or lifts from, the driven window's surface
    /// `surface` at `at`.
    pub(crate) fn touch(&mut self, surface: WindowId, at: (f64, f64), down: bool, time: Duration) {
        let (window, app) = self.split();
        window.touch(app, surface, at, down, time);
    }

    /// Answers the driven window's emoji picker with `text`.
    pub(crate) fn answer_emoji(&mut self, text: Option<String>) -> bool {
        let (window, app) = self.split();
        window.answer_emoji(app, text)
    }

    /// The person's own dialog open in the driven window.
    pub(crate) fn open_dialog(&self) -> Option<DialogKind> {
        self.open_chooser()
            .or_else(|| self.open_print())
            .or_else(|| self.shown().emoji.is_open().then_some(DialogKind::EmojiPicker))
    }

    /// Drops what [`Self::hold_files`] holds over the driven window.
    pub(crate) fn drop_held(&mut self) {
        let (window, app) = self.split();
        window.drop_held(app);
    }

    /// Holds `paths` from outside the app at `at` over the driven window.
    pub(crate) fn hold_files(&mut self, at: crate::layout::Point, paths: &[std::path::PathBuf]) {
        let (window, app) = self.split();
        window.hold_files(app, at, paths);
    }

    /// The serial of each element of the driven window that drags with no
    /// keyboard twin, and what names it.
    pub(crate) fn drags_without_twin(&mut self) -> Vec<(u64, String)> {
        let (window, app) = self.split();
        window.drags_without_twin(app)
    }

    /// The serial of each element of the driven window whose gesture has no
    /// other way, what names it, and the gesture.
    pub(crate) fn gestures_alone(&mut self) -> Vec<(u64, String, Lone)> {
        let (window, app) = self.split();
        window.gestures_alone(app)
    }

    /// The numbers of the driven window's controls that do the same, those
    /// of each command together.
    pub(crate) fn controls_alike(&mut self) -> Vec<Vec<u32>> {
        let (window, app) = self.split();
        window.controls_alike(app)
    }

    /// The window the test drives, with what the app's windows share.
    pub(crate) fn split(&mut self) -> (&mut WindowHost, &mut Common<P>) {
        let driven = self.driven();
        let shown = self.windows.get_mut(driven).or_else(|| self.closed.last_mut());
        let window = shown.expect("the app opened a window");
        window.enter();
        (window, &mut self.app)
    }

    /// The sounds and haptics the app asked for so far, in order.
    pub(crate) fn feedback(&self) -> &[Feedback] {
        &self.app.feedback
    }

    /// What the source of the last drag that ended was told.
    pub(crate) fn drag_told(&self) -> Option<Option<crate::drag::DropOperation>> {
        self.app.drag_told
    }

    /// Wakes the render thread to read its presenter: the platform with
    /// no screen shows a frame without a wake of its own.
    pub(crate) fn wake_render(&self) {
        self.app.render.waker().wake();
    }

    /// The driven window's recent frames, as the render thread recorded
    /// them.
    pub(crate) fn timeline(&self) -> Vec<Record> {
        self.timeline_of(self.shown().id)
    }

    /// The recent frames of `window`, as [`Host::timeline`].
    pub(crate) fn timeline_of(&self, window: WindowId) -> Vec<Record> {
        self.app.render.timeline(window)
    }

    /// Lays every window out right to left or left to right whatever the
    /// person's languages say, or as they say with `None`.
    pub(crate) fn set_direction(&mut self, direction: Option<Direction>) {
        for window in &mut self.windows {
            window.direction = direction;
            window.enter();
            window.retheme(&mut self.app);
        }
    }

    /// Draws the driven window's next frame with the lists' rows in it
    /// rather than in layers of their own, which a test's picture shows,
    /// or back in layers.
    pub(crate) fn draw_flat(&mut self, flat: bool) {
        let (window, app) = self.split();
        window.layered = !flat;
        window.tree.repaint_window();
        let now = (app.clock)();
        window.draw(app, now);
    }

    /// Draws the driven window's next frame as [`AppHost::draw_flat`] does,
    /// and has it and those after it tell all their words.
    #[cfg(feature = "preview")]
    pub(crate) fn draw_told(&mut self) {
        self.split().0.tree.tell_words();
        self.draw_flat(true);
    }
}

/// What `TestApp` reads of one of the app's windows.
#[cfg(feature = "testing")]
impl WindowHost {
    /// The window's ID on the platform.
    pub(crate) fn window(&self) -> WindowId {
        self.id
    }

    /// The window's ID for the app's code.
    pub(crate) fn public(&self) -> PublicId {
        self.public
    }

    /// The window's root component.
    pub(crate) fn root(&self) -> InstanceId {
        self.root
    }

    /// The window's widgets, as last laid out.
    pub(crate) fn tree(&self) -> &WindowTree {
        &self.tree
    }

    /// The window's tree, for a test that reads what it would tell the
    /// screen reader.
    pub(crate) fn tree_mut(&mut self) -> &mut WindowTree {
        &mut self.tree
    }

    /// The window's view as last shown, whose paths are the tree's.
    pub(crate) fn view(&self) -> Option<&Rc<Node>> {
        self.view.as_ref()
    }

    /// The window's size in points, as last configured.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// Whether the window is still open.
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// When the next frame starts to be built, if one is wanted.
    pub(crate) fn due(&self) -> Option<u64> {
        self.due
    }

    /// Keeps the frames handed to the render thread from now on, the
    /// window's and its surfaces', for a test to draw on a render rig.
    #[cfg(test)]
    pub(crate) fn keep_frames(&mut self) {
        self.handed = Some(Vec::new());
    }

    /// The frames kept since [`WindowHost::keep_frames`] or the last look,
    /// each with the window or surface it is of, oldest first.
    #[cfg(test)]
    pub(crate) fn kept_frames(&mut self) -> Vec<(WindowId, Frame)> {
        self.handed.as_mut().map_or_else(Vec::new, std::mem::take)
    }

    /// Has element motions drawn at `time`, a test's animation clock in
    /// nanoseconds, rather than at the frames' clock.
    pub(crate) fn set_motion_clock(&mut self, time: u64) {
        self.motion_clock = Some(time);
    }

    /// The scene of the last frame handed to the render thread.
    pub(crate) fn scene(&self) -> Option<&Arc<Scene>> {
        self.last_frame.as_ref().map(|(scene, _)| scene)
    }

    /// When the last frame handed to the render thread started and
    /// finished being built, on the frames' clock.
    pub(crate) fn last_built(&self) -> Option<(u64, u64)> {
        self.last_frame.as_ref().map(|(_, built)| *built)
    }

    /// Whether the window is open and the window server shows it.
    pub(crate) fn is_in_sight(&self) -> bool {
        self.open && !self.state.suspended
    }
}

/// Whether a window in `state` fills its screen or a part of it, at a size
/// that is not its own.
fn fills(state: WindowState) -> bool {
    state.fullscreen || state.maximized || state.tiled
}

/// Whether `event` is the person's own use of a window. A key that comes up
/// is the end of one that went down there, or elsewhere.
fn is_the_person_s(event: &Event) -> bool {
    match event {
        Event::Key(key) => key.pressed,
        Event::Pointer(_) | Event::Motion(_) | Event::Act { .. } | Event::TextInput { .. } => true,
        _ => false,
    }
}

/// Each command `node`'s subtree, at `path`, holds, with the path of its
/// element: a control's own, and those an element offers.
fn held_commands(node: &Node, path: &mut Vec<usize>, into: &mut Vec<(Vec<usize>, Act)>) {
    if let Kind::Widget(kind) = &node.kind {
        let own = kind.command().cloned().into_iter().chain(kind.sends());
        into.extend(own.map(|act| (path.clone(), act)));
    }
    into.extend(node.offers.iter().map(|act| (path.clone(), act.clone())));
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        held_commands(child, path, into);
        path.pop();
    }
}

/// Undo and Redo where `node` or what is in it shows them.
fn held_standards(node: &Node, into: &mut Vec<crate::Standard>) {
    if let Kind::Widget(kind) = &node.kind {
        into.extend(kind.standard());
    }
    node.children.iter().for_each(|child| held_standards(child, into));
}

/// Whether `asked` are the commands of `kept` in the same order, each
/// with the same answer.
fn same_states(asked: &[(Act, CommandState)], kept: &[(Act, CommandState)]) -> bool {
    asked.len() == kept.len()
        && asked
            .iter()
            .zip(kept)
            .all(|((asked, now), (kept, then))| now == then && asked.command.same(&*kept.command))
}

/// The widgets' answer to whether a command can run: the one asked for
/// the command in `states`, and yes for any other.
fn answers(states: &Rc<Vec<(Act, CommandState)>>) -> CommandStates {
    let states = Rc::clone(states);
    Rc::new(move |command| {
        states
            .iter()
            .find(|(act, _)| act.command.same(command))
            .map_or_else(CommandState::available, |(_, state)| state.clone())
    })
}

/// What was last drawn of a window or of a surface, which what is drawn next
/// is compared with.
#[derive(Clone)]
struct Drawn {
    /// Its device pixels.
    size: (u16, u16),
    scene: Arc<Scene>,
}

impl Drawn {
    /// The pixels where it looks different from `last`: none when any may,
    /// as at another size, or where nothing was drawn before.
    fn changes_from(&self, last: Option<&Drawn>) -> Option<Damage> {
        let last = last.filter(|last| last.size == self.size)?;
        self.scene.changes_from(&last.scene)
    }
}

/// Nanoseconds of `time`, as many as a `u64` holds.
fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

/// The reports, whole after any panic: each change to them is one push.
fn lock(reports: &Mutex<Vec<Report>>) -> std::sync::MutexGuard<'_, Vec<Report>> {
    reports.lock().unwrap_or_else(PoisonError::into_inner)
}
