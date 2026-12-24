// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboards and pointers: the device files inputd hands the
//! desktop (inputd(8), ADR 0707), and what they say.
//!
//! windowd asks inputd, with a copy of its holder of the screens, and
//! is handed a description of each device's file, tied to that holder:
//! the kernel gives it events only while the desktop is in front
//! (radix-input(2)). Devices that come later are handed on as they
//! come. What a device says is put together report by report
//! ([`decode`]) and told the desktop. A touchpad's fingers, and a
//! pointing stick's motion and buttons, go through their own rules
//! first (the `touchpad` library, ADR 1132): the pointer's motion,
//! taps, clicks, scrolling, pinches and swipes. Whether the touchpads
//! are heard is set (`touchpad.enabled`) and turned by their key.
//!
//! When inputd goes, as when it is started again, the files it handed
//! out are heard on, and the inputd that is there is asked for the
//! devices again (ADR 0849): a second after the connection went and
//! then ever more slowly ([`Retry`]). When it first speaks, the files
//! of the inputd before are let go, with every key and button that is
//! held: its own files say the same devices, and those that come from
//! then on.

pub mod decode;

use std::fs::File;
use std::io::ErrorKind::{Interrupted, WouldBlock};
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use input::abi::{
    ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_MT_TOOL_TYPE, ABS_MT_TRACKING_ID, ABS_X,
    ABS_Y, BTN_LEFT, BTN_RIGHT, BUS_I8042, BUS_USB, EV_KEY, EV_SYN, INPUT_PROP_BUTTONPAD,
    INPUT_PROP_POINTING_STICK, INPUT_PROP_SEMI_MT, INPUT_PROP_TOPBUTTONPAD, InputEvent,
    SYN_DROPPED, SYN_PAUSED, SYN_RESUMED,
};
use input::kind::Kinds;
use input::service::{DEVICE, GONE, Inbox, READY, REFUSED, REFUSED_FULL, Record, SOCKET};
use input::{Control, Device};
use radix_abi::capability::Rights;
use screen_loan::Retry;
use smithay::backend::input::AxisSource;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use sysapi::time::monotonic_ns;
use sysapi::{fd, kernel, net};
use touchpad::events::{Frames, Held};
use touchpad::stick::{Stick, StickAct};
use touchpad::{Act, Engine, SLOTS, Surface};

use crate::desktop::Desktop;
use crate::link::Link;
use crate::settings::{Pads, PadsHeard};
use decode::{Heard, Report};

/// How many events of a device are read at once.
const EVENTS: usize = 64;

/// How many devices are kept at most: one more is left unread. Each
/// takes a place of the list windowd waits on.
const DEVICES_MAX: usize = 64;

/// How a device is connected, in InputInfo's `bus`: by Bluetooth.
/// Linux's number, which windowd alone has a use for.
const BUS_BLUETOOTH: u16 = 0x05;

/// The least and the most a device's axis says, for each of the two
/// axes of a device that points at places.
type Spans = [Option<(i32, i32)>; 2];

/// A device's file.
#[derive(Debug)]
struct Reached(File);

impl Control for Reached {
    fn control(&self, request: u32, argument: u64, buffer: &mut [u8]) -> io::Result<u64> {
        kernel::control(&self.0, request, argument, buffer).map_err(kernel::io_error)
    }
}

/// A touchpad's events and its rules.
#[derive(Debug)]
struct Pad {
    /// What its events have said, frame by frame.
    frames: Frames,
    engine: Engine,
}

/// How a device's events become the desktop's.
#[derive(Debug)]
enum Feel {
    /// Report by report, as [`decode`] puts them together.
    Plain,
    /// A touchpad's frames, through its rules.
    Touchpad(Box<Pad>),
    /// A pointing stick's reports, through its rules.
    Stick(Stick),
}

/// What one device's events, or the touchpads' ticks, come to besides
/// what is told the desktop at once; and the room the rules put their
/// acts in.
#[derive(Debug, Default)]
struct Out {
    /// A touchpad's acts, told the desktop as they come.
    acts: Vec<Act>,
    /// A pointing stick's.
    stick: Vec<StickAct>,
    /// The keys typed, and when: those of a keyboard of the machine's
    /// own go to the touchpads' palm rules.
    typed: Vec<(u64, u16, bool)>,
    /// The buttons a touchpad's top strip pressed or let go, and when,
    /// which are the pointing stick's.
    stick_buttons: Vec<(u64, u16, bool)>,
    /// Whether a keyboard let go of its keys without saying so key by
    /// key: events were lost, or the desktop went to the back.
    keys_let_go: bool,
    /// Whether a touchpad's events were lost, and the pointing sticks
    /// are to forget their held middle buttons: the desktop lets go of
    /// every button itself.
    sticks_let_go: bool,
}

