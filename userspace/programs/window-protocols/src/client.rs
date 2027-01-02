// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program's side of the protocols: asking the window server for a
//! part of a window's title bar (`dukovo_title_bar_v1`, ADR 0720),
//! giving a window the name the window server knows it again by
//! (`dukovo_session_v1`, ADR 0729), and saying what a window holds
//! (`dukovo_accessibility_v1`, ADR 0880). The screen reader's side of
//! its own protocol is here too (`dukovo_reader_v1`, ADR 0881), and so
//! are hearing the person's look (`dukovo_look_v1`, ADR 1024) and when
//! a window's frames must arrive (`dukovo_frame_clock_v1`, ADR 1078),
//! proposing shortcuts that work from anywhere
//! (`dukovo_global_shortcuts_v1`, ADR 1087), adding launchers to the menus
//! (`dukovo_launchers_v1`, ADR 1408), the permissions an app asks
//! for while it runs (`dukovo_permissions_v1`, ADR 1270), a terminal's
//! word of the shell each Enter went to (`dukovo_typed_v1`), hearing of the
//! machine's power (`dukovo_power_v1`, ADR 1183), saying what a
//! program's taskbar button shows (`dukovo_taskbar_v1`), having the
//! screens show their numbers (`dukovo_screens_v1`), showing the window
//! of another process (`dukovo_find_window_v1`, ADR 1239), what a
//! window needs to know of a drag from another program
//! (`dukovo_drag_v1`, ADR 1227), which windows go together as tabs
//! (`dukovo_tabs_v1`), and both sides of the Terminal in an app's window
//! (`dukovo_terminal_pane_v1`, `dukovo_pane_terminal_v1`, ADR 1476).
//! actionsd's side of `dukovo_consent_v1` (ADR 1048) is in
//! `client/consent.rs`, with an app's of `dukovo_app_actions_v1`,
//! desktopd's side of `dukovo_shell_v1` (ADR 1202) in `client/shell.rs`,
//! and a test program's side of `dukovo_test_input_v1` (ADR 1039) in
//! `client/test_input.rs`. When a key that is held is pressed again, which
//! Wayland itself leaves to the program, is in `client/held_key.rs`.
//!
//! The protocols are spoken from this crate's tables, by the numbers of
//! their requests and events, with no code written by a tool: this is
//! how a toolkit with no generator of its own for a protocol speaks it.
//! A program that speaks the rest of Wayland with `wayland-client` has
//! its connection's [`Backend`] and its objects' [`ObjectId`]s to give.

use std::ffi::CString;
use std::fmt;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Interface, Message};

use crate::accessibility::{self, Action, Spot, accessible, wanted};
use crate::frame_clock::{self, Timing, clock, flags};
use crate::look::{self, LOOK, Measurement, Renderer, Subpixel, TOKENS_MOST, Temperature};
use crate::reader::{self, HELD_SHIFT, HOW_AFTER, HOW_NOW, Kind, Typed, event, request as asks};
use crate::session;
use crate::title_bar::{self, Mode, Scheme, bar};

mod capture;
mod consent;
mod drag;
mod find_window;
mod global_shortcuts;
mod held_key;
mod launchers;
mod pane_terminal;
mod permissions;
mod power;
mod screens;
mod session_object;
mod shell;
mod tabs;
mod taskbar;
mod terminal_pane;
mod test_input;
mod typed;
pub mod web;

pub use capture::{Capture, Captures, Frame as CaptureFrame, PickedColor, Told as CaptureTold};
pub use consent::{AppActions, Card as ConsentCard, CardTold, Consent, Told as ConsentTold};
pub use drag::{Drag, Told as DragTold};
pub use find_window::{FindWindow, Found};
pub use global_shortcuts::{GlobalShortcuts, Told as ShortcutTold};
pub use held_key::HeldKey;
pub use launchers::{Launchers, Picture as LauncherPicture, Told as LauncherTold};
pub use pane_terminal::{PaneTerminal, Told as PaneTerminalTold};
pub use permissions::{Permissions, Told as PermissionTold};
pub use power::{Power, Told as PowerTold};
pub use screens::ScreenNumbers;
pub use session_object::{Session, Told as SessionTold};
pub use shell::{
    Area as ShellArea, AreaTold as ShellAreaTold, Boxed, Capturing as ShellCapturing,
    Caret as ShellCaret, Copy as ShellCopy, Desktops as ShellDesktops, IconWanted,
    Keys as ShellKeys, Lies, List as ShellList, Picture as Wallpaper, PictureOf, Pictured,
    Pressed as ShellPressed, Run as ShellRun, Scene as ShellScene, SceneTold, Sees as ShellSees,
    Session as ShellSession, Shell, ShotChoice, ShotChoices, ShotTaken, Shots as ShellShots,
    ShotsTold, Surface as ShellSurface, SurfaceAcks, SurfaceTold, Target as SceneTarget,
    Told as ShellTold, Window as ShellWindow, Windows as ShellWindows,
};
pub use tabs::{Among, Tabs, Told as TabsTold};
pub use taskbar::Taskbar;
pub use terminal_pane::{TerminalPane, TerminalPanes, Told as PaneTold};
pub use test_input::{FramesSaid, TestInput, TextInputSaid, TreeSaid, WindowSaid, WindowsSaid};
pub use typed::TypedEnter;

/// The number of `wl_registry.bind` among the registry's requests.
pub const BIND: u16 = 0;

/// Why a request was not sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSent {
    /// The object it is a request of is gone, or the connection is.
    Gone,
    /// A name it carries has a zero byte in it.
    ZeroByte,
    /// The window server speaks a version of the protocol that came
    /// before the request.
    Older,
    /// A text it carries is longer than the protocol allows.
    TooLong,
}

impl fmt::Display for NotSent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NotSent::Gone => "the object is gone",
            NotSent::ZeroByte => "the name has a zero byte in it",
            NotSent::Older => "the window server speaks an older version",
            NotSent::TooLong => "a text is longer than the protocol allows",
        })
    }
}

impl std::error::Error for NotSent {}

impl From<NotSent> for String {
    fn from(why: NotSent) -> String {
        why.to_string()
    }
}

/// A connection that came with an event. Whoever hears of it first takes it.
#[derive(Clone, Debug)]
pub struct Connection(Arc<Mutex<Option<OwnedFd>>>);

impl Connection {
    /// The connection `given`, which goes with its event: one of its own
    /// stays, unless this program has as many descriptors as it may.
    fn of(given: &OwnedFd) -> Connection {
        Connection(Arc::new(Mutex::new(given.try_clone().ok())))
    }

