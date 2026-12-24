// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboards and pointers of the sign-in and lock screens, and what
//! they say.
//!
//! sessiond reads the devices as windowd does (inputd(8), ADR 0707): it
//! asks inputd with a copy of its own holder of the screens and is
//! handed a description of each device's file, tied to that holder. The
//! kernel gives it events only while sessiond's screens are in front
//! (radix-input(2)). When inputd goes, the files it handed out are heard
//! on and the inputd that is there is asked again, a second after the
//! connection went and then ever more slowly ([`Retry`]).
//!
//! What the devices say comes out as [`Heard`]: keys as the keyboard's
//! layout reads them, the few chords sessiond has, the brightness and
//! sleep keys, the pointer's place and the lid. inputd hands sessiond each switch
//! device untied, so the lid is heard whoever is in front (ADR 1134);
//! its state is read when it is handed over and again when its reports
//! resume after a pause or a loss, and a change missed meanwhile, as
//! while inputd started again, is told then. Nothing here talks to a program, so unlike windowd's, a key
//! that is held repeats in what is heard: the kernel's repeats of
//! characters, Backspace and the arrows are passed on. The reading of
//! keys ([`Keys`]), of the pointer ([`Pointer`]) and of a device's
//! events ([`Hearing`]) is pure and tested on the host.

use std::fs::File;
use std::io::ErrorKind::{Interrupted, WouldBlock};
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use ::display::loan::reader::{Named, Typed};
use ::display::screen_link::Step;
use aids::{Modifier, Sticky};
use input::abi::{
    ABS_X, ABS_Y, BTN_LEFT, EV_ABS, EV_KEY, EV_REL, EV_SW, EV_SYN, InputEvent, KEY_BACKSPACE,
    KEY_CAPSLOCK, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_F1, KEY_F12, KEY_KPENTER, KEY_LEFT,
    KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHT, KEY_RIGHTALT, KEY_RIGHTCTRL,
    KEY_RIGHTMETA, KEY_RIGHTSHIFT, KEY_S, KEY_SLEEP, KEY_TAB, KEY_UP, REL_X, REL_Y, REPEATED,
    SW_LID, SYN_DROPPED, SYN_PAUSED, SYN_REPORT, SYN_RESUMED,
};
use input::service::{DEVICE, GONE, Inbox, REFUSED, REFUSED_FULL, Record, SOCKET};
use input::{Control, Device, kind};
use keymap::{Dead, Keymap, Sym};
use radix_abi::capability::Rights;
use screen_loan::Retry;
use sysapi::{fd, kernel, net};

use crate::ui::Press;

/// How many events of a device are read at once.
const EVENTS: usize = 64;

/// How many devices are kept at most. Each takes a place of the list
/// sessiond waits on.
const DEVICES_MAX: usize = 64;

/// The codes of a pointer's buttons: BTN_LEFT and the fifteen after it,
/// as Linux numbers them. The keys of keyboards are below and above.
const BUTTONS: std::ops::Range<u16> = BTN_LEFT..BTN_LEFT + 16;

/// The codes that are no key of a keyboard but a button of some device
/// (BTN_MISC up to KEY_OK).
const NOT_KEYS: std::ops::Range<u16> = 0x100..0x160;

/// The consoles Ctrl+Alt+F1 to F6 show; the keys after are the
/// desktop's, not sessiond's.
const CONSOLES: u16 = 6;

/// One thing the devices said, as sessiond's screens take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A key, as the layout reads it.
    Press(Press),
    /// The console of this number is to show (Ctrl+Alt+F1 to F6).
    Console(u32),
    /// The screen reader is to go on, or off if it is on (Super+Ctrl+S).
    Reader,
    /// Caps Lock changed: it is on for `true`.
    CapsLock(bool),
    /// A brightness key went down, or repeats.
    Brightness(Step),
    /// The sleep key went down.
    Sleep,
    /// The lid closed, for `true`, or opened. The kernel tells only a
    /// change.
    Lid(bool),
    /// The pointer is now here, in the area [`Input::set_area`] gave.
    Pointer {
        /// From the left edge.
        x: i32,
        /// From the top edge.
        y: i32,
    },
    /// The primary button went down at the pointer's place.
    Click {
        /// From the left edge.
        x: i32,
        /// From the top edge.
        y: i32,
    },
    /// Some other input: a key let go, another button, a wheel. It is
    /// told so that idle time and a screen that is off see the person.
    Woke,
}

/// A key's change, as a device's value says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Down,
    Up,
    /// Still held, and the kernel repeats it.
    Repeat,
}

impl Edge {
    fn of(value: i32) -> Edge {
        match value {
            0 => Edge::Up,
            value if value == i32::from(REPEATED) => Edge::Repeat,
            _ => Edge::Down,
        }
    }
}

/// The modifiers in effect for one key.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    shift: bool,
    ctrl: bool,
    /// Alt, which is not AltGr.
    alt: bool,
    altgr: bool,
    logo: bool,
}

/// Keys, from codes and modifiers to what sessiond hears.
#[derive(Debug)]
pub struct Keys {
    layout: Keymap,
    /// The modifier keys the person holds down, and when each went down.
    down: Vec<(u16, u64)>,
    caps: bool,
    /// An accent typed that waits for the letter it goes on.
    dead: Option<Dead>,
    sticky: Sticky,
}

impl Keys {
    /// Keys read by `layout`, with sticky keys off.
    pub fn new(layout: Keymap) -> Keys {
        Keys { layout, down: Vec::new(), caps: false, dead: None, sticky: Sticky::new(true) }
    }

    /// Turns sticky keys on or off: what they hold lets go.
    pub fn set_sticky(&mut self, on: bool) {
        self.sticky.set(on);
    }

    /// Every key that went down by `time_ns` counts as let go: the
    /// screens went to the back then, or events were lost, and nothing says
    /// which keys went up. A key that went down since stays down: each
    /// device says by itself that the screens went to the back, and one may
    /// be read only after another's keys.
    pub fn let_go(&mut self, time_ns: u64) {
        self.down.retain(|(_, since)| *since > time_ns);
        if self.down.is_empty() {
            self.dead = None;
            self.sticky.let_go();
        }
    }

    /// Whether the person holds the modifier key `code` down.
    fn is_down(&self, code: u16) -> bool {
        self.down.iter().any(|(down, _)| *down == code)
    }