/// Which of a mouse's first two buttons is the main one, for the presses
/// that are under way: a change of the settings waits until neither is held,
/// so that each is let go as the button it was pressed as.
#[derive(Debug, Default)]
struct MainButton {
    /// Whether the two are exchanged.
    right: bool,
    /// Which of the two are held, the left and the right.
    held: [bool; 2],
}

impl MainButton {
    /// What `heard` is with the right button the main one, if it is set to
    /// be, `right`.
    fn exchanged(&mut self, right: bool, heard: Heard) -> Heard {
        let (at, pressed) = match heard {
            Heard::Button { code: BTN_LEFT, pressed } => (0, pressed),
            Heard::Button { code: BTN_RIGHT, pressed } => (1, pressed),
            Heard::LetGo => {
                self.held = [false; 2];
                return heard;
            }
            heard => return heard,
        };
        if self.held == [false; 2] {
            self.right = right;
        }
        self.held[at] = pressed;
        let is_right = (at == 1) != self.right;
        Heard::Button { code: if is_right { BTN_RIGHT } else { BTN_LEFT }, pressed }
    }
}

/// One device inputd handed out.
#[derive(Debug)]
struct Handed {
    /// inputd's number for it.
    number: u32,
    kinds: Kinds,
    /// How it is connected, a BUS_*, and its maker's number on that
    /// bus: 0 where it does not say.
    bus: u16,
    vendor: u16,
    device: Device<Reached>,
    feel: Feel,
    /// The report its file is in the middle of.
    report: Report,
    /// The least and the most each of its axes says, if it points at
    /// places.
    spans: Spans,
    /// Whether an inputd that is gone handed it out. It is heard until
    /// the inputd asked in its place first speaks.
    before: bool,
    /// Whether its right button is to be the main one, as is set of a
    /// mouse, and which are exchanged now.
    right_is_main: bool,
    main: MainButton,
}

impl Handed {
    /// The device inputd described in `record` and handed out as
    /// `file`, which feels as `pads` has it if it is a touchpad or a
    /// pointing stick.
    fn of(record: Record, file: OwnedFd, pads: &Pads) -> io::Result<Handed> {
        fd::set_nonblocking(&file, true)?;
        let device = Device::new(Reached(File::from(file)));
        // A device with no such axis, as a mouse, has no span.
        let span = |code| device.axis(code).ok().map(|axis| (axis.min, axis.max));
        let spans = [span(ABS_X), span(ABS_Y)];
        let kinds = record.kinds();
        let (bus, vendor) = device.info().map_or((0, 0), |info| (info.bus, info.vendor));
        let props = device.props().unwrap_or_default();
        let feel = match surface(&device, &props) {
            Some(surface) if kinds.is(Kinds::TOUCHPAD) => {
                // Fingers may be down already.
                let mut frames = Frames::default();
                frames.resync(&held(&device));
                let engine = Engine::new(surface, pads.touchpad);
                Feel::Touchpad(Box::new(Pad { frames, engine }))
            }
            _ if has(&props, INPUT_PROP_POINTING_STICK) => Feel::Stick(Stick::new(pads.stick)),
            _ => Feel::Plain,
        };
        Ok(Handed {
            number: record.number,
            kinds,
            bus,
            vendor,
            device,
            feel,
            report: Report::default(),
            spans,
            before: false,
            right_is_main: pads.right_is_main && !kinds.is(Kinds::TOUCHPAD),
            main: MainButton::default(),
        })
    }

    /// Whether it is a mouse, which turns the touchpads off while it is
    /// plugged in where that is set: a pointer of USB or Bluetooth that
    /// is not a touchpad or a pointing stick.
    fn is_mouse(&self) -> bool {
        is_a_mouse(self.kinds, matches!(self.feel, Feel::Plain), self.bus)
    }

    /// Whether it is a touchpad.
    fn is_pad(&self) -> bool {
        matches!(self.feel, Feel::Touchpad(_))
    }

    /// Its touchpad's events and rules, if it is one.
    fn pad(&mut self) -> Option<&mut Pad> {
        match &mut self.feel {
            Feel::Touchpad(pad) => Some(pad),
            _ => None,
        }
    }

