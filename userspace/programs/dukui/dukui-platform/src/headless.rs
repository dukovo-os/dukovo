// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The platform with no screen, for tests and for DukUI's own
//! `TestApp`.
//!
//! A window opens configured at once, as asked, active and at a scale of
//! 1 or the one [`Headless::with_scale`] names. A frame is kept, with
//! its damage, and shows at the next [`Headless::tick`], which is the
//! screen's refresh. What the window server would tell the app, a test
//! pushes with [`Headless::push`]. Nothing here reads a clock or starts
//! a thread, so a test of an app is the same each time it runs.
//!
//! Its presenter keeps buffers in memory by the same rules as on windowd
//! (`crate::ledger`), so a test counts the buffers a render thread makes
//! and holds. The screen holds the buffer it shows until another frame
//! shows at a tick, and lets go then.
//!
//! The input method is the test's too: the platform keeps the field state
//! the app last handed it for each window ([`Headless::text_input`]), and
//! what the input method types is pushed with
//! [`Headless::push_text_input`]. The primary selection is a second
//! in-memory clipboard ([`Headless::memory_primary_selection`]), which
//! serves a paste at the next turn, as windowd has the app serve it, and
//! refuses every selection while middle-click paste is off
//! ([`Headless::set_middle_click_paste`]).
//!
//! A window that holds the pointer has it at the next turn, unless
//! [`Headless::refuse_pointer_holds`] says otherwise, and loses it with the
//! keyboard, as on windowd (`pointer_lock`).
//!
//! A screen reader listens to a window once a test says so
//! ([`Headless::listen`]): the window's tree is then written as the
//! Wayland platform writes it, read back as the reader reads it, and kept
//! ([`Headless::tree`]); a test asks the reader's actions of its nodes
//! with [`Headless::ask`].
//!
//! Popups are placed by windowd's rule against a screen a test sets
//! ([`Headless::set_screen`]), with the app's windows at its corner; a
//! press in another program, which dismisses every popup that grabs, is
//! [`Headless::press_elsewhere`] (`popups`). The desktop's own platform,
//! with its panels, is [`Headless::desktop`] (`panels`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::io;
use std::mem;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use reading::tree::{Say, Tree, Update};
use window_protocols::accessibility::Action;

use crate::access::{Listener, WHOLE_MOST};
use crate::capture::pretend::Asked;
use crate::clipboard::Memory;
use crate::ledger::{Choice, Ledger, MOST, Shape};
use crate::present::{Canvas, Commit, Held, LARGEST, PIXEL, Presenter};
use crate::shell::{PanelManner, PanelPlace, Pictured, ShellRequest};
use crate::{
    Area, BarRoom, Claim, Clipboard, CursorShape, DragOut, DropEffect, Event, Frame, FrameAct,
    FrameState, Hints, Interest, Limits, Look, OverFrame, Placement, Platform, PlatformError, Rect,
    Role, Shortcut, Size, Spots, Stale, TabAct, TabGroup, TextInputEvent, TextInputState, Wait,
    Why, WindowAnswer, WindowId, WindowOptions, WindowState, look_among,
};

mod capture;
mod drag;
mod panels;
mod pointer_lock;
mod popups;
mod tabs;
mod terminal_pane;

pub use capture::ColorAsked;
pub use drag::Brought;
pub use terminal_pane::Pane;

/// A frame the platform was handed, as the screen would have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The frame's number.
    pub number: u64,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its pixels, row by row.
    pub pixels: Vec<u32>,
    /// What changed since the frame before, or nothing for all of it.
    pub damage: Vec<Rect>,
    /// The scale its commit named, if it was committed through the
    /// presenter.
    pub scale: Option<f64>,
    /// Whether its commit said that every pixel is opaque.
    pub covers: bool,
}

/// A window with no screen to be on.
#[derive(Debug)]
struct Screenless {
    app_id: String,
    title: String,
    name: Option<String>,
    cursor: CursorShape,
    listener: Listener,
    /// The window's tree as a reader that listens keeps it.
    tree: Tree,
    /// What the reader was asked to say that no node of the tree is.
    heard: Vec<Say>,
    role: Role,
    /// Where a popup is against its parent, or a panel among the screens.
    place: Option<Area>,
    /// The size it was last configured to, and the one it had before it
    /// filled the screen.
    size: Size,
    before_full: Option<Size>,
    /// Whether it filled the screen before it first showed, so that the
    /// window server has no size for it to go back to.
    opened_full: bool,
    /// The scale a panel was last told, its screen's.
    scale: f64,
    /// How a panel is.
    manner: PanelManner,
    limits: Limits,
    above: bool,
    hints: Hints,
    /// Whether the app asks for a part of the title bar, whether it has
    /// it, how many rows the bar then has of the window's, and what the app
    /// draws over the frame.
    asks_bar: bool,
    shares_bar: bool,
    bar_rows: u32,
    over: OverFrame,
    /// Which windows it goes with as tabs.
    tabs: Option<TabGroup>,
    /// What its taskbar button was told.
    progress: Option<f64>,
    attention: bool,
}

/// A window's frames as the screen has them.
#[derive(Debug, Default)]
struct Glass {
    shown: Option<Shown>,
    /// The number of the frame that shows at the next tick, and the
    /// buffer it is in: none for one of one color or one handed over
    /// whole.
    waiting: Option<(u64, Option<usize>)>,
    /// The buffer the screen shows, which it holds.
    showing: Option<usize>,
    ledger: Ledger,
    /// The buffers' memory, by slot: empty where none is made.
    buffers: [Vec<u8>; MOST],
    reserve: Option<(u32, u32)>,
    lent: Option<usize>,
    spare: Option<usize>,
    /// A canvas was refused for want of a buffer, so a release is told.
    starved: bool,
    /// The configures the presenter was told were taken, in turn.
    acknowledged: Vec<u32>,
    /// Where its frames last said that its panes are, by their numbers.
    panes: BTreeMap<u32, [i32; 4]>,
}

impl Glass {
    /// Drops the buffers the screen does not hold.
    fn drop_free(&mut self) {
        for slot in self.ledger.free() {
            self.drop_slot(slot);
        }
        self.spare = None;
    }

    fn drop_slot(&mut self, slot: usize) {
        self.buffers[slot] = Vec::new();
        self.ledger.dropped(slot);
    }

    /// Takes out the memory of the buffer of `slot`, of `shape`, with
    /// that of the newest frame's buffer to catch up from, for the
    /// presenter to lend: a canvas cannot borrow from behind the lock.
    fn lend_out(&mut self, window: WindowId, slot: usize, shape: Shape) -> Out {
        let last = self.ledger.last_for(slot, &shape);
        Out {
            window,
            slot,
            shape,
            behind: self.ledger.behind(slot),
            pixels: mem::take(&mut self.buffers[slot]),
            last: last.map(|last| (last, mem::take(&mut self.buffers[last]))),
        }
    }

    /// Takes the buffer `choice` names for a frame of `shape`.
    fn take(&mut self, choice: Choice, shape: Shape) -> Option<usize> {
        let slot = match choice {
            Choice::Use(slot) => return Some(slot),
            Choice::Wait => return None,
            Choice::Recut(slot) => slot,
            Choice::Make(slot) => {
                self.ledger.dropped(slot);
                self.buffers[slot] = vec![0; shape.memory];
                slot
            }
        };
        self.ledger.shaped(slot, shape);
        Some(slot)
    }

    /// Has `shown`, in the buffer `slot`, show at the next tick, in place
    /// of a frame that never showed. Returns the number of that frame.
    fn hand_over(&mut self, shown: Shown, slot: Option<usize>) -> Option<u64> {
        let replaced = self.waiting.replace((shown.number, slot));
        self.shown = Some(shown);
        let (number, buffer) = replaced?;
        // The screen lets go at once of a buffer it never showed.
        if let Some(buffer) = buffer.filter(|buffer| Some(*buffer) != slot) {
            self.ledger.released(buffer);
        }
        Some(number)
    }
}

/// The memory of a buffer the presenter lent, and of the one it catches
/// up from, until it is put back.
#[derive(Debug)]
struct Out {
    window: WindowId,
    slot: usize,
    shape: Shape,
    behind: Stale,
    pixels: Vec<u8>,
    last: Option<(usize, Vec<u8>)>,
}

impl Out {
    fn canvas(&mut self) -> Canvas<'_> {
        let bytes = self.shape.bytes();
        Canvas {
            width: self.shape.size.0,
            height: self.shape.size.1,
            stride: self.shape.stride,
            pixels: &mut self.pixels[..bytes],
            behind: self.behind.clone(),
            last: self.last.as_ref().map(|(_, last)| &last[..bytes]),
            direct: true,
        }
    }
}

/// What the platform and its presenter share: the screen.
#[derive(Debug, Default)]
struct Screen {
    windows: BTreeMap<WindowId, Glass>,
    /// What the screen tells of frames, for whoever presents.
    told: VecDeque<Event>,
}

fn locked(screen: &Mutex<Screen>) -> MutexGuard<'_, Screen> {
    screen.lock().unwrap_or_else(PoisonError::into_inner)
}

fn refused(why: &str) -> PlatformError {
    PlatformError::Io(io::Error::new(io::ErrorKind::InvalidInput, why.to_owned()))
}

