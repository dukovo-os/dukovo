// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's platform: what an app's windows are given and give back
//! (ADR 1021).
//!
//! An app's UI thread works with its windows through a [`Platform`]:
//! it opens windows, hands over each frame's pixels, and takes the
//! events that came, as [`Event`]s, in the order they came. Two
//! platforms serve it: Dukovo's window server, through Wayland and the
//! protocols of Dukovo's own, and one with no screen at all, which tests
//! drive. Nothing above this crate knows which it has.
//!
//! The UI thread waits in one place, the [`EventLoop`]: for the
//! platform's connection, for any other descriptor it reads, for a wake
//! from another thread, and for its next timer (section 38.1 of the
//! design). It never blocks anywhere else.
//!
//! The render thread draws and commits the windows' frames through the
//! platform's [`Presenter`], which it takes from the platform once
//! ([`Platform::presenter`]); an app with no render thread hands whole
//! frames to [`Platform::present`] instead.
//!
//! What a window holds for the screen reader comes as AccessKit's
//! updates ([`Platform::access`]), which a platform writes as version 2
//! of the reader's format while a reader listens; what the reader asks
//! of a node comes back as AccessKit's requests ([`Event::Act`]).
//!
//! The field that has the focus is told to the input method with
//! [`Platform::set_text_input`], and what the input method types comes
//! back as [`Event::TextInput`]. The primary selection, which a middle
//! click pastes, is a second [`Clipboard`] ([`Platform::primary_selection`]).

#![forbid(unsafe_code)]

/// Runs a statement in measuring builds alone, so that no other build pays
/// for a count.
macro_rules! measure {
    ($counted:expr) => {
        #[cfg(feature = "measure")]
        {
            $counted;
        }
    };
}

mod access;
pub mod capture;
pub mod clipboard;
pub mod drag;
pub mod event_loop;
pub mod files;
pub mod global_shortcuts;
pub mod headless;
pub mod keys;
mod ledger;
#[cfg(feature = "measure")]
pub mod measure;
pub mod permissions;
pub mod placement;
mod pointer_lock;
pub mod present;
pub mod shell;
mod stale;
mod tabs;
pub mod terminal_pane;
pub mod text_input;
#[cfg(any(target_os = "radix", feature = "wayland"))]
pub mod wayland;

use std::collections::VecDeque;
use std::fmt;
use std::fs::File;
use std::io;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

pub use access::{AsRead, PIECE_MOST, WHOLE_MOST, as_read, grafted};
pub use clipboard::{Clipboard, Content, Offer};
pub use drag::{
    DragEnd, DragEvent, DragOut, DragPicture, DropEffect, Dropped, Incoming, PicturePlace,
};
pub use event_loop::{Descriptor, EventLoop, Source, Timer, Wait, Waker, Woke};
pub use global_shortcuts::{Shortcut, Why};
pub use headless::Headless;
pub use keys::{Key, KeyEvent, KeyPrints, Modifiers, Named};
use permissions::Permission;
pub use placement::{Area, Around, Edge, Placement};
pub use pointer_lock::{PointerHold, PointerMotion};
pub use present::{Canvas, Commit, Held, Presenter};
use shell::{Panel, PanelManner, PanelPlace, ShellEvent, ShellRequest};
pub use stale::Stale;
pub use tabs::{GROUP_NAME_MOST, TabAct, TabGroup, TabPlace, Tabbing};
pub use text_input::{
    ContentHints, ContentPurpose, SURROUNDING_MOST, TextInputEvent, TextInputState, around_caret,
};
#[cfg(any(target_os = "radix", feature = "wayland"))]
pub use wayland::Wayland;
pub use window_protocols::look::{Measurement, Temperature};

/// A window of the app's, by the number its platform gave it, which is
/// not given again while the platform lasts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WindowId(pub u32);

/// A size in points: what a window is laid out in, before the
/// screen's scale makes pixels of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Size {
    /// How wide.
    pub width: u32,
    /// How tall.
    pub height: u32,
}

impl Size {
    /// The size in pixels at `scale` pixels to a point: each side
    /// rounds to the nearest pixel, as `wp_fractional_scale_v1` has it,
    /// which is the size a frame for a window of this size has.
    pub fn pixels(self, scale: f64) -> Size {
        let side = |points: u32| (f64::from(points) * scale).round() as u32;
        Size { width: side(self.width), height: side(self.height) }
    }
}

/// A rectangle of a window's pixels: what changed of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Rect {
    /// The left edge, from the window's left.
    pub x: u32,
    /// The top edge, from the window's top.
    pub y: u32,
    /// How wide.
    pub width: u32,
    /// How tall.
    pub height: u32,
}

/// Where in a window the control with the keyboard and the text cursor
/// are, for the magnifier to follow (`dukovo_accessibility_v1`'s `spot`,
/// ADR 1170). Places are in the window's points, as
/// [`TextInputState::caret`] has them: the person's text size is in them,
/// and the window's scale is not. None is nowhere: no control has the
/// keyboard, or the one that has it takes no typed text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spots {
    /// The control with the keyboard.
    pub focus: Option<Rect>,
    /// The text cursor of that control.
    pub caret: Option<Rect>,
}

/// What a window asks of its size and shape beyond its size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Limits {
    /// The least size its content can be laid out in, if it has one.
    pub min: Option<Size>,
    /// The greatest size the person can give it, if it has one.
    pub max: Option<Size>,
    /// Width over height, kept while the person resizes: from 0.05 to
    /// 20. A ratio beyond either end is that end, and one that is not
    /// above 0 is none.
    pub aspect: Option<f64>,
}

impl Limits {
    /// The aspect ratio as the window server keeps it.
    pub(crate) fn ratio(self) -> Option<f64> {
        let ratio = self.aspect.filter(|ratio| *ratio > 0.0)?;
        Some(ratio.clamp(0.05, 20.0))
    }

    /// The largest size within `size` that the limits and the ratio
    /// allow, or the least size where nothing does. A window opens at the
    /// size it is asked to, so an app asks for one its limits fit.
    #[must_use]
    pub fn fit(self, size: Size) -> Size {
        let least = self.min.unwrap_or_default();
        let none = |side: u32| if side == 0 { u32::MAX } else { side };
        let most = self.max.unwrap_or_default();
        let (most_width, most_height) = (none(most.width), none(most.height));
        let Some(ratio) = self.ratio() else {
            return Size {
                width: size.width.min(most_width).max(least.width),
                height: size.height.min(most_height).max(least.height),
            };
        };
        let lowest = f64::from(least.width).max(f64::from(least.height) * ratio).ceil();
        let highest = f64::from(most_width).min(f64::from(most_height) * ratio).floor();
        let asked = f64::from(size.width).min(f64::from(size.height) * ratio);
        let width = asked.min(highest).max(lowest).round().max(1.0);
        Size { width: width as u32, height: (width / ratio).round().max(1.0) as u32 }
    }
}