    /// Takes the device's next `event`: what it comes to is told
    /// `desktop`, or put in `out`. A touchpad's frames are heard if
    /// `pads_heard`; `heard` is room for a report's parts.
    fn take<L: Link>(
        &mut self,
        event: &InputEvent,
        pads_heard: bool,
        desktop: &mut Desktop<L>,
        heard: &mut Vec<Heard>,
        out: &mut Out,
    ) where
        PixmanRenderer: Bind<L::Pixels>,
    {
        let time_ns = event.time_ns;
        match &mut self.feel {
            Feel::Touchpad(pad) => match (event.kind, event.code) {
                // Events were lost, or the desktop went to the back:
                // what the fingers were doing ends, and every key and
                // button is let go, as for any device.
                (EV_SYN, code @ (SYN_PAUSED | SYN_DROPPED)) => {
                    pad.engine.stop(time_ns, &mut out.acts);
                    pad.act(desktop, time_ns, out);
                    out.stick_buttons.clear();
                    out.sticks_let_go = true;
                    desktop.let_go(time_ns);
                    if code == SYN_DROPPED {
                        pad.frames.resync(&held(&self.device));
                    }
                }
                (EV_SYN, SYN_RESUMED) => pad.frames.resync(&held(&self.device)),
                (kind, code) => {
                    let frame = pad.frames.take(time_ns, kind, code, event.value);
                    if let Some(frame) = frame.filter(|_| pads_heard) {
                        pad.engine.frame(frame, &mut out.acts);
                        pad.act(desktop, time_ns, out);
                    }
                }
            },
            Feel::Stick(stick) => {
                self.report.take(event, heard);
                for heard in heard.drain(..) {
                    match heard {
                        Heard::Moved { dx, dy } => stick.moved(dx, dy, &mut out.stick),
                        Heard::Button { code, pressed } => {
                            stick.button(time_ns, code, pressed, &mut out.stick);
                        }
                        Heard::LetGo => {
                            stick.let_go();
                            desktop.let_go(time_ns);
                        }
                        heard => tell(desktop, &self.spans, time_ns, heard),
                    }
                    stick_acts(desktop, time_ns, &mut out.stick);
                }
            }
            Feel::Plain => {
                self.report.take(event, heard);
                for heard in heard.drain(..) {
                    match heard {
                        Heard::Key { code, pressed } => out.typed.push((time_ns, code, pressed)),
                        Heard::LetGo => out.keys_let_go = true,
                        _ => {}
                    }
                    let heard = self.main.exchanged(self.right_is_main, heard);
                    tell(desktop, &self.spans, time_ns, heard);
                }
            }
        }
    }
}

impl Pad {
    /// Tells `desktop` what the touchpad's frame or tick at `time_ns`
    /// came to, the acts in `out`: all but its top strip's buttons,
    /// which stay in `out` for the pointing stick.
    fn act<L: Link>(&mut self, desktop: &mut Desktop<L>, time_ns: u64, out: &mut Out)
    where
        PixmanRenderer: Bind<L::Pixels>,
    {
        for act in out.acts.drain(..) {
            match act {
                Act::Move { dx, dy, raw } => desktop.pad_moved(time_ns, dx, dy, raw),
                Act::Button { code, pressed } => desktop.button(time_ns, code, pressed),
                Act::StickButton { code, pressed } => {
                    out.stick_buttons.push((time_ns, code, pressed));
                }
                Act::Scroll { dx, dy } | Act::Coast { dx, dy } => {
                    desktop.scrolled(time_ns, AxisSource::Finger, dx, dy);
                }
                // A program that hears no stop has windowd go on
                // scrolling for it.
                Act::ScrollStop => {
                    if desktop.scroll_stopped(time_ns, AxisSource::Finger) {
                        self.engine.coast(time_ns);
                    }
                }
                Act::PinchBegin => desktop.pinch_began(time_ns),
                Act::Zoom { steps } => desktop.zoomed(time_ns, steps),
                Act::PinchEnd => desktop.pinch_ended(time_ns),
                Act::FourTap => desktop.four_tapped(time_ns),
                Act::Swipe { fingers, toward, phase } => {
                    desktop.swiped(time_ns, fingers, toward, phase);
                }
                Act::SwipeMoved { fingers, toward, share } => {
                    desktop.swipe_moved(time_ns, fingers, toward, share);
                }
                Act::SwipeEnded { share, speed, .. } => {
                    desktop.swipe_ended(time_ns, share, speed);
                }
            }
        }
    }
}

/// The devices.
#[derive(Debug)]
pub struct Devices {
    /// inputd's connection, while inputd is there.
    inputd: Option<UnixStream>,
    inbox: Inbox<OwnedFd>,
    handed: Vec<Handed>,
    /// Where inputd listens.
    socket: PathBuf,
    /// When inputd is next asked, while it is away.
    retry: Retry,
    /// Whether the inputd there is one that was asked again and has
    /// said nothing yet.
    again: bool,
    /// Whether every device the inputd there had when it was asked is
    /// handed out: it said READY. Until then the mice are not all
    /// known, and the touchpads stay as they were.
    settled: bool,
    /// What is set of the touchpads and the pointing sticks.
    pads: Pads,
    /// Whether the touchpads are heard.
    pads_on: PadsOn,
}

impl Devices {
    /// Asks inputd for the devices, for the holder of the screens whose
    /// description `holder` is.
    ///
    /// # Errors
    ///
    /// When inputd is not there, or the request could not be sent.
    pub fn ask(holder: BorrowedFd<'_>) -> io::Result<Devices> {
        let named = named(holder)?;
        let inputd = UnixStream::connect(SOCKET)?;
        net::send_with_fds(&inputd, &Record::holder().to_bytes(), &[named.as_fd()])?;
        inputd.set_nonblocking(true)?;
        Ok(Devices::of(inputd, Path::new(SOCKET)))
    }