/// The platform with no screen.
#[derive(Debug)]
pub struct Headless {
    windows: BTreeMap<WindowId, Screenless>,
    events: VecDeque<Event>,
    screen: Arc<Mutex<Screen>>,
    /// A render thread took the presenter.
    taken: bool,
    /// The count the taskbar was told of last.
    badge: u32,
    scale: f64,
    next_window: u32,
    clipboard: Arc<Memory>,
    primary: Arc<Memory>,
    /// What the app last told the input method of each window's focused
    /// field, for the windows that have one.
    text_inputs: BTreeMap<WindowId, TextInputState>,
    /// The windows that hold the desktop's keys.
    every_key: BTreeSet<WindowId>,
    /// The window that holds the pointer, and whether one may.
    pointer_lock: pointer_lock::PointerLock,
    /// Where the app last said each window's focus and text cursor are,
    /// for the windows that said.
    spots: BTreeMap<WindowId, Spots>,
    /// How many times an app told where its spots are, in any window.
    spots_told: usize,
    /// What the person was asked for, each by its name in the manifest with
    /// the app's reason, in order.
    permissions_asked: Vec<(String, String)>,
    /// The keys the commands were given, by command ID.
    shortcuts: BTreeMap<String, String>,
    /// The proposals not yet answered: a window server answers when the
    /// app next listens, so a test may keep a key first.
    proposed: Vec<(String, String)>,
    /// The labels the proposals named the commands by.
    labels: BTreeMap<String, String>,
    /// The keys that proposals are refused for.
    kept_keys: Vec<String>,
    /// The screen's area in points, which popups are kept within: the
    /// app's toplevels have their corner at its origin.
    screen_area: Area,
    /// Whether a popup open is moved when asked, as a window server
    /// with `xdg_wm_base` version 3 or later does.
    moves_popups: bool,

    /// The room of the title bars it shares with the apps, if it does.
    title_bars: Option<BarRoom>,
    /// What the apps asked for the frames of their windows.
    frame_acts: Vec<(WindowId, FrameAct)>,

    /// The windows that share a frame as tabs.
    frames: tabs::Frames,

    /// The drag that is under way, the app's or another program's.
    drag: Option<drag::Drag>,
    /// The window with the keyboard, which the app last brought forward or
    /// a popup grabbed.
    active: Option<WindowId>,
    /// On whose behalf each window came forward last.
    claims: BTreeMap<WindowId, Claim>,
    /// The app's `unsaved`, in order: each sign-out's serial and the
    /// window it named.
    unsaved: Vec<(u32, WindowId)>,
    verifications: Vec<(u32, WindowId, String, u32)>,
    /// The captures of the screen the app asked for.
    captures: Vec<Asked>,
    /// The colors that the person was asked to point at.
    colors: Vec<ColorAsked>,
    /// The panes of Terminal that the app opened, and whether the window
    /// server has none to give.
    panes: Vec<Pane>,
    lacks_panes: bool,
    /// The serials of the sign-outs the app said it was done with.
    signed_out: Vec<u32>,
    /// How often the app asked for the service that answers AI clients.
    services_wanted: usize,
    /// The addresses the app handed to the system to open.
    links_opened: Vec<String>,
    /// How many tokens of a press the app asked for.
    press_tokens: u32,
    /// Whether it opens no link, as a window server that knows no browser.
    opens_no_links: bool,
    /// The other programs' processes that have a window, and those whose
    /// window the app showed the person.
    windowed: BTreeSet<u64>,
    windows_shown: Vec<u64>,
    server: Server,
    /// The desktop's half, for an app that is the desktop.
    desk: Option<panels::Desk>,
}

/// How the window server of a platform with no screen is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Server {
    #[default]
    Up,
    /// It ended, which the app's next wait says.
    Ended,
    /// It is away, and the app knows.
    Away,
    /// It is there again, for the app to connect to.
    Back,
}

impl Default for Headless {
    /// A platform whose windows are at a scale of 1.
    fn default() -> Headless {
        Headless::with_scale(1.0)
    }
}

impl Headless {
    /// A platform whose windows are configured at `scale` pixels to a
    /// point.
    pub fn with_scale(scale: f64) -> Headless {
        Headless {
            windows: BTreeMap::new(),
            events: VecDeque::new(),
            screen: Arc::default(),
            taken: false,
            badge: 0,
            scale,
            next_window: 1,
            clipboard: Arc::default(),
            primary: Arc::new(Memory::serving_later()),
            text_inputs: BTreeMap::new(),
            every_key: BTreeSet::new(),
            pointer_lock: pointer_lock::PointerLock::default(),
            spots: BTreeMap::new(),
            spots_told: 0,
            permissions_asked: Vec::new(),
            shortcuts: BTreeMap::new(),
            proposed: Vec::new(),
            labels: BTreeMap::new(),
            kept_keys: Vec::new(),
            screen_area: popups::SCREEN,
            moves_popups: true,
            title_bars: None,
            frame_acts: Vec::new(),
            frames: tabs::Frames::default(),
            drag: None,
            active: None,
            claims: BTreeMap::new(),
            unsaved: Vec::new(),
            verifications: Vec::new(),
            captures: Vec::new(),
            colors: Vec::new(),
            panes: Vec::new(),
            lacks_panes: false,
            signed_out: Vec::new(),
            services_wanted: 0,
            links_opened: Vec::new(),
            press_tokens: 0,
            opens_no_links: false,
            windowed: BTreeSet::new(),
            windows_shown: Vec::new(),
            server: Server::Up,
            desk: None,
        }
    }

    /// The window server ends, as when it crashes: the app's next wait
    /// says that it is gone, and no connection is made until
    /// [`Headless::start_server`].
    pub fn end_server(&mut self) {
        self.server = Server::Ended;
    }

    /// The window server is there again: the app's next
    /// [`Platform::reconnect`] succeeds. It knows no windows and no
    /// captures, and its clipboard is empty.
    pub fn start_server(&mut self) {
        self.server = Server::Back;
        self.captures.clear();
        self.colors.clear();
        self.panes.clear();
    }

    /// Has the app be told `event`, after what it was told already.
    pub fn push(&mut self, event: Event) {
        self.note_act(&event);
        let unfocused = match event {
            Event::Focus { window, focused: false } => Some(window),
            _ => None,
        };
        self.events.push_back(event);
        if let Some(window) = unfocused {
            self.end_pointer_hold(window);
        }
    }

    /// Whether the window server said something the app has not read yet,
    /// such as the size of a window that just opened.
    pub fn has_said(&self) -> bool {
        !self.events.is_empty()
    }

    /// The windows the app said hold a sign-out back, with the sign-out's
    /// serial, in the order it said so.
    pub fn unsaved_told(&self) -> &[(u32, WindowId)] {
        &self.unsaved
    }

    /// The requests to confirm the person that nobody answered yet, each
    /// with its number, window, reason and the milliseconds a yes may be
    /// old.
    pub fn verifications(&self) -> &[(u32, WindowId, String, u32)] {
        &self.verifications
    }

    /// What the person was asked for, each by its name in the manifest with
    /// the app's reason, in order.
    pub fn permissions_asked(&self) -> &[(String, String)] {
        &self.permissions_asked
    }

    /// The oldest request to confirm the person, taken to be answered.
    pub fn take_verification(&mut self) -> Option<u32> {
        (!self.verifications.is_empty()).then(|| self.verifications.remove(0).0)
    }

    /// The serials of the sign-outs the app said it was done with.
    pub fn signed_out_told(&self) -> &[u32] {
        &self.signed_out
    }

    /// How often the app asked for the service that answers AI clients.
    pub fn services_wanted(&self) -> usize {
        self.services_wanted
    }

    /// Has `processes`, of other programs, and no more of them have a
    /// window that the app can find and show.
    pub fn give_windows_to(&mut self, processes: impl IntoIterator<Item = u64>) {
        self.windowed = processes.into_iter().collect();
    }

    /// The processes whose window the app showed the person, in order.
    pub fn windows_shown(&self) -> &[u64] {
        &self.windows_shown
    }

    /// Has it take no link from here on, so that what asks the system
    /// elsewhere can be tried.
    pub fn open_no_links(&mut self) {
        self.opens_no_links = true;
    }

    /// The addresses the app handed to the system to open, in order.
    pub fn links_opened(&self) -> &[String] {
        &self.links_opened
    }

    /// The clipboard, which a test reads what the app copied from and
    /// puts what another program copied into.
    pub fn memory_clipboard(&self) -> &Memory {
        &self.clipboard
    }

    /// The primary selection, which a test reads what the app selected
    /// from and puts what another program selected into.
    pub fn memory_primary_selection(&self) -> &Memory {
        &self.primary
    }

    /// Has the person's middle-click paste on, as it is at first, or off.
    /// Off, the window server refuses the primary selection, as windowd
    /// does: what is selected is dropped, what the app selects is
    /// canceled, and nothing is selected for it to paste. The app has the
    /// handle either way, as windowd always offers the global.
    pub fn set_middle_click_paste(&mut self, on: bool) {
        self.primary.set_refusing(!on);
    }

    /// What the app last told the input method of the field with the
    /// focus in `window`: none while no field has it, or the window is not
    /// open.
    pub fn text_input(&self, window: WindowId) -> Option<&TextInputState> {
        self.text_inputs.get(&window)
    }

    /// Whether `window` asks for the desktop's keys too now.
    pub fn holds_keys(&self, window: WindowId) -> bool {
        self.every_key.contains(&window)
    }

    /// Where the app last said the focus and the text cursor of `window`
    /// are, for a magnifier: nowhere until it said, or once the window is
    /// closed. A headless platform takes them whether or not anything
    /// follows them, so a test sees what windowd would be sent.
    pub fn spots(&self, window: WindowId) -> Spots {
        self.spots.get(&window).copied().unwrap_or_default()
    }

    /// How many times an app told where its focus and text cursor are,
    /// in any window: a test of an app that tells only what moved.
    pub fn spots_told(&self) -> usize {
        self.spots_told
    }

    /// The input method asks `event` of the field with the focus in
    /// `window`, and the app is told. Returns whether it is: an input
    /// method asks nothing of a window with no field in focus.
    pub fn push_text_input(&mut self, window: WindowId, event: TextInputEvent) -> bool {
        if !self.text_inputs.contains_key(&window) {
            return false;
        }
        self.events.push_back(Event::TextInput { window, event });
        true
    }

    /// The window server keeps `key` for itself, as it keeps the keys of
    /// the desktop: a proposal of it is refused, and a command that has it
    /// already loses it, which the app is told.
    pub fn keep_shortcut_key(&mut self, key: &str) {
        self.answer_proposals();
        self.kept_keys.push(key.to_owned());
        let lost: Vec<String> = self
            .shortcuts
            .iter()
            .filter(|(_, given)| given.eq_ignore_ascii_case(key))
            .map(|(command, _)| command.clone())
            .collect();
        for command in lost {
            self.shortcuts.remove(&command);
            self.events.push_back(Event::Shortcut(Shortcut::Lacks { command, why: Why::Kept }));
        }
    }