    /// The modifiers in effect now: those held down, and those sticky
    /// keys hold.
    fn held(&self) -> Held {
        let down = |codes: &[u16]| codes.iter().any(|&code| self.is_down(code));
        let sticks = |modifier| self.sticky.holds(modifier);
        let right_alt = self.is_down(KEY_RIGHTALT);
        Held {
            shift: down(&[KEY_LEFTSHIFT, KEY_RIGHTSHIFT]) || sticks(Modifier::Shift),
            ctrl: down(&[KEY_LEFTCTRL, KEY_RIGHTCTRL]) || sticks(Modifier::Ctrl),
            alt: self.is_down(KEY_LEFTALT)
                || (right_alt && !self.layout.altgr)
                || sticks(Modifier::Alt),
            altgr: right_alt && self.layout.altgr,
            logo: down(&[KEY_LEFTMETA, KEY_RIGHTMETA]) || sticks(Modifier::Super),
        }
    }

    /// The key of Linux code `code` changed at `time_ns` as `edge` says:
    /// what it came to is added to `out`.
    fn key(&mut self, time_ns: u64, code: u16, edge: Edge, out: &mut Vec<Heard>) {
        // Whatever is held: a brightness key is no chord and types
        // nothing, so it leaves sticky keys alone.
        if let Some(step) = Step::of_key(code) {
            out.push(if edge == Edge::Up { Heard::Woke } else { Heard::Brightness(step) });
            return;
        }
        if code == KEY_SLEEP {
            // Held down it asks once.
            out.push(if edge == Edge::Down { Heard::Sleep } else { Heard::Woke });
            return;
        }
        if code == KEY_CAPSLOCK {
            match edge {
                Edge::Down => {
                    self.caps = !self.caps;
                    out.push(Heard::CapsLock(self.caps));
                }
                Edge::Up => out.push(Heard::Woke),
                Edge::Repeat => {}
            }
            return;
        }
        if Modifier::of(code).is_some() {
            self.modifier(time_ns, code, edge, out);
            return;
        }
        match edge {
            Edge::Up => out.push(Heard::Woke),
            Edge::Down | Edge::Repeat => self.pressed(code, edge == Edge::Repeat, out),
        }
    }

    /// A modifier key changed. Its press and release are no key to the
    /// screens, only a sign of the person; sticky keys hear them.
    fn modifier(&mut self, time_ns: u64, code: u16, edge: Edge, out: &mut Vec<Heard>) {
        match edge {
            Edge::Down => {
                if !self.is_down(code) {
                    self.down.push((code, time_ns));
                }
                self.sticky.pressed(code);
            }
            Edge::Up => {
                self.down.retain(|(down, _)| *down != code);
                // Whether it turned sticky keys on or off or holds
                // shows in the keys that follow.
                self.sticky.released(code);
            }
            Edge::Repeat => return,
        }
        out.push(Heard::Woke);
    }

    /// A key that is no modifier went down, or repeats for `repeat`.
    fn pressed(&mut self, code: u16, repeat: bool, out: &mut Vec<Heard>) {
        let held = self.held();
        if !repeat {
            self.sticky.pressed(code);
            self.sticky.used();
        }
        let heard = chord(held, code).or_else(|| self.typed(held, code, repeat));
        match (heard, repeat) {
            (Some(heard), _) => out.push(heard),
            // A key that does nothing repeats nothing.
            (None, true) => {}
            (None, false) => out.push(Heard::Woke),
        }
    }

    /// What the key `code` types or does while `held` is in effect, if
    /// it is no chord. A key that does not repeat (`repeat`) says
    /// nothing then.
    fn typed(&mut self, held: Held, code: u16, repeat: bool) -> Option<Heard> {
        if held.ctrl || held.alt || held.logo {
            self.dead = None;
            return None;
        }
        let repeats = |press| Some(Heard::Press(press));
        let once = |press| if repeat { None } else { repeats(press) };
        let heard = match code {
            KEY_ENTER | KEY_KPENTER => once(Press::Enter),
            KEY_ESC => once(Press::Escape),
            KEY_TAB => once(if held.shift { Press::BackTab } else { Press::Tab }),
            KEY_LEFT => repeats(Press::Left),
            KEY_RIGHT => repeats(Press::Right),
            KEY_UP => repeats(Press::Up),
            KEY_DOWN => repeats(Press::Down),
            KEY_BACKSPACE => repeats(Press::Backspace),
            _ => return self.character(held, code),
        };
        self.dead = None;
        heard
    }

    /// The character the key `code` types, with an accent that waited
    /// for it put on. A dead key types nothing yet.
    fn character(&mut self, held: Held, code: u16) -> Option<Heard> {
        match self.layout.sym(code, held.shift, held.altgr, self.caps) {
            Sym::Char(typed) => {
                let typed = match self.dead.take() {
                    Some(accent) if typed == ' ' => accent.spacing(),
                    Some(accent) => keymap::compose(accent, typed).unwrap_or(typed),
                    None => typed,
                };
                Some(Heard::Press(Press::Char(typed)))
            }
            Sym::Dead(accent) => {
                self.dead = Some(accent);
                None
            }
            Sym::None => None,
        }
    }
}

/// The key of sessiond's screens that a braille display's key `typed` is,
/// if it is one of theirs. A character with Ctrl or Alt is none.
pub fn of_braille(typed: Typed) -> Option<Press> {
    Some(match typed.key {
        Named::Character(c) if !typed.ctrl && !typed.alt => Press::Char(c),
        Named::Enter => Press::Enter,
        Named::Tab if typed.shift => Press::BackTab,
        Named::Tab => Press::Tab,
        Named::Backspace => Press::Backspace,
        Named::Escape => Press::Escape,
        Named::Left => Press::Left,
        Named::Right => Press::Right,
        Named::Up => Press::Up,
        Named::Down => Press::Down,
        _ => return None,
    })
}

/// What the key `code` asks of sessiond while `held` is in effect, if
/// it is a chord: a console or the screen reader.
fn chord(held: Held, code: u16) -> Option<Heard> {
    let alt = held.alt || held.altgr;
    if held.ctrl && alt && !held.shift && !held.logo && (KEY_F1..=KEY_F12).contains(&code) {
        let number = code - KEY_F1 + 1;
        return (number <= CONSOLES).then_some(Heard::Console(u32::from(number)));
    }
    let reader = held.logo && held.ctrl && !alt && !held.shift;
    (reader && code == KEY_S).then_some(Heard::Reader)
}