    /// The devices of the inputd at the other end of `inputd`, which
    /// was asked and does not block, and which listens at `socket`.
    pub fn of(inputd: UnixStream, socket: &Path) -> Devices {
        Devices {
            inputd: Some(inputd),
            inbox: Inbox::new(),
            handed: Vec::new(),
            socket: socket.to_owned(),
            retry: Retry::none(),
            again: false,
            settled: false,
            pads: Pads::default(),
            pads_on: PadsOn::new(),
        }
    }

    /// inputd's connection, to wait on, while inputd is there.
    pub fn inputd(&self) -> Option<BorrowedFd<'_>> {
        self.inputd.as_ref().map(AsFd::as_fd)
    }

    /// Each device's file, to wait on, in an order that holds until
    /// [`Devices::inputd_wrote`] or [`Devices::devices_wrote`] runs.
    pub fn waited_on(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.handed.iter().map(|handed| handed.device.file().0.as_fd())
    }

    /// When inputd is next asked for the devices again, while it is
    /// away, or a touchpad's rules are due ([`Devices::tick`]), on the
    /// monotonic clock.
    pub fn due(&self) -> Option<u64> {
        let pads = self.handed.iter().filter_map(|handed| match &handed.feel {
            Feel::Touchpad(pad) => pad.engine.due(),
            _ => None,
        });
        pads.chain(self.retry.due()).min()
    }

    /// It is `now_ns`: what the touchpads' rules have due by then, a
    /// tap's release or scrolling that goes on, is told `desktop`.
    pub fn tick<L: Link>(&mut self, now_ns: u64, desktop: &mut Desktop<L>)
    where
        PixmanRenderer: Bind<L::Pixels>,
    {
        let mut out = Out::default();
        for pad in self.handed.iter_mut().filter_map(Handed::pad) {
            if pad.engine.due().is_some_and(|due| due <= now_ns) {
                pad.engine.tick(now_ns, &mut out.acts);
                pad.act(desktop, now_ns, &mut out);
            }
        }
        self.stick_buttons(desktop, &mut out);
    }

    /// Has the touchpads and the pointing sticks feel as `pads` says
    /// from here on, `now_ns`.
    pub fn set<L: Link>(&mut self, pads: Pads, now_ns: u64, desktop: &mut Desktop<L>)
    where
        PixmanRenderer: Bind<L::Pixels>,
    {
        self.pads = pads;
        for handed in &mut self.handed {
            handed.right_is_main = pads.right_is_main && !handed.kinds.is(Kinds::TOUCHPAD);
            match &mut handed.feel {
                Feel::Touchpad(pad) => pad.engine.set(pads.touchpad),
                Feel::Stick(stick) => stick.set(pads.stick),
                Feel::Plain => {}
            }
        }
        self.hear_pads(now_ns, desktop);
    }

    /// Whether any touchpad is handed out.
    fn has_pads(&self) -> bool {
        self.handed.iter().any(Handed::is_pad)
    }

    /// Looks again at `now_ns` at whether the touchpads are heard, as
    /// set and with the mice that are plugged in, once inputd has
    /// handed out all it had. Touchpads that are heard no more let go of
    /// what they hold.
    fn hear_pads<L: Link>(&mut self, now_ns: u64, desktop: &mut Desktop<L>)
    where
        PixmanRenderer: Bind<L::Pixels>,
    {
        if !self.settled {
            return;
        }
        let mouse = self.handed.iter().any(Handed::is_mouse);
        if let Some(on) = self.pads_on.set(as_set(self.pads.heard, mouse)) {
            self.switch_pads(on, now_ns, desktop);
        }
    }

    /// The touchpads are heard from `now_ns` if `on`, and otherwise no
    /// more: they let go of what they hold.
    fn switch_pads<L: Link>(&mut self, on: bool, now_ns: u64, desktop: &mut Desktop<L>)
    where
        PixmanRenderer: Bind<L::Pixels>,
    {
        if !on {
            let mut out = Out::default();
            for pad in self.handed.iter_mut().filter_map(Handed::pad) {
                pad.engine.stop(now_ns, &mut out.acts);
                pad.act(desktop, now_ns, &mut out);
            }
            self.stick_buttons(desktop, &mut out);
        }
        if self.has_pads() {
            let now = if on { "heard" } else { "not heard" };
            eprintln!("desktop: the touchpads are {now}");
        }
    }

    /// The touchpads' key was pressed at `now_ns`: they are heard no
    /// more, or again, and a notice says which. Where there is no
    /// touchpad it does nothing.
    fn turn_pads<L: Link>(&mut self, now_ns: u64, desktop: &mut Desktop<L>)
    where
        PixmanRenderer: Bind<L::Pixels>,
    {
        if !self.has_pads() {
            return;
        }
        if let Some(on) = self.pads_on.flip() {
            self.switch_pads(on, now_ns, desktop);
        }
        desktop.pads_turned(now_ns, self.pads_on.on);
    }

    /// Lets go at `now_ns` of the devices `goes` picks, which are gone:
    /// what a touchpad's fingers were doing ends and the buttons it holds
    /// go up, as if it were turned off.
    fn let_go_of<L: Link>(
        &mut self,
        now_ns: u64,
        desktop: &mut Desktop<L>,
        goes: impl Fn(&Handed) -> bool,
    ) where
        PixmanRenderer: Bind<L::Pixels>,
    {
        let mut out = Out::default();
        for handed in self.handed.iter_mut().filter(|handed| goes(handed)) {
            if let Some(pad) = handed.pad() {
                pad.engine.stop(now_ns, &mut out.acts);
                pad.act(desktop, now_ns, &mut out);
            }
        }
        self.handed.retain(|handed| !goes(handed));
        self.stick_buttons(desktop, &mut out);
    }

    /// Tells the pointing stick's rules of the buttons in `out` that a
    /// touchpad's top strip pressed or let go; with no stick they are
    /// the pointer's plain buttons.
    fn stick_buttons<L: Link>(&mut self, desktop: &mut Desktop<L>, out: &mut Out)
    where
        PixmanRenderer: Bind<L::Pixels>,
    {
        let mut stick = self.handed.iter_mut().find_map(|handed| match &mut handed.feel {
            Feel::Stick(stick) => Some(stick),
            _ => None,
        });
        for (time_ns, code, pressed) in out.stick_buttons.drain(..) {
            match &mut stick {
                Some(stick) => {
                    stick.button(time_ns, code, pressed, &mut out.stick);
                    stick_acts(desktop, time_ns, &mut out.stick);
                }
                None => desktop.button(time_ns, code, pressed),
            }
        }
    }

    /// Whether the device at `at` of [`Devices::waited_on`] is a
    /// keyboard of the machine's own, whose typing the touchpads' palm
    /// rules hear of: one of the PS/2 controller, or one connected as a
    /// touchpad is and by the same maker.
    fn built_in(&self, at: usize) -> bool {
        let Some(keyboard) = self.handed.get(at) else { return false };
        let pads = self.handed.iter().filter(|pad| matches!(pad.feel, Feel::Touchpad(_)));
        keyboard.kinds.is(Kinds::KEYBOARD)
            && is_built_in((keyboard.bus, keyboard.vendor), pads.map(|pad| (pad.bus, pad.vendor)))
    }

    /// Asks inputd for the devices again, if that is due at `now_ns`.
    /// `holder` gives a description that names the desktop's holder of
    /// the screens ([`named`]). What inputd answers is taken in when it
    /// comes ([`Devices::inputd_wrote`]).
    pub fn ask_again(&mut self, now_ns: u64, holder: impl FnOnce() -> io::Result<OwnedFd>) {
        if !self.retry.is_due(now_ns) {
            return;
        }
        let asked = holder().and_then(|holder| {
            let inputd = net::connect_now(&self.socket)?;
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

    /// inputd's connection is over at `now_ns`, for `why`. The devices
    /// it handed out are heard on, and inputd is asked again.
    fn inputd_went(&mut self, now_ns: u64, why: &dyn std::fmt::Display) {
        eprintln!(
            "desktop: inputd is away ({why}): the keyboards and pointers it handed out are \
             heard, and it is asked for them again"
        );
        (self.inputd, self.inbox) = (None, Inbox::new());
        for handed in &mut self.handed {
            handed.before = true;
        }
        // From a second on if it had spoken, and ever more slowly if
        // it had not.
        self.retry.failed(now_ns);
    }

    /// Takes in what inputd sent by `now_ns`: devices that came and
    /// went. When an inputd asked again first speaks, the devices of
    /// the one before are let go, and so is every key and button
    /// `desktop` holds: none of them is heard to be released.
    pub fn inputd_wrote<L: Link>(&mut self, now_ns: u64, desktop: &mut Desktop<L>)
    where
        PixmanRenderer: Bind<L::Pixels>,
    {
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
            // It speaks: when it goes it is asked from a second on.
            self.retry = Retry::none();
            if std::mem::take(&mut self.again) {
                eprintln!(
                    "desktop: inputd is back: the keyboards and pointers it hands out are heard \
                     from here on"
                );
            }
            if self.handed.iter().any(|handed| handed.before) {
                self.let_go_of(now_ns, desktop, |handed| handed.before);
                desktop.let_go(now_ns);
                self.settled = false;
            }
            match (record.what, file) {
                (DEVICE, Some(file)) if self.handed.len() < DEVICES_MAX => {
                    match Handed::of(record, file, &self.pads) {
                        Ok(handed) => self.handed.push(handed),
                        Err(error) => {
                            eprintln!("desktop: input device {}: {error}", record.number);
                        }
                    }
                }
                (GONE, _) => {
                    self.let_go_of(now_ns, desktop, |handed| handed.number == record.number);
                }
                (READY, _) => self.settled = true,
                // A device beyond the most, and whatever a later inputd
                // says.
                _ => {}
            }
        }
        // A mouse may have come or gone.
        self.hear_pads(now_ns, desktop);
    }

    /// inputd refused at `now_ns`, for `reason`, a REFUSED_*, and
    /// closed the connection. One that serves as many programs as it
    /// can is asked again, as one of them may go. One that does not
    /// take this desktop's holder or its words is not.
    fn refused(&mut self, now_ns: u64, reason: u32) {
        (self.inputd, self.inbox) = (None, Inbox::new());
        if reason == REFUSED_FULL {
            self.retry.failed(now_ns);
            return;
        }
        eprintln!(
            "desktop: inputd refused, for reason {reason}: the keyboards and pointers that \
             come from here on are not heard"
        );
        self.retry = Retry::none();
    }

    /// The devices wrote whose places in [`Devices::waited_on`] `wrote`
    /// names: what they said is told `desktop`.
    pub fn devices_wrote<L: Link>(
        &mut self,
        wrote: impl IntoIterator<Item = usize>,
        desktop: &mut Desktop<L>,
    ) where
        PixmanRenderer: Bind<L::Pixels>,
    {
        let mut bytes = [0u8; EVENTS * InputEvent::SIZE];
        let mut heard = Vec::new();
        let mut went = Vec::new();
        let mut out = Out::default();
        // The keyboards first: a key that comes in the same wait as a
        // touch is known when the touch is judged.
        let mut wrote: Vec<usize> = wrote.into_iter().collect();
        wrote.sort_by_key(|&at| self.handed.get(at).is_some_and(Handed::is_pad));
        for at in wrote {
            let built_in = self.built_in(at);
            let Some(handed) = self.handed.get_mut(at) else { continue };
            let read = match (&handed.device.file().0).read(&mut bytes) {
                Ok(read) => read,
                Err(error) if matches!(error.kind(), WouldBlock | Interrupted) => continue,
                Err(_) => {
                    // The device went. Its file says so at every wait
                    // from here on, so it is not waited on until inputd
                    // says the same.
                    went.push(handed.number);
                    continue;
                }
            };
            for event in input::wire::events(&bytes[..read]) {
                handed.take(&event, self.pads_on.on, desktop, &mut heard, &mut out);
            }
            let keys_let_go = std::mem::take(&mut out.keys_let_go);
            for pad in self.handed.iter_mut().filter_map(Handed::pad).filter(|_| built_in) {
                for &(time_ns, code, pressed) in &out.typed {
                    pad.engine.key(time_ns, code, pressed);
                }
                if keys_let_go {
                    pad.engine.keys_let_go();
                }
            }
            out.typed.clear();
            if std::mem::take(&mut out.sticks_let_go) {
                for handed in &mut self.handed {
                    if let Feel::Stick(stick) = &mut handed.feel {
                        stick.let_go();
                    }
                }
            }
            self.stick_buttons(desktop, &mut out);
        }
        if !went.is_empty() {
            self.let_go_of(monotonic_ns(), desktop, |handed| went.contains(&handed.number));
            // A mouse may have gone.
            self.hear_pads(monotonic_ns(), desktop);
        }
        if desktop.take_pads_turned() {
            self.turn_pads(monotonic_ns(), desktop);
        }
    }

    /// Lights the lock lights `lights` names, in INPUT_LIGHTS's bits, on
    /// every keyboard.
    pub fn light(&self, lights: u32) {
        // One request lights every keyboard: the first keyboard that is
        // heard and has lights takes it.
        let keyboards = self.handed.iter().filter(|handed| handed.kinds.is(Kinds::KEYBOARD));
        let _ = keyboards.map(|handed| handed.device.light(lights)).find(Result::is_ok);
    }
}

/// A copy of the description `holder` of the desktop's holder of the
/// screens that names it and can do nothing but be passed on, as inputd
/// is sent one.
///
/// # Errors
///
/// When the kernel makes no copy, as with no place left for one.
pub fn named(holder: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    kernel::narrowed(holder, Rights::COPY).map_err(kernel::io_error)
}

/// Tells `desktop` what a device whose axes span `spans` said at
/// `time_ns`.
fn tell<L: Link>(desktop: &mut Desktop<L>, spans: &Spans, time_ns: u64, heard: Heard)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    match heard {
        Heard::Key { code, pressed } => desktop.key(time_ns, code, pressed),
        Heard::Button { code, pressed } => desktop.button(time_ns, code, pressed),
        Heard::Moved { dx, dy } => desktop.moved(time_ns, dx, dy),
        Heard::Points { x, y } => {
            desktop.pointed(time_ns, along(spans[0], x), along(spans[1], y));
        }
        Heard::Wheel { vertical, horizontal } => desktop.wheel(time_ns, vertical, horizontal),
        Heard::LetGo => desktop.let_go(time_ns),
    }
}