    /// The key the command `command` was given, if it was given one.
    pub fn shortcut_key(&self, command: &str) -> Option<&str> {
        self.shortcuts.get(command).map(String::as_str)
    }

    /// The label the last proposal of the command `command` gave it, which
    /// the person reads on the window server's card.
    pub fn shortcut_label(&self, command: &str) -> Option<&str> {
        self.labels.get(command).map(String::as_str)
    }

    /// The person chose `key` for the command `command` in place of the
    /// proposed one, and the app is told so. Another program may hold the
    /// proposed key; nothing is checked.
    pub fn choose_shortcut_key(&mut self, command: &str, key: &str) {
        self.answer_proposals();
        self.shortcuts.insert(command.to_owned(), key.to_owned());
        let (command, key) = (command.to_owned(), key.to_owned());
        self.events.push_back(Event::Shortcut(Shortcut::Has { command, key }));
    }

    /// The person presses `key`: the app is told of each command that
    /// has it. Returns whether any did.
    pub fn press_shortcut_key(&mut self, key: &str) -> bool {
        self.tell_key(key, Shortcut::Pressed)
    }

    /// The person lets go of `key`, which the app is told as it is of a
    /// press.
    pub fn release_shortcut_key(&mut self, key: &str) -> bool {
        self.tell_key(key, Shortcut::Released)
    }

    /// The person presses the button of `command` on the app's page in
    /// Settings, which the app is told.
    pub fn press_in_settings(&mut self, command: &str) {
        self.events.push_back(Event::Shortcut(Shortcut::Run(command.to_owned())));
    }

    /// Answers the proposals made since the app last listened: the key as
    /// proposed, or a refusal of a key that is kept.
    fn answer_proposals(&mut self) {
        for (command, key) in mem::take(&mut self.proposed) {
            let told = if self.kept_keys.iter().any(|kept| kept.eq_ignore_ascii_case(&key)) {
                self.shortcuts.remove(&command);
                Shortcut::Lacks { command, why: Why::Kept }
            } else {
                self.shortcuts.insert(command.clone(), key.clone());
                Shortcut::Has { command, key }
            };
            self.events.push_back(Event::Shortcut(told));
        }
    }

    fn tell_key(&mut self, key: &str, told: fn(String) -> Shortcut) -> bool {
        self.answer_proposals();
        let commands: Vec<String> = self
            .shortcuts
            .iter()
            .filter(|(_, given)| given.eq_ignore_ascii_case(key))
            .map(|(command, _)| command.clone())
            .collect();
        let heard = !commands.is_empty();
        self.events.extend(commands.into_iter().map(|command| Event::Shortcut(told(command))));
        heard
    }

    /// The screen refreshes at `time` on the monotonic clock: each
    /// frame handed over since the last refresh shows, the app is told
    /// that it did, and the buffer shown before is let go.
    pub fn tick(&mut self, time: Duration) {
        let mut screen = locked(&self.screen);
        let Screen { windows, told } = &mut *screen;
        for (window, glass) in windows {
            let Some((frame, buffer)) = glass.waiting.take() else { continue };
            let window = *window;
            told.push_back(Event::Presented { window, frame, time, refresh: None });
            let before = mem::replace(&mut glass.showing, buffer);
            if let Some(before) = before.filter(|before| Some(*before) != buffer) {
                glass.ledger.released(before);
                if mem::take(&mut glass.starved) {
                    told.push_back(Event::Free(window));
                }
            }
        }
    }

    /// The last frame the window was handed, which is what its screen
    /// shows from the next tick.
    pub fn shown(&self, window: WindowId) -> Option<Shown> {
        locked(&self.screen).windows.get(&window)?.shown.clone()
    }

    /// The configures the presenter was told the window took, in turn.
    pub fn acknowledged(&self, window: WindowId) -> Vec<u32> {
        let screen = locked(&self.screen);
        screen.windows.get(&window).map_or_else(Vec::new, |glass| glass.acknowledged.clone())
    }

    /// On whose behalf the window last came forward, if the app said.
    pub fn claim(&self, window: WindowId) -> Option<&Claim> {
        self.claims.get(&window)
    }

    /// The ID of the app the window says it is of, if it is open.
    pub fn app_id(&self, window: WindowId) -> Option<&str> {
        self.windows.get(&window).map(|screenless| screenless.app_id.as_str())
    }

    /// The window's title, if it is open.
    pub fn title(&self, window: WindowId) -> Option<&str> {
        self.windows.get(&window).map(|screenless| screenless.title.as_str())
    }

    /// The lasting name the window was given, if it was given one.
    pub fn name(&self, window: WindowId) -> Option<&str> {
        self.windows.get(&window)?.name.as_deref()
    }

    /// The shape the window has the pointer show, if it is open.
    pub fn cursor(&self, window: WindowId) -> Option<CursorShape> {
        self.windows.get(&window).map(|screenless| screenless.cursor)
    }

    /// Has a screen reader listen to the window's tree, or stop: the app
    /// is told when that changes, and a reader that begins anew starts
    /// from an empty tree, as on windowd.
    pub fn listen(&mut self, window: WindowId, listening: bool) {
        let Some(screenless) = self.windows.get_mut(&window) else { return };
        if screenless.listener.listen(listening, false) {
            screenless.tree = Tree::default();
            self.events.push_back(Event::TreeWanted { window, wanted: listening });
        }
    }

    /// The window's tree as a reader that listens keeps it, if the window
    /// is open.
    pub fn tree(&self, window: WindowId) -> Option<&Tree> {
        self.windows.get(&window).map(|screenless| &screenless.tree)
    }

    /// What a reader that listens was asked to say in the window, in order:
    /// what the app announced, and why a key's command cannot run.
    pub fn heard(&self, window: WindowId) -> &[Say] {
        self.windows.get(&window).map_or(&[], |screenless| &screenless.heard)
    }

    /// Has the reader ask `action` of the window's node `node`, with
    /// `argument`, as windowd's `act` and `act_on` do. Returns whether the
    /// app is told: not when nobody listens, the tree holds no such node,
    /// or the argument is not one the action takes.
    pub fn ask(&mut self, window: WindowId, node: u32, action: Action, argument: &str) -> bool {
        let Some(screenless) = self.windows.get(&window) else { return false };
        let Some(request) = screenless.listener.request(node, action, argument) else {
            return false;
        };
        self.events.push_back(Event::Act { window, request });
        true
    }

    /// The limits the window asks to keep.
    pub fn limits(&self, window: WindowId) -> Option<Limits> {
        self.windows.get(&window).map(|screenless| screenless.limits)
    }

    /// Whether the window is kept above the others.
    pub fn is_above(&self, window: WindowId) -> bool {
        self.windows.get(&window).is_some_and(|screenless| screenless.above)
    }

    /// What is said of the window.
    pub fn hints(&self, window: WindowId) -> Option<Hints> {
        self.windows.get(&window).map(|screenless| screenless.hints)
    }

    /// Has the screen share title bars with the room of `bars`, and draw
    /// its frames under what the apps name, or do neither, as at first.
    pub fn set_title_bars(&mut self, bars: Option<BarRoom>) {
        self.title_bars = bars;
        let windows: Vec<WindowId> = self.windows.keys().copied().collect();
        for window in windows {
            self.settle_bar(window);
        }
    }

    /// What the window draws over its frame.
    pub fn over_frame(&self, window: WindowId) -> OverFrame {
        self.windows.get(&window).map_or_default(|screenless| screenless.over)
    }

    /// Makes `window` `size`, not counting the rows of a title bar it
    /// shares, unless it is that already.
    pub fn set_size(&mut self, window: WindowId, mut size: Size) {
        let Some(screenless) = self.windows.get(&window) else { return };
        if screenless.shares_bar {
            size.height += screenless.bar_rows;
        }
        if screenless.size != size {
            self.configure(window, size);
        }
    }

    /// What the apps asked for the frames of their windows, in turn.
    pub fn frame_acts(&self) -> &[(WindowId, FrameAct)] {
        &self.frame_acts
    }

    /// Shares the title bar of `window` if its app asks and the screen
    /// shares them: the bar's rows are then the window's own top rows, and
    /// its size is as much higher.
    fn settle_bar(&mut self, window: WindowId) {
        let rows = self.title_bars.map_or(0, |bar| bar.height);
        let shares = self.title_bars.is_some();
        let Some(screenless) = self.windows.get_mut(&window) else { return };
        if screenless.role != Role::Toplevel {
            return;
        }
        let shares = shares && screenless.asks_bar;
        let mut size = screenless.size;
        match (screenless.shares_bar, shares) {
            (false, true) => size.height += rows,
            (true, false) => size.height = size.height.saturating_sub(screenless.bar_rows),
            _ => {}
        }
        (screenless.shares_bar, screenless.bar_rows) = (shares, rows);
        self.configure(window, size);
    }

    /// What the taskbar was told of the window: how far something in it
    /// is, and whether it asks for the person.
    pub fn on_taskbar(&self, window: WindowId) -> (Option<f64>, bool) {
        self.windows
            .get(&window)
            .map_or((None, false), |screenless| (screenless.progress, screenless.attention))
    }

    /// The count the taskbar was told of last.
    pub fn badge(&self) -> u32 {
        self.badge
    }

    /// Whether the window fills the screen.
    pub fn is_full_screen(&self, window: WindowId) -> bool {
        self.windows.get(&window).is_some_and(|screenless| screenless.before_full.is_some())
    }

    /// The window `window`, which is a toplevel or a dialog.
    fn toplevel_mut(&mut self, window: WindowId) -> Result<&mut Screenless, PlatformError> {
        let screenless = self.window_mut(window)?;
        if matches!(screenless.role, Role::Popup { .. } | Role::Panel(_)) {
            return Err(PlatformError::Lacks("this of what is no window of its own"));
        }
        Ok(screenless)
    }