/// The pointer: where it is in the area of the screens side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointer {
    width: i32,
    height: i32,
    x: i32,
    y: i32,
}

impl Pointer {
    /// The area is `width` by `height`: the pointer is put in the middle
    /// the first time, and kept inside after.
    fn set_area(&mut self, width: i32, height: i32) {
        let first = self.width <= 0 || self.height <= 0;
        (self.width, self.height) = (width.max(0), height.max(0));
        (self.x, self.y) = if first { (width / 2, height / 2) } else { (self.x, self.y) };
        self.keep_inside();
    }

    /// Puts the place back inside the area, whose last point is one
    /// less than its size.
    fn keep_inside(&mut self) {
        self.x = self.x.clamp(0, (self.width - 1).max(0));
        self.y = self.y.clamp(0, (self.height - 1).max(0));
    }

    /// A device that counts moved by `dx` and `dy`, one count a pixel.
    fn moved(&mut self, dx: i32, dy: i32) {
        self.x = self.x.saturating_add(dx);
        self.y = self.y.saturating_add(dy);
        self.keep_inside();
    }

    /// A device points at `x` and `y`, each how far along its axis from
    /// 0 to 1, if it said. An axis it did not say stays.
    #[allow(clippy::cast_possible_truncation)] // the fraction is kept in 0..=1 of an i32 size
    fn points(&mut self, x: Option<f64>, y: Option<f64>) {
        let scaled = |along: f64, size: i32| (along.clamp(0.0, 1.0) * f64::from(size - 1)).round();
        if let Some(along) = x {
            self.x = scaled(along, self.width) as i32;
        }
        if let Some(along) = y {
            self.y = scaled(along, self.height) as i32;
        }
        self.keep_inside();
    }
}

/// How far along an axis `value` is, for an axis that says from its
/// least to its most: 0 at the least, 1 at the most.
fn along(span: Option<(i32, i32)>, value: Option<i32>) -> Option<f64> {
    let (least, most) = span?;
    let width = f64::from(most) - f64::from(least);
    (width > 0.0).then_some((f64::from(value?) - f64::from(least)) / width)
}

/// What a device said of the pointer in the report it is in the middle
/// of.
#[derive(Clone, Copy, Debug, Default)]
struct Motion {
    dx: i32,
    dy: i32,
    x: Option<i32>,
    y: Option<i32>,
}

impl Motion {
    /// The report is over, or a button needs the pointer's place: the
    /// motion is put on `pointer`, and told in `out` if it moved. `spans`
    /// are the device's axes, as [`Handed`] has them.
    fn flush(
        &mut self,
        pointer: &mut Pointer,
        spans: &[Option<(i32, i32)>; 2],
        out: &mut Vec<Heard>,
    ) {
        let motion = std::mem::take(self);
        let before = *pointer;
        pointer.moved(motion.dx, motion.dy);
        pointer.points(along(spans[0], motion.x), along(spans[1], motion.y));
        if *pointer != before || motion.dx != 0 || motion.dy != 0 {
            out.push(Heard::Pointer { x: pointer.x, y: pointer.y });
        }
    }
}

/// What the devices have said, put together: the keys and the pointer.
#[derive(Debug)]
struct Hearing {
    keys: Keys,
    pointer: Pointer,
}

impl Hearing {
    /// Takes `event`, the next of a device's file whose report so far is
    /// `motion`: what it came to is added to `out`.
    fn event(
        &mut self,
        event: &InputEvent,
        motion: &mut Motion,
        spans: &[Option<(i32, i32)>; 2],
        out: &mut Vec<Heard>,
    ) {
        match (event.kind, event.code) {
            (EV_SYN, SYN_REPORT) => motion.flush(&mut self.pointer, spans, out),
            (EV_SYN, SYN_PAUSED | SYN_DROPPED) => {
                *motion = Motion::default();
                self.keys.let_go(event.time_ns);
            }
            (EV_SYN, SYN_RESUMED) => *motion = Motion::default(),
            (EV_SYN, _) => {}
            (EV_KEY, code) if BUTTONS.contains(&code) => {
                motion.flush(&mut self.pointer, spans, out);
                let pressed = Edge::of(event.value) == Edge::Down;
                out.push(if code == BTN_LEFT && pressed {
                    Heard::Click { x: self.pointer.x, y: self.pointer.y }
                } else {
                    Heard::Woke
                });
            }
            (EV_KEY, code) if !NOT_KEYS.contains(&code) => {
                self.keys.key(event.time_ns, code, Edge::of(event.value), out);
            }
            (EV_REL, REL_X) => motion.dx = motion.dx.saturating_add(event.value),
            (EV_REL, REL_Y) => motion.dy = motion.dy.saturating_add(event.value),
            (EV_ABS, ABS_X) => motion.x = Some(event.value),
            (EV_ABS, ABS_Y) => motion.y = Some(event.value),
            (EV_SW, SW_LID) => out.push(Heard::Lid(event.value != 0)),
            // Another switch, as a tablet's mode, is no sign of the
            // person.
            (EV_SW, _) => {}
            // A wheel, a touch and what a later kernel adds are a sign
            // of the person.
            _ => out.push(Heard::Woke),
        }
    }
}

/// A file of the kernel's, asked its input requests.
#[derive(Debug)]
struct Reached<F>(F);

impl<F: AsFd> Control for Reached<F> {
    fn control(&self, request: u32, argument: u64, buffer: &mut [u8]) -> io::Result<u64> {
        kernel::control(&self.0, request, argument, buffer).map_err(kernel::io_error)
    }
}

/// The kernel's time of the last input (INPUT_LAST), in nanoseconds on
/// the monotonic clock of [`sysapi::time::monotonic_ns`]: 0 if none has
/// come since boot. `control` is a description of
/// _/devices/input/control_.
///
/// # Errors
///
/// The request's failure.
pub fn last_input(control: BorrowedFd<'_>) -> io::Result<u64> {
    input::last_input(&Reached(control))
}