    /// The connection, if nobody took it.
    #[must_use]
    pub fn take(&self) -> Option<OwnedFd> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl PartialEq for Connection {
    /// Two are the same when they came with one event.
    fn eq(&self, other: &Connection) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Connection {}

/// What the window server said of a window's title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarSaid {
    /// Whose the bar is.
    pub mode: Mode,
    /// How high the bar is.
    pub height: u32,
    /// The columns at the bar's left end the window server keeps.
    pub left: u32,
    /// The columns at its right end the window server keeps.
    pub right: u32,
}

/// What the window server said of the tone of a window's title bar
/// (ADR 0876).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToneSaid {
    /// Which of the desktop's schemes shows.
    pub scheme: Scheme,
    /// The colour in the middle of the bar's rows, as 0xRRGGBB.
    pub ground: u32,
    /// The title's colour, as 0xRRGGBB.
    pub words: u32,
}

/// A press on the title of a window whose title opens something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitlePressed {
    /// The press, for a popup that takes the keyboard.
    pub serial: u32,
    /// Where the title is, from the window's corner: x, y, width, height.
    pub at: (i32, i32, i32, i32),
}

/// What the title bar object last heard. An object's events come
/// wherever the connection is read, so they are kept behind a lock for
/// the program to look at.
#[derive(Debug, Default)]
struct Hears(Mutex<Heard>);

#[derive(Debug, Default)]
struct Heard {
    bar: Option<BarSaid>,
    tone: Option<ToneSaid>,
    above: Option<bool>,
    pressed: Option<TitlePressed>,
    covered: Option<(i32, i32, i32, i32)>,
}

impl ObjectData for Hears {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let mut heard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match (event.opcode, &event.args[..]) {
            // A mode this program does not know is one of a later
            // version, which it did not ask for.
            (
                bar::BAR,
                &[
                    Argument::Uint(mode),
                    Argument::Uint(height),
                    Argument::Uint(left),
                    Argument::Uint(right),
                ],
            ) => {
                if let Some(mode) = Mode::of(mode) {
                    heard.bar = Some(BarSaid { mode, height, left, right });
                }
            }
            (
                bar::TONE,
                &[Argument::Uint(scheme), Argument::Uint(ground), Argument::Uint(words)],
            ) => {
                // A colour is its three lowest bytes.
                let (ground, words) = (ground & 0xff_ffff, words & 0xff_ffff);
                heard.tone = Some(ToneSaid { scheme: Scheme::of(scheme), ground, words });
            }
            (bar::ABOVE, &[Argument::Uint(above)]) => heard.above = Some(above != 0),
            (
                bar::TITLE_PRESSED,
                &[
                    Argument::Uint(serial),
                    Argument::Int(x),
                    Argument::Int(y),
                    Argument::Int(width),
                    Argument::Int(height),
                ],
            ) => heard.pressed = Some(TitlePressed { serial, at: (x, y, width, height) }),
            (
                bar::COVERED,
                &[Argument::Int(x), Argument::Int(y), Argument::Int(width), Argument::Int(height)],
            ) => heard.covered = Some((x, y, width, height)),
            _ => {}
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A manager hears nothing: it has no events.
#[derive(Debug)]
pub struct Quiet;

impl ObjectData for Quiet {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        _event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// Sends the request `opcode` of `object` with `args`, and gives the
/// object it makes, if it makes one: `makes` is what hears that
/// object's events, and `bound` its interface and version where the
/// request's table does not say (`wl_registry.bind`).
///
/// # Errors
///
/// When the object is gone.
pub fn request(
    backend: &Backend,
    object: &ObjectId,
    opcode: u16,
    args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>,
    makes: Option<Arc<dyn ObjectData>>,
    bound: Option<(&'static Interface, u32)>,
) -> Result<ObjectId, NotSent> {
    let request = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
    backend.send_request(request, makes, bound).map_err(|_| NotSent::Gone)
}

/// The version `object` is spoken in, or 1 for one that is gone.
fn version(backend: &Backend, object: &ObjectId) -> u32 {
    backend.info(object.clone()).map_or(1, |info| info.version)
}

/// A global of the registry: its number, and the version the window
/// server has of it.
pub type Global = (u32, u32);

/// Binds the manager `manager` from the global `global` of `registry`,
/// in the lower of the versions both sides have: a manager that hears
/// nothing.
fn bind(
    backend: &Backend,
    registry: &ObjectId,
    global: Global,
    manager: &'static Interface,
) -> Result<ObjectId, NotSent> {
    bind_with(backend, registry, global, manager, Arc::new(Quiet))
}

/// The number whose halves are `high` and `low`.
fn long(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// The two arguments of a number of 64 bits, its high half first.
fn halves<Id, Fd>(number: u64) -> [Argument<Id, Fd>; 2] {
    // Each cast takes the 32 bits it is meant to.
    [Argument::Uint((number >> 32) as u32), Argument::Uint(number as u32)]
}

/// Binds an object of `interface` from the global `global` of
/// `registry`, in the lower of the versions both sides have, whose
/// events `hears` hears.
fn bind_with(
    backend: &Backend,
    registry: &ObjectId,
    (global, has): Global,
    manager: &'static Interface,
    hears: Arc<dyn ObjectData>,
) -> Result<ObjectId, NotSent> {
    let name = CString::new(manager.name).map_err(|_| NotSent::ZeroByte)?;
    let version = manager.version.min(has).max(1);
    let bind = [
        Argument::Uint(global),
        Argument::Str(Some(Box::new(name))),
        Argument::Uint(version),
        Argument::NewId(ObjectId::null()),
    ];
    let bound = Some((manager, version));
    request(backend, registry, BIND, bind, Some(hears), bound)
}

/// A window's title bar object.
#[derive(Debug)]
pub struct TitleBar {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl TitleBar {
    /// Makes the title bar object of `toplevel`, with a manager bound
    /// from the global `global` of `registry` and let go again: the
    /// object outlives it.
    ///
    /// # Errors
    ///
    /// When the registry or the toplevel is gone.
    pub fn of(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
        toplevel: &ObjectId,
    ) -> Result<TitleBar, NotSent> {
        let manager = bind(backend, registry, global, &title_bar::MANAGER)?;
        let hears = Arc::new(Hears::default());
        let get = [Argument::NewId(ObjectId::null()), Argument::Object(toplevel.clone())];
        let makes = Some(hears.clone() as Arc<dyn ObjectData>);
        let object =
            request(backend, &manager, title_bar::manager::GET_TITLE_BAR, get, makes, None)?;
        request(backend, &manager, title_bar::manager::DESTROY, [], None, None)?;
        Ok(TitleBar { backend: backend.clone(), object, hears })
    }

    /// The version of the protocol that both sides speak.
    pub fn version(&self) -> u32 {
        version(&self.backend, &self.object)
    }

    /// What the window server last said of the bar.
    pub fn said(&self) -> Option<BarSaid> {
        self.hears.0.lock().unwrap_or_else(PoisonError::into_inner).bar
    }

    /// What the window server last said of the bar's tone: nothing,
    /// from one that has the protocol's first version alone.
    pub fn tone(&self) -> Option<ToneSaid> {
        self.hears.0.lock().unwrap_or_else(PoisonError::into_inner).tone
    }

    /// The press on the title that came since this was last asked.
    pub fn take_pressed(&self) -> Option<TitlePressed> {
        self.hears.0.lock().unwrap_or_else(PoisonError::into_inner).pressed.take()
    }

    /// What the window server last said covers the window, from its
    /// corner: nothing, from one that never said.
    pub fn covered(&self) -> Option<(i32, i32, i32, i32)> {
        self.hears.0.lock().unwrap_or_else(PoisonError::into_inner).covered
    }

    /// Names the part of the bar the program draws, from the corner of
    /// the window, for the window's next commit.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn region(&self, (x, y, width, height): (i32, i32, i32, i32)) -> Result<(), NotSent> {
        let args = [x, y, width, height].map(Argument::Int);
        request(&self.backend, &self.object, bar::SET_REGION, args, None, None).map(|_| ())
    }

    /// Says the flags and the kind of the window (the `set_hints`
    /// request of [`title_bar`]), for the window's next commit.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn hints(&self, flags: u32, kind: title_bar::Kind) -> Result<(), NotSent> {
        self.hints_numbered(flags, kind as u32)
    }

    /// As [`TitleBar::hints`], with the kind as the protocol's number,
    /// for what a window server is to refuse.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn hints_numbered(&self, flags: u32, kind: u32) -> Result<(), NotSent> {
        let args = [Argument::Uint(flags), Argument::Uint(kind)];
        request(&self.backend, &self.object, bar::SET_HINTS, args, None, None).map(|_| ())
    }

    /// Has the window stay above the others, or not, from its next
    /// commit.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn set_above(&self, above: bool) -> Result<(), NotSent> {
        let args = [Argument::Uint(u32::from(above))];
        request(&self.backend, &self.object, bar::SET_ABOVE, args, None, None).map(|_| ())
    }