    /// Tells that `window` is `size` now, in the state it is in.
    fn configure(&mut self, window: WindowId, size: Size) {
        let Some(screenless) = self.windows.get_mut(&window) else { return };
        screenless.size = size;
        self.tell(window, Some(size));
    }

    /// Tells the state that `window` is in, and its `size`, or that the size
    /// is for the app to choose.
    fn tell(&mut self, window: WindowId, size: Option<Size>) {
        let Some(screenless) = self.windows.get(&window) else { return };
        let behind = self.frames.is_behind(window);
        let state = WindowState {
            active: !behind,
            suspended: behind,
            above: screenless.above,
            fullscreen: screenless.before_full.is_some(),
            frame: FrameState {
                bar: self.title_bars,
                shared: screenless.shares_bar,
                goes_on: self.title_bars.is_some(),
            },
            ..WindowState::default()
        };
        let scale = self.scale;
        self.events.push_back(Event::Configure { window, size, state, scale, serial: None });
        self.frame_changed(window);
    }

    fn window_mut(&mut self, window: WindowId) -> Result<&mut Screenless, PlatformError> {
        self.windows.get_mut(&window).ok_or(PlatformError::NoWindow(window))
    }
}

impl Platform for Headless {
    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        if self.server == Server::Ended {
            self.server = Server::Away;
            return Err(PlatformError::Gone);
        }
        if !self.taken {
            self.events.append(&mut locked(&self.screen).told);
        }
        self.events.extend(self.clipboard.take_change().map(Event::Clipboard));
        self.primary.serve_asked();
        self.answer_proposals();
        if self.server != Server::Up {
            self.events.clear();
        }
        Ok(if self.events.is_empty() { Interest::Read } else { Interest::Nothing })
    }

    fn reconnect(&mut self) -> Result<(), PlatformError> {
        if !matches!(self.server, Server::Up | Server::Back) {
            return Err(PlatformError::Gone);
        }
        // The windows of the old connection are gone, and so are its
        // frames, which the presenter of the old one goes on with alone.
        *self = Headless {
            next_window: self.next_window,
            kept_keys: mem::take(&mut self.kept_keys),
            screen_area: self.screen_area,
            moves_popups: self.moves_popups,
            title_bars: self.title_bars,
            events: VecDeque::from([Event::Connected]),
            ..Headless::with_scale(self.scale)
        };
        Ok(())
    }

    fn wait(&self) -> Wait<'_> {
        Wait::Waker
    }

    fn deadline(&self) -> Option<Instant> {
        None
    }

    fn ready(&mut self, _readable: bool, _writable: bool) -> Result<(), PlatformError> {
        Ok(())
    }

    fn events(&mut self) -> Vec<Event> {
        if !self.taken {
            self.events.append(&mut locked(&self.screen).told);
        }
        self.events.extend(self.clipboard.take_change().map(Event::Clipboard));
        self.primary.serve_asked();
        self.answer_proposals();
        if self.server != Server::Up {
            // No one is there to say anything.
            self.events.clear();
        }
        self.events.drain(..).collect()
    }

    fn look(&self) -> Option<&Look> {
        look_among(&self.events)
    }

    fn verify_person(
        &mut self,
        window: WindowId,
        id: u32,
        reason: &str,
        within_ms: u32,
    ) -> Result<(), PlatformError> {
        self.verifications.push((id, window, reason.to_owned(), within_ms));
        Ok(())
    }

    fn capture(
        &mut self,
        id: u32,
        wants: &crate::capture::Wants,
    ) -> Result<Arc<dyn crate::capture::Link>, PlatformError> {
        self.asked_capture(id, wants)
    }

    fn shows_terminals(&self) -> bool {
        !self.lacks_panes
    }

    fn open_pane(
        &mut self,
        pane: u32,
        window: WindowId,
        folder: &str,
        open: &File,
    ) -> Result<Arc<dyn crate::terminal_pane::Link>, PlatformError> {
        self.pane_opened(pane, window, folder, open)
    }

    fn line_in_pane(&mut self, pane: u32, number: u32, line: &str) -> Result<(), PlatformError> {
        self.open_pane_of(pane)?.lines.push((number, line.to_owned()));
        Ok(())
    }

    fn take_pane_back(&mut self, pane: u32) -> Result<(), PlatformError> {
        self.open_pane_of(pane)?.taken_back += 1;
        Ok(())
    }

    /// The screen of a test is the app's own window.
    fn picks_colors(&self) -> bool {
        true
    }

    fn pick_color(
        &mut self,
        id: u32,
        window: WindowId,
        reason: &str,
    ) -> Result<Arc<dyn crate::capture::Link>, PlatformError> {
        self.asked_color(id, window, reason)
    }

    fn ask_permission(&mut self, permission: &str, reason: &str) -> Result<(), PlatformError> {
        self.permissions_asked.push((permission.to_owned(), reason.to_owned()));
        Ok(())
    }

    fn unsaved(&mut self, serial: u32, window: WindowId) {
        self.unsaved.push((serial, window));
    }

    fn signed_out(&mut self, serial: u32) {
        self.signed_out.push(serial);
    }

    fn wants_service(&mut self) {
        self.services_wanted += 1;
    }

    fn find_window(&mut self, process: u64, answer: WindowAnswer) -> Result<(), PlatformError> {
        answer.give(self.windowed.contains(&process));
        Ok(())
    }

    fn show_window_of(&mut self, process: u64) -> Result<(), PlatformError> {
        if self.windowed.contains(&process) {
            self.windows_shown.push(process);
        }
        Ok(())
    }

    /// The window's own number, as there is no surface it could be of.
    fn surface(&self, window: WindowId) -> Option<u32> {
        self.windows.contains_key(&window).then_some(window.0)
    }

    fn open(&mut self, options: &WindowOptions) -> Result<WindowId, PlatformError> {
        self.check_role(options.role)?;
        let window = WindowId(self.next_window);
        self.next_window += 1;
        let screenless = Screenless {
            app_id: options.app_id.clone(),
            title: options.title.clone(),
            name: options.name.clone(),
            cursor: CursorShape::default(),
            listener: Listener::default(),
            tree: Tree::default(),
            heard: Vec::new(),
            role: options.role,
            place: None,
            size: options.size,
            before_full: None,
            opened_full: false,
            scale: self.scale,
            manner: PanelManner::default(),
            limits: options.limits,
            above: options.above,
            hints: options.hints,
            asks_bar: false,
            shares_bar: false,
            bar_rows: 0,
            over: OverFrame::default(),
            tabs: options.tabs.clone().filter(|_| options.role == Role::Toplevel),
            progress: None,
            attention: false,
        };
        self.windows.insert(window, screenless);
        locked(&self.screen).windows.insert(window, Glass::default());
        if let Role::Popup { placement, grab, .. } = options.role {
            self.place_popup(window, &placement);
            if grab {
                self.grab_keyboard(window);
            }
            return Ok(window);
        }
        if let Some(claim) = &options.claim {
            self.claims.insert(window, claim.clone());
        }
        if let Role::Panel(panel) = options.role {
            self.lay(window, &panel);
            if options.claim == Some(Claim::Person) && self.takes_keyboard(window) {
                self.activate(window, Claim::Person)?;
            }
            return Ok(window);
        }
        self.configure(window, options.size);
        if options.role == Role::Toplevel {
            self.open_as_tab(window, options.tabs.as_ref());
        }
        Ok(window)
    }

    fn close(&mut self, window: WindowId) {
        self.close_panes_of(window);
        self.drag_window_closed(window);
        self.return_keyboard(window);
        self.leaves_tabs(window);
        self.text_inputs.remove(&window);
        self.every_key.remove(&window);
        self.pointer_lock.forget(window);
        self.spots.remove(&window);
        self.claims.remove(&window);
        locked(&self.screen).windows.remove(&window);
    }

    fn set_title(&mut self, window: WindowId, title: &str) -> Result<(), PlatformError> {
        title.clone_into(&mut self.window_mut(window)?.title);
        Ok(())
    }

    fn open_link(&mut self, url: &str) -> bool {
        if self.opens_no_links {
            return false;
        }
        self.links_opened.push(url.to_owned());
        true
    }

    /// It is `press-1`, then `press-2`: a window server would judge them.
    fn press_token(&mut self) -> Option<Receiver<String>> {
        let (gives, given) = mpsc::channel();
        self.press_tokens += 1;
        let _ = gives.send(format!("press-{}", self.press_tokens));
        Some(given)
    }

    fn set_name(&mut self, window: WindowId, name: &str) -> Result<(), PlatformError> {
        self.toplevel_mut(window)?.name = Some(name.to_owned());
        Ok(())
    }

    fn resize(&mut self, window: WindowId, size: Size) -> Result<(), PlatformError> {
        let screenless = self.window_mut(window)?;
        if matches!(screenless.role, Role::Panel(_)) {
            return Err(PlatformError::Lacks("a size for a window but its place's"));
        }
        let limits = screenless.limits;
        self.configure(window, limits.fit(size));
        Ok(())
    }

    fn set_limits(&mut self, window: WindowId, limits: Limits) -> Result<(), PlatformError> {
        let screenless = self.toplevel_mut(window)?;
        screenless.limits = limits;
        // A window that fills the screen keeps its size there.
        let (size, full) = (screenless.size, screenless.before_full.is_some());
        let within = limits.fit(size);
        if !full && within != size {
            self.configure(window, within);
        }
        Ok(())
    }

    fn set_above(&mut self, window: WindowId, above: bool) -> Result<(), PlatformError> {
        let screenless = self.toplevel_mut(window)?;
        if mem::replace(&mut screenless.above, above) != above {
            let size = screenless.size;
            self.configure(window, size);
        }
        Ok(())
    }

    fn set_hints(&mut self, window: WindowId, hints: Hints) -> Result<(), PlatformError> {
        self.toplevel_mut(window)?.hints = hints;
        self.part_strangers(window);
        Ok(())
    }

    fn share_title_bar(&mut self, window: WindowId, share: bool) -> Result<(), PlatformError> {
        self.toplevel_mut(window)?.asks_bar = share;
        self.settle_bar(window);
        Ok(())
    }

    fn act_on_tabs(&mut self, window: WindowId, act: TabAct) -> Result<(), PlatformError> {
        self.ask_of_tabs(window, act)
    }

    fn set_over_frame(&mut self, window: WindowId, over: OverFrame) -> Result<(), PlatformError> {
        self.toplevel_mut(window)?.over = over;
        Ok(())
    }

    fn act_on_frame(&mut self, window: WindowId, act: FrameAct) -> Result<(), PlatformError> {
        self.toplevel_mut(window)?;
        self.frame_acts.push((window, act));
        Ok(())
    }

    fn set_progress(&mut self, window: WindowId, done: Option<f64>) -> Result<(), PlatformError> {
        self.toplevel_mut(window)?.progress = done;
        Ok(())
    }

    fn set_badge(&mut self, count: u32) -> Result<(), PlatformError> {
        self.badge = count;
        Ok(())
    }

    fn request_attention(&mut self, window: WindowId) -> Result<(), PlatformError> {
        self.toplevel_mut(window)?.attention = true;
        Ok(())
    }

    fn set_full_screen(&mut self, window: WindowId, full: bool) -> Result<(), PlatformError> {
        let screen = self.screen().unwrap_or_default();
        // It still has to hear of its first size.
        let opens =
            |event: &Event| matches!(event, Event::Configure { window: of, .. } if *of == window);
        let is_opening = self.events.iter().any(opens);
        let screenless = self.toplevel_mut(window)?;
        match (full, screenless.before_full) {
            (true, None) => {
                screenless.before_full = Some(screenless.size);
                screenless.opened_full = is_opening;
                self.configure(window, screen);
            }
            (false, Some(before)) => {
                (screenless.before_full, screenless.size) = (None, before);
                let known = (!screenless.opened_full).then_some(before);
                self.tell(window, known);
            }
            _ => {}
        }
        Ok(())
    }

    fn reposition(&mut self, window: WindowId, placement: &Placement) -> Result<(), PlatformError> {
        if !self.moves_popups {
            return Err(PlatformError::Lacks("a popup's new place"));
        }
        let Role::Popup { placement: placed, .. } = &mut self.window_mut(window)?.role else {
            return Err(refused("only a popup is placed"));
        };
        *placed = *placement;
        self.place_popup(window, placement);
        Ok(())
    }

    fn set_cursor(&mut self, window: WindowId, shape: CursorShape) -> Result<(), PlatformError> {
        self.window_mut(window)?.cursor = shape;
        Ok(())
    }

    fn screen(&self) -> Option<Size> {
        Some(Size { width: self.screen_area.width, height: self.screen_area.height })
    }

    fn present(&mut self, window: WindowId, frame: &Frame<'_>) -> Result<bool, PlatformError> {
        if self.taken {
            return Err(PlatformError::PresenterTaken);
        }
        let whole = (frame.width as usize).checked_mul(frame.height as usize);
        if frame.width == 0 || frame.height == 0 || whole != Some(frame.pixels.len()) {
            return Err(refused("the frame's pixels are not as many as its size says"));
        }
        let mut screen = locked(&self.screen);
        let glass = screen.windows.get_mut(&window).ok_or(PlatformError::NoWindow(window))?;
        let shown = Shown {
            number: frame.number,
            width: frame.width,
            height: frame.height,
            pixels: frame.pixels.to_vec(),
            damage: frame.damage.to_vec(),
            scale: None,
            covers: false,
        };
        if let Some(number) = glass.hand_over(shown, None) {
            screen.told.push_back(Event::Discarded { window, frame: number });
        }
        Ok(true)
    }

    fn access(
        &mut self,
        window: WindowId,
        update: accesskit::TreeUpdate,
    ) -> Result<(), PlatformError> {
        let screenless = self.window_mut(window)?;
        if let Some(bytes) = screenless.listener.take(update, WHOLE_MOST) {
            // The reader reads what a window server would pass it, and
            // drops what it cannot read, as the desktop's reader does.
            if let Some(update) = Update::read(&bytes) {
                screenless.heard.extend(screenless.tree.apply(update).say);
            }
        }
        Ok(())
    }

    fn clipboard(&self) -> Arc<dyn Clipboard> {
        Arc::clone(&self.clipboard) as Arc<dyn Clipboard>
    }

    fn primary_selection(&self) -> Option<Arc<dyn Clipboard>> {
        Some(Arc::clone(&self.primary) as Arc<dyn Clipboard>)
    }

    fn set_text_input(
        &mut self,
        window: WindowId,
        state: Option<&TextInputState>,
    ) -> Result<(), PlatformError> {
        self.window_mut(window)?;
        match state {
            Some(state) => self.text_inputs.insert(window, state.clone()),
            None => self.text_inputs.remove(&window),
        };
        Ok(())
    }

    fn hold_keys(&mut self, window: WindowId, holds: bool) -> Result<(), PlatformError> {
        self.window_mut(window)?;
        if holds {
            self.every_key.insert(window);
        } else {
            self.every_key.remove(&window);
        }
        Ok(())
    }

    fn holds_pointers(&self) -> bool {
        true
    }

    fn hold_pointer(&mut self, window: WindowId, holds: bool) -> Result<(), PlatformError> {
        self.window_mut(window)?;
        self.set_pointer_hold(window, holds);
        Ok(())
    }

    fn set_spots(&mut self, window: WindowId, spots: &Spots) -> Result<(), PlatformError> {
        self.window_mut(window)?;
        self.spots.insert(window, *spots);
        self.spots_told += 1;
        Ok(())
    }

    fn set_pictures(
        &mut self,
        window: WindowId,
        pictures: &[Pictured],
    ) -> Result<(), PlatformError> {
        self.put_pictures(window, pictures)
    }

    fn propose_shortcut(
        &mut self,
        command: &str,
        label: &str,
        key: &str,
    ) -> Result<(), PlatformError> {
        self.labels.insert(command.to_owned(), label.to_owned());
        self.proposed.push((command.to_owned(), key.to_owned()));
        Ok(())
    }

    fn presenter(&mut self) -> Result<Box<dyn Presenter>, PlatformError> {
        if mem::replace(&mut self.taken, true) {
            return Err(PlatformError::PresenterTaken);
        }
        Ok(Box::new(HeadlessPresenter { screen: Arc::clone(&self.screen), out: None }))
    }

    fn start_drag(&mut self, window: WindowId, out: DragOut) -> Result<(), PlatformError> {
        self.start_dragging(window, out)
    }

    fn activate(&mut self, window: WindowId, claim: Claim) -> Result<(), PlatformError> {
        self.window_mut(window)?;
        if !self.takes_keyboard(window) {
            return Err(PlatformError::Lacks("the keyboard for this window"));
        }
        let unasked = claim == Claim::Nobody;
        self.claims.insert(window, claim);
        if unasked {
            return Ok(());
        }
        if let Some(before) = self.active.replace(window).filter(|before| *before != window) {
            self.push(Event::Focus { window: before, focused: false });
        }
        self.push(Event::Focus { window, focused: true });
        self.frames.used(window);
        Ok(())
    }

    fn export(&mut self, window: WindowId) -> Result<(), PlatformError> {
        if !matches!(self.window_mut(window)?.role, Role::Toplevel | Role::Dialog { .. }) {
            return Err(PlatformError::Lacks("this of what is no window of its own"));
        }
        self.push(Event::Exported { window, handle: format!("{window:?}") });
        Ok(())
    }

    fn is_desktop(&self) -> bool {
        self.desk.is_some()
    }

    fn ask_shell(&mut self, request: &ShellRequest, by_person: bool) -> Result<(), PlatformError> {
        self.asked(request, by_person)
    }

    fn place_panel(&mut self, window: WindowId, place: PanelPlace) -> Result<(), PlatformError> {
        self.move_panel(window, place)
    }

    fn set_manner(&mut self, window: WindowId, manner: PanelManner) -> Result<(), PlatformError> {
        self.manner_is(window, manner)
    }

    fn leave_keyboard(&mut self, window: WindowId) -> Result<(), PlatformError> {
        self.take_keyboard_from(window)
    }

    fn set_drop(&mut self, effect: Option<DropEffect>) {
        self.take_effect(effect);
    }

    fn end_drag(&mut self) {
        self.end_dragging();
    }
}

