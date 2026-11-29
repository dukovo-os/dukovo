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
//! ([`decode`]) and told the desktop.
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

use input::abi::{ABS_X, ABS_Y, InputEvent};
use input::kind::Kinds;
use input::service::{DEVICE, GONE, Inbox, REFUSED, REFUSED_FULL, Record, SOCKET};
use input::{Control, Device};
use radix_abi::capability::Rights;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use sysapi::{fd, kernel, net};

use crate::desktop::Desktop;
use crate::link::Link;
use crate::retry::Retry;
use decode::{Heard, Report};

/// How many events of a device are read at once.
const EVENTS: usize = 64;

/// How many devices are kept at most: one more is left unread. Each
/// takes a place of the list windowd waits on.
const DEVICES_MAX: usize = 64;

/// A device's file.
#[derive(Debug)]
struct Reached(File);

impl Control for Reached {
    fn control(&self, request: u32, argument: u64, buffer: &mut [u8]) -> io::Result<u64> {
        kernel::control(&self.0, request, argument, buffer).map_err(kernel::io_error)
    }
}

/// One device inputd handed out.
#[derive(Debug)]
struct Handed {
    /// inputd's number for it.
    number: u32,
    kinds: Kinds,
    device: Device<Reached>,
    /// The report its file is in the middle of.
    report: Report,
    /// The least and the most each of its axes says, if it points at
    /// places.
    spans: [Option<(i32, i32)>; 2],
    /// Whether an inputd that is gone handed it out. It is heard until
    /// the inputd asked in its place first speaks.
    before: bool,
}

impl Handed {
    fn of(record: Record, file: OwnedFd) -> io::Result<Handed> {
        fd::set_nonblocking(&file, true)?;
        let device = Device::new(Reached(File::from(file)));
        // A device with no such axis, as a mouse, has no span.
        let span = |code| device.axis(code).ok().map(|axis| (axis.min, axis.max));
        let spans = [span(ABS_X), span(ABS_Y)];
        Ok(Handed {
            number: record.number,
            kinds: record.kinds(),
            device,
            report: Report::default(),
            spans,
            before: false,
        })
    }

    /// How far along its axis `at` the device points for `value`: 0 at
    /// the least it says, 1 at the most.
    fn along(&self, at: usize, value: Option<i32>) -> Option<f64> {
        let (least, most) = self.spans[at]?;
        let span = f64::from(most) - f64::from(least);
        (span > 0.0).then_some((f64::from(value?) - f64::from(least)) / span)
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

    /// When inputd is next asked for the devices again, on the
    /// monotonic clock, while it is away.
    pub fn due(&self) -> Option<u64> {
        self.retry.due()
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
                desktop.let_go(now_ns);
                self.handed.retain(|handed| !handed.before);
            }
            match (record.what, file) {
                (DEVICE, Some(file)) if self.handed.len() < DEVICES_MAX => {
                    match Handed::of(record, file) {
                        Ok(handed) => self.handed.push(handed),
                        Err(error) => {
                            eprintln!("desktop: input device {}: {error}", record.number);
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
        for at in wrote {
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
                handed.report.take(&event, &mut heard);
                for heard in heard.drain(..) {
                    tell(desktop, handed, event.time_ns, heard);
                }
            }
        }
        self.handed.retain(|handed| !went.contains(&handed.number));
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

/// Tells `desktop` what `handed` said at `time_ns`.
fn tell<L: Link>(desktop: &mut Desktop<L>, handed: &Handed, time_ns: u64, heard: Heard)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    match heard {
        Heard::Key { code, pressed } => desktop.key(time_ns, code, pressed),
        Heard::Button { code, pressed } => desktop.button(time_ns, code, pressed),
        Heard::Moved { dx, dy } => desktop.moved(time_ns, dx, dy),
        Heard::Points { x, y } => {
            desktop.pointed(time_ns, handed.along(0, x), handed.along(1, y));
        }
        Heard::Wheel { vertical, horizontal } => desktop.wheel(time_ns, vertical, horizontal),
        Heard::LetGo => desktop.let_go(time_ns),
    }
}