    /// Has the window's content keep `ratio`, or none for 0, from its
    /// next commit.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn aspect(&self, ratio: f64) -> Result<(), NotSent> {
        // wl_fixed holds 24 bits and 8 of fraction.
        let args = [Argument::Fixed((ratio * 256.0).round() as i32)];
        request(&self.backend, &self.object, bar::SET_ASPECT, args, None, None).map(|_| ())
    }

    /// Says the program draws no part of the bar.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn keep_full(&self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, bar::KEEP_FULL, [], None, None).map(|_| ())
    }

    /// Asks for a part of the bar again after [`TitleBar::keep_full`].
    /// Only a window server of the version [`bar::GLASS_SINCE`] takes it.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn share(&self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, bar::SHARE, [], None, None).map(|_| ())
    }

    /// Has the frame go on under the first `rows` rows of the window
    /// below the title bar, from the window's next commit. Only a window
    /// server of the version [`bar::GLASS_SINCE`] takes it.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn glass(&self, rows: u32) -> Result<(), NotSent> {
        let args = [Argument::Uint(rows)];
        request(&self.backend, &self.object, bar::SET_GLASS, args, None, None).map(|_| ())
    }

    /// Whether the window server last said the window is kept above:
    /// nothing, from one of an older version.
    pub fn above(&self) -> Option<bool> {
        self.hears.0.lock().unwrap_or_else(PoisonError::into_inner).above
    }

    /// Gives the bar back to the window server.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn give_back(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, bar::DESTROY, [], None, None).map(|_| ())
    }
}

/// Gives `toplevel` the name `name`, with a manager bound from the
/// global of the number `global` of `registry` and let go again: the
/// name outlives it.
///
/// # Errors
///
/// When the registry or the toplevel is gone, or the name has a zero
/// byte in it.
pub fn name_window(
    backend: &Backend,
    registry: &ObjectId,
    global: u32,
    toplevel: &ObjectId,
    name: &str,
) -> Result<(), NotSent> {
    let manager = bind(backend, registry, (global, session::MANAGER.version), &session::MANAGER)?;
    let name = CString::new(name).map_err(|_| NotSent::ZeroByte)?;
    let names = [Argument::Object(toplevel.clone()), Argument::Str(Some(Box::new(name)))];
    request(backend, &manager, session::manager::NAME_WINDOW, names, None, None)?;
    request(backend, &manager, session::manager::DESTROY, [], None, None).map(|_| ())
}

/// `text` as an argument of a request: a zero byte ends a string of
/// the protocol's, so what follows one is left off.
fn text(text: &str) -> Argument<ObjectId, RawFd> {
    let whole = text.split('\0').next().unwrap_or_default();
    Argument::Str(Some(Box::new(CString::new(whole).unwrap_or_default())))
}

/// What the screen reader asked of a node of a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// The node's number.
    pub node: u32,
    /// What to do with it.
    pub action: Action,
    /// What the action is done with, for those of version 2's `act_on`
    /// that take something: the value, the selection's four numbers or
    /// the command's ID. A program checks it as it checks what a person
    /// types.
    pub argument: String,
}

/// What a window's accessible object heard: what is wanted of the
/// program, and what the screen reader asked of the window's nodes
/// since the program last looked.
#[derive(Debug, Default)]
struct Wanted(Mutex<WantedNow>);

/// What is wanted, as the window server last said it, and what was
/// asked of which nodes.
#[derive(Debug, Default)]
struct WantedNow {
    what: Option<u32>,
    /// Whether updates of the tree came to be wanted since the program
    /// last asked.
    began: bool,
    asked: Vec<Asked>,
}

impl ObjectData for Wanted {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let mut heard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match (event.opcode, &event.args[..]) {
            (accessible::WANTED, &[Argument::Uint(what)]) => {
                let before = heard.what.replace(what).unwrap_or_default();
                heard.began |= what & !before & wanted::TREE != 0;
            }
            // An action this program does not know is one of a later
            // version, which it leaves alone.
            (
                accessible::ACT,
                &[Argument::Uint(node), Argument::Uint(action), Argument::Uint(_)],
            ) => {
                let argument = String::new();
                heard.asked.extend(Action::of(action).map(|action| Asked {
                    node,
                    action,
                    argument,
                }));
            }
            (
                accessible::ACT_ON,
                [
                    Argument::Uint(node),
                    Argument::Uint(action),
                    Argument::Str(Some(argument)),
                    Argument::Uint(_),
                ],
            ) => {
                let (node, argument) = (*node, string(argument));
                heard.asked.extend(Action::of(*action).map(|action| Asked {
                    node,
                    action,
                    argument,
                }));
            }
            _ => {}
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A window's accessible object: through it a program says what the
/// window holds (dukovo-accessibility(7)).
#[derive(Debug)]
pub struct Accessible {
    backend: Backend,
    object: ObjectId,
    wanted: Arc<Wanted>,
}

impl Accessible {
    /// Makes the accessible object of `toplevel`, with a manager bound
    /// from the global `global` of `registry` and let go again: the
    /// object outlives it.
    ///
    /// # Errors
    ///
    /// When the registry or the toplevel is gone.
    pub fn of(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
        toplevel: &ObjectId,
    ) -> Result<Accessible, NotSent> {
        let get_accessible = accessibility::manager::GET_ACCESSIBLE;
        Accessible::made(backend, registry, global, (get_accessible, toplevel))
    }