/// One device inputd handed out.
#[derive(Debug)]
struct Handed {
    /// inputd's number for it.
    number: u32,
    device: Device<Reached<File>>,
    /// What its file said of the pointer in the report it is in the
    /// middle of.
    motion: Motion,
    /// The least and the most each of its axes says, if it points at
    /// places.
    spans: [Option<(i32, i32)>; 2],
    /// Whether an inputd that is gone handed it out. It is heard until
    /// the inputd asked in its place first speaks.
    before: bool,
    /// Whether its lid is closed, if it is a lid.
    lid: Option<bool>,
}

impl Handed {
    fn of(record: Record, file: OwnedFd) -> io::Result<Handed> {
        fd::set_nonblocking(&file, true)?;
        let device = Device::new(Reached(File::from(file)));
        // A device with no such axis, as a mouse, has no span.
        let span = |code| device.axis(code).ok().map(|axis| (axis.min, axis.max));
        let spans = [span(ABS_X), span(ABS_Y)];
        let is_lid = device.bits(EV_SW).is_ok_and(|bits| kind::has(&bits, SW_LID));
        let lid = is_lid.then(|| lid_closed(&device));
        Ok(Handed {
            number: record.number,
            device,
            motion: Motion::default(),
            spans,
            before: false,
            lid,
        })
    }
}

/// Whether the lid `device` is closed, as the kernel has its switch now
/// (INPUT_STATE). A lid whose state cannot be read is taken to be open,
/// as the kernel takes one whose firmware does not say.
fn lid_closed<C: Control>(device: &Device<C>) -> bool {
    device.state(EV_SW).is_ok_and(|state| kind::has(&state, SW_LID))
}

/// What a lid handed over as `closed` says, when it was `known` before:
/// a move made while no inputd handed it out. The first lid handed over
/// since sessiond started says nothing, whatever its state: a machine may
/// start with its lid closed and another screen on.
fn moved(known: Option<bool>, closed: bool) -> Option<Heard> {
    known.filter(|&known| known != closed).map(|_| Heard::Lid(closed))
}

/// Follows a lid that was `closed` through `event`, which the lid's file
/// said next. After a pause (another program held the input) or a loss
/// (a full queue) its reports did not come, so the kernel's state is read
/// again with `read`; a change found so is what this returns, as the
/// report that was not heard.
fn missed_lid(closed: &mut bool, event: &InputEvent, read: impl FnOnce() -> bool) -> Option<Heard> {
    match (event.kind, event.code) {
        (EV_SW, SW_LID) => *closed = event.value != 0,
        (EV_SYN, SYN_RESUMED | SYN_DROPPED) => {
            let now = read();
            if now != std::mem::replace(closed, now) {
                return Some(Heard::Lid(now));
            }
        }
        _ => {}
    }
    None
}

/// A copy of the description `holder` of sessiond's holder of the
/// screens that names it and can do nothing but be passed on, as inputd
/// is sent one.
fn named(holder: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    kernel::narrowed(holder, Rights::COPY).map_err(kernel::io_error)
}

/// The keyboards and pointers inputd hands sessiond, and what they say.
#[derive(Debug)]
pub struct Input {
    hearing: Hearing,
    /// The layout's name, as the machine's setting has it.
    layout: String,
    /// inputd's connection, while inputd is there.
    inputd: Option<UnixStream>,
    inbox: Inbox<OwnedFd>,
    handed: Vec<Handed>,
    /// When inputd is next asked, while it is away.
    retry: Retry,
    /// Whether the inputd there is one that was asked again and has
    /// said nothing yet.
    again: bool,
    /// Whether the lid was closed when last heard of, once a lid was
    /// handed over: a lid handed over again by an inputd that started
    /// again is told if it moved meanwhile.
    lid: Option<bool>,
}

impl Input {
    /// Input with the machine's keyboard layout (keymap(1)), as the
    /// desktop has it: the one the setting names, or English (US) if
    /// that cannot be read. No device is asked for yet ([`Input::connect`]).
    pub fn new() -> Input {
        let name = keymap::chosen().unwrap_or_else(|why| {
            eprintln!("sessiond: {why}; the keys type in English (US)");
            keymap::DEFAULT.to_owned()
        });
        let layout = keymap::load(&name).unwrap_or_else(|why| {
            eprintln!("sessiond: {why}; the keys type in English (US)");
            Keymap::us()
        });
        let name = if layout.name.is_empty() { name } else { layout.name.clone() };
        Input {
            hearing: Hearing { keys: Keys::new(layout), pointer: Pointer::default() },
            layout: name,
            inputd: None,
            inbox: Inbox::new(),
            handed: Vec::new(),
            retry: Retry::none(),
            again: false,
            lid: None,
        }
    }

    /// Asks inputd for the devices tied to `holder`, a description of
    /// _/devices/display/control_ that consoled lent sessiond. If inputd
    /// is not there it is asked again later ([`Input::tick`]); what it
    /// hands out is taken in by [`Input::heard`].
    pub fn connect(&mut self, holder: BorrowedFd<'_>, now_ns: u64) {
        self.ask(now_ns, || named(holder));
    }