/// What windowd shows of a window beside its content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hints {
    /// No other program is shown the window.
    pub private: bool,
    /// The window has changes not saved.
    pub edited: bool,
    /// The title opens something of the app's, which is told of a press on
    /// it ([`Event::TitlePressed`]) by a window server that knows this.
    pub opens: bool,
    /// The frame's glass continues behind the app's command bar.
    pub glass: bool,
    /// What the window is for.
    pub kind: HintKind,
}

/// What a window is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HintKind {
    /// An ordinary window.
    #[default]
    Normal,
    /// A small window with no taskbar entry of its own.
    Utility,
    /// A window on a document.
    Document,
    /// A game's window.
    Game,
}

/// What an app asks of a window it opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowOptions {
    /// The title its frame and the window lists show.
    pub title: String,
    /// The app's ID, as its bundle names it (`org.example.notes`): what
    /// the desktop groups the app's windows and finds its icon by.
    pub app_id: String,
    /// The name the app gives the same window whenever it opens it, for a
    /// toplevel or a dialog: with it the window server shows the window
    /// where it was the last time. It is not empty and has at most
    /// [`NAME_MOST`] bytes, and no other open window of the app has it.
    pub name: Option<String>,
    /// The size it asks to have at first; the window server may give
    /// another.
    pub size: Size,
    /// The least and greatest size and the shape it asks to keep.
    pub limits: Limits,
    /// What kind of window it is.
    pub role: Role,
    /// Whether it stays above the person's other windows.
    pub above: bool,
    /// What the window server shows of it.
    pub hints: Hints,
    /// On whose behalf it comes forward as it first shows, for a toplevel
    /// or a dialog. With none it shows as the window server shows a
    /// window of a program it knows nothing more of: windowd gives it the
    /// keyboard.
    pub claim: Option<Claim>,
    /// The name of another program's window that this toplevel is a modal
    /// dialog of, which that program was given ([`Event::Exported`]) and
    /// passed on. It is asked to close ([`Event::Close`]) where the window
    /// server knows no such name, and shows by itself where that takes none
    /// from this program.
    pub over: Option<String>,
    /// Which windows this toplevel goes with as tabs of one frame. With none
    /// it is never a tab.
    pub tabs: Option<TabGroup>,
}

/// What takes the answer to [`Platform::find_window`]: whether there is a
/// window. It is dropped where no answer comes.
pub struct WindowAnswer(Box<dyn FnOnce(bool)>);

impl WindowAnswer {
    /// An answer that `takes` takes.
    #[must_use]
    pub fn new(takes: impl FnOnce(bool) + 'static) -> WindowAnswer {
        WindowAnswer(Box::new(takes))
    }

    /// Gives the answer.
    pub fn give(self, has: bool) {
        (self.0)(has);
    }
}

impl fmt::Debug for WindowAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WindowAnswer")
    }
}

/// On whose behalf an app brings a window of its own forward. The window
/// server gives the keyboard to a window the person asked for, and shows
/// any other behind the window they work in, so that what they type next
/// never goes where they did not send it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Claim {
    /// The person's, who just asked for it with a key or a button in one
    /// of the app's windows, or with the app's global shortcut, the close
    /// button or their screen reader. The window server knows, and takes
    /// it for a second.
    Person,
    /// Nobody's: a timer's, a script's, or work's that ended.
    Nobody,
    /// The person's, who asked for it in another program: this token is
    /// what that program was given for it and gave to the app.
    Token(String),
}

/// What kind of window a window is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// A window of its own, which the person moves and sizes.
    #[default]
    Toplevel,
    /// A surface placed against another of the app's windows, its
    /// parent: a menu, a popover, a list a control opened, a tooltip.
    /// Its size is its placement's, and the window server says where it
    /// went ([`Event::Placed`]) and when it is to go away
    /// ([`Event::Dismissed`]). It is drawn on its parent's frame clock:
    /// windowd times only windows of their own.
    Popup {
        /// The window it is placed against: a toplevel, a dialog, or the
        /// popup of the menu a submenu is of.
        parent: WindowId,
        /// Where it goes.
        placement: Placement,
        /// Whether it takes the keyboard and the pointer from the press
        /// or key that opened it until it is dismissed, which a press in
        /// another program does. A popup with no grab never has the
        /// keyboard, and the pointer only as `pointer` says.
        grab: bool,
        /// Whether a popup with no grab takes the pointer while the
        /// pointer is over it, as a hover card the person moves into to
        /// use its controls does. One that does not, a tooltip, has the
        /// pointer go through it to what is under it. A popup that grabs
        /// takes the pointer whatever this says.
        pointer: bool,
    },
    /// A window of its own that belongs to another, its parent: the
    /// window server keeps it above the parent and, when it is `modal`,
    /// keeps the person from the parent until it closes.
    Dialog {
        /// The window it belongs to.
        parent: WindowId,
        /// Whether the parent takes no input while it is open.
        modal: bool,
    },
    /// A surface of the desktop's own, fixed to a screen, which only the
    /// program of the desktop has ([`Platform::is_desktop`]). It takes the
    /// size the window server gives it, and is told to go away as a popup
    /// is ([`Event::Dismissed`]) if it asks to be.
    Panel(Panel),
}

/// The room a shared title bar leaves the app, in points: how high the bar
/// is, and the columns at its left and right that stay the window server's,
/// for the icon and for the buttons with a strip to move the window by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarRoom {
    /// The rows of the title bar.
    pub height: u32,
    /// The window server's columns at the left.
    pub left: u32,
    /// The window server's columns at the right.
    pub right: u32,
}

/// What the window's frame leaves to the app (DukUI design, sections 7.2
/// and 7.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameState {
    /// The title bar's room, from a window server that shares title bars,
    /// whether it shares this one or not.
    pub bar: Option<BarRoom>,
    /// The title bar lies over the window's own top rows, as many as the
    /// bar is high, and the app draws a part of it
    /// ([`OverFrame::region`]). Otherwise the bar is above the window.
    pub shared: bool,
    /// The frame goes on under the rows the app names
    /// ([`OverFrame::rows`]).
    pub goes_on: bool,
}

/// What the app draws over the window's frame, in points from the window's
/// corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverFrame {
    /// The part of a shared title bar the app draws.
    pub region: Option<Area>,
    /// How many rows right below the title bar the frame goes on under.
    pub rows: u32,
}

/// What the person does with the window's frame in a part of it the app
/// draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAct {
    /// They drag it: the window moves with the pointer until its button is
    /// let go.
    Move,
    /// They double-clicked: the window fills its screen's work area, or is
    /// as it was.
    ToggleMaximized,
    /// They ask for the window's menu, at this place in the window's
    /// points.
    Menu(i32, i32),
}