/// The presenter of the platform with no screen.
#[derive(Debug)]
struct HeadlessPresenter {
    screen: Arc<Mutex<Screen>>,
    /// What the last canvas lent.
    out: Option<Out>,
}

impl HeadlessPresenter {
    /// Runs `work` on the screen and the window `window` on it.
    fn with<T>(
        &self,
        window: WindowId,
        work: impl FnOnce(&mut Glass, &mut VecDeque<Event>) -> Result<T, PlatformError>,
    ) -> Result<T, PlatformError> {
        let mut screen = locked(&self.screen);
        let Screen { windows, told } = &mut *screen;
        let glass = windows.get_mut(&window).ok_or(PlatformError::NoWindow(window))?;
        work(glass, told)
    }

    /// Puts back what the last canvas lent.
    fn put_back(&mut self) {
        let Some(out) = self.out.take() else { return };
        let _ = self.with(out.window, |glass, _| {
            glass.buffers[out.slot] = out.pixels;
            if let Some((last, memory)) = out.last {
                glass.buffers[last] = memory;
            }
            Ok(())
        });
    }
}

/// The pixels of the rows of `bytes`, `stride` apart, `size` pixels.
fn words(bytes: &[u8], stride: usize, size: (u32, u32)) -> Vec<u32> {
    let width = size.0 as usize * PIXEL;
    let rows = bytes.chunks(stride).take(size.1 as usize);
    rows.flat_map(|row| {
        row[..width].as_chunks::<PIXEL>().0.iter().map(|pixel| u32::from_ne_bytes(*pixel))
    })
    .collect()
}