    /// What to wait on for input, in an order that holds until the next
    /// [`Input::heard`] or [`Input::tick`]: inputd's connection first,
    /// if inputd is there, then each device's file.
    pub fn waited_on(&self) -> Vec<BorrowedFd<'_>> {
        let inputd = self.inputd.iter().map(AsFd::as_fd);
        inputd.chain(self.handed.iter().map(|handed| handed.device.file().0.as_fd())).collect()
    }

    /// When inputd is next asked for the devices again, on the monotonic
    /// clock, while it is away or has not been asked.
    pub fn due(&self) -> Option<u64> {
        self.retry.due()
    }

    /// Asks inputd for the devices if that is due at `now_ns`, with a
    /// description that names `holder`, sessiond's holder of the
    /// screens.
    pub fn tick(&mut self, now_ns: u64, holder: BorrowedFd<'_>) {
        if self.retry.is_due(now_ns) {
            self.ask(now_ns, || named(holder));
        }
    }

    /// Asks inputd now, and sets when to ask again if that fails.
    fn ask(&mut self, now_ns: u64, holder: impl FnOnce() -> io::Result<OwnedFd>) {
        let asked = holder().and_then(|holder| {
            let inputd = net::connect_now(std::path::Path::new(SOCKET))?;
            net::send_with_fds(&inputd, &Record::holder().to_bytes(), &[holder.as_fd()])?;
            Ok(inputd)
        });
        match asked {
            Ok(inputd) => {
                (self.inputd, self.again) = (Some(inputd), true);
                self.retry.tried();
            }
            // Not there yet.
            Err(_) => self.retry.failed(now_ns),
        }
    }

    /// Sets the area of the pointer to `width` by `height` pixels, the
    /// screens side by side. The pointer is in its middle the first time
    /// and kept inside after.
    pub fn set_area(&mut self, width: i32, height: i32) {
        self.hearing.pointer.set_area(width, height);
    }

    /// Where the pointer is, from the left and top edges of the area.
    pub fn place(&self) -> (i32, i32) {
        (self.hearing.pointer.x, self.hearing.pointer.y)
    }

    /// Two or three capital letters for the layout, as the sign-in
    /// shows it: the language, as `EN` for every English layout.
    pub fn layout_short(&self) -> String {
        short(&self.layout)
    }

    /// Turns sticky keys on or off: Shift, Ctrl, Alt and Super pressed
    /// and let go alone hold for the next key.
    pub fn set_sticky_keys(&mut self, on: bool) {
        self.hearing.keys.set_sticky(on);
    }

    /// What was said by the files at the places `ready` names in
    /// [`Input::waited_on`], which poll found readable, at `now_ns`.
    /// Devices that went away are dropped, and inputd's devices that
    /// come and go are taken in.
    pub fn heard(&mut self, ready: &[usize], now_ns: u64) -> Vec<Heard> {
        let first = usize::from(self.inputd.is_some());
        let mut out = Vec::new();
        let mut went = Vec::new();
        for at in ready.iter().filter_map(|at| at.checked_sub(first)) {
            let Some(handed) = self.handed.get_mut(at) else { continue };
            if !self.hearing.read(handed, &mut out) {
                went.push(handed.number);
            }
        }
        self.handed.retain(|handed| !went.contains(&handed.number));
        if first == 1 && ready.contains(&0) {
            self.inputd_wrote(now_ns, &mut out);
        }
        if let Some(closed) = out.iter().rev().find_map(|heard| match heard {
            Heard::Lid(closed) => Some(*closed),
            _ => None,
        }) {
            self.lid = Some(closed);
        }
        out.dedup_by(|next, last| *next == Heard::Woke && *last == Heard::Woke);
        out
    }

    /// inputd's connection is over at `now_ns`, for `why`. The devices
    /// it handed out are heard on, and inputd is asked again.
    fn inputd_went(&mut self, now_ns: u64, why: &dyn std::fmt::Display) {
        eprintln!(
            "sessiond: inputd is away ({why}): the keyboards and pointers it handed out are \
             heard, and it is asked for them again"
        );
        (self.inputd, self.inbox) = (None, Inbox::new());
        for handed in &mut self.handed {
            handed.before = true;
        }
        self.retry.failed(now_ns);
    }

    /// inputd refused at `now_ns`, for `reason`, a REFUSED_*, and closed
    /// the connection. One that serves as many programs as it can is
    /// asked again, as one of them may go; one that does not take
    /// sessiond's holder or its words is not.
    fn refused(&mut self, now_ns: u64, reason: u32) {
        (self.inputd, self.inbox) = (None, Inbox::new());
        if reason == REFUSED_FULL {
            self.retry.failed(now_ns);
            return;
        }
        eprintln!(
            "sessiond: inputd refused, for reason {reason}: the keyboards and pointers that \
             come from here on are not heard"
        );
        self.retry = Retry::none();
    }

    /// Takes in what inputd sent by `now_ns`: devices that came and
    /// went. When an inputd asked again first speaks, the devices of the
    /// one before are let go, and so is every key held: none of them is
    /// heard to be released.
    fn inputd_wrote(&mut self, now_ns: u64, out: &mut Vec<Heard>) {
        let Some(inputd) = &self.inputd else { return };
        let mut bytes = [0u8; 4 * Record::SIZE];
        let mut files = Vec::new();
        let read = match net::receive_with_fds(inputd, &mut bytes, &mut files, 4) {
            Err(error) if matches!(error.kind(), WouldBlock | Interrupted) => return,
            Err(error) => return self.inputd_went(now_ns, &error),
            Ok(0) => return self.inputd_went(now_ns, &"it ended"),
            Ok(read) => read,
        };
        self.inbox.take(&bytes[..read], files);
        while let Some(next) = self.inbox.next() {
            let (record, file) = match next {
                Ok(next) => next,
                Err(why) => return self.inputd_went(now_ns, &why),
            };
            if record.what == REFUSED {
                return self.refused(now_ns, record.number);
            }
            self.spoke();
            match (record.what, file) {
                (DEVICE, Some(file)) if self.handed.len() < DEVICES_MAX => {
                    match Handed::of(record, file) {
                        Ok(handed) => {
                            out.extend(handed.lid.and_then(|closed| moved(self.lid, closed)));
                            self.lid = handed.lid.or(self.lid);
                            self.handed.push(handed);
                        }
                        Err(error) => {
                            eprintln!("sessiond: input device {}: {error}", record.number);
                        }
                    }
                }
                (GONE, _) => self.handed.retain(|handed| handed.number != record.number),
                // READY, a device beyond the most, and whatever a later
                // inputd says.
                _ => {}
            }
        }
    }

    /// inputd said something: when it goes it is asked again from a
    /// second on, and the devices of an inputd before are let go.
    fn spoke(&mut self) {
        self.retry = Retry::none();
        if std::mem::take(&mut self.again) {
            eprintln!(
                "sessiond: inputd is back: the keyboards and pointers it hands out are heard \
                 from here on"
            );
        }
        if self.handed.iter().any(|handed| handed.before) {
            // Whatever they held is not heard to go up.
            self.hearing.keys.let_go(u64::MAX);
            self.handed.retain(|handed| !handed.before);
        }
    }
}

impl Hearing {
    /// Reads what `handed`'s file has and puts what it says in `out`.
    /// Whether the device is still there.
    fn read(&mut self, handed: &mut Handed, out: &mut Vec<Heard>) -> bool {
        let mut bytes = [0u8; EVENTS * InputEvent::SIZE];
        let read = match (&handed.device.file().0).read(&mut bytes) {
            Ok(read) => read,
            Err(error) if matches!(error.kind(), WouldBlock | Interrupted) => return true,
            // The device went. Its file says so at every wait from here
            // on, so it is not waited on until inputd says the same.
            Err(_) => return false,
        };
        for event in input::wire::events(&bytes[..read]) {
            self.event(&event, &mut handed.motion, &handed.spans, out);
            if let Some(closed) = &mut handed.lid {
                out.extend(missed_lid(closed, &event, || lid_closed(&handed.device)));
            }
        }
        true
    }
}