/// How the window server has a window be, beside its size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowState {
    /// It has the keyboard, and draws as the window in front.
    pub active: bool,
    /// It fills its screen's work area.
    pub maximized: bool,
    /// It fills its screen, with nothing of the desktop's around it.
    pub fullscreen: bool,
    /// It is snapped against an edge of its screen, or more, and draws
    /// no shadow or rounded corner there.
    pub tiled: bool,
    /// Nothing of it can be seen (xdg-shell's `suspended`): it draws
    /// nothing and keeps the buffer it shows (section 39.4).
    pub suspended: bool,
    /// The person drags one of its edges (xdg-shell's `resizing`): its
    /// buffers are cut from memory reserved for its screen's size, and
    /// it is drawn with no layers (section 35.5).
    pub resizing: bool,
    /// The window server keeps it above the person's other windows: the
    /// app asked, or the person chose Keep on top.
    pub above: bool,
    /// What its frame leaves to the app.
    pub frame: FrameState,
}

/// What a frame shows: the window's pixels, as premultiplied BGRA in
/// native-endian words (Wayland's ARGB8888), row by row.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    /// The frame's number, by which [`Event::Presented`] and
    /// [`Event::Discarded`] name it: the app's own count.
    pub number: u64,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// The pixels: `width * height` words.
    pub pixels: &'a [u32],
    /// What changed since the frame before, or nothing for all of it.
    pub damage: &'a [Rect],
}

/// Names a shape of the pointer over a window, as the person's cursor theme draws each
/// (`wp_cursor_shape_v1`'s shapes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CursorShape {
    /// The arrow.
    #[default]
    Default,
    /// A hand, over a link.
    Pointer,
    /// The text cursor.
    Text,
    /// Work goes on, and the window still takes input.
    Progress,
    /// The window takes no input until work is done.
    Wait,
    /// What is under it cannot be done.
    NotAllowed,
    /// Something can be grabbed.
    Grab,
    /// Something is held.
    Grabbing,
    /// What is dragged is copied where it is dropped.
    Copy,
    /// What is dragged is moved where it is dropped.
    Move,
    /// A link to what is dragged is made where it is dropped.
    Link,
    /// A column's edge, moved left and right.
    ColumnResize,
    /// A row's edge, moved up and down.
    RowResize,
    /// A crosshair, for picking a point.
    Crosshair,
    /// No pointer shows.
    Hidden,
}

/// A button of a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Button {
    /// The primary button, usually the left.
    Primary,
    /// The secondary button, usually the right.
    Secondary,
    /// The middle button, or a pressed wheel.
    Middle,
    /// The back button of a mouse with side buttons.
    Back,
    /// The forward button.
    Forward,
    /// Another, by its code (radix-input(2)).
    Other(u32),
}

/// What a pointer did over a window.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PointerKind {
    /// It came onto the window.
    Enter,
    /// It left the window.
    Leave,
    /// It moved.
    Move,
    /// A button went down, or up.
    Button {
        /// Which.
        button: Button,
        /// Whether it went down.
        pressed: bool,
    },
    /// A wheel turned or fingers scrolled: right and down are positive.
    Scroll {
        /// How far across: in points when `precise`, else in wheel
        /// notches.
        x: f64,
        /// How far down, in the same unit.
        y: f64,
        /// Whether it came smoothly, in points, as fingers on a touchpad
        /// or a free-spinning wheel move; a wheel's clicks come in
        /// notches, a fraction of one from a high-resolution wheel.
        precise: bool,
        /// Where in the gesture it is.
        phase: ScrollPhase,
    },
}

/// Where in a scroll gesture a [`PointerKind::Scroll`] is.
///
/// Fingers on a touchpad begin, move and lift, and the lift is what starts
/// a coast. A wheel, and a scroll with no lift, such as a pointing
/// stick's, are told as `Update` and, for the second, an `End` that
/// follows it at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ScrollPhase {
    /// The fingers began to move.
    Begin,
    /// The fingers move, or a wheel turns.
    Update,
    /// The fingers lifted.
    End,
}

/// A pointer's event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    /// The window it is over.
    pub window: WindowId,
    /// What it did.
    pub kind: PointerKind,
    /// Where it is, in points from the window's corner.
    pub x: f64,
    /// Where it is down from the window's top.
    pub y: f64,
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// When it happened, on the monotonic clock, as finely as the
    /// window server says.
    pub time: Duration,
}

/// How a window's frames are timed (`dukovo_frame_clock_v1`, ADR 1078).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTiming {
    /// The screen's refresh, or none while it is not known: the
    /// shortest one for a variable refresh.
    pub refresh: Option<Duration>,
    /// How long before a refresh a commit must arrive to show at it.
    pub lead: Duration,
    /// Whether the screen refreshes when a frame is ready.
    pub variable: bool,
    /// The size in pixels of the screen the window follows, once it is
    /// known: what a resize reserves memory for (section 35.5).
    pub screen: Option<(u32, u32)>,
}

/// Says which of the desktop's schemes shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Scheme {
    /// Light things on dark grounds.
    #[default]
    Dark,
    /// Dark things on light grounds.
    Light,
    /// Black and white, with lines that show.
    HighContrast,
}

/// How an output's pixels are striped, which decides whether text can be
/// drawn in the colors of the stripes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Subpixel {
    /// Not striped, or not known: text is drawn in gray.
    #[default]
    None,
    /// Red, green and blue from left to right.
    HorizontalRgb,
    /// Blue, green and red from left to right.
    HorizontalBgr,
    /// Red, green and blue from top to bottom.
    VerticalRgb,
    /// Blue, green and red from top to bottom.
    VerticalBgr,
}

/// The window color a person chose, which the frames of windows and the
/// desktop's panels take. No app paints a window of its own with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WindowColor {
    /// Red, green and blue.
    pub rgb: [u8; 3],
    /// How much of it the frames take, from 15 to 85.
    pub intensity: u8,
}

impl Default for WindowColor {
    /// The theme's own, twilight.
    fn default() -> WindowColor {
        WindowColor { rgb: [0x1d, 0x4e, 0x94], intensity: 42 }
    }
}

/// The person's look, as the window server tells every app
/// (`dukovo_look_v1`, ADR 1024).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Look {
    /// The theme's tokens for the scheme that shows, in the compact form
    /// `dukui-tokens` reads (dukovo-look(7)); empty until they come.
    pub tokens: Vec<u8>,
    /// The scheme that shows.
    pub scheme: Scheme,
    /// The window color.
    pub window_color: WindowColor,
    /// The text size, in percent.
    pub text_size: u32,
    /// Nothing moves or fades on the way.
    pub reduce_motion: bool,
    /// Translucent surfaces are solid.
    pub reduce_transparency: bool,
    /// The percent of its usual time that what goes away by itself stays.
    pub reading_time: u32,
    /// Whether Left and Right move the cursor through the text's order.
    pub logical_cursor: bool,
    /// The person's languages, as BCP 47 tags, the first preferred.
    pub languages: Vec<String>,
    /// The locale numbers and dates are written in, as a BCP 47 tag. Its
    /// extensions say what the person has of the clock, the week and the
    /// order of a date (dukovo-look(7)), as in `en-US-u-hc-h12-fw-sun`.
    pub formats: String,
    /// The system of measurement.
    pub measurement: Measurement,
    /// The temperature scale.
    pub temperature: Temperature,
    /// The latest subpixel order told for each output, by the protocol
    /// ID of the app's `wl_output` for it. [`Look::subpixel`] reads it.
    pub subpixels: Vec<(u32, Subpixel)>,
    /// The keys the person gave to this app's commands, by the command's
    /// ID: every key that reaches it, or none. A command that is not here
    /// has the keys it is built with.
    pub app_keys: Vec<(String, Vec<String>)>,
}