    /// As [`Accessible::of`], of a surface of the desktop's own
    /// ([`Shell::surface`]).
    ///
    /// # Errors
    ///
    /// When the registry or the surface is gone, or the window server has
    /// no version of the protocol that has such objects.
    pub fn of_shell_surface(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
        surface: &ObjectId,
    ) -> Result<Accessible, NotSent> {
        if global.1 < accessibility::manager::SHELL_SINCE {
            return Err(NotSent::Gone);
        }
        let get_accessible = accessibility::manager::GET_SHELL_ACCESSIBLE;
        Accessible::made(backend, registry, global, (get_accessible, surface))
    }

    /// Makes the accessible object of `of` with the manager's request
    /// `get_accessible`.
    fn made(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
        (get_accessible, of): (u16, &ObjectId),
    ) -> Result<Accessible, NotSent> {
        let manager = bind(backend, registry, global, &accessibility::MANAGER)?;
        let wanted = Arc::new(Wanted::default());
        let get = [Argument::NewId(ObjectId::null()), Argument::Object(of.clone())];
        let makes = Some(wanted.clone() as Arc<dyn ObjectData>);
        let object = request(backend, &manager, get_accessible, get, makes, None)?;
        request(backend, &manager, accessibility::manager::DESTROY, [], None, None)?;
        Ok(Accessible { backend: backend.clone(), object, wanted })
    }

    /// Whether updates of the window's tree are wanted now: a screen
    /// reader listens, and has read what was sent. While they are not,
    /// a program builds and sends nothing.
    pub fn wants_tree(&self) -> bool {
        let heard = self.wanted.0.lock().unwrap_or_else(PoisonError::into_inner);
        heard.what.is_some_and(|what| what & wanted::TREE != 0)
    }

    /// Whether a screen reader began to listen since the program last
    /// asked, which is then to be sent the whole tree.
    ///
    /// One reader can stop and the next begin before a program with much
    /// to do reads either event. [`Accessible::wants_tree`] says the same
    /// before and after, and only this tells the two apart: a program
    /// asks both each time it has read its events.
    pub fn reader_began(&self) -> bool {
        core::mem::take(&mut self.wanted.0.lock().unwrap_or_else(PoisonError::into_inner).began)
    }

    /// Whether the window server wants to be told where the thing with
    /// the keyboard and the text cursor are now: a magnifier follows
    /// them.
    pub fn wants_spot(&self) -> bool {
        let heard = self.wanted.0.lock().unwrap_or_else(PoisonError::into_inner);
        heard.what.is_some_and(|what| what & wanted::SPOT != 0)
    }

    /// Says that `spot` is at `(x, y, width, height)` of the window,
    /// or nowhere with a width or a height of 0.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn spot(&self, spot: Spot, area: (i32, i32, i32, i32)) -> Result<(), NotSent> {
        let (x, y, width, height) = area;
        let args = [x, y, width, height].map(Argument::Int);
        let args = core::iter::once(Argument::Uint(spot as u32)).chain(args);
        request(&self.backend, &self.object, accessible::SPOT, args, None, None).map(|_| ())
    }

    /// What the screen reader asked of the window's nodes since this
    /// was last asked, in the order it asked.
    pub fn asked(&self) -> Vec<Asked> {
        core::mem::take(&mut self.wanted.0.lock().unwrap_or_else(PoisonError::into_inner).asked)
    }

    /// Whether the window server takes updates in pieces
    /// ([`Accessible::update_part`]) and may ask actions with an
    /// argument: both speak version 2.
    pub fn takes_parts(&self) -> bool {
        version(&self.backend, &self.object) >= accessible::PARTS_SINCE
    }

    /// Sends the update in the first `size` bytes of `file`, which the
    /// program has finished writing, or the last piece of one sent in
    /// pieces. The window server keeps a copy of the descriptor, so the
    /// program's may be closed at once.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn update(&self, file: BorrowedFd<'_>, size: u32) -> Result<(), NotSent> {
        let args = [Argument::Fd(file.as_raw_fd()), Argument::Uint(size)];
        request(&self.backend, &self.object, accessible::UPDATE, args, None, None).map(|_| ())
    }

    /// Sends a piece of an update that is not its last, from the first
    /// `size` bytes of `file`, as [`Accessible::update`] does a whole
    /// one: the update that ends it sends its last piece.
    ///
    /// # Errors
    ///
    /// When the object is gone, or the window server does not take
    /// updates in pieces ([`Accessible::takes_parts`]).
    pub fn update_part(&self, file: BorrowedFd<'_>, size: u32) -> Result<(), NotSent> {
        if !self.takes_parts() {
            return Err(NotSent::Older);
        }
        let args = [Argument::Fd(file.as_raw_fd()), Argument::Uint(size)];
        request(&self.backend, &self.object, accessible::UPDATE_PART, args, None, None).map(|_| ())
    }

    /// Stops describing the window.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn stop(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, accessible::DESTROY, [], None, None).map(|_| ())
    }
}

/// What the window server told the screen reader.
#[derive(Debug)]
pub enum Told {
    /// A window is there, or its title or its program's name changed.
    Window {
        /// The number the window is known by.
        id: u32,
        /// Its title.
        title: String,
        /// Its program's name.
        program: String,
        /// Whose it is.
        kind: Kind,
    },
    /// The window of this number is gone.
    WindowGone(u32),
    /// The window of this number has the keyboard, or with 0 none
    /// has, or a thing of the window server's own.
    Keyboard(u32),
    /// An update of a window's tree, or of the window server's own
    /// for the window 0.
    Tree {
        /// The window's number.
        window: u32,
        /// The file whose first `size` bytes hold the update.
        file: OwnedFd,
        /// How long the update is.
        size: u32,
        /// The serial to answer with once it is read.
        serial: u32,
    },
    /// A piece of the next update of a window's tree, which its
    /// program sent in pieces: the update's [`Told::Tree`] follows,
    /// with its last piece.
    TreePart {
        /// The window's number.
        window: u32,
        /// The file whose first `size` bytes hold the piece.
        file: OwnedFd,
        /// How long the piece is.
        size: u32,
    },
    /// The program of a window describes it in this version of
    /// `dukovo_accessible_v1`: from 2 on it takes the actions with an
    /// argument ([`Reader::act_on`]).
    Speaks {
        /// The window's number.
        window: u32,
        /// The version.
        version: u32,
    },
    /// A key was pressed with the reader key held.
    Key {
        /// The key's code (input(2)).
        code: u16,
        /// Whether Shift is held.
        shift: bool,
    },
    /// A key went to the program that has the keyboard.
    Typed(Typed),
    /// The desktop came to the front, or left it.
    Front(bool),
}