/// The capital letters of the language of layout `name`, as the
/// sign-in's corner shows them.
fn short(name: &str) -> String {
    let base = name.split('-').next().unwrap_or(name);
    let language = match (name, base) {
        ("ch-fr", _) | (_, "fr" | "be" | "ca") => "FR",
        (_, "us" | "gb" | "ie") => "EN",
        (_, "de" | "at" | "ch") => "DE",
        (_, "es" | "latam") => "ES",
        (_, "pt" | "br") => "PT",
        (_, "dk") => "DA",
        (_, "se") => "SV",
        (_, "ee") => "ET",
        (_, "cz") => "CS",
        (_, "si") => "SL",
        (_, "al") => "SQ",
        (_, "jp") => "JA",
        (
            _,
            "nl" | "it" | "no" | "fi" | "is" | "fo" | "lv" | "lt" | "pl" | "sk" | "hu" | "hr"
            | "ro" | "tr" | "mt",
        ) => return base.to_uppercase(),
        // A layout of a person's own: the first letters of its name.
        _ => {
            let letters: String = name
                .chars()
                .filter(|c| c.is_alphabetic())
                .take(3)
                .flat_map(char::to_uppercase)
                .collect();
            return if letters.is_empty() { "??".to_owned() } else { letters };
        }
    };
    language.to_owned()
}

#[cfg(test)]
mod tests {
    use input::abi::{
        BTN_RIGHT, KEY_A, KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP, KEY_F2, KEY_F6, KEY_F7, PRESSED,
        RELEASED,
    };

    use super::*;

    fn keys(layout: &str) -> Keys {
        Keys::new(Keymap::builtin(layout).expect("a built-in layout"))
    }

    /// What the keys heard for `changes`, each a key and its edge.
    fn hear(keys: &mut Keys, changes: &[(u16, Edge)]) -> Vec<Heard> {
        let mut out = Vec::new();
        for &(code, edge) in changes {
            keys.key(0, code, edge, &mut out);
        }
        out
    }

    fn tap(keys: &mut Keys, code: u16) -> Vec<Heard> {
        hear(keys, &[(code, Edge::Down), (code, Edge::Up)])
    }

    const CHAR_A: Heard = Heard::Press(Press::Char('a'));
    const CAPITAL_A: Heard = Heard::Press(Press::Char('A'));