impl Look {
    /// The subpixel order last told for the output whose `wl_output`
    /// has the protocol ID `output`, or none if the window server told
    /// none for it, as one older than version 2 of the look.
    pub fn subpixel(&self, output: u32) -> Option<Subpixel> {
        self.subpixels.iter().find(|(known, _)| *known == output).map(|(_, order)| *order)
    }
}

/// The newest look among `events`.
fn look_among(events: &VecDeque<Event>) -> Option<&Look> {
    events.iter().rev().find_map(|event| match event {
        Event::Look(look) => Some(look),
        _ => None,
    })
}

/// What came of [`Platform::verify_person`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyResult {
    /// The person confirmed it is them.
    Yes,
    /// They closed the prompt.
    Canceled,
    /// Nobody could be asked, for this reason in a sentence.
    Unavailable(String),
}

/// What the platform tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The app is connected to a window server again, as it asked
    /// ([`Platform::reconnect`]). None of its windows is open there: it
    /// opens each again, takes the presenter and the clipboard's handles
    /// anew, and proposes its global shortcuts again. Nobody answers what it
    /// asked before.
    Connected,
    /// The person's look, when the app starts and whenever it changes:
    /// the whole of it each time.
    Look(Look),
    /// What the person's keyboard layout prints on each key, when the
    /// app starts and whenever the layout changes: the whole of it each
    /// time.
    KeyPrints(KeyPrints),
    /// The window server has the window be `size` (none to leave it to
    /// the app) and `state`, at `scale` pixels to a point: the next
    /// frame is drawn so.
    Configure {
        /// The window.
        window: WindowId,
        /// Its size, if the window server chose one.
        size: Option<Size>,
        /// How it is.
        state: WindowState,
        /// Pixels to a point, as a fraction: 1.25 at a scale of 125%.
        scale: f64,
        /// The configure's number, which the first frame drawn for it
        /// names ([`Commit::configure`]), or which
        /// [`Presenter::configured`] takes when no frame is drawn for
        /// it, as for a window that is now `suspended`. None for a new
        /// scale, which comes on its own, and on a platform whose
        /// [`Platform::present`] takes every configure as it comes.
        serial: Option<u32>,
    },
    /// The window server has room for a window of `size`, which the bars
    /// at the screen's edges leave: an app that chooses the window's size
    /// makes it no larger. It comes before the window's first configure,
    /// and again when the room changes.
    Room {
        /// The window.
        window: WindowId,
        /// How large it is at the most, in points.
        size: Size,
    },
    /// The person asked to close the window, or it is a dialog of another
    /// program's window that is not there ([`WindowOptions::over`]).
    Close(WindowId),
    /// The person pressed the window's title, which opens something as the
    /// window's [`Hints`] say. A popup may take the keyboard for it.
    TitlePressed {
        /// The window.
        window: WindowId,
        /// Where the title is, from the window's corner: over its first row.
        at: Area,
    },
    /// The keyboard on the screen lies over `area` of the window, in its
    /// points, and within it. An area with no width or height is that
    /// nothing covers the window.
    Covered {
        /// The window.
        window: WindowId,
        /// What is covered.
        area: Area,
    },
    /// The person asked for a new tab after this window's.
    NewTab(WindowId),
    /// Where the window is among the tabs of its frame, as it shows for the
    /// first time and whenever that changes.
    Tabs {
        /// The window.
        window: WindowId,
        /// Where it is.
        place: TabPlace,
    },
    /// The window server placed the popup at `rect`, in its parent's
    /// points: where it is, which its placement may not have said once
    /// the screen's edge flipped or slid it. It comes before the
    /// configure that sizes the popup, and again when the popup moves.
    Placed {
        /// The popup.
        window: WindowId,
        /// Where it is against its parent.
        rect: Area,
    },
    /// The window server took the popup's grab away, as a press in
    /// another program does, or the person is done with the panel: the app
    /// closes it.
    Dismissed {
        /// The popup or the panel.
        window: WindowId,
    },
    /// A screen was plugged in or pulled out. Every program hears of it;
    /// which screens there are is told to the desktop alone
    /// ([`ShellEvent::Screens`]).
    ScreensChanged,
    /// The name of a window for other programs, which
    /// [`Platform::export`] asked for.
    Exported {
        /// The window.
        window: WindowId,
        /// Its name.
        handle: String,
    },
    /// What the desktop alone is told.
    Shell(ShellEvent),
    /// A key, for the window with the keyboard.
    Key(KeyEvent),
    /// The window has the keyboard, or lost it.
    Focus {
        /// The window.
        window: WindowId,
        /// Whether it has it now.
        focused: bool,
    },
    /// A pointer's event.
    Pointer(PointerEvent),
    /// What became of the pointer's hold that the app asked for
    /// ([`Platform::hold_pointer`]).
    PointerHold {
        /// The window that asked.
        window: WindowId,
        /// What became of it.
        hold: PointerHold,
    },
    /// How far the mouse went while a window holds the pointer.
    Motion(PointerMotion),
    /// What is on the clipboard changed, or was first told: its kinds, as
    /// MIME types, and none when it is empty. The bytes are asked for
    /// only when the app pastes ([`Clipboard::receive`]).
    Clipboard(Vec<String>),
    /// The input method asks something of the field that has the focus
    /// in the window (`text-input-v3`'s `done`): its events of one `done`
    /// come one after the other, in the order they apply.
    TextInput {
        /// The window.
        window: WindowId,
        /// What is asked.
        event: TextInputEvent,
    },
    /// A command's global shortcut was decided, or its key was pressed
    /// or let go, in whatever program has the keyboard.
    Shortcut(Shortcut),
    /// Where a permission stands that the app asks for while it runs, or
    /// what became of its question ([`Platform::ask_permission`]).
    Permission(Permission),
    /// What came of a capture that the app asked for ([`Platform::capture`]).
    Capture {
        /// The number the app gave it.
        id: u32,
        /// What is told of it.
        told: capture::Told,
    },
    /// What the window server told of a pane that the app opened
    /// ([`Platform::open_pane`]).
    Pane {
        /// The number the app gave it.
        pane: u32,
        /// What is told of it.
        told: terminal_pane::Told,
    },
    /// What came of a color that the person was to point at
    /// ([`Platform::pick_color`]).
    ColorPicked {
        /// The number the app gave it.
        id: u32,
        /// Its red, green and blue in sRGB, or why there is none.
        color: Result<[u8; 3], capture::Reason>,
    },
    /// How the window's frames are timed changed, or was first told.
    Timing {
        /// The window.
        window: WindowId,
        /// How.
        timing: FrameTiming,
    },
    /// The frame of this number showed (`wp_presentation`).
    Presented {
        /// The window.
        window: WindowId,
        /// The frame's number.
        frame: u64,
        /// When it showed, on the monotonic clock.
        time: Duration,
        /// The screen's refresh then, if it is known.
        refresh: Option<Duration>,
    },
    /// The frame of this number never showed: a later one took its
    /// place, or the window could not be seen.
    Discarded {
        /// The window.
        window: WindowId,
        /// The frame's number.
        frame: u64,
    },
    /// The window may be drawn again: the buffer it would be drawn into
    /// is free, after a frame that waited for one.
    Free(WindowId),
    /// The window server will likely show the hidden window soon: what
    /// its first frame needs is made now, and nothing is drawn until it
    /// is no longer `suspended` (section 35.4).
    AboutToShow(WindowId),
    /// The show the last [`Event::AboutToShow`] foretold will not come.
    ShowCanceled(WindowId),
    /// A screen reader listens to the window's tree, or no longer does.
    /// The app describes the window only while one does
    /// ([`Platform::access`]), and its first update after one begins to
    /// listen holds the whole tree.
    TreeWanted {
        /// The window.
        window: WindowId,
        /// Whether a reader listens now.
        wanted: bool,
    },
    /// The screen reader asks something of a node of the window, as
    /// AccessKit names it: the node, the action, and what it is done
    /// with, read from the reader's words as a person's typing is.
    Act {
        /// The window.
        window: WindowId,
        /// What is asked.
        request: accesskit::ActionRequest,
    },

    /// A drag is over one of the app's windows: one that the app started
    /// ([`Platform::start_drag`]), or another program.
    Drag {
        /// The window.
        window: WindowId,
        /// What the drag did there.
        event: DragEvent,
    },
    /// The window server ended the drag that the app started.
    DragEnded(DragEnd),
    /// The person's session is signing out (`dukovo_session_v1`): the app
    /// saves and closes what it can, says [`Platform::unsaved`] for each
    /// window that holds the sign-out, then [`Platform::signed_out`].
    SigningOut {
        /// Names this sign-out, which a second one that comes while it
        /// runs does not share.
        serial: u32,
        /// Whether nothing can hold it: the app saves at once and asks the
        /// person nothing.
        forced: bool,
    },
    /// The person canceled the sign-out of `serial`.
    SignOutCanceled {
        /// The sign-out's.
        serial: u32,
    },
    /// The answer to [`Platform::verify_person`] `id`
    /// (`dukovo_session_v1`).
    Verified {
        /// The number the request was sent with.
        id: u32,
        /// What came of it.
        result: VerifyResult,
    },
    /// A newer version of the app is installed.
    Updated {
        /// The new version.
        version: String,
    },
    /// What powers the machine and how much it is to use, when the app
    /// starts and whenever either changes (`dukovo_power_v1`).
    Power {
        /// Whether the machine runs on its battery.
        on_battery: bool,
        /// Whether it is to use as little power as possible.
        saving: bool,
    },
    /// The machine sleeps a moment from now, and the app with it.
    Sleep,
    /// The machine woke, or did not sleep after all.
    Wake,
}

