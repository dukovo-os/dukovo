// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop: the programs' windows on the screens, and the keys and
//! the pointer that reach them.
//!
//! [`Desktop`] is told what happened, one thing at a time: a program
//! wrote, a device said something, the display layer has an event, the
//! time to draw has come. It waits for nothing itself, so `main` waits
//! for all of it in one place, and the tests tell it each thing in the
//! order they choose.
//!
//! Each press, motion and key is the window manager's first
//! ([`crate::manager`]): what it does not keep reaches the program
//! whose surface is under the pointer, or which has the keyboard.

mod asked_picture;
mod capturing;
mod corner;
mod desktopd;
#[cfg(feature = "test-input")]
mod driven;
mod driving;
pub mod for_client;
mod panels;
mod picking;
mod picturing;
mod pointing;
mod shot_bar;
pub mod shot_taken;
mod trial;
mod views;

use std::io;
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use accounts::request::{ClientsWork, PressAsked};
use aids::Did;
use display::Holder;
use display::abi::DisplayEvent;
use display::loan::Asked;
use display::loan::reader::{Named, Screen, Speech, Typed as BrailleKey};
use display::screen_link::{AiRule, Opens, Rest};
use input::abi::{
    BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT,
    KEY_RIGHTALT,
};
use keymap::Keymap;
use radix_abi::input::{PRESSED, RELEASED};
use reading::{Pressed, ReaderKey};
use serde_json::Value;
use settings_file::hours::{self, WallClock};
use settings_file::screens::{entry_key, lay_layout};
use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::desktop::Window;
use smithay::input::keyboard::{FilterResult, Keysym, ModifiersState, XkbConfig};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, RelativeMotionEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, Resource};
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER};
use sysapi::time::monotonic_ns;
use touchpad::{Phase, Toward};
use window_frame::{Part, Zoom};
use window_protocols::accessibility::Spot;
use window_protocols::power::State;
use window_protocols::shell::{Key, Shot};

use crate::access::Accessible;
use crate::banners::Banners;
#[cfg(test)]
use crate::capture::Captures;
use crate::capture::picker::Picker;
use crate::capture::sign::Sign;
use crate::cards::{ASK_WITHIN_NS, Id};
use crate::clients::{Clients, Serves, Who};
use crate::consent::Status;
use crate::constraints::{self, Held, Kind};
use crate::curve::Curve;
use crate::drag_edge::DragEdge;
use crate::drives::swiping::Goes;
use crate::drives::{HeldBy, looking};
#[cfg(test)]
use crate::find_window::Finder;
use crate::frame_clock;
use crate::given_keys;
use crate::hot_corner::HotCorner;
use crate::key_aids::KeyAids;
use crate::keys::{self, Aid, Ask, Chord};
use crate::link::Link;
use crate::locator::{self, Locator};
use crate::look::Dress;
use crate::magnify::{self, PERCENT_LEAST};
use crate::manager::Manager;
use crate::mouse_keys::{Button, Does, MouseKeys, Pace};
use crate::notices::Notice;
use crate::osd::{OnScreen, SHOWS_FOR};
use crate::permissions::Permissions;
use crate::picture::On;
use crate::places::Places;
use crate::pointer::{Pointers, Shape, Shown};
use crate::presses;
use crate::reader::{self, own::Own};
use crate::scene::{Behind, Mark, MarkParts, Scene};
use crate::screen_link::{LevelKind, Says};
use crate::screen_picture::{self, Picturing, Stage};
use crate::screens::{Failed, Magnifier, Pointing, Screens, Told};
use crate::session_protocol::{self, Step};
use crate::settings::screens::ScreensSet;
use crate::settings::{Choice, Colors, CornerDoes, Keys, Magnifying, Settings, Tint};
use crate::shell::Shell;
use crate::shell_protocol::Desktopd;
use crate::shell_protocol::surfaces::keyboard::Key as TypedKey;
use crate::stuck::Stuck;
#[cfg(feature = "test-input")]
use crate::test_input;
use crate::tips::{self, Help};
#[cfg(test)]
use crate::typed::Typed;
use crate::windows::{Framed, Under, Windows};
use dukui_tokens::script::reads_from_the_right;
use screen_colors::filter::{self, Filter};
use screen_colors::tint;
use window_frame::level::{self, Icon, Level, Shows};

/// How far one notch of a wheel scrolls, as the programs reckon it.
const NOTCH: f64 = 15.0;

/// The Linux codes of a pointer's buttons.
const BUTTONS: std::ops::Range<u16> = BTN_LEFT..BTN_LEFT + 8;

/// For how long after a card that had the keyboard no key reaches a window
/// that did not have it before: as long as a card is held itself, since the
/// key was on its way to the card.
const KEYS_REST_NS: u64 = 500_000_000;

/// How many frames in a row may fail to be drawn before the desktop
/// ends. One fails when a program's pixels cannot be read, and that
/// program is gone before the next is drawn; frames that go on failing
/// fail for a reason that letting a program go does not mend.
const SPOILED_MOST: u8 = 3;

/// By how many pixels to a point a key of the desktop's makes a screen
/// larger or smaller, and the most it makes one: a zoom is set as far
/// as four in a file (windowd.json(5)), which one press too many
/// should not reach.
const SCALE_STEP: f64 = 0.25;
const SCALE_MOST: f64 = 3.0;

/// What a key that reaches no program is windowd's for.
#[derive(Clone, Copy, Debug)]
enum Kept {
    /// A chord that `main` sees to.
    Chord(Chord),
    /// A key of the window manager's.
    Ask(Ask),
    /// A key of desktopd's, with the number of a button of the taskbar, or of
    /// the steps to a window.
    Desktop(Key, i32),
    /// The key that is held to look through the windows.
    Look,
    /// A key that is nobody's: a window that has all to itself keeps it from
    /// the desktop, or desktopd, whose it is, hangs, or a switch between the
    /// windows had it.
    Nobody,
    /// A key of the desktop's aids.
    Aid(Aid),
    /// Escape while a change of the screens is tried.
    PutBack,
    /// A key while the window manager has the keys, with Ctrl and Shift
    /// held or not, and what it types in the layout's Latin letters.
    Key((bool, bool), Option<char>),
    /// The secure key, where the kernel did not keep it: it asks
    /// nothing.
    Secure,
    /// A key the global shortcut card took, or an app's global
    /// shortcut, whose program was sent `pressed` (ADR 1087).
    Shortcut,
    /// A key while the card has the keyboard, with Shift held or not (ADR
    /// 1048).
    Card { shift: bool },
    /// A key with Ctrl, Alt or Super held while the card has the keyboard,
    /// which is no chord of the desktop's: it was meant for a window, and
    /// asks nothing.
    BesideCard,
    /// Escape while a program drags, which ends the drag.
    Drag,
    /// A Print key, with what it takes a picture of (ADR 1211).
    Picture(Shot),
    /// A key while the person marks a picture, with Shift and Ctrl held or
    /// not.
    Marking { shift: bool, ctrl: bool },
}

/// What becomes of the key of `code` pressed with `held` down, the left
/// Shift among them or not, if it is one of the desktop's chords (lock,
/// switch console, end the session) or aids: they act even while a card
/// waits for a key. A session that `locks` has no chord that ends it, and
/// any other none that locks.
fn kept_always(
    table: &keys::Table,
    held: &ModifiersState,
    (code, left_shift): (u16, bool),
    locks: bool,
) -> Option<Kept> {
    let acts = |chord: &Chord| match chord {
        Chord::Lock => locks,
        Chord::End => !locks,
        _ => true,
    };
    let chord = table.chord(held, code).filter(acts).map(Kept::Chord);
    let mouse_keys = || table.turns_mouse_keys(held, code, left_shift).then_some(Aid::MouseKeys);
    chord.or_else(|| table.aid(held, code).or_else(mouse_keys).map(Kept::Aid))
}

/// A thing the magnifier's view is brought to: a rectangle of a
/// window, or of the desktop for no window.
type Thing = (Option<Window>, Rectangle<i32, Logical>);

/// Where the things were that the magnifier's view follows beside the
/// pointer, when the desktop last settled: a thing is looked at when
/// it is somewhere else than it was.
#[derive(Clone, Debug, Default, PartialEq)]
struct Looked {
    /// What has the keyboard.
    focus: Option<Thing>,
    /// The text cursor.
    caret: Option<Thing>,
    /// What the screen reader reads.
    reader: Option<Thing>,
}

/// What a card took the keyboard from.
#[derive(Debug)]
struct KeysFrom {
    /// The window the person worked in, which has it back.
    window: Option<Window>,
    /// The one that came after it by itself.
    now: Option<Window>,
    /// Whether a panel of the window manager's had the keys.
    panel: bool,
}

/// A time of the monotonic clock as the protocols carry it: in
/// milliseconds, the low 32 bits.
fn ms(time_ns: u64) -> u32 {
    (time_ns / 1_000_000) as u32
}

/// A row of the sign-out sheet, as the tests look at it: what it says,
/// the word at its right, and where it lies on the desktop.
#[cfg(test)]
pub type SheetRow = (String, String, Option<Rectangle<i32, Logical>>);

/// The desktop.
pub struct Desktop<L: Link>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    display: Display<Shell>,
    shell: Shell,
    clients: Clients,
    renderer: PixmanRenderer,
    screens: Screens<L>,
    /// What the person has set of the screens.
    screens_set: ScreensSet,
    /// The changes of the screens that can be undone ([`trial`]).
    trial: trial::Trial,
    /// What of the settings could not be followed, a line for each
    /// thing, until `main` says it.
    said: Vec<String>,
    /// Whether a frame of this desktop's has shown on a screen.
    showed: bool,
    manager: Manager,
    /// The corner of a screen that the pointer is in, and what such a corner
    /// does.
    corner: HotCorner,
    corner_does: CornerDoes,
    /// What is under the pointer.
    under: Under,
    /// Whether the program with the pointer has yet to hear where it is, as
    /// it did not answer ([`crate::answers`]).
    move_held: bool,
    /// The pointers the person chose.
    pictures: Pointers,
    /// Which shape of them the pointer shows over windowd's own
    /// things, or `None` for what the program whose surface is under
    /// it asks for.
    own: Option<Shape>,
    /// Which picture of its turn a shape that turns shows.
    turn: u32,
    /// Counts the pictures the pointer has shown.
    pointer_picture: u64,
    curve: Curve,
    /// Whether a Super key is down and nothing else was pressed since:
    /// letting it go shows the list of windows.
    super_alone: bool,
    /// Whether windowd kept a key that was pressed with Alt and no Ctrl,
    /// since Alt went down.
    alt_used: bool,
    /// The keys whose press was a chord of windowd's: their release
    /// reaches no program either.
    kept: Vec<u16>,
    /// The pointers' buttons that are held.
    held: Vec<u16>,
    /// The pointer was last moved by a device that points at places, as a
    /// tablet does, a virtual machine's window or a helper from afar.
    points_at_places: bool,
    /// The keys and buttons that are down, and when each went down.
    down: Vec<(u16, u64)>,
    /// The banners over the windows.
    banners: Banners,
    /// The notification of an almost empty battery, until the machine is
    /// plugged in.
    almost_empty: Option<Notice>,
    /// The help line while no window shows, and whether the session
    /// is locked, in which it does not.
    help: Option<Help>,
    locked: bool,
    /// What had the keys as the person sent them to the card, while the
    /// card has them.
    keys_from: Option<KeysFrom>,
    /// Until when the keys are nobody's, after a card had them and the window
    /// that had them before is gone.
    keys_rest: u64,
    /// windowd's own marks of the AI clients that act, one for each screen
    /// that is to have one while one does.
    status: Vec<Status>,
    /// What says on each screen which app captures what.
    signs: Vec<Sign>,
    /// The card that showed when the desktop last settled.
    looked_card: Option<Id>,
    /// The buttons whose press was on a banner or on such a mark: their
    /// release reaches nothing either.
    on_banner: Vec<u16>,
    /// What chords asked for, in their order, until `main` takes them.
    asked: Vec<Chord>,
    /// Whether it serves a screen session (ADR 1120), the only desktop
    /// Super+L locks: elsewhere the key goes to the focused program. A
    /// screen session ends by signing out, never by Ctrl+Alt+Backspace,
    /// which goes to the focused program there.
    locks: bool,
    /// How many frames in a row could not be drawn.
    spoiled: u8,
    /// The reader key, while a screen reader listens (ADR 0884), and
    /// the time the keys' times are counted from for it.
    reader_key: ReaderKey,
    /// Whether the desktop was in front when it last settled which
    /// windows nobody sees, if it did.
    unseen_front: Option<bool>,
    began: Instant,
    /// The keys of the keyboard's layout, to type what a braille
    /// display types with.
    typing: Keymap,
    /// Whether a box shows around what the screen reader reads, and
    /// what the renderer knows the box by.
    marks: bool,
    mark: MarkParts,
    /// What the person has set of the color filter, and turned on or
    /// off since.
    colors: Colors,
    /// What the person has set of the screen tint.
    tint: Tint,
    /// When the monotonic clock reads the time the tint's hours begin
    /// or end next, if they do.
    tint_due: Option<u64>,
    /// The clock those hours go by.
    wall_clock: WallClock,
    /// What the person has set of the magnifier, and changed with its
    /// keys since.
    magnifying: Magnifying,
    looked: Looked,
    /// What a key of the desktop's changed of the settings, until
    /// `main` keeps it in the person's file.
    chose: Vec<Choice>,
    /// Whether a key of the desktop's changed a screen's zoom: the
    /// screens are arranged anew before the next frame is drawn.
    rescaled: bool,
    /// Slow keys and sticky keys (ADR 0889).
    aids: KeyAids,
    /// What the person has set of the keyboard's aids, and turned on
    /// or off with their keys since.
    keys_set: Keys,
    /// How many milliseconds a held key waits before it repeats, which is how
    /// long mouse keys wait before the pointer moves on by itself, and how
    /// often a second it repeats then.
    repeat: (u32, u32),
    /// Mouse keys, while they are on (ADR 0893), and the keys of the
    /// number pad whose press was theirs: the release is too.
    mouse: Option<MouseKeys>,
    pad: Vec<u16>,
    /// The curve a pointing stick's motion goes through: the mouse's,
    /// at the stick's own speed (`trackpoint.speed`).
    stick_curve: Curve,
    /// The axes, horizontal and vertical, that fingers or a pointing
    /// stick scrolled since they last stopped.
    scrolling: [bool; 2],
    /// Whether Ctrl went down for a pinch, to go up when it ends.
    pinch_ctrl: bool,
    /// The windows a swipe took off the screens to show the desktop,
    /// the one used last first, which the swipe back brings back.
    put_back: Vec<Window>,
    /// Whether the touchpads' key was pressed since the devices last
    /// asked ([`Desktop::take_pads_turned`]).
    pads_turned: bool,
    /// The on-screen level, while it shows.
    level: Option<OnScreen>,
    /// Whether a tap of Ctrl shows where the pointer is
    /// (`pointer.locate`, ADR 1172).
    locate: bool,
    /// Whether Ctrl is being tapped.
    ctrl_tap: locator::Tap,
    /// The rings that show where the pointer is, while they show.
    locator: Option<Locator>,
    /// The ring of a drag held at a screen's edge.
    drag_edge: DragEdge,
    /// The picture of the screen that is under way ([`crate::screen_picture`]).
    picturing: Picturing,
    /// The card that the person picks what an app captures with, if one waits
    /// or shows.
    picker: Option<Picker>,
}

/// What of the `screen` the person sees that is free for a sign of windowd's
/// own, and the zoom to draw it at: its work area, or the part of that which
/// the magnifier shows, as `viewed` says.
fn seen_of(
    windows: &Windows,
    viewed: Option<(Rectangle<i32, Logical>, Rectangle<i32, Logical>)>,
    screen: Rectangle<i32, Logical>,
) -> On {
    let mut on = windows.on_at(screen.loc.to_f64());
    if let Some((_, seen)) = viewed.filter(|(of, _)| *of == screen) {
        on.0 = seen.intersection(on.0).unwrap_or(seen);
    }
    on
}

/// A notice of the desktop's own, with the title `title` over `body`.
fn own_notice(title: &str, body: &str) -> Notice {
    Notice {
        id: None,
        from: "Desktop".to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
        critical: false,
        seconds: None,
    }
}

/// The code of the pointer's button `button` (input(2)).
fn button_code(button: Button) -> u16 {
    match button {
        Button::Left => BTN_LEFT,
        Button::Middle => BTN_MIDDLE,
        Button::Right => BTN_RIGHT,
    }
}