impl Presenter for HeadlessPresenter {
    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        let told = locked(&self.screen).told.is_empty();
        Ok(if told { Interest::Read } else { Interest::Nothing })
    }

    fn wait(&self) -> Wait<'_> {
        Wait::Waker
    }

    fn ready(&mut self, _readable: bool, _writable: bool) -> Result<(), PlatformError> {
        Ok(())
    }

    fn events(&mut self) -> Vec<Event> {
        locked(&self.screen).told.drain(..).collect()
    }

    fn canvas(
        &mut self,
        window: WindowId,
        width: u32,
        height: u32,
    ) -> Result<Option<Canvas<'_>>, PlatformError> {
        if width == 0 || height == 0 {
            return Err(refused("a frame has no pixels"));
        }
        if width > LARGEST || height > LARGEST {
            return Err(refused("a frame is larger than any picture a screen shows"));
        }
        self.put_back();
        let out = self.with(window, |glass, _| {
            let shape = Shape::of((width, height), glass.reserve);
            let Some(slot) = glass.take(glass.ledger.choose(&shape), shape) else {
                glass.starved = true;
                return Ok(None);
            };
            glass.lent = Some(slot);
            Ok(Some(glass.lend_out(window, slot, shape)))
        })?;
        Ok(out.map(|out| self.out.insert(out).canvas()))
    }

    fn commit(&mut self, window: WindowId, commit: &Commit<'_>) -> Result<(), PlatformError> {
        self.put_back();
        self.with(window, |glass, told| {
            let slot = glass.lent.take().ok_or_else(|| refused("no canvas was given to commit"))?;
            let shape = glass.ledger.shape(slot).ok_or_else(|| refused("the buffer is gone"))?;
            glass.ledger.send(slot, commit.damage);
            if let Some(serial) = commit.configure {
                glass.acknowledged.push(serial);
            }
            glass.panes.extend(commit.panes.iter().map(|placed| (placed.pane, placed.place)));
            let shown = Shown {
                number: commit.number,
                width: shape.size.0,
                height: shape.size.1,
                pixels: words(&glass.buffers[slot], shape.stride, shape.size),
                damage: commit.damage.to_vec(),
                scale: Some(commit.scale),
                covers: commit.covers,
            };
            if let Some(number) = glass.hand_over(shown, Some(slot)) {
                told.push_back(Event::Discarded { window, frame: number });
            }
            Ok(())
        })
    }

    fn commit_color(
        &mut self,
        window: WindowId,
        argb: u32,
        size: (u32, u32),
        commit: &Commit<'_>,
    ) -> Result<bool, PlatformError> {
        self.put_back();
        self.with(window, |glass, told| {
            glass.lent = None;
            glass.ledger.sent_elsewhere();
            if let Some(serial) = commit.configure {
                glass.acknowledged.push(serial);
            }
            glass.panes.extend(commit.panes.iter().map(|placed| (placed.pane, placed.place)));
            let pixels = vec![argb; size.0 as usize * size.1 as usize];
            let shown = Shown {
                number: commit.number,
                width: size.0,
                height: size.1,
                pixels,
                damage: commit.damage.to_vec(),
                scale: Some(commit.scale),
                covers: commit.covers,
            };
            if let Some(number) = glass.hand_over(shown, None) {
                told.push_back(Event::Discarded { window, frame: number });
            }
            Ok(true)
        })
    }

    fn configured(&mut self, window: WindowId, serial: u32) -> Result<(), PlatformError> {
        self.with(window, |glass, _| {
            glass.acknowledged.push(serial);
            Ok(())
        })
    }

    fn spare(&mut self, window: WindowId) -> Result<Option<Canvas<'_>>, PlatformError> {
        self.put_back();
        let out = self.with(window, |glass, _| {
            let ledger = &glass.ledger;
            let Some(shape) = ledger.newest().and_then(|slot| ledger.shape(slot)) else {
                return Ok(None);
            };
            if ledger.free().iter().any(|slot| ledger.shape(*slot) == Some(shape)) {
                return Ok(None);
            }
            let Some(slot) = glass.take(glass.ledger.choose(&shape), shape) else {
                return Ok(None);
            };
            glass.spare = Some(slot);
            Ok(Some(glass.lend_out(window, slot, shape)))
        })?;
        Ok(out.map(|out| self.out.insert(out).canvas()))
    }

    fn caught_up(&mut self, window: WindowId) -> Result<(), PlatformError> {
        self.put_back();
        self.with(window, |glass, _| {
            if let Some(slot) = glass.spare.take() {
                glass.ledger.caught_up(slot);
            }
            Ok(())
        })
    }

    fn free_spare(&mut self, window: WindowId) {
        self.put_back();
        let _ = self.with(window, |glass, _| {
            glass.drop_free();
            Ok(())
        });
    }

    fn free_third(&mut self, window: WindowId) {
        self.put_back();
        let _ = self.with(window, |glass, _| {
            if let Some(slot) = glass.ledger.third() {
                glass.spare = glass.spare.filter(|spare| *spare != slot);
                glass.drop_slot(slot);
            }
            Ok(())
        });
    }

    fn trim(&mut self, window: WindowId) {
        self.free_spare(window);
    }

    fn reserve(&mut self, window: WindowId, screen: Option<(u32, u32)>) {
        let _ = self.with(window, |glass, _| {
            glass.reserve = screen;
            Ok(())
        });
    }

    fn held(&self, window: WindowId) -> Held {
        let screen = locked(&self.screen);
        screen.windows.get(&window).map_or_else(Held::default, |glass| glass.ledger.made(0))
    }

    fn forget(&mut self, window: WindowId) {
        self.put_back();
        let _ = self.with(window, |glass, _| {
            *glass = Glass::default();
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EventLoop;

    fn options() -> WindowOptions {
        WindowOptions {
            title: "Notes".into(),
            app_id: "org.example.notes".into(),
            size: Size { width: 320, height: 200 },
            ..WindowOptions::default()
        }
    }

    fn frame<'a>(number: u64, pixels: &'a [u32], damage: &'a [Rect]) -> Frame<'a> {
        Frame { number, width: 2, height: 2, pixels, damage }
    }

    #[test]
    fn a_window_asked_to_be_another_size_is_configured_to_it() {
        let mut platform = Headless::with_scale(2.0);
        let window = platform.open(&options()).unwrap();
        platform.events();
        let size = Size { width: 640, height: 480 };
        platform.resize(window, size).unwrap();
        let state = WindowState { active: true, ..WindowState::default() };
        assert_eq!(
            platform.events(),
            [Event::Configure { window, size: Some(size), state, scale: 2.0, serial: None }]
        );
        platform.close(window);
        assert!(matches!(platform.resize(window, size), Err(PlatformError::NoWindow(_))));
    }

    #[test]
    fn a_window_is_configured_at_once_as_asked_active_and_unscaled() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        let state = WindowState { active: true, ..WindowState::default() };
        let size = Some(Size { width: 320, height: 200 });
        assert_eq!(
            platform.events(),
            [Event::Configure { window, size, state, scale: 1.0, serial: None }]
        );
        assert!(platform.events().is_empty());
        let scaled = Headless::with_scale(1.5).open_and_events();
        assert!(matches!(scaled[..], [Event::Configure { scale, .. }] if scale == 1.5));
    }

    impl Headless {
        fn open_and_events(mut self) -> Vec<Event> {
            self.open(&options()).unwrap();
            self.events()
        }
    }

    #[test]
    fn a_resized_window_keeps_its_limits_and_its_ratio() {
        let mut platform = Headless::default();
        let limits = Limits {
            min: Some(Size { width: 100, height: 50 }),
            max: Some(Size { width: 600, height: 400 }),
            aspect: Some(2.0),
        };
        let window = platform.open(&WindowOptions { limits, ..options() }).unwrap();
        let sized = |platform: &mut Headless| match platform.events()[..] {
            [Event::Configure { size, .. }] => size.map(|size| (size.width, size.height)),
            ref other => panic!("{other:?}"),
        };
        // The app fits the first size itself, as with windowd.
        assert_eq!(sized(&mut platform), Some((320, 200)));
        for (asked, given) in [((900, 900), (600, 300)), ((10, 10), (100, 50))] {
            platform.resize(window, Size { width: asked.0, height: asked.1 }).unwrap();
            assert_eq!(sized(&mut platform), Some(given));
        }
        // New limits reach a window drawn outside them.
        let wide = Limits { aspect: Some(100.0), min: None, max: None };
        platform.set_limits(window, wide).unwrap();
        assert_eq!(sized(&mut platform), Some((100, 5)));
        assert_eq!(platform.limits(window), Some(wide));
    }

    #[test]
    fn full_screen_is_the_screens_size_and_back_and_above_and_hints_are_kept() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        platform.set_full_screen(window, true).unwrap();
        assert!(platform.is_full_screen(window));
        let screen = platform.screen();
        assert!(matches!(
            platform.events()[..],
            [Event::Configure { size, state, .. }] if size == screen && state.fullscreen
        ));
        platform.set_full_screen(window, false).unwrap();
        assert!(!platform.is_full_screen(window));
        let size = Some(Size { width: 320, height: 200 });
        assert!(matches!(
            platform.events()[..],
            [Event::Configure { size: back, state, .. }] if back == size && !state.fullscreen
        ));
        platform.set_above(window, true).unwrap();
        assert!(platform.is_above(window));
        assert!(matches!(
            platform.events()[..],
            [Event::Configure { state, .. }] if state.above
        ));
        let hints = Hints { private: true, edited: true, ..Hints::default() };
        platform.set_hints(window, hints).unwrap();
        assert_eq!(platform.hints(window), Some(hints));
    }

    #[test]
    fn windows_are_numbered_in_turn_and_never_again() {
        let mut platform = Headless::default();
        let first = platform.open(&options()).unwrap();
        let second = platform.open(&options()).unwrap();
        platform.close(first);
        let third = platform.open(&options()).unwrap();
        assert_eq!((first, second, third), (WindowId(1), WindowId(2), WindowId(3)));
        // Closing one that is not open does nothing.
        platform.close(first);
    }

    #[test]
    fn a_frame_is_kept_and_shows_at_the_next_tick() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        let damage = [Rect { x: 0, y: 1, width: 2, height: 1 }];
        assert_eq!(platform.shown(window), None);
        assert!(platform.present(window, &frame(7, &[1, 2, 3, 4], &damage)).unwrap());
        let shown = platform.shown(window).unwrap();
        assert_eq!((shown.number, shown.pixels.as_slice()), (7, [1, 2, 3, 4].as_slice()));
        assert_eq!((shown.width, shown.height, shown.damage.as_slice()), (2, 2, damage.as_slice()));
        assert!(platform.events().is_empty());
        platform.tick(Duration::from_millis(16));
        let time = Duration::from_millis(16);
        assert_eq!(platform.events(), [Event::Presented { window, frame: 7, time, refresh: None }]);
        // A tick with nothing handed over shows nothing, and the pixels stay.
        platform.tick(Duration::from_millis(33));
        assert!(platform.events().is_empty());
        assert_eq!(platform.shown(window).unwrap().number, 7);
    }

    #[test]
    fn a_frame_that_never_showed_is_discarded_when_another_takes_its_place() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        platform.present(window, &frame(1, &[0; 4], &[])).unwrap();
        platform.present(window, &frame(2, &[9; 4], &[])).unwrap();
        assert_eq!(platform.events(), [Event::Discarded { window, frame: 1 }]);
        platform.tick(Duration::from_secs(1));
        let time = Duration::from_secs(1);
        assert_eq!(platform.events(), [Event::Presented { window, frame: 2, time, refresh: None }]);
        assert_eq!(platform.shown(window).unwrap().pixels, [9; 4]);
    }

    #[test]
    fn a_frame_of_another_size_than_its_pixels_or_for_no_window_is_refused() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        let short = Frame { number: 1, width: 3, height: 2, pixels: &[0; 4], damage: &[] };
        assert!(matches!(platform.present(window, &short), Err(PlatformError::Io(_))));
        let lost = platform.present(WindowId(9), &frame(1, &[0; 4], &[]));
        assert!(matches!(lost, Err(PlatformError::NoWindow(WindowId(9)))));
        assert_eq!(platform.shown(window), None);
    }

    #[test]
    fn a_frame_of_no_pixels_is_refused_as_the_window_server_would_refuse_it() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        for (width, height) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Frame { number: 1, width, height, pixels: &[], damage: &[] };
            assert!(matches!(platform.present(window, &empty), Err(PlatformError::Io(_))));
        }
        assert_eq!(platform.shown(window), None);
    }

    #[test]
    fn a_title_and_a_cursor_are_kept_and_read_back() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        assert_eq!(
            (platform.title(window), platform.cursor(window)),
            (Some("Notes"), Some(CursorShape::Default))
        );
        platform.set_title(window, "Notes - draft").unwrap();
        platform.set_cursor(window, CursorShape::Text).unwrap();
        assert_eq!(platform.title(window), Some("Notes - draft"));
        assert_eq!(platform.cursor(window), Some(CursorShape::Text));
        assert!(matches!(platform.set_title(WindowId(5), "x"), Err(PlatformError::NoWindow(_))));
        assert!(matches!(
            platform.set_cursor(WindowId(5), CursorShape::Wait),
            Err(PlatformError::NoWindow(_))
        ));
        platform.close(window);
        assert_eq!((platform.title(window), platform.cursor(window)), (None, None));
    }

    #[test]
    fn a_test_pushes_the_events_the_window_server_would_tell_in_their_order() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        platform.push(Event::Focus { window, focused: true });
        platform.push(Event::Close(window));
        platform.push(Event::Free(window));
        assert_eq!(
            platform.events(),
            [Event::Focus { window, focused: true }, Event::Close(window), Event::Free(window)]
        );
    }

    #[test]
    fn a_test_pushes_the_phases_of_a_scroll_and_whether_it_is_precise() {
        use crate::{Modifiers, PointerEvent, PointerKind, ScrollPhase};

        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        let scroll = |precise, phase| {
            let kind = PointerKind::Scroll { x: 0.0, y: 2.0, precise, phase };
            let (x, y, time) = (10.0, 20.0, Duration::from_millis(5));
            Event::Pointer(PointerEvent {
                window,
                kind,
                x,
                y,
                modifiers: Modifiers::default(),
                time,
            })
        };
        let told = [
            scroll(true, ScrollPhase::Begin),
            scroll(true, ScrollPhase::End),
            scroll(false, ScrollPhase::Update),
        ];
        for event in &told {
            platform.push(event.clone());
        }
        assert_eq!(platform.events(), told);
    }

    #[test]
    fn a_copy_is_told_to_the_app_as_the_kinds_the_clipboard_holds_now() {
        use crate::{Content, Offer};
        let mut platform = Headless::default();
        platform.events();
        let clipboard = platform.clipboard();
        let content = Content { mime: "text/plain".into(), bytes: b"a".to_vec().into() };
        clipboard.set(Offer { contents: vec![content], sensitive: false }).unwrap();
        assert_eq!(platform.events(), [Event::Clipboard(vec!["text/plain".to_owned()])]);
        assert_eq!(platform.events(), []);
        clipboard.clear();
        assert_eq!(platform.events(), [Event::Clipboard(Vec::new())]);
        assert_eq!(platform.memory_clipboard().contents(), None);
    }

    fn field(surrounding: &str) -> TextInputState {
        let end = surrounding.len();
        TextInputState { surrounding: surrounding.into(), cursor: end..end, ..Default::default() }
    }

    #[test]
    fn the_field_the_app_told_of_is_kept_for_its_window_until_it_tells_of_none() {
        let mut platform = Headless::default();
        let (first, second) =
            (platform.open(&options()).unwrap(), platform.open(&options()).unwrap());
        assert_eq!(platform.text_input(first), None);
        platform.set_text_input(first, Some(&field("one"))).unwrap();
        platform.set_text_input(second, Some(&field("two"))).unwrap();
        platform.set_text_input(first, Some(&field("one more"))).unwrap();
        assert_eq!(platform.text_input(first), Some(&field("one more")));
        assert_eq!(platform.text_input(second), Some(&field("two")));
        platform.set_text_input(first, None).unwrap();
        assert_eq!(platform.text_input(first), None);
        assert_eq!(platform.text_input(second), Some(&field("two")));
        platform.close(second);
        assert_eq!(platform.text_input(second), None);
    }

    #[test]
    fn a_window_holds_the_keys_until_it_gives_them_back_or_closes() {
        let mut platform = Headless::default();
        let (first, second) =
            (platform.open(&options()).unwrap(), platform.open(&options()).unwrap());
        platform.hold_keys(first, true).unwrap();
        platform.hold_keys(second, true).unwrap();
        platform.hold_keys(first, false).unwrap();
        assert!(!platform.holds_keys(first) && platform.holds_keys(second));
        platform.close(second);
        assert!(!platform.holds_keys(second));
        assert!(platform.hold_keys(second, true).is_err());
    }

    #[test]
    fn the_spots_the_app_said_are_kept_for_their_window_until_it_closes() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        assert_eq!(platform.spots(window), Spots::default());
        let focus = Rect { x: 10, y: 20, width: 200, height: 30 };
        let caret = Rect { x: 40, y: 24, width: 1, height: 22 };
        let spots = Spots { focus: Some(focus), caret: Some(caret) };
        platform.set_spots(window, &spots).unwrap();
        assert_eq!(platform.spots(window), spots);
        platform.close(window);
        assert_eq!(platform.spots(window), Spots::default());
        assert!(matches!(
            platform.set_spots(window, &spots),
            Err(PlatformError::NoWindow(id)) if id == window
        ));
    }

    #[test]
    fn a_field_is_told_of_only_for_a_window_that_is_open() {
        let mut platform = Headless::default();
        assert!(matches!(
            platform.set_text_input(WindowId(5), Some(&field("x"))),
            Err(PlatformError::NoWindow(WindowId(5)))
        ));
        assert!(matches!(
            platform.set_text_input(WindowId(5), None),
            Err(PlatformError::NoWindow(WindowId(5)))
        ));
    }

    #[test]
    fn the_input_method_asks_in_order_of_a_window_with_a_field_in_focus_only() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        let commit = TextInputEvent::Commit("é".into());
        assert!(!platform.push_text_input(window, commit.clone()));
        assert_eq!(platform.events(), []);
        platform.set_text_input(window, Some(&field(""))).unwrap();
        let delete = TextInputEvent::DeleteAround { before: 1, after: 0 };
        assert!(platform.push_text_input(window, delete.clone()));
        assert!(platform.push_text_input(window, commit.clone()));
        assert_eq!(
            platform.events(),
            [
                Event::TextInput { window, event: delete },
                Event::TextInput { window, event: commit }
            ]
        );
    }

    #[test]
    fn the_primary_selection_is_a_clipboard_of_its_own_that_tells_the_app_nothing() {
        use crate::{Content, Offer};
        let mut platform = Headless::default();
        platform.events();
        let primary = platform.primary_selection().expect("a window server that offers one");
        let content = Content { mime: "text/plain".into(), bytes: b"selected".to_vec().into() };
        primary.set(Offer { contents: vec![content], sensitive: false }).unwrap();
        assert_eq!(primary.kinds(), ["text/plain"]);
        assert!(platform.memory_primary_selection().contents().is_some());
        assert_eq!(platform.memory_clipboard().contents(), None);
        assert_eq!(platform.clipboard().kinds(), Vec::<String>::new());
        assert_eq!(platform.events(), []);
    }

    #[test]
    fn with_middle_click_paste_off_the_app_has_a_primary_selection_that_refuses_all() {
        use crate::{Content, Offer};
        let mut platform = Headless::default();
        platform.set_middle_click_paste(false);
        let primary = platform.primary_selection().expect("windowd always offers one");
        let content = Content { mime: "text/plain".into(), bytes: b"selected".to_vec().into() };
        primary.set(Offer { contents: vec![content], sensitive: false }).unwrap();
        assert_eq!(primary.kinds(), Vec::<String>::new());
        assert_eq!(platform.memory_primary_selection().contents(), None);
    }

    #[test]
    fn a_paste_of_the_primary_selection_is_served_at_the_next_turn() {
        use std::io::Read;

        use crate::{Content, Offer};
        let mut platform = Headless::default();
        let primary = platform.primary_selection().expect("windowd always offers one");
        let content = Content { mime: "text/plain".into(), bytes: b"selected".to_vec().into() };
        primary.set(Offer { contents: vec![content], sensitive: false }).unwrap();
        let mut asked = primary.receive("text/plain").unwrap();
        platform.events();
        let mut read = Vec::new();
        asked.read_to_end(&mut read).unwrap();
        assert_eq!(read, b"selected");
    }

    #[test]
    fn the_loop_does_not_wait_for_a_platform_that_holds_events_and_has_no_descriptor() {
        let mut waits = EventLoop::new().unwrap();
        let mut platform = Headless::default();
        platform.open(&options()).unwrap();
        assert!(matches!(platform.wait(), Wait::Waker));
        assert_eq!(platform.deadline(), None);
        waits.wait_with(&mut platform, &mut []).unwrap();
        assert!(matches!(platform.events()[..], [Event::Configure { .. }]));
        // With nothing to wait for the loop ends at the wake the test sends.
        let waker = waits.waker();
        waker.wake();
        assert!(waits.wait_with(&mut platform, &mut []).unwrap().woken);
    }

    /// Draws `color` into every row of `canvas` the frame draws, and
    /// catches up the rest.
    fn draw(canvas: &mut Canvas<'_>, color: u32, rows: std::ops::Range<u32>) {
        let drawn = Rect { x: 0, y: rows.start, width: canvas.width, height: rows.len() as u32 };
        assert!(canvas.catch_up(&[drawn]));
        let width = canvas.width as usize * PIXEL;
        for row in rows {
            let at = row as usize * canvas.stride;
            for pixel in canvas.pixels[at..at + width].as_chunks_mut::<PIXEL>().0 {
                *pixel = color.to_ne_bytes();
            }
        }
    }

    fn commit(number: u64, damage: &[Rect]) -> Commit<'_> {
        Commit { number, damage, configure: None, scale: 1.0, covers: false, panes: &[] }
    }

    #[test]
    fn a_render_thread_draws_into_buffers_the_screen_holds_until_another_frame_shows() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        let mut presenter = platform.presenter().unwrap();
        assert!(matches!(platform.presenter(), Err(PlatformError::PresenterTaken)));
        let whole = frame(1, &[0; 4], &[]);
        assert!(matches!(platform.present(window, &whole), Err(PlatformError::PresenterTaken)));
        let mut canvas = presenter.canvas(window, 2, 2).unwrap().unwrap();
        assert_eq!((canvas.behind.rows(), canvas.last), (0..2, None));
        draw(&mut canvas, 5, 0..2);
        presenter.commit(window, &commit(1, &[])).unwrap();
        platform.tick(Duration::from_millis(16));
        // The second frame changes a row and copies the other from the
        // shown frame; the third is drawn while the second waits to show,
        // so a third buffer is made, and the second never shows.
        let row = [Rect { x: 0, y: 1, width: 2, height: 1 }];
        for (number, color) in [(2, 6), (3, 7)] {
            let mut canvas = presenter.canvas(window, 2, 2).unwrap().unwrap();
            assert_eq!(canvas.behind.rows(), 0..2);
            draw(&mut canvas, color, 1..2);
            presenter.commit(window, &commit(number, &row)).unwrap();
        }
        assert_eq!(presenter.held(window).buffers, 3);
        assert_eq!(platform.shown(window).unwrap().pixels, [5, 5, 7, 7]);
        platform.tick(Duration::from_millis(33));
        let (first, third) = (Duration::from_millis(16), Duration::from_millis(33));
        assert_eq!(
            presenter.events(),
            [
                Event::Presented { window, frame: 1, time: first, refresh: None },
                Event::Discarded { window, frame: 2 },
                Event::Presented { window, frame: 3, time: third, refresh: None },
            ]
        );
        assert!(platform.events().is_empty(), "the render thread is told");
        // The buffer the second frame was in is behind by the row the
        // third changed; the first frame's, let go, by that row too.
        let canvas = presenter.canvas(window, 2, 2).unwrap().unwrap();
        assert_eq!(canvas.behind.rows(), 0..2);
    }

    #[test]
    fn a_spare_is_caught_up_from_the_shown_frame_and_freed_with_every_free_buffer() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        let mut presenter = platform.presenter().unwrap();
        assert!(presenter.spare(window).unwrap().is_none(), "nothing shows yet");
        let mut canvas = presenter.canvas(window, 2, 2).unwrap().unwrap();
        draw(&mut canvas, 4, 0..2);
        presenter.commit(window, &commit(1, &[])).unwrap();
        platform.tick(Duration::from_millis(16));
        presenter.trim(window);
        assert_eq!(presenter.held(window).buffers, 1);
        let mut spare = presenter.spare(window).unwrap().unwrap();
        assert_eq!(spare.behind.rows(), 0..2);
        assert!(spare.catch_up(&[]));
        assert_eq!(spare.pixels[..8], [4_u32, 4].map(u32::to_ne_bytes).concat());
        presenter.caught_up(window).unwrap();
        assert!(presenter.spare(window).unwrap().is_none(), "the spare is free and whole");
        assert!(presenter.canvas(window, 2, 2).unwrap().unwrap().behind.is_empty());
        presenter.free_spare(window);
        assert_eq!(presenter.held(window), Held { buffers: 1, bytes: 4096, free: 0, picture: 0 });
        presenter.configured(window, 7).unwrap();
        assert_eq!(platform.acknowledged(window), [7]);
    }

    #[test]
    fn a_listening_reader_keeps_the_tree_and_asks_of_its_nodes() {
        use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};

        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        let mut root = Node::new(Role::Window);
        root.set_label("Notes");
        root.set_children(vec![NodeId(2)]);
        let mut save = Node::new(Role::Button);
        save.set_label("Save");
        save.add_action(accesskit::Action::Click);
        let tree = TreeUpdate {
            nodes: vec![(NodeId(1), root), (NodeId(2), save)],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(2),
        };
        platform.access(window, tree.clone()).unwrap();
        assert!(platform.tree(window).unwrap().root().is_none(), "nobody listens");
        assert!(!platform.ask(window, 2, Action::Press, ""));

        platform.listen(window, true);
        assert_eq!(platform.events(), [Event::TreeWanted { window, wanted: true }]);
        platform.access(window, tree).unwrap();
        let kept = platform.tree(window).unwrap();
        assert_eq!(kept.focus().map(|node| node.name.as_str()), Some("Save"));
        assert!(platform.ask(window, 2, Action::Press, ""));
        let [Event::Act { window: asked, request }] = &platform.events()[..] else {
            panic!("the app is told what the reader asked");
        };
        assert_eq!(
            (*asked, request.action, request.target_node),
            (window, accesskit::Action::Click, NodeId(2))
        );
        assert!(
            platform
                .access(
                    WindowId(9),
                    TreeUpdate {
                        nodes: Vec::new(),
                        tree: None,
                        tree_id: TreeId::ROOT,
                        focus: NodeId(1)
                    }
                )
                .is_err()
        );
    }

    #[test]
    fn a_proposed_shortcut_is_given_and_a_kept_key_is_refused() {
        let mut platform = Headless::default();
        platform.keep_shortcut_key("Ctrl+Alt+Delete");
        platform.propose_shortcut("mute", "Mute", "Ctrl+Alt+M").unwrap();
        platform.propose_shortcut("end", "End", "ctrl+alt+delete").unwrap();
        assert_eq!(
            platform.events(),
            [
                Event::Shortcut(Shortcut::Has { command: "mute".into(), key: "Ctrl+Alt+M".into() }),
                Event::Shortcut(Shortcut::Lacks { command: "end".into(), why: Why::Kept }),
            ]
        );
        assert_eq!(platform.shortcut_key("mute"), Some("Ctrl+Alt+M"));
        assert_eq!(platform.shortcut_label("mute"), Some("Mute"));
        assert_eq!(platform.shortcut_key("end"), None);
    }

    #[test]
    fn a_press_of_a_key_is_told_for_the_commands_that_have_it() {
        let mut platform = Headless::default();
        platform.propose_shortcut("mute", "Mute", "Ctrl+Alt+M").unwrap();
        platform.events();
        assert!(!platform.press_shortcut_key("Ctrl+Alt+N"));
        assert!(platform.press_shortcut_key("Ctrl+Alt+M"));
        assert!(platform.release_shortcut_key("ctrl+alt+m"));
        assert_eq!(
            platform.events(),
            [
                Event::Shortcut(Shortcut::Pressed("mute".into())),
                Event::Shortcut(Shortcut::Released("mute".into())),
            ]
        );
    }

    #[test]
    fn a_key_the_person_chose_replaces_the_proposed_one() {
        let mut platform = Headless::default();
        platform.propose_shortcut("mute", "Mute", "Ctrl+Alt+M").unwrap();
        platform.choose_shortcut_key("mute", "Ctrl+Alt+K");
        platform.events();
        assert!(!platform.press_shortcut_key("Ctrl+Alt+M"));
        assert!(platform.press_shortcut_key("Ctrl+Alt+K"));
    }

    #[test]
    fn a_key_kept_after_it_was_given_is_taken_from_its_command() {
        let mut platform = Headless::default();
        platform.propose_shortcut("mute", "Mute", "Ctrl+Alt+M").unwrap();
        platform.events();
        platform.keep_shortcut_key("Ctrl+Alt+M");
        assert_eq!(
            platform.events(),
            [Event::Shortcut(Shortcut::Lacks { command: "mute".into(), why: Why::Kept })]
        );
        assert!(!platform.press_shortcut_key("Ctrl+Alt+M"));
    }
}