/// How far along an axis that spans `span` a device points for
/// `value`: 0 at the least it says, 1 at the most.
fn along(span: Option<(i32, i32)>, value: Option<i32>) -> Option<f64> {
    let (least, most) = span?;
    let span = f64::from(most) - f64::from(least);
    (span > 0.0).then_some((f64::from(value?) - f64::from(least)) / span)
}

/// Tells `desktop` what a pointing stick's motion or button at
/// `time_ns` came to, the acts in `acts`.
fn stick_acts<L: Link>(desktop: &mut Desktop<L>, time_ns: u64, acts: &mut Vec<StickAct>)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    for act in acts.drain(..) {
        match act {
            StickAct::Move { dx, dy } => desktop.stick_moved(time_ns, dx, dy),
            StickAct::Button { code, pressed } => desktop.button(time_ns, code, pressed),
            StickAct::Scroll { dx, dy } => desktop.stick_scrolled(time_ns, dx, dy),
            // windowd goes on scrolling for no stick.
            StickAct::ScrollStop => {
                desktop.scroll_stopped(time_ns, AxisSource::Continuous);
            }
        }
    }
}

/// The surface of the touchpad `device`, whose INPUT_PROP_* bits are
/// `props`; none if it gives no places of fingers.
fn surface(device: &Device<Reached>, props: &[u8]) -> Option<Surface> {
    let axis = |code| {
        let axis = device.axis(code).ok()?;
        Some(touchpad::Axis { min: axis.min, max: axis.max, per_mm: axis.resolution })
    };
    let (x, y) = (axis(ABS_MT_POSITION_X)?, axis(ABS_MT_POSITION_Y)?);
    // Its slots are 0 to the most ABS_MT_SLOT says.
    let most = device.axis(ABS_MT_SLOT).ok().and_then(|slot| usize::try_from(slot.max).ok());
    let slots = most.map_or(1, |most| most.saturating_add(1).min(SLOTS));
    Some(Surface {
        x,
        y,
        slots,
        clickpad: has(props, INPUT_PROP_BUTTONPAD),
        semi_mt: has(props, INPUT_PROP_SEMI_MT),
        top_buttons: has(props, INPUT_PROP_TOPBUTTONPAD),
    })
}