/// What the reader's object heard since the reader last looked.
#[derive(Debug, Default)]
struct Tells(Mutex<Vec<Told>>);

/// The text of the argument `text` of an event.
fn string(text: &CString) -> String {
    text.to_string_lossy().into_owned()
}

impl ObjectData for Tells {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        mut event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let told = match (event.opcode, &mut event.args[..]) {
            (
                event::WINDOW,
                [
                    Argument::Uint(id),
                    Argument::Str(Some(title)),
                    Argument::Str(Some(program)),
                    Argument::Uint(kind),
                ],
            ) => Some(Told::Window {
                id: *id,
                title: string(title),
                program: string(program),
                kind: Kind::of(*kind),
            }),
            (event::WINDOW_GONE, [Argument::Uint(id)]) => Some(Told::WindowGone(*id)),
            (event::KEYBOARD, [Argument::Uint(id)]) => Some(Told::Keyboard(*id)),
            (
                event::TREE,
                [Argument::Uint(window), _, Argument::Uint(size), Argument::Uint(serial)],
            ) => {
                let (window, size, serial) = (*window, *size, *serial);
                match event.args.swap_remove(1) {
                    Argument::Fd(file) => Some(Told::Tree { window, file, size, serial }),
                    _ => None,
                }
            }
            (event::TREE_PART, [Argument::Uint(window), _, Argument::Uint(size)]) => {
                let (window, size) = (*window, *size);
                match event.args.swap_remove(1) {
                    Argument::Fd(file) => Some(Told::TreePart { window, file, size }),
                    _ => None,
                }
            }
            (event::SPEAKS, [Argument::Uint(window), Argument::Uint(version)]) => {
                Some(Told::Speaks { window: *window, version: *version })
            }
            (event::KEY, [Argument::Uint(code), Argument::Uint(held)]) => {
                let code = u16::try_from(*code).ok();
                code.map(|code| Told::Key { code, shift: *held & HELD_SHIFT != 0 })
            }
            // A class this reader does not know is one of a later
            // version: it is any other key's.
            (event::TYPED, [Argument::Uint(what)]) => {
                Some(Told::Typed(Typed::of(*what).unwrap_or(Typed::Other)))
            }
            (event::FRONT, [Argument::Uint(yes)]) => Some(Told::Front(*yes != 0)),
            _ => None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The screen reader's object: what desktop-reader(8) hears the
/// desktop through, and has its words said through.
#[derive(Debug)]
pub struct Reader {
    backend: Backend,
    object: ObjectId,
    tells: Arc<Tells>,
}

impl Reader {
    /// Binds the reader's object from the global `global` of
    /// `registry`, which the window server offers the reader alone.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(backend: &Backend, registry: &ObjectId, global: Global) -> Result<Reader, NotSent> {
        let tells = Arc::new(Tells::default());
        let object = bind_with(backend, registry, global, &reader::READER, tells.clone())?;
        Ok(Reader { backend: backend.clone(), object, tells })
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<Told> {
        core::mem::take(&mut *self.tells.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Sends the request `opcode` with `args`.
    fn ask(
        &self,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>,
    ) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// The reader is done: the window server tells it nothing more,
    /// and asks no program for its tree.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn done(self) -> Result<(), NotSent> {
        self.ask(asks::DESTROY, [])
    }

    /// Says that the update of `serial` of the tree of `window` was
    /// read, and its file closed.
    ///
    /// # Errors
    ///
    /// When the connection is gone, as for every request here.
    pub fn read(&self, window: u32, serial: u32) -> Result<(), NotSent> {
        self.ask(asks::READ, [window, serial].map(Argument::Uint))
    }

    /// Has `words` said: at once, over what was being said, if `now`,
    /// and after it otherwise.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn say(&self, words: &str, now: bool) -> Result<(), NotSent> {
        let how = if now { HOW_NOW } else { HOW_AFTER };
        self.ask(asks::SAY, [text(words), Argument::Uint(how)])
    }

    /// Stops the speech.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn stop(&self) -> Result<(), NotSent> {
        self.ask(asks::STOP, [])
    }

    /// Has the voice speak a step faster (`up`) or slower.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn rate(&self, up: bool) -> Result<(), NotSent> {
        self.ask(asks::RATE, [Argument::Uint(up.into())])
    }

    /// Shows `rows` on the braille display as a text screen `columns`
    /// wide, with its cursor at column `x` of row `y`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn show(&self, columns: u32, rows: &[String], (x, y): (u32, u32)) -> Result<(), NotSent> {
        let count = u32::try_from(rows.len()).unwrap_or(u32::MAX);
        self.ask(asks::SCREEN, [columns, count, x, y].map(Argument::Uint))?;
        rows.iter().try_for_each(|row| self.ask(asks::ROW, [text(row)]))
    }

    /// Asks the program of `window` to do `action` with the node
    /// `node` of the window's tree.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn act(&self, window: u32, node: u32, action: Action) -> Result<(), NotSent> {
        self.ask(asks::ACT, [window, node, action as u32].map(Argument::Uint))
    }

    /// Asks the program of `window` to do `action` with the node `node`
    /// of the window's tree, with `argument`: an action of version 2's
    /// `act_on`, which only a program that speaks that version is
    /// passed ([`Told::Speaks`]).
    ///
    /// # Errors
    ///
    /// When the connection is gone, the window server speaks version 1
    /// of the reader's protocol, or `argument` is longer than
    /// [`accessibility::ARGUMENT_MOST`].
    pub fn act_on(
        &self,
        window: u32,
        node: u32,
        action: Action,
        argument: &str,
    ) -> Result<(), NotSent> {
        if version(&self.backend, &self.object) < reader::PARTS_SINCE {
            return Err(NotSent::Older);
        }
        if argument.len() > accessibility::ARGUMENT_MOST {
            return Err(NotSent::TooLong);
        }
        let args = [window, node, action as u32].map(Argument::Uint);
        self.ask(asks::ACT_ON, args.into_iter().chain([text(argument)]))
    }

    /// Has a box drawn around the rectangle `at` (x, y, width, height)
    /// of `window`, from the corner of the window's geometry, or of
    /// the desktop for the window 0; with no rectangle, has none
    /// drawn.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn mark(&self, window: u32, at: Option<[i32; 4]>) -> Result<(), NotSent> {
        match at {
            Some(at) => {
                let at = at.map(Argument::Int);
                self.ask(asks::MARK, [Argument::Uint(window)].into_iter().chain(at))
            }
            None => self.ask(asks::NO_MARK, []),
        }
    }
}