/// Why the platform could not do what was asked.
#[derive(Debug)]
pub enum PlatformError {
    /// The window server is gone, or ended the connection.
    Gone,
    /// The window server lacks what the platform needs: its name.
    Lacks(&'static str),
    /// The window of this number is not open.
    NoWindow(WindowId),
    /// The system refused: memory, descriptors, or the connection.
    Io(io::Error),
    /// The render thread took the presenter, and presents every frame.
    PresenterTaken,
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlatformError::Gone => f.write_str("the window server is gone"),
            PlatformError::Lacks(what) => write!(f, "the window server lacks {what}"),
            PlatformError::NoWindow(window) => write!(f, "no window {} is open", window.0),
            PlatformError::Io(error) => error.fmt(f),
            PlatformError::PresenterTaken => f.write_str("the render thread presents the frames"),
        }
    }
}

impl std::error::Error for PlatformError {}

impl From<io::Error> for PlatformError {
    fn from(error: io::Error) -> PlatformError {
        PlatformError::Io(error)
    }
}

/// What the event loop waits for on a platform's descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interest {
    /// Nothing: events wait already, and the loop does not sleep.
    Nothing,
    /// That it can be read.
    Read,
    /// That it can be read, or written: what the platform has to send
    /// did not all fit.
    ReadWrite,
}

/// The bytes a window's lasting name has at most.
pub const NAME_MOST: usize = 255;

/// Where an app's windows live: the window server, or no screen at all.
///
/// The UI thread calls it in a cycle, through [`EventLoop::wait_with`]:
/// [`Platform::prepare`], a wait on [`Platform::wait`] with what else the
/// thread waits for, [`Platform::ready`], then [`Platform::events`]; in
/// between, it opens windows and hands over frames.
///
/// Only the wait finds the window server gone, and says so once
/// ([`PlatformError::Gone`]). Every window went with it. From then until
/// [`Event::Connected`] answers a [`Platform::reconnect`], what the app
/// asks goes nowhere: a window opened then has a number and nothing else,
/// as those opened before do, and the app opens them all again.
pub trait Platform {
    /// Gets ready for the UI thread to wait: handles what was read
    /// already, sends what waits to be sent, and says what to wait for.
    ///
    /// Until [`Platform::ready`], the platform may hold its connection's
    /// read, and a render thread that reads the connection then waits
    /// for it: the UI thread does not wait on the render thread between
    /// the two, and ends it before a last `prepare`.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    fn prepare(&mut self) -> Result<Interest, PlatformError>;

    /// What the event loop waits on for the platform.
    fn wait(&self) -> Wait<'_>;

    /// Gives the platform what wakes the loop that waits for it, before
    /// its first wait: one whose [`Platform::wait`] is [`Wait::Waker`] says
    /// with it that it has events.
    fn wake_with(&mut self, _waker: Waker) {}

    /// When the platform is to be called again whatever comes, as for a
    /// key that repeats while it is held.
    fn deadline(&self) -> Option<Instant>;

    /// The wait ended: its descriptor can be read if `readable`, and
    /// written if `writable`. Reads what came, and handles it.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError>;

    /// The events that came since this was last asked, in their order.
    fn events(&mut self) -> Vec<Event>;

    /// The newest look among the events that wait to be taken, so that the
    /// app's first window opens in it. The event is told as any other.
    fn look(&self) -> Option<&Look> {
        None
    }

    /// Begins to connect to the window server again, after a wait found
    /// it gone. [`Event::Connected`] says when windows can open; a wait
    /// that says it is gone before that says that this came to nothing. A
    /// connection there is ends.
    ///
    /// # Errors
    ///
    /// When there is no window server to connect to.
    fn reconnect(&mut self) -> Result<(), PlatformError> {
        Err(PlatformError::Gone)
    }