/// Whether the bits `bits`, a byte for each eight codes, have the bit of
/// `code`.
fn has(bits: &[u8], code: u16) -> bool {
    bits.get(usize::from(code / 8)).is_some_and(|byte| byte & (1 << (code % 8)) != 0)
}

/// What the touchpad `device` holds now: read after events were
/// missed, or when it comes. What cannot be read holds nothing.
fn held(device: &Device<Reached>) -> Held {
    let slots = |code| device.slots(code).unwrap_or_default();
    Held {
        ids: slots(ABS_MT_TRACKING_ID),
        x: slots(ABS_MT_POSITION_X),
        y: slots(ABS_MT_POSITION_Y),
        tools: slots(ABS_MT_TOOL_TYPE),
        slot: device.axis(ABS_MT_SLOT).map_or(0, |axis| axis.value),
        keys: device.state(EV_KEY).unwrap_or_default(),
    }
}

/// Whether the touchpads are heard as `heard` sets, with a mouse
/// plugged in if `mouse`.
fn as_set(heard: PadsHeard, mouse: bool) -> bool {
    match heard {
        PadsHeard::On => true,
        PadsHeard::Off => false,
        PadsHeard::OffWithMouse => !mouse,
    }
}

/// Whether a device of `kinds` on `bus` is a mouse that turns the
/// touchpads off where that is set: a pointer of USB or Bluetooth, read
/// `plain`ly, as no touchpad or pointing stick is.
fn is_a_mouse(kinds: Kinds, plain: bool, bus: u16) -> bool {
    kinds.is(Kinds::POINTER) && plain && matches!(bus, BUS_USB | BUS_BLUETOOTH)
}