/// The window color the person chose, as the look says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowColor {
    /// Its name in the theme, or `#RRGGBB`.
    pub name: String,
    /// The color as 0xRRGGBB.
    pub rgb: u32,
    /// How much of it the frames take, from 15 to 85.
    pub intensity: u32,
}

/// What the window server last said of the person's look, as of the
/// last `done`: what it has not said yet is the first of its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookSaid {
    /// The scheme that shows.
    pub scheme: look::Scheme,
    /// The window color.
    pub window_color: WindowColor,
    /// The text size, in percent.
    pub text_size: u32,
    /// What is reduced: the bits of [`look::reduce`].
    pub reduce: u32,
    /// The percent of its usual time that what goes away by itself stays.
    pub reading_time: u32,
    /// Whether Left and Right move the cursor through the text's order.
    pub logical_cursor: bool,
    /// How frames are drawn.
    pub renderer: Renderer,
    /// The desktop style's name.
    pub desktop_style: String,
    /// The person's languages, the one they prefer first.
    pub languages: Vec<String>,
    /// The locale of numbers and dates.
    pub formats: String,
    /// The system of measurement.
    pub measurement: Measurement,
    /// The temperature scale.
    pub temperature: Temperature,
    /// How many bytes the file of tokens has, if one came.
    pub tokens_size: Option<u32>,
    /// The last order said for each `wl_output`, by the object's ID.
    pub subpixels: Vec<(ObjectId, Subpixel)>,
    /// How many bytes the file of the app's keys has, if one came.
    pub app_keys_size: Option<u32>,
    /// How many batches of events ended in `done`.
    pub batches: u32,
}

impl Default for LookSaid {
    fn default() -> LookSaid {
        LookSaid {
            scheme: look::Scheme::Dark,
            window_color: WindowColor::default(),
            text_size: 100,
            reduce: 0,
            reading_time: 100,
            logical_cursor: false,
            renderer: Renderer::Glass,
            desktop_style: String::new(),
            languages: Vec::new(),
            formats: String::new(),
            measurement: Measurement::Metric,
            temperature: Temperature::Celsius,
            tokens_size: None,
            subpixels: Vec::new(),
            app_keys_size: None,
            batches: 0,
        }
    }
}

/// One event of a batch, until the `done` that ends it.
#[derive(Debug)]
enum Change {
    Tokens(OwnedFd, u32),
    Scheme(look::Scheme),
    WindowColor(WindowColor),
    TextSize(u32),
    Reduce(u32),
    ReadingTime(u32),
    CursorMovement(u32),
    Renderer(Renderer),
    DesktopStyle(String),
    Languages(Vec<String>),
    Formats(String),
    Units(Measurement, Temperature),
    Subpixel(ObjectId, Subpixel),
    AppKeys(OwnedFd, u32),
}

/// What the look object heard, behind a lock for the program to look
/// at: what is whole, the file of tokens that came with it, and the
/// events of the batch that is not whole yet.
#[derive(Debug, Default)]
struct Sees(Mutex<Seen>);

#[derive(Debug, Default)]
struct Seen {
    said: LookSaid,
    file: Option<OwnedFd>,
    keys: Option<OwnedFd>,
    batch: Vec<Change>,
}

impl Seen {
    /// Takes the batch in: the program has all of one change.
    fn settle(&mut self) {
        for change in self.batch.drain(..) {
            match change {
                Change::Tokens(file, size) => {
                    self.said.tokens_size = Some(size);
                    self.file = Some(file);
                }
                Change::AppKeys(file, size) => {
                    self.said.app_keys_size = Some(size);
                    self.keys = Some(file);
                }
                Change::Scheme(scheme) => self.said.scheme = scheme,
                Change::WindowColor(color) => self.said.window_color = color,
                Change::TextSize(percent) => self.said.text_size = percent,
                Change::Reduce(bits) => self.said.reduce = bits,
                Change::ReadingTime(percent) => self.said.reading_time = percent,
                Change::CursorMovement(logical) => self.said.logical_cursor = logical != 0,
                Change::Renderer(renderer) => self.said.renderer = renderer,
                Change::DesktopStyle(style) => self.said.desktop_style = style,
                Change::Languages(tags) => self.said.languages = tags,
                Change::Formats(locale) => self.said.formats = locale,
                Change::Units(measurement, temperature) => {
                    self.said.measurement = measurement;
                    self.said.temperature = temperature;
                }
                Change::Subpixel(output, order) => {
                    match self.said.subpixels.iter_mut().find(|(known, _)| *known == output) {
                        Some(said) => said.1 = order,
                        None => self.said.subpixels.push((output, order)),
                    }
                }
            }
        }
        self.said.batches = self.said.batches.wrapping_add(1);
    }
}

impl ObjectData for Sees {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        mut event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let change = match (event.opcode, &mut event.args[..]) {
            (look::object::TOKENS, [_, Argument::Uint(size)]) if *size <= TOKENS_MOST => {
                let size = *size;
                match event.args.swap_remove(0) {
                    Argument::Fd(file) => Some(Change::Tokens(file, size)),
                    _ => None,
                }
            }
            (look::object::APP_KEYS, [_, Argument::Uint(size)]) if *size <= TOKENS_MOST => {
                let size = *size;
                match event.args.swap_remove(0) {
                    Argument::Fd(file) => Some(Change::AppKeys(file, size)),
                    _ => None,
                }
            }
            (look::object::SCHEME, [Argument::Uint(scheme)]) => {
                Some(Change::Scheme(look::Scheme::of(*scheme)))
            }
            (
                look::object::WINDOW_COLOR,
                [Argument::Str(Some(name)), Argument::Uint(rgb), Argument::Uint(intensity)],
            ) => Some(Change::WindowColor(WindowColor {
                name: string(name),
                rgb: *rgb & 0xff_ffff,
                intensity: *intensity,
            })),
            (look::object::TEXT_SIZE, [Argument::Uint(percent)]) => {
                Some(Change::TextSize(*percent))
            }
            (look::object::REDUCE, [Argument::Uint(bits)]) => Some(Change::Reduce(*bits)),
            (look::object::READING_TIME, [Argument::Uint(percent)]) => {
                Some(Change::ReadingTime(*percent))
            }
            (look::object::CURSOR_MOVEMENT, [Argument::Uint(logical)]) => {
                Some(Change::CursorMovement(*logical))
            }
            (look::object::RENDERER, [Argument::Uint(renderer)]) => {
                Some(Change::Renderer(Renderer::of(*renderer)))
            }
            (look::object::DESKTOP_STYLE, [Argument::Str(Some(style))]) => {
                Some(Change::DesktopStyle(string(style)))
            }
            (look::object::LANGUAGES, [Argument::Str(Some(tags))]) => {
                let tags = string(tags).split_whitespace().map(str::to_owned).collect();
                Some(Change::Languages(tags))
            }
            (look::object::FORMATS, [Argument::Str(Some(locale))]) => {
                Some(Change::Formats(string(locale)))
            }
            (look::object::UNITS, [Argument::Uint(measurement), Argument::Uint(temperature)]) => {
                Some(Change::Units(Measurement::of(*measurement), Temperature::of(*temperature)))
            }
            (look::object::SUBPIXEL, [Argument::Object(output), Argument::Uint(order)]) => {
                Some(Change::Subpixel(output.clone(), Subpixel::of(*order)))
            }
            (look::object::DONE, []) => {
                self.0.lock().unwrap_or_else(PoisonError::into_inner).settle();
                None
            }
            _ => None,
        };
        if let Some(change) = change {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).batch.push(change);
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The look object: through it a program hears what the person's look
/// is (dukovo-look(7)).
#[derive(Debug)]
pub struct Look {
    backend: Backend,
    object: ObjectId,
    sees: Arc<Sees>,
}

impl Look {
    /// Binds the look from the global `global` of `registry`, which the
    /// window server offers every program.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(backend: &Backend, registry: &ObjectId, global: Global) -> Result<Look, NotSent> {
        Look::bind_at(backend, registry, global, LOOK.version)
    }