/// What the pointer shows when windowd's own choice of a shape is
/// `own`: that, or what the program under it asked `shell` for.
fn shown(own: Option<Shape>, shell: &Shell) -> Shown<'_> {
    match own {
        Some(own) => Shown::Own(own),
        None => Shown::Programs(&shell.pointer),
    }
}

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// A desktop on the screens `holder` reaches, which is in front,
    /// whose keyboard has the consoles' layout `layout`.
    ///
    /// # Errors
    ///
    /// What the layer's requests fail with, what the renderer does, and
    /// [`Failed::Start`] when the protocols could not be set up.
    pub fn new(holder: Holder<L>, layout: &str) -> Result<Desktop<L>, Failed> {
        let start =
            |what: &str, why: &dyn core::fmt::Display| Failed::Start(format!("{what}: {why}"));
        let display = Display::new().map_err(|err| start("the Wayland display", &err))?;
        let mut shell = Shell::new(&display.handle());
        let typing = keys::typing(layout);
        shell.shortcuts.set_layout(keys::typing(layout));
        let (layout, variant) = keys::xkb_names(layout);
        let named = XkbConfig { layout, variant, ..XkbConfig::default() };
        // As built, until the person's settings are laid
        // ([`Desktop::set`]).
        let as_built = Settings::default();
        let (delay, rate) = (as_built.repeat_delay_ms as i32, as_built.repeat_rate as i32);
        // A layout the XKB data has not is the default's, which the
        // data always has.
        let added = shell.seat.add_keyboard(named, delay, rate);
        let added = added.or_else(|_| shell.seat.add_keyboard(XkbConfig::default(), delay, rate));
        added.map_err(|err| start("the keyboard's layout", &err))?;
        let mut renderer = PixmanRenderer::new()?;
        let mut screens = Screens::new(holder);
        // As built, until the person's settings are laid
        // ([`Desktop::set`]).
        let screens_set = ScreensSet::default();
        screens.arrange(&mut renderer, &mut shell, &display.handle(), &screens_set)?;
        shell.appearance.screens(&screens.outputs());
        let mut desktop = Desktop {
            display,
            shell,
            clients: Clients::default(),
            renderer,
            screens,
            screens_set,
            trial: trial::Trial::default(),
            said: Vec::new(),
            showed: false,
            manager: Manager::default(),
            corner: HotCorner::Away,
            corner_does: CornerDoes::Nothing,
            under: Under::Nothing,
            move_held: false,
            pictures: Pointers::default(),
            own: Some(Shape::Default),
            turn: 0,
            pointer_picture: 0,
            curve: Curve::default(),
            super_alone: false,
            alt_used: false,
            kept: Vec::new(),
            held: Vec::new(),
            points_at_places: false,
            down: Vec::new(),
            banners: Banners::default(),
            almost_empty: None,
            help: None,
            keys_from: None,
            keys_rest: 0,
            status: Vec::new(),
            signs: Vec::new(),
            looked_card: None,
            locked: false,
            on_banner: Vec::new(),
            asked: Vec::new(),
            locks: false,
            spoiled: 0,
            reader_key: ReaderKey::default(),
            unseen_front: None,
            began: Instant::now(),
            typing,
            marks: true,
            mark: MarkParts::default(),
            colors: Colors::default(),
            tint: Tint::default(),
            tint_due: None,
            wall_clock: WallClock::default(),
            magnifying: Magnifying::default(),
            looked: Looked::default(),
            chose: Vec::new(),
            rescaled: false,
            aids: KeyAids::default(),
            keys_set: Keys::default(),
            repeat: (as_built.repeat_delay_ms, as_built.repeat_rate),
            mouse: None,
            pad: Vec::new(),
            stick_curve: Curve::default(),
            scrolling: [false; 2],
            pinch_ctrl: false,
            put_back: Vec::new(),
            pads_turned: false,
            level: None,
            locate: false,
            ctrl_tap: locator::Tap::default(),
            locator: None,
            drag_edge: DragEdge::default(),
            picturing: Picturing::new(),
            picker: None,
        };
        desktop.centre();
        Ok(desktop)
    }

    /// Has the desktop be as `settings`, the person's, say
    /// (windowd.json(5)): from here on, and for the windows and the
    /// programs that are there. The screens stay as they are where
    /// `settings` has those of a change that went back ([`trial`]).
    ///
    /// # Errors
    ///
    /// What showing on the screens as they are set fails with.
    pub fn set(&mut self, settings: &Settings) -> Result<(), Failed> {
        self.curve.set_speed(settings.pointer_speed);
        self.stick_curve.set_speed(settings.pads.stick.speed);
        let double_click_ns = u64::from(settings.double_click_ms) * 1_000_000;
        self.manager.double_click_ns = double_click_ns;
        self.manager.snap_bar = settings.snap_bar;
        self.manager.shake = settings.shake;
        self.corner_is_to(settings.corner);
        self.manager.shows_layouts(&mut self.shell, settings.picker, settings.assist);
        self.shell.changed.windows |= self.shell.windows.group_snapped(settings.groups);
        self.shell.windows.together = settings.desktops_together;
        self.shell.switcher = settings.switcher;
        self.shell.places.keep_desks(settings.keep_desktops);
        self.shell.cards.set_double_click(double_click_ns);
        if let Some(keyboard) = self.shell.seat.get_keyboard() {
            // The ranges a setting is held to fit both.
            let (rate, delay) = (settings.repeat_rate as i32, settings.repeat_delay_ms as i32);
            keyboard.change_repeat_info(rate, delay);
        }
        self.shell.title_bars = settings.title_bars.clone();
        self.shell.shortcuts.set_own(settings.desktop_keys.table().0);
        self.shell.shortcuts.set_kept(&settings.global_shortcuts);
        self.shell.settle_bars();
        // A view shows a window's contents, or no more, from the next frame on.
        self.shell.changed.windows |= self.shell.windows.hidden != settings.hidden_previews;
        self.shell.windows.hidden.clone_from(&settings.hidden_previews);
        self.shell.windows.kept_out.clone_from(&settings.kept_out);
        self.shell.windows.still = settings.look.still;
        self.shell.clipboard.primary.allow(settings.middle_click_paste);
        self.locate = settings.locate_pointer;
        self.picturing.set(settings);
        self.shell.appearance.set(settings);
        self.shell.cards.show_for(self.shell.appearance.stays(ASK_WITHIN_NS));
        self.shell.changed.windows |= self.marks != settings.reader_mark;
        self.marks = settings.reader_mark;
        self.colors = settings.colors;
        self.tint = settings.tint;
        self.wall_clock.clone_from(&settings.wall_clock);
        self.color();
        if self.magnifying != settings.magnifier {
            self.magnifying = settings.magnifier;
            self.magnify();
        }
        let repeat = (settings.repeat_delay_ms, settings.repeat_rate);
        if (self.keys_set, self.repeat) != (settings.keys, repeat) {
            (self.keys_set, self.repeat) = (settings.keys, repeat);
            self.aid_keys(monotonic_ns());
        }
        if self.screens_set != settings.screens && !self.trial.refuses(&settings.screens) {
            self.screens_set = settings.screens.clone();
            self.arrange()?;
        }
        let dress = self.shell.windows.dress().clone();
        self.banners.stay_longer(settings.look.longer);
        self.shell.changed.windows |=
            self.banners.set(&dress, settings.notifications, monotonic_ns());
        self.settle();
        Ok(())
    }

    /// Has the pointer show `pointers`' pictures from now on, if they
    /// are not what it shows.
    pub fn point_with(&mut self, pointers: Pointers) {
        if pointers == self.pictures {
            return;
        }
        self.pictures = pointers;
        self.pointer_picture += 1;
        self.screens.stale();
    }

    /// What the pointer shows: a shape of windowd's choice, or what
    /// the program under it asked for.
    fn shown(&self) -> Shown<'_> {
        shown(self.own, &self.shell)
    }

    /// When a pointer that turns is due its next picture, at `now_ns`
    /// on the monotonic clock: now, if the one it shows is behind.
    fn turn_due(&self, now_ns: u64) -> Option<u64> {
        let shape = self.shown().shape().filter(|_| self.screens.front())?;
        if self.pictures.turn(shape, now_ns) != self.turn {
            return Some(now_ns);
        }
        self.pictures.turns_at(shape, now_ns)
    }

    /// What the desktop's own things are drawn with.
    pub fn dress(&self) -> &Dress {
        self.shell.windows.dress()
    }

    /// Has the desktop's own things drawn with `dress` from now on, if
    /// it is not what they are drawn with.
    pub fn dress_in(&mut self, dress: Dress) {
        if dress == *self.dress() {
            return;
        }
        self.banners.dress_in(&dress);
        self.shell.cards.dress_in(&dress);
        self.shell.appearance.dressed(&dress);
        self.help = None;
        self.status.clear();
        self.signs.clear();
        self.shell.windows.dress_in(dress);
        // The programs that draw in a title bar hear its new tone.
        self.shell.settle_bars();
        // A tip is drawn once, as the look was.
        self.manager.hush(&mut self.shell);
        self.shell.changed.windows = true;
    }

    /// What apps may while they run, for the link to bundled.
    pub fn permissions(&mut self) -> &mut Permissions {
        &mut self.shell.permissions
    }

    /// Has no app be given a key before bundled said which are of a later maker
    /// of their ID, as it does on the link of a screen session.
    pub fn await_makers(&mut self) {
        self.shell.shortcuts.await_makers();
    }

    /// Has the keys that the person gave an app go by its maker as bundled said
    /// it since this was last called.
    pub fn hear_makers(&mut self, now_ns: u64) {
        if let Some(makers) = self.shell.permissions.take_makers() {
            self.shell.shortcuts.set_makers(now_ns, makers);
        }
    }

    /// Has the apps run the commands of the buttons in Settings that bundled
    /// asked about, those that the person pressed at most a second before
    /// `now_ns`, and tells it which they pressed.
    pub fn press_buttons(&mut self, now_ns: u64) {
        for button in self.shell.permissions.take_pressed() {
            let ran = self.shell.press_button(&button, now_ns);
            self.shell.permissions.ran(button.number, ran);
        }
    }

    /// Whether the person did what authd asks about in `asked`, at most a
    /// second before `now_ns`. It is spent with the answer.
    pub fn person_did(&mut self, asked: PressAsked, now_ns: u64) -> Option<u64> {
        self.shell.person_did(asked, now_ns)
    }

    /// What apps may while they run, with what the person did.
    #[cfg(test)]
    pub fn permissions_and_inputs(
        &mut self,
    ) -> (&mut Permissions, &crate::clipboard::input::Inputs) {
        (&mut self.shell.permissions, &self.shell.clipboard.inputs)
    }

    /// Whether the person stopped every AI client.
    #[cfg(test)]
    pub fn clients_are_stopped(&self) -> bool {
        self.shell.consents.is_stopped()
    }

    /// The names of the screens.
    #[cfg(test)]
    pub fn screen_names(&self) -> Vec<String> {
        self.shell.windows.screens().iter().map(|(name, _)| name.clone()).collect()
    }

    /// What apps capture.
    #[cfg(test)]
    pub fn captures(&mut self) -> &mut Captures {
        &mut self.shell.captures
    }

    /// Has the desktop serve a screen session (ADR 1120), where Super+L
    /// asks sessiond to lock the screen and Ctrl+Alt+Backspace does not
    /// end it.
    pub fn serve_a_screen_session(&mut self) {
        self.locks = true;
    }

    /// Has the screen session be locked or not, as sessiond says: every
    /// toplevel is told that it is suspended (the same state the frame
    /// clock of DukUI's windows is to use, [`Shell::suspend`]) and no
    /// banner shows, those that came wait until the unlock.
    pub fn lock(&mut self, locked: bool, now_ns: u64) {
        self.shell.sessions.set_locked(locked);
        self.shell.consents.set_locked(locked);
        self.locked = locked;
        self.drop_marking();
        if !locked {
            self.color();
        } else {
            self.save_standing();
            self.end_drives(now_ns);
        }
        if locked {
            self.shell.end_leases();
            self.manager.buttons_let_go(&mut self.shell, |_| false);
            self.manager.put_away_sheet(&mut self.shell);
        }
        self.shell.suspend(locked);
        let dress = self.shell.windows.dress().clone();
        if self.banners.lock(&dress, locked, now_ns) {
            self.shell.changed.windows = true;
        }
        self.settle();
    }

    /// sessiond asked at `now_ns` for the session to sign out, `forced`
    /// if nothing may hold it: the programs are told, and the person
    /// is not asked while the programs close their windows
    /// ([`session_protocol`]).
    pub fn sign_out(&mut self, now_ns: u64, forced: bool) {
        self.manager.put_away_sheet(&mut self.shell);
        // desktopd notes the windows that are open, to open them again at
        // the next sign-in: it hears of the sign-out while they all are.
        self.shell.sessions.leave();
        self.tell_desktop(false);
        session_protocol::sign_out(&mut self.shell, now_ns, forced);
        self.settle();
    }

    /// Looks at `now_ns` whether the programs have had their say in the
    /// sign-out that waits for them: windowd then tells sessiond that
    /// it may go on, or shows the sign-out sheet.
    pub fn sign_out_step(&mut self, now_ns: u64) {
        if self.shell.sessions.due().is_none() {
            return;
        }
        let open = session_protocol::open_of(&self.shell);
        if let Some(Step::Sheet(listed)) = self.shell.sessions.progress(now_ns, &open) {
            let at = self.shell.pointer_at();
            self.manager.sign_out(&mut self.shell, &listed, at);
            self.settle();
        }
    }

    /// When a sign-out that waits for the programs stops waiting, on
    /// the monotonic clock.
    pub fn sign_out_due(&self) -> Option<u64> {
        self.shell.sessions.due()
    }

    /// The person's languages, as language tags, the most wanted first.
    pub fn languages(&self) -> Vec<String> {
        self.shell.appearance.languages()
    }

    /// What sessiond is to be told of the programs' session objects
    /// and the sign-out, since this was last asked.
    pub fn take_says(&mut self) -> Vec<Says> {
        self.shell.sessions.take_says()
    }

    /// Whether a sessiond is there to confirm the person on.
    pub fn sessiond_is_there(&mut self, linked: bool) {
        self.shell.sessions.set_linked(linked);
        if !linked {
            self.shell.consents.unlinked();
            self.sessiond_launches_none();
        }
    }

    /// sessiond answered the request to confirm the person that
    /// windowd numbered `number`.
    pub fn verified(
        &mut self,
        now_ns: u64,
        number: u32,
        verdict: display::screen_link::Verdict,
        words: &str,
    ) {
        self.shell.sessions.verified(now_ns, number, verdict, words);
    }

    /// sessiond says a newer `version` of the app `app` is installed.
    pub fn updated(&mut self, app: &str, version: &str) {
        self.shell.sessions.updated(app, version);
    }

    /// The first screen's last frame, scaled down to `width` by
    /// `height` pixels, for the picture under sessiond's prompt, as
    /// [`Screens::picture`] has it.
    pub fn picture(&mut self, width: u32, height: u32) -> Option<Vec<u8>> {
        self.screens.picture(&mut self.renderer, (width, height))
    }

    /// Whether each toplevel is told that it is suspended
    /// ([`Shell::suspended_toplevels`]).
    #[cfg(test)]
    pub fn suspended_toplevels(&self) -> Vec<bool> {
        self.shell.suspended_toplevels()
    }

    /// Keeps where the windows their programs name are in `file`, and
    /// shows those that were there before where the file has them
    /// ([`crate::places`]). `again_at` is the time on the monotonic
    /// clock, for a window server that is started again in its desktop:
    /// the windows that were open are put back when they show again
    /// (ADR 0848). The screens' desktops are as the file has them if
    /// `desks_stay`, which is the person's to say (windowd.json(5),
    /// `windows.keep_desktops`). It is asked before any window shows.
    pub fn keep_places(&mut self, file: PathBuf, again_at: Option<u64>, desks_stay: bool) {
        let (places, wrong) = Places::read(file, again_at, desks_stay);
        self.shell.windows.set_desks(places.desks().clone());
        self.shell.windows.number_groups_after(places.highest_group());
        self.shell.windows.number_tabs_after(places.highest_set());
        self.shell.places = places;
        self.said.extend(wrong.map(|wrong| format!("the windows' places: {wrong}")));
    }

    /// Writes where the windows are to the file they are kept in, if
    /// they changed since it was written.
    pub fn write_places(&mut self) {
        if let Err(why) = self.shell.places.write() {
            self.said.push(format!("the windows' places are not kept: {why}"));
        }
    }

    /// What of the settings could not be followed, and what else the
    /// person is to read, since this was last asked: a line for each
    /// thing.
    pub fn said(&mut self) -> Vec<String> {
        core::mem::take(&mut self.said)
    }

    /// Whether a frame of this desktop's has shown on a screen: the
    /// display layer said so of one.
    pub fn showed(&self) -> bool {
        self.showed
    }

    /// Shows on the screens there are now, as the person has set them.
    fn arrange(&mut self) -> Result<(), Failed> {
        self.drop_marking();
        let display = self.display.handle();
        let (renderer, shell) = (&mut self.renderer, &mut self.shell);
        let said = self.screens.arrange(renderer, shell, &display, &self.screens_set)?;
        self.said.extend(said);
        self.shell.appearance.screens(&self.screens.outputs());
        self.put_pointer();
        self.shell.numbers.clear();
        self.manager.screens_changed(&mut self.shell);
        let (dress, screen) = (self.shell.windows.dress().clone(), self.pointer_screen());
        self.banners.on(&dress, screen);
        self.set_every_screen();
        let (windows, cards) = (&self.shell.windows, &mut self.shell.cards);
        cards.screens(&dress, |at| windows.on_at(at));
        Ok(())
    }

    /// Tells the cards of the screens there are, for one that shows on each.
    fn set_every_screen(&mut self) {
        let windows = &self.shell.windows;
        let screens = windows.screens();
        let every = screens.iter().map(|(_, at)| windows.on_at(at.loc.to_f64())).collect();
        self.shell.cards.set_every(every);
    }

    /// Draws the pointer locator's rings as they are at `now_ns` about
    /// the pointer's tip at `tip`, for the screen the pointer is on as
    /// the magnifier shows it. Returns whether they show: once their
    /// time is over they are gone, and the frame drawn without them.
    fn locate_step(&mut self, now_ns: u64, tip: Point<f64, Logical>) -> bool {
        let Some(locator) = &mut self.locator else { return false };
        let (_, zoom) = self.shell.windows.on_at(tip);
        let (times, lens) = self.screens.magnified_at(tip);
        let theme = self.shell.windows.theme();
        if locator.step(now_ns, tip, (zoom, times, lens), theme) {
            return true;
        }
        self.locator = None;
        self.shell.changed.windows = true;
        false
    }

    /// When a drag that came to a screen's edge, or left one, is to be
    /// followed by [`Desktop::drag_edge_step`]: now.
    fn drag_edge_due(&self, now_ns: u64) -> Option<u64> {
        let held = self.shell.drag_at_edge().is_some();
        (held != self.drag_edge.is_held()).then_some(now_ns)
    }

    /// Has the desktop beyond a screen's edge come once a drag was held
    /// there long enough, and draws the ring that says so as it is at
    /// `now_ns`. Returns whether the ring shows.
    fn drag_edge_step(&mut self, now_ns: u64) -> bool {
        let at = self.shell.drag_at_edge();
        let held = self.drag_edge.is_held();
        if self.drag_edge.held(at.clone(), now_ns)
            && let Some((screen, side)) = at
        {
            self.shell.change_desks(&screen, side.desk(), None);
            self.settle();
            let beyond = self.shell.drag_at_edge();
            self.drag_edge.held(beyond, now_ns);
        }
        let tip = self.shell.pointer_at();
        let windows = &self.shell.windows;
        let (_, zoom) = windows.on_at(tip);
        self.drag_edge.draw(
            now_ns,
            (tip, windows.screen_at(tip)),
            zoom,
            (windows.theme(), windows.still),
        );
        let shows = self.drag_edge.is_held();
        self.shell.changed.windows |= held && !shows;
        shows
    }

    /// The area and the zoom of the screen the pointer is on.
    fn pointer_screen(&self) -> On {
        self.shell.windows.on_at(self.shell.pointer_at())
    }

    /// What is under the place `at` of the desktop: nothing where a card, a
    /// banner or the mark of the AI clients is, which are over the windows
    /// and are none themselves.
    fn under_at(&self, at: Point<f64, Logical>) -> Under {
        let marked = self.status.iter().any(|status| status.holds(at));
        let marked = marked || self.signs.iter().any(|sign| sign.holds(at));
        let covered = marked || self.shell.cards.holds(at) || self.banners.holds(at);
        if covered { Under::Nothing } else { self.shell.under(at) }
    }

    /// Whether `at` is on the mark of an AI client on a title bar, where a
    /// press is windowd's and no program's. A panel over it takes the
    /// press itself.
    fn on_title_mark(&self, at: Point<f64, Logical>) -> bool {
        let under = || matches!(self.under_at(at), Under::Part { part: Part::Mark, .. });
        !self.locked && !self.manager.takes_pointer() && under()
    }

    /// The notification `notice` came at `now_ns`: it shows as a
    /// banner, or waits its turn (ADR 0845).
    pub fn notified(&mut self, now_ns: u64, notice: Notice) {
        let (dress, screen) = (self.shell.windows.dress().clone(), self.pointer_screen());
        if self.banners.notified(&dress, notice, now_ns, screen) {
            self.shell.changed.windows = true;
            self.settle();
        }
    }

    /// notifyd's notifications of the numbers `ids` are gone at `now_ns`.
    pub fn notices_gone(&mut self, now_ns: u64, ids: &[u64]) {
        let dress = self.shell.windows.dress().clone();
        if self.banners.gone(&dress, ids, now_ns) {
            self.shell.changed.windows = true;
            self.settle();
        }
    }

    /// consoled said at `now_ns` what is asked for at the console's
    /// prompt, or that nothing is any more: the notice of it shows for
    /// as long as something is (ADR 0846).
    pub fn asks(&mut self, now_ns: u64, asked: Option<Asked>) {
        let (dress, screen) = (self.shell.windows.dress().clone(), self.pointer_screen());
        if self.banners.asks(&dress, asked, now_ns, screen) {
            self.shell.changed.windows = true;
            self.settle();
        }
    }

    /// Has every screen show its colors as the filter and the tint are
    /// set now: the filter first, then the tint over what it made. The
    /// screens are drawn anew only if that is not what they show.
    ///
    /// The tint's hours are worked out from the wall clock, and the next
    /// time they begin or end is a deadline of [`Desktop::due`], so a
    /// desktop at rest wakes for nothing else. The boot test
    /// `desktop-seeing` turns the tint on, at half warmth and with hours
    /// that hold no time of the day, and compares the screen with what the
    /// host works out.
    fn color(&mut self) {
        let Colors { filter, strength, on } = self.colors;
        let filter = if on { Filter::of(filter, strength) } else { None };
        let shows = match self.tint.hours() {
            Some(its) => self.wall_clock.shows(its, monotonic_ns()),
            None => hours::Shows::ALWAYS,
        };
        self.tint_due = self.tint.on.then_some(shows.until_ns).flatten();
        let tint = (self.tint.on && shows.now).then(|| tint::tint(self.tint.warmth)).flatten();
        let both = match (filter, tint) {
            (Some(filter), Some(tint)) => Some(filter.tinted(tint)),
            (filter, tint) => filter.or(tint.map(tint::Tint::filter)),
        };
        self.screens.filter(both);
    }

    /// Turns the chosen color filter on, or off if it is on, at
    /// `now_ns`. With none chosen a notice says so, which a screen
    /// reader reads as it does any.
    fn turn_colors(&mut self, now_ns: u64) {
        if self.colors.filter == filter::Kind::None {
            let body = "Choose one with colors.filter in windowd.json.";
            return self.notified(now_ns, own_notice("No color filter is chosen", body));
        }
        self.colors.on = !self.colors.on;
        self.color();
        let said = if self.colors.on { self.colors.filter.said() } else { "Color filter off" };
        self.shell.reader.did(said);
        self.keep("colors", "on", self.colors.on);
    }

    /// Notes that a key of the desktop's made the setting `key` of
    /// `group` be `value`, for the person's file.
    fn keep(&mut self, group: &'static str, key: &'static str, value: impl Into<Value>) {
        self.chose.push(Choice::of(group, key, value));
    }

    /// Has the screens magnify as the magnifier is set now, and the
    /// programs say where their focus and text cursor are while the
    /// whole screen's view follows those.
    fn magnify(&mut self) {
        let set = self.magnifying;
        // At 100 percent the screen shows as it is.
        let shows = set.on && set.percent > PERCENT_LEAST;
        let magnifier = shows.then(|| Magnifier {
            percent: set.percent,
            lens: set.lens.then(|| (f64::from(set.lens_size.0), f64::from(set.lens_size.1))),
            pointer: set.follow.pointer.then_some(set.pointer),
            smooth: set.smooth,
        });
        self.screens.magnify(magnifier, self.shell.pointer_at());
        let spots = shows && !set.lens && (set.follow.focus || set.follow.caret);
        let Shell { reader, windows, desktopd, .. } = &mut self.shell;
        reader.want_spots(windows, &desktopd.surfaces, spots);
    }

    /// Turns the magnifier on, or has it enlarge by a step more if it
    /// is on, or less for `out`; one that is off stays off for `out`.
    fn enlarge(&mut self, out: bool) {
        let set = &mut self.magnifying;
        if set.on {
            set.percent = magnify::stepped(set.percent, set.step, !out);
        } else if out {
            return;
        } else {
            set.on = true;
            if set.percent <= PERCENT_LEAST {
                set.percent = magnify::stepped(PERCENT_LEAST, set.step, true);
            }
            self.keep("magnifier", "on", true);
        }
        let percent = self.magnifying.percent;
        self.magnify();
        self.shell.reader.did(&format!("Magnifier {percent} percent"));
        self.keep("magnifier", "percent", percent);
    }

    /// Turns the magnifier off, if it is on.
    fn magnifier_off(&mut self) {
        if !self.magnifying.on {
            return;
        }
        self.magnifying.on = false;
        self.magnify();
        self.shell.reader.did("Magnifier off");
        self.keep("magnifier", "on", false);
    }

    /// Makes the magnifier a lens, or the whole screen if it is a
    /// lens, while it is on.
    fn turn_lens(&mut self) {
        if !self.magnifying.on {
            return;
        }
        let lens = !self.magnifying.lens;
        self.magnifying.lens = lens;
        self.magnify();
        self.shell.reader.did(if lens { "Magnifier lens" } else { "Magnifier whole screen" });
        self.keep("magnifier", "shape", if lens { "lens" } else { "screen" });
    }

    /// Does what a key of the desktop's aids asked at `now_ns`.
    fn aid(&mut self, now_ns: u64, aid: Aid) {
        match aid {
            Aid::Colors => self.turn_colors(now_ns),
            Aid::Magnify { out } => self.enlarge(out),
            Aid::MagnifyOff => self.magnifier_off(),
            Aid::Lens => self.turn_lens(),
            Aid::Scale { down } => self.rescale(down),
            Aid::MouseKeys => self.turn_mouse_keys(now_ns),
            Aid::CloseNotices => self.close_notices(now_ns),
            Aid::Touchpads => self.pads_turned = true,
            Aid::ScreensBack => self.rescue_screens(now_ns),
            Aid::StopClients => self.shell.stop_clients(),
            Aid::Card => {
                let dress = self.shell.windows.dress().clone();
                if self.shell.cards.take_keyboard(&dress) {
                    let window = self.shell.active().cloned();
                    let panel = self.manager.takes_keys();
                    self.shell.went_elsewhere = false;
                    self.keys_from = Some(KeysFrom { now: window.clone(), window, panel });
                    self.shell.changed.windows = true;
                } else if !self.locked {
                    match self.shell.turn_keys_to_shot() {
                        Some(has) => self.picturing.shot_was_given_keys = has,
                        None => self.list_clients(),
                    }
                }
            }
        }
    }

    /// Shows the list of what AI clients do now, or puts it away.
    fn list_clients(&mut self) {
        self.shell.end_popups(None);
        let at = self.shell.pointer_at();
        // Over the mark the pointer is on, if it is on one.
        let pointed = self.status.iter().find(|status| status.holds(at));
        let mark = pointed.or(self.status.first()).map(Status::area);
        self.manager.clients(&mut self.shell, mark, at);
    }

    /// Whether the touchpads' key was pressed since this was last
    /// asked: the devices turn the touchpads off, or on again.
    pub fn take_pads_turned(&mut self) -> bool {
        std::mem::take(&mut self.pads_turned)
    }

    /// The touchpads' key turned them off, or on for `on`, at
    /// `now_ns`: the on-screen level says so.
    pub fn pads_turned(&mut self, now_ns: u64, on: bool) {
        let shows = Shows::Word(if on { "On" } else { "Off" });
        let level = Level { icon: Icon::Touchpad { on }, shows };
        self.show_level(now_ns, level, &level::spoken(&level));
    }

    /// Shows `level` from `now_ns` on the screen the pointer is on, in
    /// place of one that shows, and has a screen reader that listens
    /// say `spoken`.
    pub fn show_level(&mut self, now_ns: u64, level: Level, spoken: &str) {
        let (dress, screen) = (self.shell.windows.dress().clone(), self.pointer_screen());
        let until = now_ns.saturating_add(self.shell.appearance.stays(SHOWS_FOR));
        self.level = Some(OnScreen::new(&dress, level, screen, until));
        self.shell.reader.did(spoken);
        self.shell.changed.windows = true;
        self.settle();
    }

    /// sessiond says at `now_ns` that the level of `kind` is now
    /// `percent`: it shows, and a screen reader that listens says it,
    /// a battery's with what the battery is doing.
    pub fn level_said(&mut self, now_ns: u64, kind: LevelKind, percent: u8) {
        let icon = match kind {
            LevelKind::Brightness => Icon::Brightness,
            LevelKind::Volume => Icon::Speaker { muted: false },
            LevelKind::Muted => Icon::Speaker { muted: true },
            LevelKind::Charging => Icon::Battery { charging: true },
            LevelKind::OnBattery => Icon::Battery { charging: false },
        };
        let level = Level { icon, shows: Shows::Percent(percent) };
        let battery = self.manager.battery();
        let of_battery = matches!(kind, LevelKind::Charging | LevelKind::OnBattery);
        let spoken = if !of_battery || battery.is_empty() {
            level::spoken(&level)
        } else {
            battery.to_owned()
        };
        self.show_level(now_ns, level, &spoken);
    }

    /// The level that shows, if one does.
    #[cfg(test)]
    pub fn level(&self) -> Option<Level> {
        self.level.as_ref().map(OnScreen::level)
    }

    /// sessiond says what the battery is doing, in `words` (`On
    /// battery, 72%, about 3 h 10 min left`), empty for no battery: the
    /// list of windows shows them in its first line.
    pub fn battery(&mut self, words: String) {
        self.manager.set_battery(words);
    }

    /// The battery ran down at `now_ns` to `percent`, with `seconds`
    /// left if sessiond knows: a notification warns the person, one
    /// that stays at 5% or less.
    pub fn battery_low(&mut self, now_ns: u64, percent: u8, seconds: Option<u32>) {
        let warning = supplies::words::warning(percent, seconds.map(u64::from));
        let notice = Notice {
            id: None,
            from: "System".to_owned(),
            title: warning.title,
            body: warning.body,
            critical: warning.urgent,
            seconds: None,
        };
        self.notified(now_ns, notice);
    }

    /// The battery is almost empty at `now_ns`, at `percent`, and the
    /// machine takes the `rest` in `seconds`: a notification says so until
    /// the charger is plugged in.
    pub fn battery_critical(&mut self, now_ns: u64, percent: u8, rest: Rest, seconds: u32) {
        self.battery_critical_over(now_ns);
        let warning = supplies::words::critical(percent, rest == Rest::Sleep, seconds);
        let notice = Notice {
            id: None,
            from: "System".to_owned(),
            title: warning.title,
            body: warning.body,
            critical: warning.urgent,
            seconds: None,
        };
        self.almost_empty = Some(notice.clone());
        self.notified(now_ns, notice);
    }

    /// Takes away the notification of an almost empty battery at `now_ns`,
    /// if there is one.
    fn battery_critical_over(&mut self, now_ns: u64) {
        let Some(notice) = self.almost_empty.take() else { return };
        let dress = self.shell.windows.dress().clone();
        if self.banners.take_back(&dress, now_ns, |other| *other == notice) {
            self.shell.changed.windows = true;
            self.settle();
        }
    }

    /// sessiond says what powers the machine and how much it is to use,
    /// which the programs that ask are told.
    /// The keyboard on the screen lies over `cover` of the desktop, or does
    /// not show.
    #[cfg(test)]
    pub fn set_keyboard_cover(
        &mut self,
        cover: Option<smithay::utils::Rectangle<i32, smithay::utils::Logical>>,
    ) {
        self.shell.set_keyboard_cover(cover);
    }

    pub fn power(&mut self, state: State) {
        self.shell.power.set(state);
        if !state.on_battery {
            self.battery_critical_over(monotonic_ns());
        }
        self.settle();
    }

    /// sessiond says that the machine sleeps a moment from now.
    pub fn sleeps(&mut self) {
        self.shell.power.sleep();
        self.settle();
    }

    /// The wall clock came to read another time than it was thought to: it
    /// was set, or the computer slept.
    pub fn clock_moved(&mut self) {
        self.color();
    }

    /// sessiond says that it woke after `seconds`.
    pub fn wakes(&mut self, seconds: u32) {
        self.shell.power.wake(seconds);
        self.settle();
    }

    /// Takes away the notifications that show, at `now_ns`, as a
    /// press on each does: the way to be rid of one from the keyboard.
    /// How many went is said.
    fn close_notices(&mut self, now_ns: u64) {
        let dress = self.shell.windows.dress().clone();
        let went = self.banners.dismiss(&dress, now_ns);
        self.shell.changed.windows |= went > 0;
        let said = match went {
            // desktopd may show some, which are not windowd's to close.
            0 if self.banners.is_left() => return,
            0 => "No notifications".to_owned(),
            1 => "1 notification closed".to_owned(),
            went => format!("{went} notifications closed"),
        };
        self.shell.reader.did(&said);
    }

    /// Has sticky keys, slow keys and mouse keys be as they are set
    /// now, at `now_ns`: what sticky keys held down goes up when they
    /// go off, and so does the button mouse keys held.
    fn aid_keys(&mut self, now_ns: u64) {
        let keys = self.keys_set;
        for (code, pressed) in self.aids.set_sticky(keys.sticky()) {
            self.told(now_ns, code, pressed);
        }
        self.aids.set_slow(keys.slow());
        let pace =
            Pace { speed: keys.mouse_speed, ramp_ms: keys.mouse_ramp_ms, delay_ms: self.repeat.0 };
        match (&mut self.mouse, keys.mouse) {
            (Some(mouse), true) => mouse.set_pace(pace),
            (None, true) => self.mouse = Some(MouseKeys::new(pace)),
            (Some(mouse), false) => {
                let held = mouse.end();
                self.mouse = None;
                if let Some(button) = held {
                    self.button(now_ns, button_code(button), false);
                }
            }
            (None, false) => {}
        }
    }

    /// Turns mouse keys on, or off if they are on, at `now_ns`
    /// (ADR 0893): a notice says which, and the person's file keeps
    /// it.
    fn turn_mouse_keys(&mut self, now_ns: u64) {
        let on = !self.keys_set.mouse;
        self.keys_set.mouse = on;
        self.aid_keys(now_ns);
        self.keep("keyboard", "mouse_keys", on);
        let notice = if on {
            let keys = self.shell.shortcuts.own.words("mouse_keys", "Alt+Left Shift+Num Lock");
            let off = keys.map_or_else(String::new, |keys| format!(" {keys} turns this off."));
            own_notice("Mouse keys on", &format!("The number pad moves the pointer.{off}"))
        } else {
            own_notice("Mouse keys off", "The number pad types again.")
        };
        self.notified(now_ns, notice);
    }

    /// Makes everything on the screen the pointer is on a quarter of a
    /// pixel to a point larger, up to three, or smaller for `down`,
    /// down to one (ADR 0888): the screen's `scale`, which programs are
    /// told as any change of it, and which is kept in the person's
    /// file. The layout in use goes with it, so that the screens stand to
    /// each other as they did. What the scale is now is said, at its ends
    /// too.
    fn rescale(&mut self, down: bool) {
        let Some((name, monitor, zoom)) = self.screens.named_at(self.shell.pointer_at()) else {
            return;
        };
        let now = if down {
            Zoom::nearest(zoom.number() - SCALE_STEP)
        } else {
            Zoom::nearest((zoom.number() + SCALE_STEP).min(SCALE_MOST.max(zoom.number())))
        };
        let percent = (now.number() * 100.0).round() as u32;
        self.shell.reader.did(&format!("Scale {percent} percent"));
        // It has that one already, or gets it as the screens are arranged.
        if now == zoom || self.screens_set.of(name, monitor).zoom == Some(now) {
            return;
        }
        let layout = self.screens.layout_with(name, now, &self.screens_set.layouts);
        let by_name = self.screens_set.screens.get(name).is_some_and(|set| set.zoom.is_some());
        let entry = entry_key(name, monitor, by_name).to_owned();
        self.screens_set.screens.entry(entry.clone()).or_default().zoom = Some(now);
        // A frame is due, before which the screens are arranged.
        self.rescaled = true;
        self.screens.stale();
        if let Some(layout) = layout.clone() {
            lay_layout(&mut self.screens_set.layouts, layout);
        }
        let scale = Choice::of("screens", "scale", now.number());
        self.chose.push(Choice { entry: Some(entry), layout, ..scale });
    }

    /// Brings into the magnifier's view what the person works with by
    /// the keys, where it is somewhere else than when the desktop last
    /// settled: the thing with the keyboard, of windowd's `own` or as
    /// the window's program says, the text cursor, and what the screen
    /// reader reads, each if the person has the view follow it.
    fn show_spots(&mut self, own: &Own) {
        let active = self.shell.active().cloned();
        let said = |spot: Spot| -> Option<Thing> {
            if let Some(panel) = self.shell.panel_with_keys() {
                return self.shell.desktopd.surfaces.spot_on(panel, spot).map(|area| (None, area));
            }
            let window = active.as_ref()?;
            let area = Accessible::of(window).spot(spot)?;
            Some((Some(window.clone()), area))
        };
        let now = Looked {
            focus: own.focused_at().map(|area| (None, area)).or_else(|| said(Spot::Focus)),
            caret: said(Spot::Caret).filter(|_| !own.has_keys()),
            reader: self
                .shell
                .reader
                .mark(&self.shell.windows, &self.shell.desktopd.surfaces)
                .map(|(area, _)| (None, area)),
        };
        let before = core::mem::replace(&mut self.looked, now.clone());
        let follow = self.magnifying.follow;
        let things = [
            (follow.focus, now.focus, before.focus),
            (follow.caret, now.caret, before.caret),
            (follow.reader, now.reader, before.reader),
        ];
        for (follows, now, before) in things {
            let Some((window, area)) = now.filter(|now| follows && Some(now) != before.as_ref())
            else {
                continue;
            };
            let at = match window {
                None => Some(area.loc),
                Some(window) => {
                    let framed = self.shell.windows.framed(&window);
                    let shows = framed.filter(|framed| !framed.minimized());
                    shows.map(|framed| framed.geometry_at() + area.loc)
                }
            };
            if let Some(at) = at {
                self.screens.look_at(Rectangle::new(at, area.size));
            }
        }
    }

    /// What the keys of the desktop's and a window's menu changed of the
    /// settings since this was last asked, for the person's file.
    pub fn chose(&mut self) -> Vec<Choice> {
        let mut chose = core::mem::take(&mut self.chose);
        chose.append(&mut self.shell.chose);
        chose
    }

    /// The applications the person chose, from a window's menu, to
    /// give the full title bar or to let share it, each with whether
    /// it may share, since this was last asked.
    pub fn chosen(&mut self) -> Vec<(String, bool)> {
        core::mem::take(&mut self.shell.chosen)
    }

    /// The holder of the screens.
    pub fn holder(&self) -> &Holder<L> {
        self.screens.holder()
    }

    /// Whether the desktop is in front.
    pub fn front(&self) -> bool {
        self.screens.front()
    }

    /// Where the pointer is on the desktop.
    #[cfg(test)]
    pub fn pointer_at(&self) -> (f64, f64) {
        self.shell.pointer_at().into()
    }

    /// Puts the pointer in the middle of the first screen.
    fn centre(&mut self) {
        let Some(first) = self.screens.first() else { return };
        let middle = first.loc + first.size.downscale(2).to_point();
        if let Some(pointer) = self.shell.seat.get_pointer() {
            pointer.set_location(middle.to_f64());
        }
        self.shell.cards.put_pointer(self.shell.windows.dress(), middle.to_f64());
        self.screens.point(middle.to_f64());
    }

    /// Takes the program `who` in, which connected as `stream`.
    ///
    /// # Errors
    ///
    /// As [`Clients::take_in`].
    pub fn take_in(&mut self, stream: UnixStream, who: Who) -> io::Result<()> {
        self.clients.take_in(&self.display, stream, who)
    }

    /// Takes in a program of the desktop's own, which windowd started as
    /// `who` with the other end of `stream`, for what it `serves` as.
    ///
    /// # Errors
    ///
    /// As [`Clients::take_in`].
    pub fn take_in_started(
        &mut self,
        stream: UnixStream,
        who: Who,
        serves: Serves,
    ) -> io::Result<()> {
        self.clients.take_in_started(&self.display, stream, who, serves)
    }

    /// The desktop ends, which the program windowd started that `serves`
    /// as this reads from its connection.
    pub fn hang_up(&self, serves: Serves) {
        self.clients.hang_up(serves);
    }

    /// What the screen reader asked to have said, and the text screen
    /// it last sent whole for a braille display, since this was last
    /// asked.
    pub fn read_out(&mut self) -> (Vec<Speech>, Option<Screen>) {
        self.shell.reader.take()
    }

    /// What to wait on for each program, in an order that holds until
    /// the desktop is next told anything.
    pub fn waited_on(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.clients.waited_on()
    }

    /// The programs wrote whose places in [`Desktop::waited_on`]
    /// `wrote` names.
    pub fn programs_wrote(&mut self, wrote: impl IntoIterator<Item = usize>) {
        self.clients.hear(&mut self.display, &mut self.shell, wrote);
        #[cfg(feature = "test-input")]
        self.drive();
        self.settle();
    }

    /// Does what follows from whatever the desktop was told: sends the
    /// programs what is theirs, lets go of those that are gone, does
    /// what they asked of the window manager, and notes which screens
    /// are due a frame.
    fn settle(&mut self) {
        // A program that reads nothing or is gone fails here, and is
        // found gone just below.
        let _ = self.display.flush_clients();
        self.clients.let_go(&mut self.display, &mut self.shell);
        self.settle_stuck();
        self.shell.sessions.set_front(self.screens.front());
        self.shell.settle_panes(self.held.is_empty());
        self.shell.refresh();
        self.shell.settle_terminals();
        let unsent = self.shell.appearance.flush();
        self.said.extend(unsent);
        if let Some(pointer) = self.shell.seat.get_pointer() {
            for asked in core::mem::take(&mut self.shell.asked) {
                self.manager.asked(&mut self.shell, asked, pointer.current_location());
            }
        }
        self.shell.ask_tabs();
        self.manager.check(&mut self.shell);
        self.settle_drives();
        if self.shell.desktopd.take_clients_asked() && !self.locked {
            self.list_clients();
        }
        if let Some(asked) = self.shell.picture_asked.take() {
            self.take_picture(asked);
        }
        self.settle_shot_bar();
        self.settle_shot_taken();
        self.settle_panels();
        self.settle_paste();
        self.settle_cards();
        self.settle_acting();
        self.settle_numbers();
        #[cfg(feature = "test-input")]
        test_input::settle(&mut self.shell);
        let (listens, views) = (self.shell.reader.listens(), self.screens.views());
        if listens || views {
            let keys = self.shell.shortcuts.own.words("card", "Super+A");
            let (consents, keys) = (&self.shell.consents, keys.as_deref());
            let own = Own::of(self.manager.showing(), &self.banners, &self.shell.windows)
                .with_tabs(&self.shell.windows)
                .with_clients(consents, self.status.first(), self.locked, keys)
                .with_sign(self.signs.first(), keys)
                .with_card(self.shell.cards.reads(), keys);
            if listens {
                // The screen reader hears what the desktop is like now.
                reader::settle(&mut self.shell, self.screens.front(), &own);
            }
            if views {
                self.show_spots(&own);
                // The marks stay in the corner of what shows.
                self.settle_status();
                self.settle_signs();
            }
        }
        if !listens {
            self.reader_key = ReaderKey::default();
        }
        self.settle_help();
        self.settle_views();
        let changed = core::mem::take(&mut self.shell.changed);
        if changed.windows {
            self.shell.settle_tabs();
            self.shell.windows.prune_groups();
            self.find_under();
            let placed = self.shell.windows.placed();
            self.shell.places.note(placed, self.shell.windows.desks());
        }
        self.tell_desktop(changed.windows);
        let stale = self.look() | changed.windows | changed.pointer;
        if changed.pointer {
            self.pointer_picture += 1;
        }
        if stale {
            self.screens.stale();
        }
        // After everything above that moves, draws or hides a window,
        // and the frames drawn anew, whose pixels are what hides what
        // lies under them. Nothing else changes who sees a window, and
        // the reckoning is of every window's rectangles: it is skipped
        // when none of that changed.
        let front = self.screens.front();
        if changed.windows || self.unseen_front != Some(front) {
            self.unseen_front = Some(front);
            self.shell.settle_suspended(front);
        }
        // After the windows are placed, and with the lead of the frames
        // drawn so far.
        let beats = self.screens.beats();
        let Shell { windows, desktopd, .. } = &mut self.shell;
        frame_clock::settle(windows, &mut desktopd.surfaces, &self.display.handle(), &beats);
        self.constrain();
        // What the steps above sent, as the first flush.
        let _ = self.display.flush_clients();
    }

    /// No screen shows its number while the session is locked or not in
    /// front.
    fn settle_numbers(&mut self) {
        if self.locked || !self.screens.front() {
            self.shell.changed.windows |= self.shell.numbers.clear();
        }
    }

    /// Shows the numbers that programs asked for, and takes away those
    /// whose time is over at `now_ns`.
    fn numbers_step(&mut self, now_ns: u64) {
        if self.shell.numbers.due(now_ns).is_none_or(|due| due > now_ns) {
            return;
        }
        let mirrored = self.languages().first().is_some_and(|first| reads_from_the_right(first));
        let until = now_ns.saturating_add(self.shell.appearance.stays(crate::numbers::SHOWS_FOR));
        if self.shell.numbers.step(&self.shell.windows, mirrored, (now_ns, until)) {
            self.shell.changed.windows = true;
            self.settle();
        }
    }

    /// Has the windows of the programs that do not answer look so, and no
    /// other.
    fn settle_stuck(&mut self) {
        let Shell { answers, windows, changed, .. } = &mut self.shell;
        answers.prune();
        changed.windows |= windows.mark_stuck(|surface| answers.is_stuck(surface));
        self.tell_held_move();
    }

    /// Tells the program with the pointer where it is, if that was held back
    /// and the program has answered.
    fn tell_held_move(&mut self) {
        let Some(pointer) = self.shell.seat.get_pointer().filter(|_| self.move_held) else {
            return;
        };
        let has = pointer.current_focus();
        if has.as_ref().is_some_and(|has| self.shell.answers.holds(has)) {
            return;
        }
        self.move_held = false;
        let (at, now) = (pointer.current_location(), monotonic_ns());
        let moved =
            MotionEvent { location: at, serial: SERIAL_COUNTER.next_serial(), time: ms(now) };
        let focus = self.focus();
        let comes = focus.as_ref().map(|(surface, _)| surface);
        self.shell.stamps.pointer([has.as_ref(), comes], now);
        pointer.motion(&mut self.shell, focus, &moved);
        pointer.frame(&mut self.shell);
    }

    /// The programs the person chose to end since this was last asked.
    pub fn take_ends(&mut self) -> Vec<Stuck> {
        core::mem::take(&mut self.shell.ends)
    }

    /// The program that runs as `process` was not ended, for `why`, in words
    /// that go after its name: the person reads it in a notice.
    pub fn not_ended(&mut self, now_ns: u64, process: u64, why: &str) {
        self.not_done(now_ns, process, "was not ended", why);
    }

    /// Tells the person that the program of `process` does not go on, and
    /// why.
    pub fn not_gone_on(&mut self, now_ns: u64, process: u64, why: &str) {
        self.not_done(now_ns, process, "does not go on", why);
    }

    fn not_done(&mut self, now_ns: u64, process: u64, what: &str, why: &str) {
        let is = |framed: &&Framed| Stuck::of(&framed.window).is_some_and(|p| p.process == process);
        let framed = self.shell.windows.opened().iter().find(is);
        let name = framed.map(Framed::title).filter(|title| !title.is_empty());
        let title = format!("{} {what}", name.unwrap_or("The program"));
        let mut letters = why.chars();
        let first = letters.next().map(|first| first.to_uppercase().to_string());
        let body = format!("{}{}.", first.unwrap_or_default(), letters.as_str());
        self.notified(now_ns, own_notice(&title, &body));
    }

    /// The paused programs that the person chose to have go on.
    pub fn take_go_ons(&mut self) -> Vec<Stuck> {
        core::mem::take(&mut self.shell.go_ons)
    }

    /// Shows the help line in the middle of the first screen of an
    /// unlocked desktop while no window is open and no taskbar is there,
    /// whose menu has all that the line tells of, and takes it away when
    /// one of the two shows or the desktop locks.
    fn settle_help(&mut self) {
        let bare = self.shell.windows.by_use().is_empty() && !self.has_a_taskbar();
        let line = (bare && !self.locked).then(|| {
            let terminal = self.shell.shortcuts.own.words("terminal", "Ctrl+Alt+T");
            tips::help(self.locks, terminal.as_deref())
        });
        let line = line.filter(|words| !words.is_empty()).zip(self.screens.first());
        let Some((words, screen)) = line else {
            if self.help.take().is_some() {
                self.shell.changed.windows = true;
            }
            return;
        };
        let on = self.shell.windows.on_at(screen.loc.to_f64());
        if self.help.as_ref().is_some_and(|help| help.is_for(&words, on)) {
            return;
        }
        self.help = Some(Help::new(self.shell.windows.dress(), words, on));
        self.shell.changed.windows = true;
    }

    /// The windows' state, for a test to ask of and to tell what the
    /// shell's protocol does.
    #[cfg(test)]
    pub fn shell_mut(&mut self) -> &mut Shell {
        &mut self.shell
    }

    /// Where the offered windows' small pictures go.
    #[cfg(test)]
    pub fn picture_places(&self) -> Vec<(smithay::desktop::Window, Rectangle<i32, Logical>)> {
        self.manager.picture_places()
    }

    /// What the help line that shows says, if one does.
    #[cfg(test)]
    pub fn help_words(&self) -> Option<&str> {
        self.help.as_ref().map(Help::words)
    }

    /// The box over a window whose program does not answer, if it shows.
    #[cfg(test)]
    pub fn stuck_box(&self) -> Option<&crate::stuck::Sheet> {
        match self.manager.showing() {
            Some(crate::manager::Showing::Stuck(sheet)) => Some(sheet),
            _ => None,
        }
    }

    /// The window's menu that has the keys, if one shows.
    #[cfg(test)]
    pub fn window_menu(&self) -> Option<crate::manager::Showing<'_>> {
        use crate::manager::Showing;
        self.manager.showing().filter(|showing| matches!(showing, Showing::Menu(..)))
    }

    /// Whether a line of the window's menu has its own menu open.
    #[cfg(test)]
    pub fn window_menu_is_open_beside(&self) -> bool {
        self.manager.menu_beside()
    }

    /// How many boxes of the manager's own lie over the windows.
    #[cfg(test)]
    pub fn boxes_over(&self) -> usize {
        self.manager.overs().len()
    }

    /// Whether a tip shows.
    #[cfg(test)]
    pub fn tip_shows(&self) -> bool {
        self.manager.shows_tip()
    }

    /// The rows of the sign-out sheet, if it shows: what each says, the
    /// word at its right, and where it lies on the desktop if it shows.
    #[cfg(test)]
    pub fn sheet_rows(&self) -> Option<Vec<SheetRow>> {
        let Some(crate::manager::Showing::SignOut(panel)) = self.manager.showing() else {
            return None;
        };
        let rows = panel.rows().filter_map(|(row, area)| match row {
            crate::panel::Row::Line { words, key, .. } => {
                Some((words.clone(), (*key).to_owned(), area))
            }
            _ => None,
        });
        Some(rows.collect())
    }

    /// The shape the pointer shows, if it is one of the set's.
    #[cfg(test)]
    pub fn pointer_shape(&self) -> Option<Shape> {
        self.shown().shape()
    }

    /// How many requests of the tests for a window's tree wait for it.
    #[cfg(all(test, feature = "test-input"))]
    pub fn trees_held(&self) -> usize {
        self.shell.test_input.trees_held()
    }

    /// The title of the window the person works in.
    #[cfg(test)]
    pub fn active_title(&self) -> Option<String> {
        let window = self.shell.active()?;
        self.shell.windows.framed(window).map(|framed| framed.title().to_owned())
    }

    /// Whether a real key or button press reached the first program's
    /// first toplevel within the time a request to confirm the person
    /// allows.
    #[cfg(test)]
    pub fn had_real_input(&self) -> bool {
        let toplevels = self.shell.toplevels();
        let client = toplevels.first().and_then(|toplevel| toplevel.wl_surface().client());
        client.is_some_and(|client| self.shell.sessions.typed_lately(&client.id(), monotonic_ns()))
    }

    /// Settles which surface holds the pointer now, locked or confined
    /// ([`crate::constraints`]): the one under it whose program asked,
    /// if its window is the one the person works in, no panel of the
    /// desktop's has the keyboard and the window manager has no hold of
    /// the pointer. A lock that ended leaves the
    /// pointer where its program said it would have it, if that is on
    /// the surface still and nothing of the desktop's own covers it: no
    /// program puts the pointer on a card, a banner or a mark.
    fn constrain(&mut self) {
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let now = match &self.under {
            Under::Surface { window, surface, at }
                if !self.manager.takes_pointer()
                    && self.shell.active() == Some(window)
                    && self.shell.panel_with_keys().is_none()
                    && pointer.current_focus().as_ref() == Some(surface) =>
            {
                let within = pointer.current_location() - *at;
                let moves = !self.points_at_places;
                let kind = constraints::takes(surface, &pointer, within, moves);
                kind.map(|kind| Held { surface: surface.clone(), at: *at, kind })
            }
            _ => None,
        };
        let Some(before) = core::mem::replace(&mut self.shell.held, now) else { return };
        let held = self.shell.held.as_ref();
        if held.is_some_and(|held| held.same(&before)) {
            return;
        }
        // The pointer is over the surface still, and its window is not
        // the person's any more, or the window manager has the pointer.
        if held.is_none_or(|held| held.surface != before.surface) {
            constraints::ends(&before.surface, &pointer);
        }
        let Kind::Locked { hint: Some(hint) } = before.kind else { return };
        let to = before.at + hint;
        let on_it = matches!(
            self.under_at(to),
            Under::Surface { surface, .. } if surface == before.surface
        );
        if on_it && !self.manager.takes_pointer() {
            self.put(monotonic_ns(), to);
        }
    }

    /// Has the frames and the pointer show what they should now: the
    /// button under the pointer, the one held down, and the pointer's
    /// picture over a frame. Returns whether any changed.
    fn look(&mut self) -> bool {
        // While a program has the pointer for a button that is down,
        // the frames it passes over stay as they are.
        let programs = !self.held.is_empty() && !self.manager.takes_pointer();
        let nothing = Under::Nothing;
        let under = if programs { &nothing } else { &self.under };
        let (hot, pressed) = self.manager.buttons(under);
        let active = self.shell.active().cloned();
        self.shell.name_apps();
        // On a screen the magnifier shows larger, what is windowd's
        // own is drawn for the pixels that show.
        if self.shell.windows.draw_for(self.screens.enlarged()) {
            // The banners stay on their screen, which may be that one.
            let dress = self.shell.windows.dress().clone();
            let screen = self.shell.windows.on_at(self.banners.screen_at().to_f64());
            self.banners.on(&dress, screen);
            let (windows, cards) = (&self.shell.windows, &mut self.shell.cards);
            cards.screens(&dress, |at| windows.on_at(at));
        }
        let mirrored = self.languages().first().is_some_and(|first| reads_from_the_right(first));
        self.shell.windows.mirror_tabs(mirrored);
        let on_tabs = self.manager.on_tabs(&self.shell, under);
        self.shell.windows.touch_tabs(on_tabs);
        let mut changed = self.shell.windows.redraw(active.as_ref(), hot, pressed);
        self.shell.ask_icons();
        let own = match self.shell.clipboard.drag_shape() {
            Some(icon) => Some(Shape::asked(icon.name())),
            None if self.picturing.marks() => self.marking_shape(),
            None if programs => None,
            None => self.manager.picture(&self.under),
        };
        if own != self.own {
            self.own = own;
            self.pointer_picture += 1;
            changed = true;
        }
        changed
    }

    /// The surface the pointer is over as the programs are told, and
    /// where its corner is: none while the window manager has the
    /// pointer, or over a frame.
    fn focus(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        match &self.under {
            Under::Surface { surface, at, .. } | Under::Panel { surface, at, .. }
                if !self.manager.takes_pointer() =>
            {
                Some((surface.clone(), *at))
            }
            _ => None,
        }
    }

    /// Finds what is under the pointer now, and tells the program whose
    /// surface it is, if it was not before: windows came, went or
    /// changed under a pointer that did not move.
    fn find_under(&mut self) {
        // Nothing under the pointer is a program's while the person marks.
        let Some(pointer) = self.shell.seat.get_pointer().filter(|_| !self.picturing.marks())
        else {
            return;
        };
        let at = pointer.current_location();
        self.under = self.under_at(at);
        self.manager.stays(&mut self.shell, &self.under);
        let focus = self.focus();
        // A drag's grab leaves the pointer on no surface, so the drag is
        // told what is under it even when that is nothing.
        let told = !self.shell.clipboard.drags()
            && focus.as_ref().map(|(surface, _)| surface) == pointer.current_focus().as_ref();
        if told {
            return;
        }
        let (serial, now) = (SERIAL_COUNTER.next_serial(), monotonic_ns());
        let moved = MotionEvent { location: at, serial, time: ms(now) };
        let comes = focus.as_ref().map(|(surface, _)| surface);
        self.shell.stamps.pointer([comes, None], now);
        pointer.motion(&mut self.shell, focus, &moved);
        pointer.frame(&mut self.shell);
    }

    /// The display layer said `event`.
    ///
    /// # Errors
    ///
    /// What showing on screens that came fails with.
    pub fn layer_said(&mut self, event: &DisplayEvent) -> Result<(), Failed> {
        match self.screens.told(event) {
            Told::Nothing => {}
            Told::Shown(screen, time_ns) => {
                self.showed = true;
                self.beat_of_views(&screen, time_ns);
                self.shell.frame_shown(&screen, Duration::from_nanos(time_ns));
            }
            Told::Front => self.put_pointer(),
            Told::Rearrange => self.arrange()?,
        }
        self.settle();
        Ok(())
    }

    /// Puts the pointer where it is, on screens that are new or the
    /// desktop's again, or at the nearest place that is on one.
    fn put_pointer(&mut self) {
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let at = self.screens.within(pointer.current_location());
        pointer.set_location(at);
        self.shell.cards.put_pointer(self.shell.windows.dress(), at);
        self.screens.point(at);
        self.shell.changed.windows = true;
    }

    /// The time `time_ns` of the monotonic clock, as the time the
    /// rules that count in [`Instant`]s go by.
    fn at(&self, time_ns: u64) -> Instant {
        self.began.checked_add(Duration::from_nanos(time_ns)).unwrap_or(self.began)
    }

    /// A key of a keyboard, of Linux code `code`, went down or up at
    /// `time_ns`. With slow keys it is a key for nothing until it has
    /// been held for their delay (ADR 0889). One of a program that drives the
    /// desktop is a key at once: no hand slips there, and once the delay is
    /// over nothing would tell it from one of the person's.
    pub fn key(&mut self, time_ns: u64, code: u16, pressed: bool) {
        self.went(time_ns, code, pressed);
        if self.shell.clipboard.inputs.driven {
            return self.of_a_device(time_ns, code, pressed);
        }
        for (code, pressed) in self.aids.waits((code, pressed), self.at(time_ns)) {
            self.of_a_device(time_ns, code, pressed);
        }
    }

    /// A key of a device counts at `time_ns`: the one way a key is
    /// known to be the person's own ([`crate::typed`]).
    fn of_a_device(&mut self, time_ns: u64, code: u16, pressed: bool) {
        self.shell.typed.device_key(pressed.then_some(code));
        self.counted(time_ns, code, pressed);
        self.shell.typed.device_key(None);
    }

    /// windowd's own marks of the AI clients that act, one for each screen
    /// that shows one.
    #[cfg(test)]
    pub fn status(&self) -> &[Status] {
        &self.status
    }

    /// Where each title bar that shows the mark of an AI client has it on
    /// the desktop.
    #[cfg(test)]
    pub fn title_marks(&self) -> Vec<Rectangle<i32, Logical>> {
        let windows = self.shell.windows.by_use().into_iter();
        let marks = windows.filter_map(|framed| Some((framed.at(), framed.mark()?)));
        marks
            .map(|(at, mark)| {
                let at = at + Point::from((mark.x, mark.y));
                Rectangle::new(at, (mark.w, mark.h).into())
            })
            .collect()
    }

    /// Each window's own surface.
    #[cfg(test)]
    pub fn surfaces(&self) -> Vec<WlSurface> {
        let windows = self.shell.windows.by_use().into_iter();
        windows.filter_map(|framed| Some(framed.window.toplevel()?.wl_surface().clone())).collect()
    }

    /// The part of a screen the magnifier shows over all of it, if it does.
    #[cfg(test)]
    pub fn viewed(&self) -> Option<Rectangle<i32, Logical>> {
        self.screens.viewed().map(|(_, part)| part)
    }

    /// Each window's own surface, by its number, and the AI client that acts
    /// in it.
    #[cfg(test)]
    pub fn windows_acting(&self) -> Vec<(u32, Option<(String, usize)>)> {
        let windows = self.shell.windows.by_use().into_iter();
        windows
            .filter_map(|framed| {
                let surface = framed.window.toplevel()?.wl_surface().id().protocol_id();
                let acting = framed.acting().map(|(name, more)| (name.to_owned(), more));
                Some((surface, acting))
            })
            .collect()
    }

    /// The lines of the list of what AI clients do now, while it shows, and
    /// where each lies on the desktop.
    #[cfg(test)]
    pub fn clients_listed(&self) -> Vec<(String, Option<Rectangle<i32, Logical>>)> {
        use crate::panel::Row;
        let Some(crate::manager::Showing::Clients(panel)) = self.manager.showing() else {
            return Vec::new();
        };
        let words = |row: &Row| match row {
            Row::Line { words, .. } | Row::Says(words) => Some(words.clone()),
            Row::Client { name, doing } => Some(format!("{name}: {doing}")),
            Row::Choice { .. } | Row::Gap => None,
        };
        panel.rows().filter_map(|(row, area)| Some((words(row)?, area))).collect()
    }

    /// The cards the person is asked with.
    #[cfg(test)]
    pub fn cards(&self) -> &crate::cards::Cards {
        &self.shell.cards
    }

    /// What finds the window that a process shows itself in.
    #[cfg(test)]
    pub fn window_finder(&mut self) -> &mut Finder {
        &mut self.shell.finder
    }

    /// The word of the lines the person typed.
    #[cfg(test)]
    pub fn typed_keys(&mut self) -> &mut Typed {
        &mut self.shell.typed
    }

    /// The desktop is of the login session `login`, 0 for none.
    pub fn set_login(&mut self, login: u64) {
        self.shell.consents.set_login(login);
    }

    /// The system started a terminal of the session as the process
    /// `process`.
    pub fn terminal_started(&mut self, process: u64) {
        self.shell.typed.add_terminal(process);
        self.shell.desktopd.owners.started.add_terminal(process);
        self.shell.consents.terminal(process);
    }

    /// sessiond answered the start windowd numbered `serial`: the process
    /// of the program, or of the app's runner, or why there is none.
    pub fn app_started(&mut self, serial: u32, started: Result<u64, &str>) {
        if self.shell.started_for_client(serial, started)
            || self.sessiond_launched(serial, started)
            || self.shell.terminal_started(serial, started)
        {
            return;
        }
        if let Err(why) = started {
            eprintln!("desktop: an app was not started for its shortcut: {why}");
            self.shell.shortcuts.not_started(serial);
        }
    }

    /// sessiond answered the question windowd numbered `serial`: what the
    /// account's managers allow AI clients.
    pub fn ai_rule(&mut self, serial: u32, rule: AiRule) {
        self.shell.consents.rule(serial, rule);
    }

    /// Whether an app asked, and waits at `now_ns`, for the service that
    /// answers AI clients, which does not run.
    pub fn wants_actionsd(&self, now_ns: u64) -> bool {
        self.shell.consents.is_wanted(now_ns) || self.shell.consents.is_to_hear_of_stop()
    }

    /// sessiond asks, as its question `serial`, which AI client had the app
    /// of the bundle `app` ask for an administrator's rights.
    pub fn who_asks(&mut self, serial: u32, app: &str) {
        let Shell { consents, sessions, .. } = &mut self.shell;
        consents.who_asks(sessions, serial, app);
    }

    /// A key that counts went down or up at `time_ns`. While a screen
    /// reader listens, the reader key and
    /// the keys pressed with it held are the reader's, which no program
    /// and no chord of windowd's sees (ADR 0884).
    fn counted(&mut self, time_ns: u64, code: u16, pressed: bool) {
        if !self.shell.reader.listens() {
            return self.struck(time_ns, code, pressed);
        }
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        let at = self.at(time_ns);
        let made = self.reader_key.key(code, if pressed { PRESSED } else { RELEASED }, at);
        // A key that went down as a program's goes up as one, whatever
        // was pressed since.
        let down = keyboard.pressed_keys().contains(&(u32::from(code) + 8).into());
        match made {
            _ if !pressed && (down || self.pad.contains(&code)) => {
                self.struck(time_ns, code, false);
            }
            Pressed::Passed => self.struck(time_ns, code, pressed),
            // Pressed twice, the reader key is itself: for a program
            // it goes down and up at once, since the key's own release
            // is the reader's.
            Pressed::Itself => {
                self.struck(time_ns, code, true);
                self.struck(time_ns, code, false);
            }
            // A key that changes what other keys mean is the
            // keyboard's still, so that Shift held with a command is
            // known to be: no command is such a key alone.
            Pressed::Command(code) if keys::modifier(code) => self.struck(time_ns, code, true),
            Pressed::Command(code) => {
                self.shell.reader.key(code, keyboard.modifier_state().shift);
                for (code, pressed) in self.aids.command(code) {
                    self.told(time_ns, code, pressed);
                }
                self.settle();
            }
            Pressed::Taken => {}
        }
    }

    /// A key that is not the screen reader's went down or up at
    /// `time_ns`. Sticky keys make of it what the keyboard is told,
    /// which is the programs' and that of windowd's own chords: a
    /// modifier they hold stays down (ADR 0889). What they did is
    /// said, and that they went on or off is a notice and is kept in
    /// the person's file.
    fn struck(&mut self, time_ns: u64, code: u16, pressed: bool) {
        // Ctrl tapped shows where the pointer is, if the person asked:
        // as the person pressed it, though sticky keys hold it down.
        if self.ctrl_tap.key(code, pressed, time_ns) && self.locate {
            self.locator = Some(Locator::new(time_ns, self.shell.windows.still));
            self.screens.stale();
        }
        let (keys, did) = self.aids.key((code, pressed));
        for (code, pressed) in keys {
            self.told(time_ns, code, pressed);
        }
        match did {
            Did::Nothing => {}
            Did::Latched { says, .. } => {
                self.shell.reader.did(says);
                self.settle();
            }
            Did::Turned(on) => {
                self.keys_set.sticky = Some(on);
                self.keep("keyboard", "sticky_keys", on);
                let notice = if on {
                    let body = "Shift, Ctrl, Alt and Super hold for the next key. \
                                Shift five times turns this off.";
                    own_notice("Sticky keys on", body)
                } else {
                    own_notice("Sticky keys off", "Shift five times turns them on.")
                };
                self.notified(time_ns, notice);
            }
        }
    }

    /// The keyboard is told that a key went down or up at `time_ns`,
    /// unless the key is of the number pad and mouse keys have it.
    fn told(&mut self, time_ns: u64, code: u16, pressed: bool) {
        if !self.pad_key(time_ns, code, pressed) {
            self.keyed(time_ns, code, pressed);
        }
    }

    /// Whether the key is mouse keys' (ADR 0893), which then do what
    /// it is for: a key of the number pad that goes down while they
    /// are on and neither Ctrl, Alt nor Super is held, and the same
    /// key when it goes up. Shift is theirs, for a pointer that stays
    /// slow.
    fn pad_key(&mut self, time_ns: u64, code: u16, pressed: bool) -> bool {
        let does = if pressed {
            let held = self.shell.seat.get_keyboard().map(|keyboard| keyboard.modifier_state());
            if held.is_none_or(|held| held.ctrl || held.alt || held.logo) {
                return false;
            }
            let Some(does) = self.mouse.as_mut().and_then(|mouse| mouse.key(code, true, time_ns))
            else {
                return false;
            };
            if !self.pad.contains(&code) {
                self.pad.push(code);
            }
            does
        } else {
            let Some(at) = self.pad.iter().position(|taken| *taken == code) else { return false };
            self.pad.swap_remove(at);
            // Mouse keys that went off since have nothing held.
            let mouse = self.mouse.as_mut();
            mouse.and_then(|mouse| mouse.key(code, false, time_ns)).unwrap_or_default()
        };
        // A key between Super's press and its release: no list.
        self.super_alone = false;
        for does in does {
            match does {
                Does::Move(x, y) => self.carry(time_ns, (x, y).into(), (x, y)),
                Does::Down(button) => self.button(time_ns, button_code(button), true),
                Does::Up(button) => self.button(time_ns, button_code(button), false),
                Does::Say(said) => self.shell.reader.did(said),
            }
        }
        self.settle();
        true
    }

    /// A braille display typed `typed` at `time_ns` (consoled(8)): it
    /// is typed as from a keyboard, after windowd's own chords, with
    /// the modifiers it names held. A character is typed by the key of
    /// the keyboard's layout that has it, and one that no key has is
    /// not typed (docs/deferred.md).
    pub fn typed(&mut self, time_ns: u64, typed: BrailleKey) {
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        let caps = keyboard.modifier_state().caps_lock;
        let key = match typed.key {
            Named::Character(c) => keys::key_typing(&self.typing, c, caps),
            named => named.code().map(|code| (code, false, false)),
        };
        let Some((code, shift, altgr)) = key else { return };
        let held = [
            (typed.shift || shift, KEY_LEFTSHIFT),
            (typed.ctrl, KEY_LEFTCTRL),
            (typed.alt, KEY_LEFTALT),
            (altgr, KEY_RIGHTALT),
        ];
        let held = held.into_iter().filter(|(held, _)| *held).map(|(_, code)| code);
        let down: Vec<u16> = held.chain([code]).collect();
        for &code in &down {
            self.struck(time_ns, code, true);
        }
        for &code in down.iter().rev() {
            self.struck(time_ns, code, false);
        }
    }

    /// The keyboard's key went down or up at `time_ns`: a chord of
    /// windowd's, a key of the window manager's, or the key of the
    /// program that has the keyboard.
    fn keyed(&mut self, time_ns: u64, code: u16, pressed: bool) {
        if pressed && code == KEY_LEFTCTRL && std::mem::take(&mut self.pinch_ctrl) {
            // The left Ctrl is down already, for a pinch: from now it is
            // this key's, and goes up as it does.
            return;
        }
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        self.settle_card_keys();
        if pressed {
            self.manager.hush(&mut self.shell);
        } else {
            self.marking_key_up(code);
        }
        let state = if pressed { KeyState::Pressed } else { KeyState::Released };
        let desktopd = self.desktop_takes_keys(time_ns);
        let its = self.desktop_keys(desktopd.is_some());
        let (kept, takes) = (&mut self.kept, self.manager.takes_keys());
        let offers = self.manager.offers();
        // XKB's codes are Linux's and 8.
        let xkb = (u32::from(code) + 8).into();
        let down = keyboard.pressed_keys();
        let is_down = |key: u16| down.contains(&(u32::from(key) + 8).into());
        let secure = keys::secure(code, is_down);
        let (locks, marks) = (self.locks, self.picturing.marks());
        // desktopd's bar has the keys that mark nothing, and all while a menu
        // of it is open, but none of a program that drives the desktop.
        let driven = self.shell.clipboard.inputs.driven;
        let bar_has_keys = marks && !driven && self.shell.shot_bar_with_keys().is_some();
        let bar_menu = bar_has_keys && self.shell.has_popups();
        let counts = matches!(self.picturing.stage, Some(Stage::Counting(_)));
        let tries = self.trial.runs() && !self.locked;
        let left_shift = is_down(KEY_LEFTSHIFT);
        let dress = self.shell.windows.dress().clone();
        let lists = self.manager.lists();
        let rests = !keys::modifier(code) && monotonic_ns() < self.keys_rest;
        // A program that asked has the desktop's keys too, while its window
        // has the keyboard and nothing of windowd's own does.
        let focus = keyboard.current_focus().filter(|_| !self.locked && !takes);
        let asked = focus.filter(|on| given_keys::wants(&self.shell.seat, on));
        let takes_first =
            marks || self.shell.cards.takes_keys() || self.shell.drives.switch.takes_keys();
        let whole = asked.is_some() && !takes_first;
        let crosses = self.shell.can_cross_pane();
        let own = |table: &keys::Table, held: &ModifiersState, code: u16| {
            // A key of the person's own is no program's while desktopd is
            // away or hangs: it does nothing.
            let is_own = matches!(table.desktop(held, code, false), Some((Key::Own, _)));
            let nobody = || is_own.then_some(Kept::Nobody);
            let goes = |ask: &Ask| crosses || !matches!(ask, Ask::Pane { .. });
            let ask = || table.ask(held, code).filter(goes).map(Kept::Ask);
            its.and_then(|its| its.kept(table, held, code)).or_else(nobody).or_else(ask)
        };
        let mut switched = Vec::new();
        let (what, modifiers_changed) =
            keyboard.input_intercept(&mut self.shell, xkb, state, |shell, held, symbol| {
                if !pressed {
                    shell.shortcuts.released(code);
                    let was_kept = kept.iter().position(|other| *other == code);
                    return match was_kept.map(|at| kept.swap_remove(at)) {
                        Some(_) => FilterResult::Intercept(None),
                        None => FilterResult::Forward,
                    };
                }
                let table = &shell.shortcuts.own;
                let whole = whole && !table.is_fixed(held, code);
                let always = || kept_always(table, held, (code, left_shift), locks);
                let what = if secure {
                    Kept::Secure
                } else if let Some(always) = (!whole).then(always).flatten() {
                    always
                } else if marks && !keys::modifier(code) {
                    let with = held.ctrl || held.alt || held.logo;
                    if bar_menu || bar_has_keys && !with && !shot_bar::is_marking_key(code) {
                        return FilterResult::Forward;
                    }
                    Kept::Marking { shift: held.shift, ctrl: held.ctrl }
                } else if counts && code == KEY_ESC {
                    Kept::Marking { shift: false, ctrl: false }
                } else if shell.shortcuts.key(&dress, &mut shell.cards, held, code) {
                    // The card asks for the key the person wants: it is
                    // no program's.
                    Kept::Shortcut
                } else if code == KEY_ESC && tries && !(held.ctrl || held.alt || held.logo) {
                    Kept::PutBack
                } else if code == KEY_ESC && shell.clipboard.drags() {
                    Kept::Drag
                } else if (whole && !rests) || keys::modifier(code) {
                    return FilterResult::Forward;
                } else if let Some(of) = shell.shortcuts.own.picture(held, code) {
                    Kept::Picture(of)
                } else if shell.drives.switch.takes_keys() {
                    let on = shell.shortcuts.own.switches(held, code);
                    let (goes, done) = shell.drives.switch.key((code, held.shift), on, time_ns);
                    switched = done;
                    if goes {
                        return FilterResult::Forward;
                    }
                    Kept::Nobody
                } else if shell.cards.takes_keys() {
                    // Never a key of the card's: Alt+Tab goes to a window,
                    // and Ctrl+Enter was meant for one.
                    if !(held.ctrl || held.alt || held.logo || held.iso_level3_shift) {
                        Kept::Card { shift: held.shift }
                    } else if let Some(own) =
                        own(&shell.shortcuts.own, held, code).filter(|_| !takes || offers)
                    {
                        own
                    } else {
                        Kept::BesideCard
                    }
                } else if let Some(on) = shell.shortcuts.own.switches(held, code).filter(|_| lists)
                {
                    // The list that shows goes on, whichever way it came.
                    Kept::Ask(if on < 0 { Ask::Previous } else { Ask::Next })
                } else if takes && !(offers && own(&shell.shortcuts.own, held, code).is_some()) {
                    let letter = symbol.raw_latin_sym_or_raw_current_sym();
                    Kept::Key((held.ctrl, held.shift), letter.and_then(Keysym::key_char))
                } else if let Some(own) = own(&shell.shortcuts.own, held, code) {
                    own
                } else if let Some(fired) = shell.shortcuts.fired(held, code) {
                    // An app's global shortcut, which its program was
                    // sent; the window with the keyboard hears nothing.
                    if let Some(program) = fired.program {
                        shell.clipboard.inputs.brought(&program, monotonic_ns());
                    }
                    Kept::Shortcut
                } else if rests {
                    Kept::Nobody
                } else {
                    if matches!(shell.shortcuts.own.ask(held, code), Some(Ask::Pane { .. })) {
                        shell.pane_key = shell.clipboard.inputs.last_down();
                    }
                    return FilterResult::Forward;
                };
                kept.push(code);
                FilterResult::Intercept(Some(what))
            });
        // What a switch has desktopd asked comes before the key.
        self.do_switch(switched, time_ns);
        let other_alt =
            [KEY_LEFTALT, KEY_RIGHTALT].into_iter().any(|key| key != code && is_down(key));
        if keys::is_alt(code) && pressed && !other_alt {
            self.alt_used = false;
        }
        // A program takes an Alt that goes down and up with nothing between
        // as asking for its menu bar. It was not told of a key windowd kept
        // meanwhile, so it loses the keyboard before Alt comes up, and hears
        // of no Alt let go. One with a menu open keeps the keyboard while
        // the menu holds it, and hears of it. A panel of desktopd's has no
        // menu bar, and would close.
        let had = keyboard.current_focus();
        let used = keys::is_alt(code) && !pressed && std::mem::take(&mut self.alt_used);
        let spent = used && self.shell.panel_with_keys().is_none();
        if spent {
            keyboard.set_focus(&mut self.shell, None, SERIAL_COUNTER.next_serial());
        }
        let what = match what {
            FilterResult::Intercept(what) => what,
            // The key is the program's that has the keyboard.
            FilterResult::Forward => {
                let modifiers = keyboard.modifier_state();
                let (again, modifies) = (down.contains(&xkb), modifiers_changed);
                let driven = self.shell.clipboard.inputs.driven;
                self.typed_on(TypedKey {
                    time_ns,
                    code,
                    xkb,
                    pressed,
                    again,
                    modifiers,
                    modifies,
                    driven,
                });
                None
            }
        };
        let at = self.shell.seat.get_pointer().map(|pointer| pointer.current_location());
        let at = at.unwrap_or_default();
        // Super pressed and let go with nothing between shows the Super
        // menu, or the list.
        let modifiers = keyboard.modifier_state();
        let tapped = !pressed
            && keys::is_super(code)
            && self.super_alone
            && !marks
            && !whole
            && self.shell.shortcuts.own.super_alone();
        self.super_alone = pressed && keys::is_super(code) && keyboard.pressed_keys().len() == 1;
        // Alt says what a drop does, and then asks for no menu bar.
        let dragging = self.shell.clipboard.drags();
        self.alt_used |= (what.is_some() || dragging) && modifiers.alt && !modifiers.ctrl;
        self.shell.clipboard.drag_held(self.shell.held());
        match what {
            Some(Kept::Chord(chord)) => self.asked.push(chord),
            Some(Kept::Ask(ask)) => self.ask(ask, at, HeldBy::keys(&modifiers)),
            Some(Kept::Aid(aid)) => {
                if let (Aid::MagnifyOff, Some(on)) = (aid, &asked) {
                    self.shell.given_keys.take_back(&self.shell.seat, on);
                }
                self.aid(time_ns, aid);
            }
            Some(Kept::Key(held, letter)) => self.manager.key(&mut self.shell, code, letter, held),
            Some(Kept::Desktop(key, number)) => {
                self.desktop_key((key, number), &modifiers, desktopd, time_ns);
            }
            Some(Kept::Look) => {
                let press = looking::Press { code, with: HeldBy::keys(&modifiers) };
                self.shell.drives.look.press(press, time_ns);
            }
            // It puts away the list, or a menu of windowd's own.
            None if tapped && (!takes || offers) && desktopd.is_some() => {
                self.send_key((Key::Menu, 0), driving::own_of(Key::Menu), desktopd, time_ns);
            }
            None if tapped => self.ask(Ask::List, at, None),
            Some(Kept::Shortcut) => self.shell.changed.windows = true,
            Some(Kept::Card { .. })
                if self.shell.clipboard.inputs.driven && self.shell.cards.shows_the_persons() => {}
            Some(Kept::Card { shift }) => {
                self.shell.cards.key(&dress, time_ns, code, shift);
                self.shell.changed.windows = true;
            }
            Some(Kept::Drag) => self.shell.end_drag(),
            Some(Kept::PutBack) => {
                self.put_screens_back_at(time_ns);
            }
            Some(Kept::Picture(_) | Kept::Marking { .. }) if self.shell.clipboard.inputs.driven => {
            }
            Some(Kept::Picture(of)) => self.take_picture(screen_picture::Asked::Shot(of)),
            Some(Kept::Marking { shift, ctrl }) => self.marking_key(time_ns, code, shift, ctrl),
            Some(Kept::Secure | Kept::BesideCard | Kept::Nobody) | None => {}
        }
        let active = self.shell.active().cloned();
        self.end_held(modifiers, (code, pressed), time_ns);
        if spent && self.shell.active() == active.as_ref() && keyboard.current_focus().is_none() {
            // The window the person works in is the same.
            keyboard.set_focus(&mut self.shell, had, SERIAL_COUNTER.next_serial());
        }
        self.manager.hint(&self.shell, time_ns);
        self.settle();
    }

    /// Takes the keyboard off the card once the person works elsewhere: they
    /// went to a window or another desktop, or a panel of the window
    /// manager's opened. A window that comes in front because the one before
    /// it closed does not have it: the Enter meant for the card would go where
    /// an app led it. It has it a moment after the card went, and so has the
    /// window the person works in where the card went without their answer:
    /// whoever asked can choose that moment.
    fn settle_card_keys(&mut self) {
        let went = core::mem::take(&mut self.shell.went_elsewhere);
        let fell = self.shell.cards.take_fell();
        let Some(from) = self.keys_from.take() else { return };
        let active = self.shell.active();
        if !self.shell.cards.takes_keys() {
            if fell || active != from.window.as_ref() {
                self.keys_rest = monotonic_ns().saturating_add(KEYS_REST_NS);
            }
            return;
        }
        let panel = self.manager.takes_keys();
        let stays = active == from.now.as_ref() || !went;
        if stays && (from.panel || !panel) {
            self.keys_from = Some(KeysFrom { now: active.cloned(), panel, ..from });
            return;
        }
        let dress = self.shell.windows.dress().clone();
        self.shell.changed.windows |= self.shell.cards.give_keyboard_back(&dress);
    }

    /// Has the cards ask what waits for the person, and hands each answer
    /// to whoever asked. No card shows and no global shortcut fires while
    /// the session is locked or not in front.
    fn settle_cards(&mut self) {
        self.settle_card_keys();
        let (locked, front) = (self.locked, self.screens.front());
        let (dress, pointer) = (self.shell.windows.dress().clone(), self.shell.pointer_at());
        let now_ns = monotonic_ns();
        let trial = self.trial_card();
        // The trial's card alone shows on every screen. The magnifier may
        // have changed what they are drawn for since they were arranged.
        if trial.is_some() {
            self.set_every_screen();
        }
        let mut tried = None;
        self.settle_captures();
        self.settle_picker(now_ns);
        self.settle_eyedropper();
        self.settle_asked_picture(now_ns);
        self.shell.shortcuts.set_session(locked, front);
        self.shell.permissions.set_session(locked, front);
        self.shell.cards.set_away(locked || !front || self.picturing.marks());
        self.shell.settle_client_cards();
        self.shell.settle_after(now_ns);
        let mut told = self.shell.cards.take_told();
        // An answer can have the next card asked for, which shows before
        // the others that wait.
        loop {
            told.retain(|(id, told)| !self.picker_told(*id, *told));
            for (id, told) in told {
                let Shell { cards, shortcuts, permissions, added_launchers, .. } = &mut self.shell;
                if trial.as_ref().is_some_and(|trial| *trial == id) {
                    tried = Some((id, told));
                } else if !added_launchers.told(now_ns, id, told)
                    && !shortcuts.told(now_ns, &dress, cards, id, told)
                    && !permissions.told(now_ns, id, told)
                    && !self.shell.after_told(id, told)
                    && !self.asked_picture_told(id, told)
                {
                    self.shell.client_told(now_ns, id, told);
                }
            }
            let Shell {
                windows,
                cards,
                shortcuts,
                permissions,
                added_launchers,
                desktopd,
                changed,
                ..
            } = &mut self.shell;
            // Asked for a new card alone, as this runs at every turn.
            let on = || windows.on_at(pointer);
            shortcuts.settle(now_ns, &dress, cards);
            added_launchers.settle(now_ns, &desktopd.owners.launchers, &dress, cards);
            permissions.settle(now_ns, &dress, cards);
            changed.windows |= cards.settle(now_ns, &dress, on, self.banners.areas());
            told = cards.take_told();
            if told.is_empty() {
                break;
            }
        }
        let Shell { shortcuts, sessions, .. } = &mut self.shell;
        self.chose.extend(shortcuts.take_chose());
        shortcuts.start_apps(|app| sessions.start_app(app, Opens::InFront));
        if let Some((id, told)) = tried {
            self.trial_told(id, told);
        }
        self.show_new_card();
    }

    /// Brings a card into the magnifier's view once, as it appears: it
    /// takes no keys, and nothing else would take the view to it.
    fn show_new_card(&mut self) {
        let card = self.shell.cards.on_screen();
        let id = card.map(|(id, _)| id);
        if std::mem::replace(&mut self.looked_card, id) != id
            && let Some((_, area)) = card
        {
            self.screens.look_at(area);
        }
    }

    /// Has each window an AI client acts in say so on its title bar, tells
    /// desktopd who acts, and has windowd's own mark say so where desktopd's
    /// is not seen (ADR 1049). On a locked session no mark shows.
    fn settle_acting(&mut self) {
        let Shell { windows, consents, desktopd, changed, .. } = &mut self.shell;
        consents.acting.settle(monotonic_ns());
        // Most of the time no client acts, and this runs at every turn.
        if consents.acting.has_marks() || windows.has_acting_marks() {
            let acting = |surfaces: &[WlSurface]| consents.acting.in_window(surfaces);
            changed.windows |= windows.mark_acting(acting);
        }
        desktopd.tell_acting(consents);
        self.settle_status();
        self.settle_signs();
    }

    /// The areas of the screens that windowd's own mark is for: those where
    /// desktopd's panels with the mark are there and not seen, as under a
    /// window that fills the screen; and the first one when desktopd has no
    /// such panel on any.
    fn unmarked(&self) -> Vec<Rectangle<i32, Logical>> {
        let Shell { windows, desktopd, .. } = &self.shell;
        let viewed = self.screens.viewed();
        let marked = desktopd.mark().map(|name| desktopd.surfaces.named(name, windows, viewed));
        match marked.filter(|marked| !marked.is_empty()) {
            Some(marked) => {
                marked.into_iter().filter(|(_, seen)| !seen).map(|(area, _)| area).collect()
            }
            None => self.screens.first().into_iter().collect(),
        }
    }

    /// Has windowd's own marks say who acts, each in the corner of a screen
    /// or in that of the part of it the magnifier shows.
    fn settle_status(&mut self) {
        let stopped = self.shell.consents.is_stopped() && !self.locked;
        let who = self.shell.consents.status().filter(|_| !self.locked);
        let screens = match &who {
            // desktopd's mark names who acts, and nobody does. What it draws
            // in the corner stays in sight.
            _ if stopped => {
                let screens = self.shell.windows.screens();
                screens.first().map(|first| self.shell.windows.work_of(first)).into_iter().collect()
            }
            Some(_) => self.unmarked(),
            None => Vec::new(),
        };
        let Shell { windows, changed, .. } = &mut self.shell;
        let who = who.unwrap_or_default();
        // The banners' corner is the banners'.
        let left = self.banners.take_bottom_right();
        let viewed = self.screens.viewed();
        let on: Vec<On> =
            screens.into_iter().map(|screen| seen_of(windows, viewed, screen)).collect();
        let mut are = self.status.iter().zip(&on);
        if self.status.len() != on.len() || !are.all(|(mark, on)| mark.is_for(&who, left, *on)) {
            let mark = |on| Status::new(windows.dress(), who.clone(), left, on);
            self.status = on.into_iter().map(mark).collect();
            changed.windows = true;
        }
    }

    /// A key or a button of a real device went down, and is given to
    /// the program of `surface`: the program may ask to confirm the
    /// person for a moment. This is the one place that says so, and
    /// nothing a program sent comes here ([`session_protocol`]).
    fn pressed_for(&mut self, surface: Option<&WlSurface>, time_ns: u64) {
        if let Some(client) = surface.and_then(Resource::client) {
            self.shell.sessions.input(&client.id(), monotonic_ns());
            self.desktop_pressed(&client.id(), time_ns);
        }
    }

    /// A key or button event with `serial` goes to the program of
    /// `surface`: the clipboard answers to it when that program pastes
    /// or copies (section 16.5).
    fn sent_input(&mut self, surface: Option<&WlSurface>, serial: u32, sent: presses::Sent<'_>) {
        if let Some(surface) = surface
            && let Some(client) = surface.client()
        {
            let now_ns = monotonic_ns();
            let inputs = &mut self.shell.clipboard.inputs;
            match sent {
                presses::Sent::Key { code, pressed } if keys::modifier(code) => {
                    inputs.sent_modifier(&client.id(), serial, pressed, now_ns);
                }
                presses::Sent::Key { pressed, .. } | presses::Sent::Button { pressed, .. } => {
                    inputs.sent(&client.id(), serial, pressed, now_ns);
                }
            }
            let clock = (now_ns, self.manager.double_click_ns);
            self.shell.sent_in(surface, serial, sent, clock);
        }
    }

    /// What ended the leases of pages since this was asked last (ADR 1272).
    pub fn take_ended(&mut self) -> Vec<presses::Ended> {
        self.shell.acts.take_ended(&self.shell.windows)
    }

    /// The person's settings, which the clients change, are in `home`.
    pub fn keep_changes(&mut self, home: PathBuf) {
        self.shell.consents.after.keep(home);
    }

    /// What authd is to be told of the clients' work since this was asked
    /// last.
    pub fn take_clients_work(&mut self) -> Vec<ClientsWork> {
        self.shell.consents.after.take_says()
    }

    /// authd says that `waits` jobs of the clients' wait for the person.
    pub fn work_waits(&mut self, waits: usize) {
        self.shell.work_waits(waits);
    }

    /// What to wait on for a picture that is made ready for a client.
    pub fn picture_waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.shell.consents.pictures.waited_on()
    }

    /// What to wait on for what the clients changed.
    pub fn after_waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.shell.consents.after.waited_on()
    }

    /// A key of the window manager's asked `ask`, with the pointer at
    /// `at`. A popup that had the keys is done. `held` is what holds a list
    /// of windows that it shows.
    fn ask(&mut self, ask: Ask, at: Point<f64, Logical>, held: Option<HeldBy>) {
        self.shell.end_popups(None);
        self.manager.ask(&mut self.shell, ask, at, held);
    }

    /// Whether a button's press at `at`, or its release, is a
    /// banner's, and so neither the window manager's nor a program's:
    /// a press on a banner, which dismisses a notification, or on the mark
    /// of the AI clients, which opens their list, and the release that
    /// follows it. So is one where a window came into a place of another's, or
    /// left it, too short a time ago to have been seen: it is nobody's. A
    /// press while another button is held belongs with that one.
    fn banner_takes(
        &mut self,
        time_ns: u64,
        at: Point<f64, Logical>,
        code: u16,
        pressed: bool,
    ) -> bool {
        if !pressed {
            let was = self.on_banner.iter().position(|other| *other == code);
            return was.map(|was| self.on_banner.swap_remove(was)).is_some();
        }
        if !self.held.is_empty() {
            return false;
        }
        let dress = self.shell.windows.dress().clone();
        if self.signs.iter().any(|sign| sign.holds(at)) {
            self.sign_pressed(at, code);
        } else if self.status.iter().any(|status| status.holds(at)) || self.on_title_mark(at) {
            self.list_clients();
        } else if !self.banners.pressed(&dress, at, time_ns) {
            let under = self.under_at(at);
            let changed = |on: &Window| self.shell.windows.changed_just_now(on, at, time_ns);
            if !under.window().is_some_and(changed) {
                return false;
            }
        }
        self.on_banner.push(code);
        self.shell.changed.windows = true;
        self.settle();
        true
    }

    /// A pointer's button, of Linux code `code`, went down or up. A
    /// press on a window gives the window the keyboard and brings it
    /// to the front; one on a frame is the window manager's, and one
    /// on a banner the banner's.
    pub fn button(&mut self, time_ns: u64, code: u16, pressed: bool) {
        self.went(time_ns, code, pressed);
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let at = pointer.current_location();
        self.super_alone = false;
        self.ctrl_tap.spoil();
        if self.marking_button(time_ns, at, code, pressed) {
            return;
        }
        let dress = self.shell.windows.dress().clone();
        let driven = self.shell.clipboard.inputs.driven;
        let cards = &mut self.shell.cards;
        let is_none_of_its = driven && cards.shows_the_persons();
        let card = if pressed {
            // A press while another button is held belongs with that one,
            // and one while a program holds the pointer is the program's.
            let holds = matches!(self.shell.held, Some(Held { kind: Kind::Locked { .. }, .. }));
            let card = cards.press(&dress, time_ns, code, self.held.is_empty() && !holds);
            if is_none_of_its {
                cards.forget_press();
            }
            card
        } else {
            if is_none_of_its {
                cards.forget_press();
            }
            cards.release(&dress, time_ns, code)
        };
        if card {
            // The card's press and release are no window's.
            self.shell.changed.windows = true;
            self.settle();
            return;
        }
        if self.banner_takes(time_ns, at, code, pressed) {
            return;
        }
        let under = self.under_at(at);
        // Before the press brings its window to the front.
        let over = presses::uppermost(&self.shell.windows, at);
        if pressed {
            self.press_ends_switch();
            self.press_on_panels(&under);
            self.manager.press(&mut self.shell, &under, at, code, time_ns);
        } else {
            self.manager.release(&mut self.shell, &under, at, code);
        }
        self.manager.hint(&self.shell, time_ns);
        self.held.retain(|held| *held != code);
        if pressed {
            self.held.push(code);
            under.window().iter().for_each(|on| self.shell.windows.hold_pane(on));
        }
        // The program under the pointer hears of the button; over a
        // frame, and while the window manager has the pointer, none is.
        self.give_button(time_ns, at, (code, pressed), over.as_ref());
        self.shell.changed.windows = true;
        self.settle();
    }

    /// Tells the program whose surface has the pointer, at `at`, that the
    /// button `code` went down or up. `over` is the window that was uppermost
    /// there.
    fn give_button(
        &mut self,
        time_ns: u64,
        at: Point<f64, Logical>,
        (code, pressed): (u16, bool),
        over: Option<&Window>,
    ) {
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let state = if pressed { ButtonState::Pressed } else { ButtonState::Released };
        let serial = SERIAL_COUNTER.next_serial();
        let event = ButtonEvent { serial, time: ms(time_ns), button: u32::from(code), state };
        self.shell.stamps.pointer([pointer.current_focus().as_ref(), None], time_ns);
        if pressed {
            let on = pointer.current_focus();
            self.pressed_for(on.as_ref(), time_ns);
            on.iter().for_each(|on| self.shell.given_keys.pressed_in(on));
        }
        let focus = pointer.current_focus();
        let sent = presses::Sent::Button { pressed, over, at };
        self.sent_input(focus.as_ref(), serial.into(), sent);
        pointer.button(&mut self.shell, &event);
        pointer.frame(&mut self.shell);
    }

    /// A mouse moved (`dx`, `dy`) counts right and down.
    pub fn moved(&mut self, time_ns: u64, dx: i32, dy: i32) {
        let by: Point<f64, Logical> = self.curve.moved(time_ns, dx, dy).into();
        self.carry(time_ns, by, (f64::from(dx), f64::from(dy)));
    }

    /// The pointer is to go `by` further at `time_ns`, as for a mouse
    /// that counted `counts`: a mouse's motion after the speed's
    /// curve, and what mouse keys move it by (ADR 0893).
    fn carry(&mut self, time_ns: u64, by: Point<f64, Logical>, counts: (f64, f64)) {
        self.points_at_places = false;
        self.hand_did();
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        if self.picturing.marks() {
            return self.put(time_ns, pointer.current_location() + by);
        }
        // The program with the pointer hears the motion as the mouse
        // made it too, if it asked: how far the pointer goes for it,
        // held or not, and the mouse's own counts.
        let own =
            RelativeMotionEvent { delta: by, delta_unaccel: counts.into(), utime: time_ns / 1000 };
        let focus = self.focus();
        let holds = pointer.current_focus().is_some_and(|has| self.shell.answers.holds(&has));
        if !holds {
            pointer.relative_motion(&mut self.shell, focus, &own);
        }
        if matches!(self.shell.held, Some(Held { kind: Kind::Locked { .. }, .. })) {
            // The pointer stays, and that motion is all the program
            // hears.
            if let Some(has) = pointer.current_focus().filter(|_| !holds) {
                self.shell.moved_over(&has);
            }
            pointer.frame(&mut self.shell);
            self.settle();
            return;
        }
        self.steer(time_ns, pointer.current_location() + by);
    }

    /// A device points at a place of the first screen: `x` of the way
    /// from its left edge to its right, `y` of the way down, each from
    /// 0 to 1. An axis that is `None` stays where the pointer is.
    pub fn pointed(&mut self, time_ns: u64, x: Option<f64>, y: Option<f64>) {
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let Some(first) = self.screens.first().map(Rectangle::to_f64) else {
            return;
        };
        self.points_at_places = true;
        self.hand_did();
        let mut at = pointer.current_location();
        if let Some(x) = x {
            at.x = first.loc.x + x.clamp(0.0, 1.0) * (first.size.w - 1.0);
        }
        if let Some(y) = y {
            at.y = first.loc.y + y.clamp(0.0, 1.0) * (first.size.h - 1.0);
        }
        self.steer(time_ns, at);
    }

    /// A device of the person's moves the pointer to `to`, or as near to it
    /// as the surface that holds the pointer lets it go: nowhere, if the
    /// pointer is locked.
    fn steer(&mut self, time_ns: u64, to: Point<f64, Logical>) {
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let nearest = match &self.shell.held {
            _ if self.picturing.marks() => to,
            None => to,
            Some(Held { kind: Kind::Locked { .. }, .. }) => return,
            Some(Held { surface, at, kind: Kind::Confined }) => {
                // The part of the surface that shows, and of that the
                // region its program named.
                let allowed = |place: Point<f64, Logical>| {
                    let on_it = matches!(
                        self.shell.under(place),
                        Under::Surface { surface: under, .. } if under == *surface
                    );
                    on_it && constraints::lets(surface, &pointer, place - *at)
                };
                let size = constraints::size_of(surface).unwrap_or_default();
                let bounds = Rectangle::new(*at, size.to_f64());
                constraints::confined(pointer.current_location(), to, bounds, allowed)
            }
        };
        if nearest == to {
            // The person's own hand brings the pointer there. Where a
            // program's confines do, it is put there.
            let dress = self.shell.windows.dress().clone();
            let at = self.screens.within(to);
            self.shell.changed.windows |= self.shell.cards.point(&dress, at);
        }
        self.put(time_ns, nearest);
        self.corner_hears(time_ns);
    }

    /// Puts the pointer at the place on a screen nearest to `at`, and
    /// tells the window manager, then the program whose surface is
    /// under it.
    fn put(&mut self, time_ns: u64, at: Point<f64, Logical>) {
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let at = self.screens.within(at);
        if self.marking_moves(time_ns, at) {
            return;
        }
        let dress = self.shell.windows.dress().clone();
        self.shell.changed.windows |= self.shell.cards.put_pointer(&dress, at);
        self.manager.motion(&mut self.shell, at);
        self.manager.hint(&self.shell, time_ns);
        self.under = self.under_at(at);
        self.manager.rests(&mut self.shell, &self.under, time_ns);
        let focus = self.focus();
        let serial = SERIAL_COUNTER.next_serial();
        let moved = MotionEvent { location: at, serial, time: ms(time_ns) };
        // A pointer that is held stays with the program that has it;
        // otherwise the one under it hears of the motion.
        let (has, comes) = (pointer.current_focus(), focus.as_ref().map(|(surface, _)| surface));
        let stays = has.as_ref().filter(|has| {
            (pointer.is_grabbed() || comes == Some(*has)) && !self.shell.clipboard.drags()
        });
        self.move_held = stays.is_some_and(|has| self.shell.answers.holds(has));
        if self.move_held {
            pointer.set_location(at);
        } else {
            if let Some(has) = &has {
                self.shell.moved_over(has);
            }
            self.shell.stamps.pointer([has.as_ref(), comes], time_ns);
            pointer.motion(&mut self.shell, focus, &moved);
            pointer.frame(&mut self.shell);
        }
        self.screens.point(at);
        self.settle();
    }

    /// A mouse's wheels turned, in 120ths of a notch: `vertical` away
    /// from the person, `horizontal` to the right.
    pub fn wheel(&mut self, time_ns: u64, vertical: i32, horizontal: i32) {
        self.hand_did();
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let held = self.shell.seat.get_keyboard().map(|keyboard| keyboard.modifier_state());
        // Ctrl held for the wheel is held to zoom, and shows nothing.
        self.ctrl_tap.spoil();
        if held.is_some_and(|held| held.logo) && vertical != 0 {
            // With Super held the wheel is the magnifier's: turned
            // away from the person it enlarges more. Super was not
            // pressed alone, then.
            self.super_alone = false;
            self.enlarge(vertical < 0);
            return self.settle();
        }
        if self.picturing.marks() {
            return;
        }
        // Three rows of text for a notch, where the card has the wheel.
        if self.own_scrolls(f64::from(-vertical) * 3.0 * NOTCH / 120.0) {
            return;
        }
        let mut frame = AxisFrame::new(ms(time_ns)).source(AxisSource::Wheel);
        // The protocol's vertical axis grows towards the person.
        for (axis, turned) in [(Axis::Vertical, -vertical), (Axis::Horizontal, horizontal)] {
            if turned != 0 {
                frame = frame.v120(axis, turned).value(axis, f64::from(turned) * NOTCH / 120.0);
            }
        }
        // A turn of the wheel is a move like any other to a program that
        // stands still, and one that it did not hear has no meaning later.
        if let Some(has) = pointer.current_focus() {
            if self.shell.answers.holds(&has) {
                return self.settle();
            }
            self.shell.moved_over(&has);
        }
        self.shell.stamps.pointer([pointer.current_focus().as_ref(), None], time_ns);
        pointer.axis(&mut self.shell, frame);
        pointer.frame(&mut self.shell);
        self.shell.scrolled_over(pointer.current_focus().as_ref());
        self.settle();
    }

    /// Scrolls the card, the list of AI clients or a bar of tabs by `rows`
    /// of the desktop, if the pointer is on it. Returns whether it is: no program
    /// hears of it then.
    fn own_scrolls(&mut self, rows: f64) -> bool {
        let (dress, at) = (self.shell.windows.dress().clone(), self.shell.pointer_at());
        if !self.shell.cards.scroll(&dress, rows)
            && !self.manager.scroll(&mut self.shell, at, rows)
            && !self.manager.scroll_tabs(&mut self.shell, &self.under, rows)
        {
            return false;
        }
        self.shell.changed.windows = true;
        self.settle();
        true
    }

    /// A touchpad's finger moved the pointer `dx` logical pixels right
    /// and `dy` down, after the touchpad's curve; `raw` is the same
    /// motion before it, in the counts of a mouse.
    pub fn pad_moved(&mut self, time_ns: u64, dx: f64, dy: f64, raw: (f64, f64)) {
        self.carry(time_ns, (dx, dy).into(), raw);
    }

    /// A pointing stick moved (`dx`, `dy`) counts right and down: on
    /// the mouse's curve, at the stick's own speed.
    pub fn stick_moved(&mut self, time_ns: u64, dx: i32, dy: i32) {
        let by: Point<f64, Logical> = self.stick_curve.moved(time_ns, dx, dy).into();
        self.carry(time_ns, by, (f64::from(dx), f64::from(dy)));
    }

    /// A pointing stick scrolled (`dx`, `dy`) counts right and down,
    /// with its middle button held: as far as it would have moved the
    /// pointer.
    pub fn stick_scrolled(&mut self, time_ns: u64, dx: i32, dy: i32) {
        let (dx, dy) = self.stick_curve.moved(time_ns, dx, dy);
        self.scrolled(time_ns, AxisSource::Continuous, dx, dy);
    }

    /// Fingers, or a pointing stick as `source` says, scrolled the view
    /// under the pointer `dx` logical pixels right and `dy` down. No
    /// notches are counted, which would have a program scroll in steps.
    pub fn scrolled(&mut self, time_ns: u64, source: AxisSource, dx: f64, dy: f64) {
        self.hand_did();
        self.ctrl_tap.spoil();
        if self.picturing.marks() || self.own_scrolls(dy) {
            return;
        }
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        let mut frame = AxisFrame::new(ms(time_ns)).source(source);
        for (at, (axis, by)) in
            [(Axis::Horizontal, dx), (Axis::Vertical, dy)].into_iter().enumerate()
        {
            if by != 0.0 {
                frame = frame.value(axis, by);
                self.scrolling[at] = true;
            }
        }
        // A turn of the wheel is a move like any other to a program that
        // stands still, and one that it did not hear has no meaning later.
        if let Some(has) = pointer.current_focus() {
            if self.shell.answers.holds(&has) {
                return self.settle();
            }
            self.shell.moved_over(&has);
        }
        self.shell.stamps.pointer([pointer.current_focus().as_ref(), None], time_ns);
        pointer.axis(&mut self.shell, frame);
        pointer.frame(&mut self.shell);
        self.shell.scrolled_over(pointer.current_focus().as_ref());
        self.settle();
    }

    /// The fingers, or the stick's button, that scrolled let go at
    /// `time_ns`: the program under the pointer hears that each axis
    /// that scrolled stopped, and may go on scrolling by itself.
    /// Returns whether windowd is to go on for it: it scrolled, and
    /// its program bound no `wl_pointer` of version 5 or later, which
    /// alone hears of a stop.
    pub fn scroll_stopped(&mut self, time_ns: u64, source: AxisSource) -> bool {
        let scrolled = std::mem::take(&mut self.scrolling);
        let Some(pointer) = self.shell.seat.get_pointer() else { return false };
        if scrolled == [false; 2] {
            return false;
        }
        let mut frame = AxisFrame::new(ms(time_ns)).source(source);
        for (axis, scrolled) in [Axis::Horizontal, Axis::Vertical].into_iter().zip(scrolled) {
            if scrolled {
                frame = frame.stop(axis);
            }
        }
        pointer.axis(&mut self.shell, frame);
        pointer.frame(&mut self.shell);
        self.settle();
        let client = pointer.current_focus().and_then(|surface| surface.client());
        client.is_some_and(|client| {
            !pointer.client_pointers(&client).any(|bound| bound.version() >= 5)
        })
    }

    /// Two fingers began to pinch at `time_ns`. The window under the
    /// pointer is given the keyboard, as a click would give it, since
    /// only that program hears the keyboard's modifiers; and Ctrl goes
    /// down for it unless it is held, so that each step of the pinch is
    /// Ctrl with the wheel ([`Desktop::zoomed`]).
    pub fn pinch_began(&mut self, time_ns: u64) {
        if self.picturing.marks() {
            return;
        }
        let Some(pointer) = self.shell.seat.get_pointer() else { return };
        if let Under::Surface { window, .. } | Under::Part { window, .. } =
            self.under_at(pointer.current_location())
        {
            self.shell.focus(Some(&window));
        }
        self.ctrl_tap.spoil();
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        if !keyboard.modifier_state().ctrl {
            self.pinch_ctrl = true;
            self.ctrl(time_ns, KeyState::Pressed);
        }
        self.settle();
    }

    /// A pinch went `steps` steps of a tenth of its size further apart,
    /// or closer for fewer than none: each is a notch of the wheel,
    /// away from the person for further apart, with Ctrl held. Once
    /// Ctrl is let go of the pinch zooms no more, as a wheel without it
    /// scrolls.
    pub fn zoomed(&mut self, time_ns: u64, steps: i32) {
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        if keyboard.modifier_state().ctrl {
            self.wheel(time_ns, steps.saturating_mul(120), 0);
        }
    }

    /// The pinch ended at `time_ns`: Ctrl goes up if it went down for
    /// it.
    pub fn pinch_ended(&mut self, time_ns: u64) {
        if std::mem::take(&mut self.pinch_ctrl) {
            self.ctrl(time_ns, KeyState::Released);
            self.settle();
        }
    }

    /// The left Ctrl goes down or up, as `state` says, for the program
    /// that has the keyboard, at `time_ns`; none of windowd's keys is
    /// asked of.
    fn ctrl(&mut self, time_ns: u64, state: KeyState) {
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        self.shell.stamps.keys(keyboard.current_focus().as_ref(), time_ns);
        let (serial, time) = (SERIAL_COUNTER.next_serial(), ms(time_ns));
        let ctrl = (u32::from(KEY_LEFTCTRL) + 8).into();
        keyboard.input(&mut self.shell, ctrl, state, serial, time, |_, _, _| {
            FilterResult::<()>::Forward
        });
    }

    /// `fingers` fingers swiped `toward` a side, and the swipe is at
    /// `phase` (windowd(1)): three sideways go through the windows as
    /// Alt with Tab does, resting holds the choice and lifting takes
    /// it; three up show the list of windows, or bring back what three
    /// down took off the screens to show the desktop; four sideways go
    /// to the desktop on that side.
    ///
    /// While desktopd takes the keys, the panel of the switch is desktopd's
    /// ([`crate::drives::switching`]), and every other swipe is what
    /// [`Desktop::swipe_moved`] and [`Desktop::swipe_ended`] make of it.
    pub fn swiped(&mut self, time_ns: u64, fingers: usize, toward: Toward, phase: Phase) {
        self.ctrl_tap.spoil();
        if self.picturing.marks() {
            return;
        }
        let at = self.shell.pointer_at();
        let sideways = matches!(toward, Toward::Left | Toward::Right);
        // The list of windows takes over where desktopd shows no panel.
        let began = match self.shell.drives.swipe.goes() {
            None | Some(Goes::AsEver) => None,
            Some(&Goes::Windows { began }) => (!self.manager.lists()).then_some(began),
            // The other swipes go by how far the fingers are.
            Some(_) => return,
        };
        match (fingers, phase) {
            (_, phase) if let Some(began) = began => {
                self.swipe_switches((toward, phase), began, time_ns);
            }
            (3, phase) if sideways => {
                let (on, back) = match toward {
                    Toward::Right => (Ask::Next, Ask::Previous),
                    _ => (Ask::Previous, Ask::Next),
                };
                let fingers = Some(HeldBy::Fingers);
                match phase {
                    Phase::Armed | Phase::Step { back: false } => self.ask(on, at, fingers),
                    Phase::Step { back: true } => self.ask(back, at, fingers),
                    Phase::Done => {
                        // A swipe fast enough acts without having shown
                        // the list.
                        if !self.manager.lists() {
                            self.ask(on, at, fingers);
                        }
                        self.manager.let_list_go(&mut self.shell);
                    }
                    Phase::Canceled => self.manager.put_away(&mut self.shell),
                }
            }
            (3, Phase::Done) if toward == Toward::Up => {
                if !self.bring_back() {
                    self.ask(Ask::List, at, None);
                }
            }
            (3, Phase::Done) if self.manager.lists() => self.ask(Ask::List, at, None),
            (3, Phase::Done) => self.show_desktop(),
            (4, Phase::Done) if sideways => {
                let back = toward == Toward::Right;
                self.ask(Ask::DeskStep { back, along: false }, at, None);
            }
            _ => return,
        }
        self.manager.hint(&self.shell, time_ns);
        self.shell.changed.windows = true;
        self.settle();
    }

    /// Takes every window that shows off the screens, to bring back
    /// ([`Desktop::bring_back`]). Where none shows, the desktop shows
    /// already, and what is to be brought back stays so.
    fn show_desktop(&mut self) {
        let windows = &self.shell.windows;
        let showing = windows.listed().into_iter().map(|framed| framed.window.clone());
        let showing: Vec<Window> = showing.filter(|window| windows.showing(window)).collect();
        if showing.is_empty() {
            return;
        }
        self.manager.put_away_offer(&mut self.shell);
        for window in &showing {
            self.shell.minimize(window);
        }
        self.put_back = showing;
    }

    /// Brings back the windows that showing the desktop took off the
    /// screens and that are off them still, the one used last in front
    /// with the keyboard. Returns whether there was one on a desktop that
    /// shows.
    fn bring_back(&mut self) -> bool {
        let back = self.to_bring_back();
        self.put_back.clear();
        for window in back.iter().rev() {
            self.shell.windows.unminimize(window);
        }
        let Some(last) = back.first() else { return false };
        self.shell.focus(Some(last));
        true
    }

    /// Those of them that are on a desktop that shows, the one used last
    /// first.
    fn to_bring_back(&self) -> Vec<Window> {
        let listed = self.shell.windows.listed();
        let off = |window: &&Window| {
            listed.iter().any(|framed| framed.window == **window && framed.minimized())
        };
        self.put_back.iter().filter(off).cloned().collect()
    }

    /// Notes when a key or a button went down, until it goes up.
    fn went(&mut self, time_ns: u64, code: u16, pressed: bool) {
        self.down.retain(|(down, _)| *down != code);
        if pressed {
            self.down.push((code, time_ns));
            self.shell.clipboard.inputs.went_down(monotonic_ns());
        }
        if BUTTONS.contains(&code) {
            self.hand_did();
        }
        self.hand_holds();
    }

    /// The person moved the pointer, turned a wheel or used a button.
    fn hand_did(&mut self) {
        self.shell.clipboard.inputs.hand.last = Some(monotonic_ns());
    }

    /// Notes whether a button of a pointer is down.
    fn hand_holds(&mut self) {
        let holds = self.down.iter().any(|(code, _)| BUTTONS.contains(code));
        self.shell.clipboard.inputs.hand.holds = holds;
    }

    /// Every key and button that went down by `time_ns` counts as let
    /// go: the desktop went to the back then, or a device's events were
    /// lost.
    ///
    /// Each device says by itself that the desktop went to the back, and
    /// one may be read only after another has said that it is in front
    /// again and which keys went down since. Those stay down.
    pub fn let_go(&mut self, time_ns: u64) {
        let time = ms(time_ns);
        self.drop_marking();
        self.down.retain(|(_, since)| *since > time_ns);
        self.hand_holds();
        let since: Vec<u16> = self.down.iter().map(|(code, _)| *code).collect();
        if let Some(keyboard) = self.shell.seat.get_keyboard() {
            self.shell.stamps.keys(keyboard.current_focus().as_ref(), time_ns);
            let mut before = keyboard.pressed_keys();
            before.retain(|key| !since.iter().any(|code| *key == (u32::from(*code) + 8).into()));
            for held in before {
                let (serial, up) = (SERIAL_COUNTER.next_serial(), KeyState::Released);
                let shell = &mut self.shell;
                keyboard
                    .input(shell, held, up, serial, time, |_, _, _| FilterResult::<()>::Forward);
            }
        }
        let keyboard = self.shell.seat.get_keyboard();
        let held = keyboard.map_or_default(|keyboard| keyboard.modifier_state());
        self.drives_let_go(&held, time_ns);
        self.kept.retain(|code| since.contains(code));
        self.on_banner.retain(|code| since.contains(code));
        self.manager.buttons_let_go(&mut self.shell, |code| since.contains(&code));
        if since.is_empty() {
            self.shell.cards.let_go();
            (self.pinch_ctrl, self.scrolling) = (false, [false; 2]);
            // Nothing waits for slow keys or is held by sticky keys, and
            // mouse keys hold no key; the button they held goes up with
            // the others.
            self.aids.let_go();
            self.ctrl_tap.let_go();
            self.pad.clear();
            if let Some(mouse) = &mut self.mouse {
                mouse.end();
            }
        }
        if let Some(pointer) = self.shell.seat.get_pointer() {
            self.shell.stamps.pointer([pointer.current_focus().as_ref(), None], time_ns);
            for button in self.held.extract_if(.., |button| !since.contains(button)) {
                let (serial, state) = (SERIAL_COUNTER.next_serial(), ButtonState::Released);
                let button = u32::from(button);
                pointer.button(&mut self.shell, &ButtonEvent { serial, time, button, state });
            }
            pointer.frame(&mut self.shell);
        }
        self.settle();
    }

    /// The time `at` on the monotonic clock ([`Desktop::at`]).
    fn ns_of(&self, at: Instant) -> u64 {
        let since = at.saturating_duration_since(self.began);
        u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
    }

    /// Moves the pointer as far as it went by itself by `now_ns`,
    /// while a direction key of mouse keys is held and a step is due
    /// (ADR 0893): slowly while Shift is held.
    fn mouse_keys_step(&mut self, now_ns: u64) {
        let Some(mouse) = self.mouse.as_mut() else { return };
        if mouse.due().is_none_or(|due| due > now_ns) {
            return;
        }
        let keyboard = self.shell.seat.get_keyboard();
        let fine = keyboard.is_some_and(|keyboard| keyboard.modifier_state().shift);
        let (x, y) = mouse.moved(now_ns, fine);
        if (x, y) != (0.0, 0.0) {
            self.carry(now_ns, (x, y).into(), (x, y));
        }
    }

    /// When the next frame is to be drawn, of a button's fade too, the
    /// pointer has rested long enough on a button for what that shows, or in
    /// the corner of a screen for what that does, the
    /// windows have stayed long enough for their places to be written, the
    /// windows that were open under the window server before are awaited no
    /// more, a notification's time is over, or the list of windows has
    /// rested on a window long enough to hint it, or the hours of the screen
    /// tint begin or end, or something of a card is due, or the mark of an
    /// AI client goes, or a key that desktopd did not read is windowd's to
    /// do, or windows that it has elsewhere are to be in their places since
    /// it hangs, or something is due of what the hands drive, or the
    /// notifications and the mark are, on the monotonic clock, if any is due.
    pub fn due(&mut self, now_ns: u64) -> Option<u64> {
        let due = [
            self.screens.due(now_ns),
            self.manager.due(),
            self.corner.due(),
            self.shell.answers.due(now_ns),
            self.shell.cards.due(now_ns),
            self.trial_due(),
            self.shell.consents.acting.due(),
            self.shell.places.due(now_ns),
            self.shell.places.awaited_until(),
            self.banners.due(),
            self.level.as_ref().map(OnScreen::until),
            self.shell.numbers.due(now_ns),
            self.turn_due(now_ns),
            self.drag_edge_due(now_ns),
            self.aids.deadline().map(|at| self.ns_of(at)),
            self.mouse.as_ref().and_then(MouseKeys::due),
            self.tint_due,
            self.panels_due(),
            self.views_due(),
            self.drives_due(),
            self.shell.desktopd.key_due(),
            self.area_due(),
            self.picturing.due(),
            self.shell.captures.due(self.shell.pointer_at()),
            self.shell.terminals.due(now_ns),
        ];
        due.into_iter().flatten().min()
    }

    /// Draws the frames that are due at `now_ns`, after what a pointer
    /// that has rested until then shows and without the notifications
    /// whose time is over then, and writes the windows' places if they
    /// have stayed long enough.
    ///
    /// A frame that cannot be drawn because a program's pixels cannot
    /// be read, as when the program cut their file short, is drawn anew
    /// once that program is let go, which Smithay has seen to by then.
    ///
    /// # Errors
    ///
    /// What the layer's requests fail with, and what the renderer does
    /// [`SPOILED_MOST`] frames in a row.
    pub fn draw(&mut self, now_ns: u64) -> Result<(), Failed> {
        // The keys that have been held for slow keys' delay count now.
        for (code, pressed) in self.aids.waited(self.at(now_ns)) {
            self.of_a_device(now_ns, code, pressed);
        }
        self.mouse_keys_step(now_ns);
        self.desktop_step(now_ns);
        if self.count_trial(now_ns) {
            self.settle();
        }
        self.picture_step(now_ns);
        let quick_ns = self.manager.double_click_ns;
        self.shell.acts.look(&self.shell.windows, monotonic_ns(), quick_ns);
        if self.tint_due.is_some_and(|due| due <= now_ns) {
            self.color();
        }
        if core::mem::take(&mut self.rescaled) {
            self.arrange()?;
            self.settle();
        }
        if self.shell.answers.tick(now_ns) | self.manager.rested(&mut self.shell, now_ns) {
            self.settle();
        }
        if self.shell.terminals_tick(now_ns)
            | self.manager.hint(&self.shell, now_ns)
            | self.corner_step(now_ns)
        {
            self.settle();
        }
        let edging = self.drag_edge_step(now_ns);
        // A fade is stepped by the frames that are drawn: while one
        // goes on each screen is due its next frame, and once it is
        // over nothing is due for it (a desktop at rest draws nothing).
        let fades =
            self.shell.windows.fade(now_ns) | self.panels_step(now_ns) | self.views_step(now_ns);
        let dress = self.shell.windows.dress().clone();
        if self.banners.passed(&dress, now_ns) {
            self.shell.changed.windows = true;
            self.settle();
        }
        let (card, mark) = (self.shell.cards.due(now_ns), self.shell.consents.acting.due());
        if card.into_iter().chain(mark).any(|due| due <= now_ns) {
            self.settle();
        }
        if self.level.as_ref().is_some_and(|level| level.until() <= now_ns) {
            self.level = None;
            self.shell.changed.windows = true;
        }
        self.numbers_step(now_ns);
        self.shell.places.tick(now_ns);
        if self.shell.places.due(now_ns).is_some_and(|due| due <= now_ns) {
            self.write_places();
        }
        let Some(pointer) = self.shell.seat.get_pointer() else { return Ok(()) };
        // A shape that turns is another picture each step of its
        // turn, which only the pointer's plane is drawn for.
        let turn = self.shown().shape().map_or(0, |shape| self.pictures.turn(shape, now_ns));
        if turn != self.turn {
            self.turn = turn;
            self.pointer_picture += 1;
            self.screens.stale();
        }
        self.raise_lit();
        // The frames of glass are drawn over what lies beneath them
        // now, before any screen is drawn that shows them (ADR 0879).
        let drew = self.screens.due(now_ns).is_some_and(|due| due <= now_ns);
        let glazed = if self.screens.due(now_ns).is_some_and(|due| due <= now_ns) {
            let Desktopd { surfaces: panels, wallpapers, .. } = &self.shell.desktopd;
            let behind = Behind { panels, wallpapers, leaves: None };
            self.shell.windows.glaze(&mut self.renderer, self.manager.preview(), behind)
        } else {
            Ok(false)
        };
        let offered = self.manager.picture_places();
        let live = self.live();
        let copied = self.renew_copies(&offered, live.as_ref(), now_ns);
        // The rings are drawn for this frame before what it is drawn from
        // is gathered.
        let locating = self.locate_step(now_ns, pointer.current_location());
        let pointing = Pointing {
            at: pointer.current_location(),
            shown: shown(self.own, &self.shell),
            picture: self.pointer_picture,
            turn,
            own: &self.pictures,
        };
        let marked = self.shell.reader.mark(&self.shell.windows, &self.shell.desktopd.surfaces);
        let marked = marked.filter(|_| self.marks);
        let elsewhere: Vec<_> = self.shell.cards.over_elsewhere().collect();
        let overs = self.manager.overs();
        let scene = Scene {
            windows: &self.shell.windows,
            panels: &self.shell.desktopd.surfaces,
            wallpapers: &self.shell.desktopd.wallpapers,
            card: self.shell.cards.over(),
            card_elsewhere: &elsewhere,
            acting: &self.status,
            signs: &self.signs,
            over: &overs,
            over_is: self.manager.overs_are(),
            over_on: self.manager.overs_on(),
            offered: &offered,
            live: live.as_ref(),
            help: self.help.as_ref().map(Help::over),
            preview: self.manager.preview(),
            banners: &self.banners,
            dragged: self.shell.dragged(),
            level: self.level.as_ref().map(OnScreen::over),
            numbers: &self.shell.numbers,
            mark: marked.map(|(area, of)| Mark { area, of, parts: &self.mark }),
            locator: self.locator.as_ref().filter(|_| locating).map(Locator::over),
            drag_edge: self.drag_edge.over(),
            leaves: None,
            picturing: self.picturing.stage.as_ref(),
        };
        let glazed = glazed.and_then(|_| {
            // As the windows' frames of glass are, and after them: a panel
            // may lie over one.
            let due = self.screens.due(now_ns).is_some_and(|due| due <= now_ns);
            if due { scene.glaze_panels(&mut self.renderer) } else { Ok(()) }
        });
        let drawn = copied.and(glazed.map_err(Failed::from)).and_then(|()| {
            self.screens.draw(&mut self.renderer, &self.shell, &scene, &pointing, now_ns)
        });
        let drawn = drawn.and_then(|()| self.freshen_copies(now_ns));
        let card = self.shell.cards.area();
        let card_drawn = card.is_some_and(|area| {
            self.screens.is_drawn((area.loc + area.size.downscale(2).to_point()).to_f64())
        });
        if fades || locating || edging {
            self.screens.stale();
        }
        self.capture_step(now_ns, drew);
        match drawn {
            Err(Failed::Renderer(_)) if self.spoiled < SPOILED_MOST => {
                self.spoiled += 1;
                self.settle();
                Ok(())
            }
            drawn => {
                self.spoiled = 0;
                if drawn.is_ok() && card_drawn {
                    self.shell.cards.drawn(now_ns);
                }
                if drawn.is_ok() {
                    // A window can have its middle off the screens.
                    let is_drawn = |at| self.screens.is_drawn(self.screens.within(at));
                    self.shell.windows.panes_drawn(now_ns, is_drawn);
                }
                drawn
            }
        }
    }

    /// The lock lights the keyboards are to show, as INPUT_LIGHTS takes
    /// them, if they changed since this was last asked.
    pub fn lights(&mut self) -> Option<u32> {
        self.shell.lights.take().map(keys::light_bits)
    }

    /// The picture of a program's buffer the screen at place `at`
    /// shows, if it shows one, and how many buffers it keeps from
    /// their programs.
    #[cfg(test)]
    pub fn straight(&self, at: usize) -> (Option<u32>, usize) {
        self.screens.straight(at)
    }

    /// The frame of windowd's own the screen at place `at` last showed:
    /// its width, and its pixels as FORMAT_XRGB8888 rows with nothing
    /// between them.
    #[cfg(test)]
    pub fn shows(&mut self, at: usize) -> (u32, Vec<u8>) {
        use smithay::backend::allocator::Fourcc;
        use smithay::backend::renderer::ExportMem;
        let ((width, height), pixels) = self.screens.pixels(at);
        let target = self.renderer.bind(pixels).unwrap();
        let all = Rectangle::from_size((width as i32, height as i32).into());
        let copy = self.renderer.copy_framebuffer(&target, all, Fourcc::Xrgb8888).unwrap();
        (width, self.renderer.map_texture(&copy).unwrap().to_vec())
    }

    /// The pointer's picture the screen at place `at` last showed: its
    /// side, and its pixels as FORMAT_ARGB8888 rows with nothing
    /// between them.
    #[cfg(test)]
    pub fn points_with(&mut self, at: usize) -> (u32, Vec<u8>) {
        use smithay::backend::allocator::Fourcc;
        use smithay::backend::renderer::ExportMem;
        let (side, pixels) = self.screens.pointer_pixels(at).unwrap();
        let target = self.renderer.bind(pixels).unwrap();
        let all = Rectangle::from_size((side as i32, side as i32).into());
        let copy = self.renderer.copy_framebuffer(&target, all, Fourcc::Argb8888).unwrap();
        (side, self.renderer.map_texture(&copy).unwrap().to_vec())
    }

    /// What chords asked of windowd since this was last asked, in
    /// their order.
    pub fn asked(&mut self) -> Vec<Chord> {
        std::mem::take(&mut self.asked)
    }
}