    /// Asks the window server to have the person confirm it is them, for
    /// the toplevel `window`, saying `reason`; a yes at most `within_ms`
    /// old counts. The answer comes as [`Event::Verified`] with `id`.
    ///
    /// # Errors
    ///
    /// When the window server has no way to ask, or the window is gone.
    fn verify_person(
        &mut self,
        window: WindowId,
        id: u32,
        reason: &str,
        within_ms: u32,
    ) -> Result<(), PlatformError> {
        let _ = (window, id, reason, within_ms);
        Err(PlatformError::Gone)
    }

    /// The serial of the last thing the person did in the app, by which the
    /// window server knows that an administrator's work is asked for by them:
    /// 0 for an act that reached it as no event, or none at all.
    fn person_serial(&mut self) -> u32 {
        0
    }

    /// Has the window server ask the person for `permission`, by its name in
    /// the manifest, for `reason`, after the last thing they did in the app.
    /// What became of it comes as [`Event::Permission`], once for each
    /// question, on the connection that it was asked on.
    ///
    /// # Errors
    ///
    /// When the window server has no way to ask, or a text is none that it
    /// takes.
    fn ask_permission(&mut self, permission: &str, reason: &str) -> Result<(), PlatformError> {
        let _ = (permission, reason);
        Err(PlatformError::Lacks("permissions that are asked for at use"))
    }

    /// Has the window server capture what `wants` says, after the last thing
    /// the person did in the app. What comes of it arrives as
    /// [`Event::Capture`] with `id`, on the connection that it was asked on.
    ///
    /// # Errors
    ///
    /// When the window server has no way to capture, or is gone.
    fn capture(
        &mut self,
        id: u32,
        wants: &capture::Wants,
    ) -> Result<Arc<dyn capture::Link>, PlatformError> {
        let _ = (id, wants);
        Err(PlatformError::Lacks("captures of the screen"))
    }

    /// Whether the window server shows the system's Terminal in a place of an
    /// app's window.
    fn shows_terminals(&self) -> bool {
        false
    }

    /// Asks for a Terminal in the pane `pane` of `window`, in the folder that
    /// is open as `open` and whose path is `folder`, after the last thing the
    /// person did in the app. The path is absolute and of no more than
    /// [`terminal_pane::FOLDER_MOST`] bytes, and an app has no more than
    /// [`terminal_pane::PANES_MOST`] panes: the window server ends the
    /// connection of one that goes past that. What comes of it arrives as
    /// [`Event::Pane`], on the connection that it was asked on. The pane shows
    /// where the window's frames say ([`present::Commit::panes`]), and stays
    /// one of `window`'s until it is let go.
    ///
    /// # Errors
    ///
    /// When the window server has no panes, the window is gone, or a text is
    /// none that it takes.
    fn open_pane(
        &mut self,
        pane: u32,
        window: WindowId,
        folder: &str,
        open: &File,
    ) -> Result<Arc<dyn terminal_pane::Link>, PlatformError> {
        let _ = (pane, window, folder, open);
        Err(PlatformError::Lacks("panes of Terminal"))
    }

    /// Asks for `line` at the prompt of the pane `pane`, after the last thing
    /// the person did in the app. What became of it is told by `number`. A
    /// line has from 1 to [`terminal_pane::LINE_MOST`] bytes and no zero byte.
    ///
    /// # Errors
    ///
    /// When there is no such pane, or the line is none that the window server
    /// takes.
    fn line_in_pane(&mut self, pane: u32, number: u32, line: &str) -> Result<(), PlatformError> {
        let _ = (pane, number, line);
        Err(PlatformError::Lacks("panes of Terminal"))
    }

    /// Asks, after the last thing the person did in the app, for the Terminal
    /// of `pane` back that they gave a window of its own.
    ///
    /// # Errors
    ///
    /// When there is no such pane.
    fn take_pane_back(&mut self, pane: u32) -> Result<(), PlatformError> {
        let _ = pane;
        Err(PlatformError::Lacks("panes of Terminal"))
    }

    /// Whether the window server lets the person point at a color of the
    /// screen for the app.
    fn picks_colors(&self) -> bool {
        false
    }

    /// Has the person point at a color of the screen for `window`, after the
    /// last thing they did in the app; `reason` tells them what it is for, in
    /// their language. What comes of it arrives as [`Event::ColorPicked`]
    /// with `id`, and nothing else of the screen does. The link's `stop`
    /// takes the question back.
    ///
    /// # Errors
    ///
    /// When the window server has no way to ask, or is gone.
    fn pick_color(
        &mut self,
        id: u32,
        window: WindowId,
        reason: &str,
    ) -> Result<Arc<dyn capture::Link>, PlatformError> {
        let _ = (id, window, reason);
        Err(PlatformError::Lacks("colors of the screen"))
    }

    /// Says that `window` has unsaved work, which holds the sign-out of
    /// `serial` back ([`Event::SigningOut`]). The window server ignores it
    /// for a forced sign-out and for a window that is not a toplevel.
    fn unsaved(&mut self, serial: u32, window: WindowId) {
        let _ = (serial, window);
    }

    /// Says that the app has said all it will for the sign-out of
    /// `serial`, and sends it at once: the app may end right after.
    fn signed_out(&mut self, serial: u32) {
        let _ = serial;
    }

    /// Asks for the service that answers AI clients (actionsd(8)) to connect
    /// to this app, for work the app holds. The window server lets one such
    /// request in ten seconds count, and answers nothing. One that offers no
    /// way to ask does nothing.
    fn wants_service(&mut self) {}

    /// Asks whether the process of the number `process`, or the nearest one
    /// above it that has any, has a window that the person can be shown by
    /// [`Platform::show_window_of`]. The app's own windows are none. What
    /// the window server says goes to `answer`, which is dropped where
    /// there is none to come: the app is one that may not ask, as in a
    /// sandbox, or the window server is gone.
    ///
    /// # Errors
    ///
    /// When the window server cannot be asked.
    fn find_window(&mut self, process: u64, answer: WindowAnswer) -> Result<(), PlatformError> {
        drop((process, answer));
        Ok(())
    }