    /// Binds the look as [`Look::bind`] does, at `version` if the
    /// window server has it: a program that is written for version 1
    /// binds 1.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind_at(
        backend: &Backend,
        registry: &ObjectId,
        (global, has): Global,
        version: u32,
    ) -> Result<Look, NotSent> {
        let sees = Arc::new(Sees::default());
        let object = bind_with(backend, registry, (global, has.min(version)), &LOOK, sees.clone())?;
        Ok(Look { backend: backend.clone(), object, sees })
    }

    /// What the window server said of the look, as of the last batch it
    /// ended with `done`.
    pub fn said(&self) -> LookSaid {
        self.sees.0.lock().unwrap_or_else(PoisonError::into_inner).said.clone()
    }

    /// How many batches the window server ended with `done`: a program
    /// that looks after each wait takes [`Look::said`] only when this
    /// changed.
    pub fn batches(&self) -> u32 {
        self.sees.0.lock().unwrap_or_else(PoisonError::into_inner).said.batches
    }

    /// The file of tokens the window server last sent, as of the last
    /// `done`: the compact form, for `dukui-tokens` to read. `None`
    /// before one came.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or has fewer bytes than the event
    /// said.
    pub fn tokens(&self) -> io::Result<Option<Vec<u8>>> {
        let seen = self.sees.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (Some(file), Some(size)) = (&seen.file, seen.said.tokens_size) else {
            return Ok(None);
        };
        let file = File::from(file.try_clone()?);
        let mut bytes = vec![0; size as usize];
        file.read_exact_at(&mut bytes, 0)?;
        Ok(Some(bytes))
    }

    /// The file of the app's keys the window server last sent, as of the
    /// last `done`, in the form dukovo-look(7) describes. `None` before one
    /// came.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or has fewer bytes than the event
    /// said.
    pub fn app_keys(&self) -> io::Result<Option<Vec<u8>>> {
        let seen = self.sees.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (Some(file), Some(size)) = (&seen.keys, seen.said.app_keys_size) else {
            return Ok(None);
        };
        let file = File::from(file.try_clone()?);
        let mut bytes = vec![0; size as usize];
        file.read_exact_at(&mut bytes, 0)?;
        Ok(Some(bytes))
    }

    /// Stops hearing of the look.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn stop(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, look::object::DESTROY, [], None, None).map(|_| ())
    }
}

/// What the window server last said of a window's frame clock, as of
/// the last `done`: what it has not said yet is none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClockSaid {
    /// The screen the window follows, as the program's own `wl_output`
    /// for it last named it; none while none was named. A window that
    /// moves to a screen the program bound no `wl_output` for is not
    /// told of it, and this still names the screen before: the timing
    /// is what such a program follows (dukovo-frame-clock(7)).
    pub output: Option<ObjectId>,
    /// How the screen refreshes and how long before that a commit must
    /// arrive.
    pub timing: Option<Timing>,
    /// The size in pixels of the screen the window follows, once said
    /// (version 2).
    pub screen: Option<(u32, u32)>,
    /// How many `about_to_show` events came (version 2). Each counts
    /// when it comes, not at a `done`, so a program that compares
    /// counts sees each hint.
    pub hinted: u32,
    /// How many `show_canceled` events came (version 2), counted as
    /// `hinted` is.
    pub canceled: u32,
    /// Whether the last of `about_to_show` and `show_canceled` to come
    /// was `about_to_show`: a show is foretold and has not been
    /// canceled.
    pub foretold: bool,
    /// How many batches of events ended in `done`.
    pub batches: u32,
}

impl ClockSaid {
    /// Whether the screen refreshes when a frame is ready.
    pub fn variable(&self) -> bool {
        self.timing.is_some_and(|timing| timing.flags & flags::VARIABLE != 0)
    }
}

/// What the frame clock object heard, behind a lock for the program to
/// look at: what is whole, and the events of the batch that is not
/// whole yet.
#[derive(Debug, Default)]
struct Paces(Mutex<Paced>);

#[derive(Debug, Default)]
struct Paced {
    said: ClockSaid,
    output: Option<ObjectId>,
    timing: Option<Timing>,
    screen: Option<(u32, u32)>,
}

impl ObjectData for Paces {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let mut paced = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match (event.opcode, &event.args[..]) {
            (clock::OUTPUT, [Argument::Object(output)]) => paced.output = Some(output.clone()),
            (
                clock::TIMING,
                &[Argument::Uint(refresh_ns), Argument::Uint(lead_ns), Argument::Uint(flags)],
            ) => paced.timing = Some(Timing { refresh_ns, lead_ns, flags }),
            (clock::SCREEN_SIZE, &[Argument::Uint(width), Argument::Uint(height)]) => {
                paced.screen = Some((width, height));
            }
            (clock::ABOUT_TO_SHOW, []) => {
                paced.said.hinted = paced.said.hinted.wrapping_add(1);
                paced.said.foretold = true;
            }
            (clock::SHOW_CANCELED, []) => {
                paced.said.canceled = paced.said.canceled.wrapping_add(1);
                paced.said.foretold = false;
            }
            (clock::DONE, []) => {
                if let Some(output) = paced.output.take() {
                    paced.said.output = Some(output);
                }
                if let Some(timing) = paced.timing.take() {
                    paced.said.timing = Some(timing);
                }
                if let Some(screen) = paced.screen.take() {
                    paced.said.screen = Some(screen);
                }
                paced.said.batches = paced.said.batches.wrapping_add(1);
            }
            _ => {}
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A window's frame clock: through it a program hears when the window's
/// frames must arrive (`protocols/dukovo-frame-clock-v1.xml`).
#[derive(Debug)]
pub struct FrameClock {
    backend: Backend,
    object: ObjectId,
    paces: Arc<Paces>,
    version: u32,
}

impl FrameClock {
    /// Makes the frame clock of the window whose `wl_surface` is
    /// `surface`, which has its `xdg_toplevel` already, with a manager
    /// bound from the global `global` of `registry` and let go again:
    /// the object outlives it.
    ///
    /// # Errors
    ///
    /// When the registry or the surface is gone.
    pub fn of(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
        surface: &ObjectId,
    ) -> Result<FrameClock, NotSent> {
        let manager = bind(backend, registry, global, &frame_clock::MANAGER)?;
        let version = frame_clock::MANAGER.version.min(global.1).max(1);
        let paces = Arc::new(Paces::default());
        let get = [Argument::NewId(ObjectId::null()), Argument::Object(surface.clone())];
        let makes = Some(paces.clone() as Arc<dyn ObjectData>);
        let get_frame_clock = frame_clock::manager::GET_FRAME_CLOCK;
        let object = request(backend, &manager, get_frame_clock, get, makes, None)?;
        request(backend, &manager, frame_clock::manager::DESTROY, [], None, None)?;
        Ok(FrameClock { backend: backend.clone(), object, paces, version })
    }