    #[test]
    fn a_character_is_what_the_layout_types_with_shift_and_caps_lock() {
        let mut keys = keys("us");
        assert_eq!(tap(&mut keys, KEY_A), [CHAR_A, Heard::Woke]);
        let with_shift = hear(&mut keys, &[(KEY_LEFTSHIFT, Edge::Down), (KEY_A, Edge::Down)]);
        assert_eq!(with_shift, [Heard::Woke, CAPITAL_A]);
        hear(&mut keys, &[(KEY_A, Edge::Up), (KEY_LEFTSHIFT, Edge::Up)]);
        assert_eq!(hear(&mut keys, &[(KEY_CAPSLOCK, Edge::Down)]), [Heard::CapsLock(true)]);
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [CAPITAL_A]);
        // Shift with Caps Lock on turns a letter back.
        let both = hear(&mut keys, &[(KEY_RIGHTSHIFT, Edge::Down), (KEY_A, Edge::Down)]);
        assert_eq!(both, [Heard::Woke, CHAR_A]);
    }

    #[test]
    fn caps_lock_reports_its_change_once_and_not_on_repeat_or_release() {
        let mut keys = keys("us");
        let said = hear(
            &mut keys,
            &[(KEY_CAPSLOCK, Edge::Down), (KEY_CAPSLOCK, Edge::Repeat), (KEY_CAPSLOCK, Edge::Up)],
        );
        assert_eq!(said, [Heard::CapsLock(true), Heard::Woke]);
        assert_eq!(hear(&mut keys, &[(KEY_CAPSLOCK, Edge::Down)]), [Heard::CapsLock(false)]);
    }

    #[test]
    fn altgr_types_the_third_level_of_a_layout_that_has_it() {
        let mut keys = keys("fr");
        let said = hear(&mut keys, &[(KEY_RIGHTALT, Edge::Down), (input::abi::KEY_E, Edge::Down)]);
        assert_eq!(said, [Heard::Woke, Heard::Press(Press::Char('€'))]);
    }

    #[test]
    fn a_dead_key_puts_its_accent_on_the_next_letter() {
        let mut keys = keys("us-intl");
        // The apostrophe is the acute accent on this layout.
        assert_eq!(tap(&mut keys, input::abi::KEY_APOSTROPHE), [Heard::Woke, Heard::Woke]);
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [Heard::Press(Press::Char('á'))]);
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [CHAR_A]);
    }

    #[test]
    fn ctrl_alt_f1_to_f6_show_a_console_and_f7_does_not() {
        let mut keys = keys("us");
        hear(&mut keys, &[(KEY_LEFTCTRL, Edge::Down), (KEY_LEFTALT, Edge::Down)]);
        assert_eq!(hear(&mut keys, &[(KEY_F2, Edge::Down)]), [Heard::Console(2)]);
        assert_eq!(hear(&mut keys, &[(KEY_F6, Edge::Down)]), [Heard::Console(6)]);
        assert_eq!(hear(&mut keys, &[(KEY_F7, Edge::Down)]), [Heard::Woke]);
        // A console is asked for once, not for each repeat.
        assert_eq!(hear(&mut keys, &[(KEY_F6, Edge::Repeat)]), [Heard::Console(6)]);
    }

    #[test]
    fn a_braille_display_types_what_the_screens_take_and_no_chord() {
        let typed = |key| Typed { key, shift: false, ctrl: false, alt: false };
        let of = |key| of_braille(typed(key));
        assert_eq!(of(Named::Character('é')), Some(Press::Char('é')));
        assert_eq!(of(Named::Enter), Some(Press::Enter));
        assert_eq!(of(Named::Tab), Some(Press::Tab));
        let back = of_braille(Typed { shift: true, ..typed(Named::Tab) });
        assert_eq!(back, Some(Press::BackTab));
        let ctrl = Typed { ctrl: true, ..typed(Named::Character('c')) };
        assert_eq!(of_braille(ctrl), None);
        let alt = Typed { alt: true, ..typed(Named::Character('c')) };
        assert_eq!(of_braille(alt), None);
        assert_eq!((of(Named::Function(4)), of(Named::PageUp)), (None, None));
    }

    #[test]
    fn super_ctrl_s_turns_the_reader_on_or_off() {
        let mut keys = keys("us");
        hear(&mut keys, &[(KEY_LEFTMETA, Edge::Down), (KEY_LEFTCTRL, Edge::Down)]);
        assert_eq!(hear(&mut keys, &[(KEY_S, Edge::Down)]), [Heard::Reader]);
        // Without Ctrl it is no chord, and no letter.
        hear(&mut keys, &[(KEY_LEFTCTRL, Edge::Up), (KEY_S, Edge::Up)]);
        assert_eq!(hear(&mut keys, &[(KEY_S, Edge::Down)]), [Heard::Woke]);
    }

    #[test]
    fn ctrl_with_a_letter_types_nothing() {
        let mut keys = keys("us");
        hear(&mut keys, &[(KEY_LEFTCTRL, Edge::Down)]);
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [Heard::Woke]);
    }

    #[test]
    fn the_keys_of_the_screens_are_told_and_shift_tab_goes_back() {
        let down = |code| hear(&mut keys("us"), &[(code, Edge::Down)]);
        assert_eq!(down(KEY_ENTER), [Heard::Press(Press::Enter)]);
        assert_eq!(down(KEY_KPENTER), [Heard::Press(Press::Enter)]);
        assert_eq!(down(KEY_ESC), [Heard::Press(Press::Escape)]);
        assert_eq!(down(KEY_TAB), [Heard::Press(Press::Tab)]);
        assert_eq!(down(KEY_UP), [Heard::Press(Press::Up)]);
        assert_eq!(down(KEY_BACKSPACE), [Heard::Press(Press::Backspace)]);
        let mut keys = keys("us");
        hear(&mut keys, &[(KEY_LEFTSHIFT, Edge::Down)]);
        assert_eq!(hear(&mut keys, &[(KEY_TAB, Edge::Down)]), [Heard::Press(Press::BackTab)]);
    }

    #[test]
    fn repeats_pass_for_characters_backspace_and_arrows_only() {
        let mut keys = keys("us");
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Repeat)]), [CHAR_A]);
        assert_eq!(hear(&mut keys, &[(KEY_LEFT, Edge::Repeat)]), [Heard::Press(Press::Left)]);
        assert_eq!(
            hear(&mut keys, &[(KEY_BACKSPACE, Edge::Repeat)]),
            [Heard::Press(Press::Backspace)]
        );
        assert_eq!(hear(&mut keys, &[(KEY_ENTER, Edge::Repeat), (KEY_TAB, Edge::Repeat)]), []);
    }

    #[test]
    fn sticky_shift_capitalizes_the_next_letter_once() {
        let mut keys = keys("us");
        keys.set_sticky(true);
        assert_eq!(tap(&mut keys, KEY_LEFTSHIFT), [Heard::Woke, Heard::Woke]);
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [CAPITAL_A]);
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [CHAR_A]);
    }

    #[test]
    fn without_sticky_keys_a_shift_let_go_holds_nothing() {
        let mut keys = keys("us");
        tap(&mut keys, KEY_LEFTSHIFT);
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [CHAR_A]);
    }

    #[test]
    fn letting_go_forgets_the_modifiers_held() {
        let mut keys = keys("us");
        hear(&mut keys, &[(KEY_LEFTSHIFT, Edge::Down)]);
        keys.let_go(0);
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [CHAR_A]);
    }

    #[test]
    fn a_brightness_key_steps_with_anything_held_and_leaves_sticky_keys_alone() {
        let mut keys = keys("us");
        keys.set_sticky(true);
        tap(&mut keys, KEY_LEFTSHIFT);
        let pressed = [(KEY_SLEEP, Edge::Down), (KEY_SLEEP, Edge::Repeat), (KEY_SLEEP, Edge::Up)];
        assert_eq!(hear(&mut keys, &pressed), [Heard::Sleep, Heard::Woke, Heard::Woke]);
        let up = Heard::Brightness(Step::Up);
        assert_eq!(hear(&mut keys, &[(KEY_BRIGHTNESSUP, Edge::Down)]), [up]);
        assert_eq!(hear(&mut keys, &[(KEY_BRIGHTNESSUP, Edge::Repeat)]), [up]);
        assert_eq!(hear(&mut keys, &[(KEY_BRIGHTNESSUP, Edge::Up)]), [Heard::Woke]);
        // The sticky Shift still waits for a letter.
        assert_eq!(hear(&mut keys, &[(KEY_A, Edge::Down)]), [CAPITAL_A]);
        hear(&mut keys, &[(KEY_LEFTCTRL, Edge::Down)]);
        assert_eq!(
            hear(&mut keys, &[(KEY_BRIGHTNESSDOWN, Edge::Down)]),
            [Heard::Brightness(Step::Down)]
        );
    }

    #[test]
    fn the_pointer_is_kept_inside_the_area_and_starts_in_its_middle() {
        let mut pointer = Pointer::default();
        pointer.set_area(1920, 1080);
        assert_eq!((pointer.x, pointer.y), (960, 540));
        pointer.moved(5000, -5000);
        assert_eq!((pointer.x, pointer.y), (1919, 0));
        pointer.moved(-9999, 9999);
        assert_eq!((pointer.x, pointer.y), (0, 1079));
        // A smaller area keeps it inside.
        pointer.moved(10, -10);
        pointer.set_area(100, 50);
        assert_eq!((pointer.x, pointer.y), (10, 49));
    }

    #[test]
    fn a_device_that_points_is_scaled_to_the_area() {
        let mut pointer = Pointer::default();
        pointer.set_area(1001, 501);
        pointer.points(Some(0.5), None);
        assert_eq!((pointer.x, pointer.y), (500, 250));
        pointer.points(Some(2.0), Some(-1.0));
        assert_eq!((pointer.x, pointer.y), (1000, 0));
        assert_eq!(along(Some((0, 200)), Some(50)), Some(0.25));
        assert_eq!(along(Some((5, 5)), Some(5)), None);
        assert_eq!(along(None, Some(5)), None);
    }

    fn event(kind: u16, code: u16, value: i32) -> InputEvent {
        InputEvent { time_ns: 7, kind, code, value }
    }

    /// A hearing in a 100 by 100 area with the pointer at 50, 50, and
    /// what it heard from `events` of a device with `spans`.
    fn hearing(events: &[InputEvent], spans: [Option<(i32, i32)>; 2]) -> Vec<Heard> {
        let mut hearing = Hearing { keys: keys("us"), pointer: Pointer::default() };
        hearing.pointer.set_area(101, 101);
        let (mut motion, mut out) = (Motion::default(), Vec::new());
        for event in events {
            hearing.event(event, &mut motion, &spans, &mut out);
        }
        out
    }

    const END: InputEvent = InputEvent { time_ns: 7, kind: EV_SYN, code: SYN_REPORT, value: 0 };

    #[test]
    fn a_pause_read_late_lets_go_only_of_what_was_down_before_it() {
        let said = |time_ns, kind, code, value| InputEvent { time_ns, kind, code, value };
        let down = |time_ns, code| said(time_ns, EV_KEY, code, i32::from(PRESSED));
        // Another device says after Ctrl and Alt that the screens were in
        // the back, at 20, before they went down.
        let paused = said(20, EV_SYN, SYN_PAUSED, 0);
        let alt = [down(40, KEY_LEFTCTRL), down(50, KEY_LEFTALT)];
        let heard = hearing(&[alt[0], alt[1], paused, down(60, KEY_F1)], [None, None]);
        assert_eq!(heard.last(), Some(&Heard::Console(1)));
        // What was down when they went is let go.
        let paused = said(55, EV_SYN, SYN_PAUSED, 0);
        let heard = hearing(&[alt[0], alt[1], paused, down(60, KEY_F1)], [None, None]);
        assert_eq!(heard.last(), Some(&Heard::Woke));
    }

    #[test]
    fn a_lid_handed_over_again_is_told_if_it_moved_and_the_first_is_not() {
        assert_eq!(moved(None, true), None);
        assert_eq!(moved(Some(false), true), Some(Heard::Lid(true)));
        assert_eq!(moved(Some(true), false), Some(Heard::Lid(false)));
        assert_eq!(moved(Some(true), true), None);
    }

    #[test]
    fn a_lid_that_moved_while_another_held_the_input_is_told_when_it_resumes() {
        let mut closed = false;
        let resumed = event(EV_SYN, SYN_RESUMED, 0);
        // Its own report keeps the state and is told by the hearing.
        assert_eq!(missed_lid(&mut closed, &event(EV_SW, SW_LID, 1), || false), None);
        assert!(closed);
        // Opened during a pause: told once, when it resumes.
        assert_eq!(missed_lid(&mut closed, &resumed, || false), Some(Heard::Lid(false)));
        assert_eq!(missed_lid(&mut closed, &resumed, || false), None);
        // Closed while reports were lost.
        let dropped = event(EV_SYN, SYN_DROPPED, 0);
        assert_eq!(missed_lid(&mut closed, &dropped, || true), Some(Heard::Lid(true)));
        // Nothing else reads the state again.
        assert_eq!(missed_lid(&mut closed, &END, || panic!("read")), None);
        assert!(closed);
    }

    #[test]
    fn the_lid_is_told_and_another_switch_is_not_the_person() {
        // Switch 1 is Linux's SW_TABLET_MODE.
        let said = hearing(
            &[event(EV_SW, SW_LID, 1), END, event(EV_SW, 1, 1), END, event(EV_SW, SW_LID, 0), END],
            [None, None],
        );
        assert_eq!(said, [Heard::Lid(true), Heard::Lid(false)]);
    }

    #[test]
    fn a_report_s_motion_is_told_once_and_a_click_lands_where_it_moved_to() {
        let said = hearing(
            &[
                event(EV_KEY, BTN_LEFT, i32::from(PRESSED)),
                event(EV_REL, REL_X, 3),
                event(EV_REL, REL_Y, -2),
                event(EV_REL, REL_X, 4),
                END,
            ],
            [None, None],
        );
        // The button came first in the report; it lands where the pointer was.
        assert_eq!(said, [Heard::Click { x: 50, y: 50 }, Heard::Pointer { x: 57, y: 48 }]);
        let said = hearing(
            &[
                event(EV_REL, REL_X, 3),
                event(EV_KEY, BTN_LEFT, i32::from(PRESSED)),
                event(EV_KEY, BTN_LEFT, i32::from(RELEASED)),
                event(EV_KEY, BTN_RIGHT, i32::from(PRESSED)),
                END,
            ],
            [None, None],
        );
        assert_eq!(
            said,
            [
                Heard::Pointer { x: 53, y: 50 },
                Heard::Click { x: 53, y: 50 },
                Heard::Woke,
                Heard::Woke
            ]
        );
    }

    #[test]
    fn an_absolute_device_moves_the_pointer_to_its_place_in_the_area() {
        let said = hearing(
            &[event(EV_ABS, ABS_X, 100), event(EV_ABS, ABS_Y, 0), END],
            [Some((0, 200)), Some((0, 100))],
        );
        assert_eq!(said, [Heard::Pointer { x: 50, y: 0 }]);
    }

    #[test]
    fn a_pause_lets_go_the_keys_and_other_events_wake() {
        let said = hearing(
            &[
                event(EV_KEY, KEY_LEFTSHIFT, i32::from(PRESSED)),
                event(EV_SYN, SYN_PAUSED, 0),
                event(EV_KEY, KEY_A, i32::from(PRESSED)),
                event(EV_REL, input::abi::REL_WHEEL_HI_RES, 120),
                END,
            ],
            [None, None],
        );
        assert_eq!(said, [Heard::Woke, CHAR_A, Heard::Woke]);
    }

    #[test]
    fn the_layout_is_short_for_its_language() {
        assert_eq!(short("us"), "EN");
        assert_eq!(short("us-dvorak"), "EN");
        assert_eq!(short("gb"), "EN");
        assert_eq!(short("fr"), "FR");
        assert_eq!(short("ch-fr"), "FR");
        assert_eq!(short("ch"), "DE");
        assert_eq!(short("de"), "DE");
        assert_eq!(short("pl"), "PL");
        assert_eq!(short("mine"), "MIN");
        assert_eq!(short("-"), "??");
    }
}