/// Whether a keyboard on `bus` by `vendor` is the machine's own, beside
/// touchpads on the buses and by the vendors `pads` names: one of the
/// PS/2 controller, or one connected as a touchpad is and by its maker.
fn is_built_in((bus, vendor): (u16, u16), mut pads: impl Iterator<Item = (u16, u16)>) -> bool {
    bus == BUS_I8042 || (vendor != 0 && pads.any(|pad| pad == (bus, vendor)))
}

/// Whether the touchpads are heard: as set, unless their key turned
/// them the other way since what is set last changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PadsOn {
    /// Whether they are heard as set, with the mice there are.
    as_set: bool,
    /// Whether the key turned them the other way since.
    flipped: bool,
    /// Whether they are heard.
    on: bool,
}

impl PadsOn {
    /// Heard, as is built.
    const fn new() -> PadsOn {
        PadsOn { as_set: true, flipped: false, on: true }
    }

    /// What is set, with the mice there are, comes to `as_set`: a
    /// change undoes what the key did. Returns whether the touchpads are
    /// heard, if that changed.
    fn set(&mut self, as_set: bool) -> Option<bool> {
        if as_set != self.as_set {
            (self.as_set, self.flipped) = (as_set, false);
        }
        self.look()
    }

    /// The key was pressed: the other way. Returns whether the
    /// touchpads are heard, as that changed.
    fn flip(&mut self) -> Option<bool> {
        self.flipped = !self.flipped;
        self.look()
    }