    /// What the window server said of the clock, as of the last batch
    /// it ended with `done`.
    pub fn said(&self) -> ClockSaid {
        self.paces.0.lock().unwrap_or_else(PoisonError::into_inner).said.clone()
    }

    /// How many batches the window server ended with `done`: a program
    /// that looks after each wait takes [`FrameClock::said`] only when
    /// this changed.
    pub fn batches(&self) -> u32 {
        self.paces.0.lock().unwrap_or_else(PoisonError::into_inner).said.batches
    }

    /// A count that changes whenever a batch ends or a hint comes: what
    /// a program compares to know that [`FrameClock::said`] has news,
    /// without copying it.
    pub fn heard(&self) -> u32 {
        let said = &self.paces.0.lock().unwrap_or_else(PoisonError::into_inner).said;
        said.batches.wrapping_add(said.hinted).wrapping_add(said.canceled)
    }

    /// The version of the manager the clock was made with: the lower
    /// of the one the window server offers and the one this program
    /// speaks. From [`frame_clock::clock::SINCE_HINTS`] the window
    /// server maps every `wl_shm` pool read-only, so the program may
    /// seal a pool's memory file.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Stops hearing of the window's frames.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn stop(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, clock::DESTROY, [], None, None).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    type Event = Message<ObjectId, OwnedFd>;

    fn event(opcode: u16, args: impl IntoIterator<Item = Argument<ObjectId, OwnedFd>>) -> Event {
        Message { sender_id: ObjectId::null(), opcode, args: args.into_iter().collect() }
    }

    fn timing(refresh_ns: u32, lead_ns: u32, flags: u32) -> Event {
        event(clock::TIMING, [refresh_ns, lead_ns, flags].map(Argument::Uint))
    }

    fn done() -> Event {
        event(clock::DONE, [])
    }

    /// What a frame clock says after it heard `events`, on a connection
    /// nothing answers.
    fn heard(events: Vec<Event>) -> ClockSaid {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let paces = Arc::new(Paces::default());
        for event in events {
            assert!(paces.clone().event(&backend, event).is_none());
        }
        paces.0.lock().unwrap().said.clone()
    }

    #[test]
    fn a_reader_that_begins_is_told_once_though_another_stopped_before_the_program_looked() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let object = ObjectId::null();
        let accessible = Accessible { backend: backend.clone(), object, wanted: Arc::default() };
        let hears = |what| {
            let wanted = event(accessible::WANTED, [Argument::Uint(what)]);
            assert!(accessible.wanted.clone().event(&backend, wanted).is_none());
        };
        assert_eq!((accessible.wants_tree(), accessible.reader_began()), (false, false));
        hears(wanted::TREE);
        assert_eq!((accessible.wants_tree(), accessible.reader_began()), (true, true));
        assert!(!accessible.reader_began(), "it was told already");
        // A magnifier that begins is no reader.
        hears(wanted::TREE | wanted::SPOT);
        assert!(!accessible.reader_began());
        hears(wanted::SPOT);
        hears(wanted::TREE | wanted::SPOT);
        assert_eq!((accessible.wants_tree(), accessible.reader_began()), (true, true));
        hears(0);
        assert_eq!((accessible.wants_tree(), accessible.reader_began()), (false, false));
    }

    #[test]
    fn a_frame_clock_is_whole_at_the_done_that_ends_a_batch() {
        assert_eq!(heard(vec![timing(16_666_667, 3_000_000, 0)]), ClockSaid::default());
        let said = heard(vec![timing(16_666_667, 3_000_000, 0), done()]);
        let expected = Timing { refresh_ns: 16_666_667, lead_ns: 3_000_000, flags: 0 };
        assert_eq!((said.timing, said.batches, said.variable()), (Some(expected), 1, false));
    }

    #[test]
    fn the_hints_count_when_they_come_and_the_screen_size_waits_for_the_done() {
        let hint = event(clock::ABOUT_TO_SHOW, []);
        let canceled = event(clock::SHOW_CANCELED, []);
        let size = event(clock::SCREEN_SIZE, [3840, 2160].map(Argument::Uint));
        let said = heard(vec![hint, canceled, event(clock::ABOUT_TO_SHOW, []), size]);
        assert_eq!((said.hinted, said.canceled, said.screen, said.batches), (2, 1, None, 0));
        assert!(said.foretold);
        let canceled = event(clock::SHOW_CANCELED, []);
        assert!(!heard(vec![event(clock::ABOUT_TO_SHOW, []), canceled]).foretold);
        let size = event(clock::SCREEN_SIZE, [3840, 2160].map(Argument::Uint));
        let said = heard(vec![size, done(), done()]);
        assert_eq!((said.screen, said.batches), (Some((3840, 2160)), 2));
    }

    #[test]
    fn a_later_batch_changes_what_it_says_and_a_batch_without_timing_keeps_it() {
        let said = heard(vec![
            timing(16_666_667, 3_000_000, 0),
            done(),
            timing(6_944_444, 2_500_000, flags::VARIABLE),
            done(),
            done(),
        ]);
        let expected = Timing { refresh_ns: 6_944_444, lead_ns: 2_500_000, flags: flags::VARIABLE };
        assert_eq!((said.timing, said.batches, said.variable()), (Some(expected), 3, true));
    }

    #[test]
    fn the_output_is_kept_with_its_batch_and_an_event_of_a_later_version_is_left_alone() {
        let output = event(clock::OUTPUT, [Argument::Object(ObjectId::null())]);
        let later = event(77, [Argument::Uint(1)]);
        let said = heard(vec![later, output, done()]);
        assert_eq!((said.output, said.timing, said.batches), (Some(ObjectId::null()), None, 1));
    }
}