    /// Shows the person that window, with the keyboard, if there is one by
    /// now: as they asked, by the last key, button or act of their screen
    /// reader's that the app was told of, no more than a second ago.
    ///
    /// # Errors
    ///
    /// When the window server cannot be asked.
    fn show_window_of(&mut self, _process: u64) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("the windows of other programs"))
    }

    /// The number of `window`'s surface on the app's connection to the
    /// window server, by which another program that knows the app's process
    /// names the window to it. None while the window is not open.
    fn surface(&self, window: WindowId) -> Option<u32> {
        let _ = window;
        None
    }

    /// Opens a window as `options` ask. It shows once it has drawn its
    /// first frame, after its first [`Event::Configure`].
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    fn open(&mut self, options: &WindowOptions) -> Result<WindowId, PlatformError>;

    /// Closes the window. Closing one that is not open does nothing. The
    /// window a popup was opened from is told next where the keyboard went
    /// that the popup had ([`Event::Focus`]).
    fn close(&mut self, window: WindowId);

    /// Gives the window another title.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn set_title(&mut self, window: WindowId, title: &str) -> Result<(), PlatformError>;

    /// Gives the window another lasting name, under which the window
    /// server keeps its place from then on ([`WindowOptions::name`]).
    ///
    /// # Errors
    ///
    /// When the window is not an open toplevel or dialog, or the name is
    /// empty or longer than [`NAME_MOST`] bytes.
    fn set_name(&mut self, window: WindowId, name: &str) -> Result<(), PlatformError> {
        let _ = (window, name);
        Ok(())
    }

    /// Hands the web address `url` to the system to open in the person's
    /// browser, and says whether it took it: a system with no program that
    /// opens links takes none.
    fn open_link(&mut self, url: &str) -> bool {
        let _ = url;
        false
    }

    /// Asks the window server for a token of what the person pressed in the
    /// app within the last second, for the program that opens what the app
    /// asks to have opened. The token comes while the loop runs, so the
    /// receiver is read on another thread. None where the window server gives
    /// none. It alone judges what a token is worth.
    fn press_token(&mut self) -> Option<Receiver<String>> {
        None
    }

    /// Asks the window server for a window of `size` points. The server
    /// answers with a configure, which may give another size: the window
    /// keeps the size it is configured with, and draws for that.
    ///
    /// A platform that cannot ask says so, and a window that is told no
    /// size keeps the one it has.
    ///
    /// # Errors
    ///
    /// When the window is not open, or the platform cannot ask for a size.
    fn resize(&mut self, _window: WindowId, _size: Size) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a request for a window's size"))
    }

    /// Has the popup `window` placed as `placement` says, against the
    /// parent it was opened with: [`Event::Placed`] says where it went,
    /// and a configure follows when its size changed.
    ///
    /// # Errors
    ///
    /// When the window is not an open popup, or the window server cannot
    /// move a popup.
    fn reposition(
        &mut self,
        _window: WindowId,
        _placement: &Placement,
    ) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a popup's new place"))
    }

    /// Has the pointer show as `shape` while it is over the window.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn set_cursor(&mut self, window: WindowId, shape: CursorShape) -> Result<(), PlatformError>;

    /// The size of the screen the app's windows show on, in points, if
    /// the platform knows it: no popup is larger.
    fn screen(&self) -> Option<Size> {
        None
    }

    /// The size, in points, no window is larger than as it opens, if the
    /// platform knows it: the screen's, or that of the room a stage in a
    /// window of another system can have.
    fn window_most(&self) -> Option<Size> {
        self.screen()
    }

    /// Has the frame of `window` show `icon` of the system's set in place of
    /// the app's own, as a window has it that is a tool's and not the app's.
    /// Dukovo's frames show no app's icon yet, so its platform does nothing.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn set_icon(&mut self, _window: WindowId, _icon: &str) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Hands over the window's next frame, drawn for the window's last
    /// configure. Returns whether it was taken: with no buffer free, it
    /// is not, and [`Event::Free`] says when one is.
    ///
    /// # Errors
    ///
    /// When the window is not open, the frame's pixels are not its size,
    /// the window server is gone, or the render thread took the
    /// presenter.
    fn present(&mut self, window: WindowId, frame: &Frame<'_>) -> Result<bool, PlatformError>;

    /// Hands over what the window holds, for the screen reader: an update
    /// of its tree, with the nodes that changed. It goes to the reader
    /// while one listens ([`Event::TreeWanted`]); an update that holds the
    /// tree's information (`tree`) holds the whole tree, and is the one
    /// the reader is sent first, the updates before it being dropped, as
    /// are those while nobody listens.
    ///
    /// # Errors
    ///
    /// When the window is not open, or no file can be made for the update.
    fn access(
        &mut self,
        window: WindowId,
        update: accesskit::TreeUpdate,
    ) -> Result<(), PlatformError>;

    /// The handle the app copies to and pastes from the clipboard with.
    /// A platform with no clipboard gives one that refuses every call.
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        Arc::new(clipboard::Lacking)
    }

    /// The handle the app copies to and pastes from the primary selection
    /// with, which a middle click pastes: none when the window server
    /// offers no primary selection. windowd offers it whatever the
    /// person's setting, and while middle-click paste is off cancels each
    /// selection the app makes and says that nothing is selected.
    fn primary_selection(&self) -> Option<Arc<dyn Clipboard>> {
        None
    }

    /// Tells the input method of the field of `window` that has the focus,
    /// or, with none, that no field has it. The state is sent when it
    /// differs from the one sent before. A platform with no input method
    /// does nothing, and the app types through its keys alone.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn set_text_input(
        &mut self,
        window: WindowId,
        state: Option<&TextInputState>,
    ) -> Result<(), PlatformError> {
        let _ = (window, state);
        Ok(())
    }

    /// Has the window server send the desktop's keys to `window` too while
    /// it has the keyboard, if it `holds` them, for a person who presses the
    /// keys that something is to have, or gives them back. Where no window
    /// server has keys of its own, or keeps them, it does nothing.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn hold_keys(&mut self, window: WindowId, holds: bool) -> Result<(), PlatformError> {
        let _ = (window, holds);
        Ok(())
    }

    /// Whether the window server can hold the pointer in a window.
    fn holds_pointers(&self) -> bool {
        false
    }

    /// Holds the pointer where it is in `window`, if it `holds` it, or lets
    /// it go. What comes of holding it is told as [`Event::PointerHold`],
    /// and while it is held a mouse's motion comes as [`Event::Motion`]. One
    /// window of an app holds it at a time: the last that asked. Where the
    /// window server can't ([`Platform::holds_pointers`]), it does nothing.
    ///
    /// The person always has the pointer back when they go to another
    /// window, open the menu or lock the screen, whatever the app asked.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn hold_pointer(&mut self, window: WindowId, holds: bool) -> Result<(), PlatformError> {
        let _ = (window, holds);
        Ok(())
    }

    /// Tells the window server where the control with the keyboard and
    /// the text cursor of `window` are, for a magnifier that follows them.
    /// The platform sends them only while the window server asks for
    /// them, and sends the last told again when it begins to. A platform
    /// with no magnifier does nothing.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn set_spots(&mut self, window: WindowId, spots: &Spots) -> Result<(), PlatformError> {
        let _ = (window, spots);
        Ok(())
    }

    /// Has the panel `window` show `pictures` of windows and desktops in
    /// place of those it showed, over what it draws there. The window
    /// server draws them; the app is never given what they show.
    ///
    /// # Errors
    ///
    /// When the window is not an open panel of the desktop's.
    fn set_pictures(
        &mut self,
        _window: WindowId,
        _pictures: &[shell::Pictured],
    ) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("pictures of windows"))
    }

    /// Proposes `key` as the global shortcut of the command `command`,
    /// which `label` names to the person. The answer comes as
    /// [`Event::Shortcut`]. A platform with no global shortcuts tells
    /// nothing, and the command has no key.
    ///
    /// # Errors
    ///
    /// When the window server cannot be asked.
    fn propose_shortcut(
        &mut self,
        command: &str,
        label: &str,
        key: &str,
    ) -> Result<(), PlatformError> {
        let _ = (command, label, key);
        Ok(())
    }

    /// Has the window keep `limits` from its next commit, which the
    /// platform makes. A window server that offers no way to keep an
    /// aspect ratio keeps the sizes alone.
    ///
    /// # Errors
    ///
    /// When the window is not an open toplevel or dialog, or the platform
    /// cannot ask.
    fn set_limits(&mut self, _window: WindowId, _limits: Limits) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a window's limits"))
    }

    /// Has the window stay above the person's other windows, or not. A
    /// window server that offers no way to does nothing.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn set_above(&mut self, _window: WindowId, _above: bool) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a window kept above"))
    }

    /// Says what the window server is to show of the window beside its
    /// content. A window server that offers no way to hear it does
    /// nothing.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn set_hints(&mut self, _window: WindowId, _hints: Hints) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a window's hints"))
    }

    /// Asks for the window to draw a part of its title bar, or to leave
    /// the bar to the window server, as it is at first. The window server
    /// answers with a configure when that changes ([`FrameState::shared`]):
    /// the person may have turned shared title bars off.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn share_title_bar(&mut self, _window: WindowId, _share: bool) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a title bar that is shared"))
    }

    /// Asks `act` of the tabs of the window's frame. The window server says
    /// what came of it ([`Event::Tabs`]).
    ///
    /// # Errors
    ///
    /// When the window is not an open toplevel, or the platform keeps no
    /// tabs.
    fn act_on_tabs(&mut self, _window: WindowId, _act: TabAct) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("windows as tabs"))
    }

    /// Says what the window draws over its frame from its next frame on.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn set_over_frame(&mut self, _window: WindowId, _over: OverFrame) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a frame the app draws over"))
    }

    /// Carries out what the person did with the frame where the app draws
    /// over it.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn act_on_frame(&mut self, _window: WindowId, _act: FrameAct) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a frame the app draws over"))
    }

    /// Shows how far something in the window is on its taskbar button, from
    /// 0 to 1; none takes it away.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn set_progress(&mut self, _window: WindowId, _done: Option<f64>) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a taskbar"))
    }

    /// Puts `count` on the app's taskbar button; 0 takes it away.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn set_badge(&mut self, _count: u32) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a taskbar"))
    }

    /// Has the window's taskbar button ask for the person, until the
    /// window has the keyboard.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn request_attention(&mut self, _window: WindowId) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a taskbar"))
    }

    /// Asks for the window to fill its screen with no frame, or to be as
    /// it was before. The window server answers with a configure.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn set_full_screen(&mut self, _window: WindowId, _full: bool) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a full-screen window"))
    }

    /// Asks for the name of `window` for other programs, by which one can
    /// put a dialog of its own over it: [`Event::Exported`] brings it. It
    /// stays the same for as long as the window is open.
    ///
    /// # Errors
    ///
    /// When the window is not open or is no window of its own, or the
    /// window server gives windows no names.
    fn export(&mut self, _window: WindowId) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a window's name for other programs"))
    }

    /// Brings `window` forward on behalf of whom `claim` says, which
    /// decides whether it is given the keyboard.
    ///
    /// # Errors
    ///
    /// As [`Platform::set_limits`].
    fn activate(&mut self, _window: WindowId, _claim: Claim) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("bringing a window forward"))
    }

    /// Whether the app is the desktop: it is told [`Event::Shell`], opens
    /// panels ([`Role::Panel`]), and asks for what [`ShellRequest`] names.
    fn is_desktop(&self) -> bool {
        false
    }

    /// Asks the window server for `request`, for the person if `by_person`:
    /// they alone raise and close windows and start apps, by the last key,
    /// button or act of their screen reader's that the app was told of.
    ///
    /// # Errors
    ///
    /// When the app is not the desktop, what is asked is not for whom it is
    /// asked, or a screen it names is gone. A window that is gone is no
    /// error.
    fn ask_shell(
        &mut self,
        _request: &ShellRequest,
        _by_person: bool,
    ) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("dukovo_shell_manager_v1"))
    }

    /// Has the panel `window` lie at `place`; its size comes with its next
    /// configure.
    ///
    /// # Errors
    ///
    /// When the window is not open, or is no panel.
    fn place_panel(&mut self, _window: WindowId, _place: PanelPlace) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("dukovo_shell_manager_v1"))
    }

    /// Has the panel `window` be as `manner` says.
    ///
    /// # Errors
    ///
    /// As [`Platform::place_panel`].
    fn set_manner(&mut self, _window: WindowId, _manner: PanelManner) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("dukovo_shell_manager_v1"))
    }

    /// Gives the keyboard back to the window the person works in, if the
    /// panel `window` has it.
    ///
    /// # Errors
    ///
    /// As [`Platform::place_panel`].
    fn leave_keyboard(&mut self, _window: WindowId) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("dukovo_shell_manager_v1"))
    }

    /// Gives the render thread the presenter, through which it draws and
    /// commits every window's frames from then on; the platform then
    /// tells nothing of the frames' buffers or presentation.
    ///
    /// # Errors
    ///
    /// When it was taken already, or the window server is gone.
    fn presenter(&mut self) -> Result<Box<dyn Presenter>, PlatformError>;

    /// Starts a drag from `window` with the press of a pointer's button
    /// that holds the pointer, so that the drag goes over the app's
    /// other windows too, and over those of other programs, which can read
    /// what is in `out` once it is dropped there. It is told as
    /// [`Event::Drag`] over each of the app's windows, `window` included,
    /// and ends with [`Event::DragEnded`]. Meanwhile the pointer is over
    /// none of them. Over its own windows the app says what a drop would do
    /// ([`Platform::set_drop`]) and resolves the drop itself.
    ///
    /// # Errors
    ///
    /// When the window is not open, a drag of the app's runs already, or
    /// the window server has no drags.
    fn start_drag(&mut self, window: WindowId, out: DragOut) -> Result<(), PlatformError> {
        let _ = (window, out);
        Err(PlatformError::Lacks("drags"))
    }

    /// Says what a drop of the drag over one of the app's windows would do
    /// where it is now: the window server shows it with the pointer, and
    /// drops the drag there only if it does something. Until the app says,
    /// a drop on a window the drag comes to does nothing. A platform with
    /// no drags does nothing.
    fn set_drop(&mut self, effect: Option<DropEffect>) {
        let _ = effect;
    }

    /// Ends the app's drag with nothing dropped, as at Escape or when
    /// its window closes. No [`Event::DragEnded`] follows: the app ended
    /// it. A platform with no drags does nothing.
    fn end_drag(&mut self) {}
}