    /// Whether the touchpads are heard, if that changed.
    fn look(&mut self) -> Option<bool> {
        let on = self.as_set != self.flipped;
        (on != self.on).then(|| {
            self.on = on;
            on
        })
    }
}

#[cfg(test)]
mod tests {
    use input::abi::BUS_I2C;

    use super::*;

    #[test]
    fn a_mouse_s_two_buttons_are_exchanged_and_one_that_is_held_is_let_go_as_it_was_pressed() {
        let mut main = MainButton::default();
        let button = |code, pressed| Heard::Button { code, pressed };
        assert_eq!(main.exchanged(true, button(BTN_LEFT, true)), button(BTN_RIGHT, true));
        assert_eq!(main.exchanged(false, button(BTN_RIGHT, true)), button(BTN_LEFT, true));
        assert_eq!(main.exchanged(false, button(BTN_LEFT, false)), button(BTN_RIGHT, false));
        assert_eq!(main.exchanged(false, button(BTN_RIGHT, false)), button(BTN_LEFT, false));
        assert_eq!(main.exchanged(false, button(BTN_LEFT, true)), button(BTN_LEFT, true));
        // Every button let go at once, as when events were lost.
        assert_eq!(main.exchanged(true, Heard::LetGo), Heard::LetGo);
        assert_eq!(main.exchanged(true, button(BTN_RIGHT, true)), button(BTN_LEFT, true));
        for heard in [button(BTN_LEFT + 2, true), Heard::Moved { dx: 1, dy: 2 }] {
            assert_eq!(main.exchanged(true, heard), heard);
        }
    }

    #[test]
    fn a_mouse_that_turns_the_touchpads_off_is_a_plain_pointer_of_usb_or_bluetooth() {
        assert!(is_a_mouse(Kinds::POINTER, true, BUS_USB));
        assert!(is_a_mouse(Kinds::POINTER, true, BUS_BLUETOOTH));
        // A pointer of the machine's own, a pointing stick, a touchpad
        // read as one, and a keyboard.
        assert!(!is_a_mouse(Kinds::POINTER, true, BUS_I8042));
        assert!(!is_a_mouse(Kinds::POINTER, false, BUS_USB));
        assert!(!is_a_mouse(Kinds::KEYBOARD, true, BUS_USB));
    }

    #[test]
    fn the_machine_s_own_keyboard_is_the_ps2_one_or_one_beside_its_touchpad() {
        assert!(is_built_in((BUS_I8042, 0), [].into_iter()));
        assert!(is_built_in((BUS_I2C, 0x044e), [(BUS_I2C, 0x044e)].into_iter()));
        assert!(!is_built_in((BUS_USB, 0x046d), [(BUS_I2C, 0x044e)].into_iter()));
        assert!(!is_built_in((BUS_USB, 0), [(BUS_USB, 0)].into_iter()));
    }

    #[test]
    fn the_touchpads_are_heard_as_set_until_the_key_and_a_change_undoes_the_key() {
        assert!(as_set(PadsHeard::On, true));
        assert!(!as_set(PadsHeard::Off, false));
        assert!(as_set(PadsHeard::OffWithMouse, false));
        assert!(!as_set(PadsHeard::OffWithMouse, true));
        let mut pads = PadsOn::new();
        assert_eq!(pads.set(true), None);
        assert_eq!(pads.flip(), Some(false));
        assert_eq!(pads.set(true), None, "the same setting keeps what the key did");
        assert_eq!(pads.flip(), Some(true));
        assert_eq!(pads.flip(), Some(false));
        // A mouse comes: off as set, and the key's turn is undone.
        assert_eq!(pads.set(false), None);
        assert_eq!(pads.flip(), Some(true));
        // It goes: on as set.
        assert_eq!(pads.set(true), None);
        assert_eq!(pads.flip(), Some(false));
        assert_eq!(pads.set(false), None);
        assert_eq!(pads.set(true), Some(true));
    }

    #[test]
    fn a_bit_of_the_bits_is_its_code_s() {
        let bits = [0b0000_0100, 0b0010_0000];
        assert!(has(&bits, 2));
        assert!(has(&bits, 13));
        assert!(!has(&bits, 3));
        assert!(!has(&bits, 40));
    }
}
