// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of a screen or a window that an app is given
//! (`dukovo_capture_v1`, ADR 1274): who may have them, how many, and until when.
//!
//! **Whoever asks is taken for hostile.** An app says what kinds of thing it
//! wants pictures of, and nothing else. Which app it is comes from its
//! connection, and whether it may from bundled(8)
//! ([`Permissions::may`]). The person picks what it gets, and the app hears
//! neither what else there was nor why it got nothing: `log desktop windowd`
//! has a line that begins with `capture:`, once for each reason.
//!
//! **Only what the person did asks**, and once ([`Acts`]): a key or a button
//! in one of the app's windows in the last second, an act of theirs through
//! their screen reader, or the yes they gave to `screen.capture` in the last
//! seconds ([`Permissions::take_yes`]), as the press that led to that
//! question is over by then. What they did before they had picked for the
//! app's last capture counts for no other.
//!
//! **Its bounds.** The person picks one thing at a time. An app has
//! [`STREAMS_OF_APP`] captures, all apps [`STREAMS_IN_ALL`]; what memory
//! their frames take is bounded in [`memory`], the tokens in [`tokens`].
//!
//! **One color** is another matter: any program may have the person point at
//! one ([`color`]), and is told no more than that.
//!
//! **A capture ends at once** as the session locks or another comes in
//! front, as the permission is taken back and as bundled goes away
//! ([`Captures::settle`]), before the next frame is drawn.
//!
//! **An app that takes no frames costs nothing**: none is drawn while it has
//! every one there is room for ([`Captures::take_stale`]).

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::ffi::CString;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::sync::Arc;

use manifest::bundle::permissions::at_use::Kind::ScreenCapture;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::utils::{Logical, Physical, Point, Rectangle};
use sysapi::time::monotonic_ns;
use window_protocols::capture::{
    Asks, CAPTURE, How, Kind, Pointer, RATE_MOST, Reason, is_token, object, stream,
};

use crate::acts::{ACT, Acts};
use crate::clients::Peer;
use crate::clipboard::input::Inputs;
use crate::log;
use crate::permissions::Permissions;
use crate::shell::Shell;

pub mod color;
pub mod drawing;
mod memory;
pub mod picker;
pub mod sign;
mod tokens;

use color::OfColor;
use drawing::{Changed, Drawing};
use tokens::Tokens;

/// How many captures an app has at a time: a call that shares two windows
/// and shows the person small pictures of both.
const STREAMS_OF_APP: usize = 4;

/// How many captures a program has that it has not destroyed, also those that
/// ended or that it never got: each is an object that windowd keeps for it.
/// Many times what an app has at a time, as it may destroy one late.
const OBJECTS_MOST: usize = 64;

/// How many captures there are at a time. Each may have a frame drawn for
/// it as often as the screen shows one.
const STREAMS_IN_ALL: usize = 16;

/// How many areas a frame says that it changed at the most. One with more
/// says that all of it did.
const CHANGED_MOST: usize = 64;

/// How many times in a row a capture may fail to be drawn. A program that
/// spoils its pixels is let go meanwhile.
const MISSED_MOST: u32 = 3;

/// How many processes and reasons the log's lines are remembered for.
const SAID_MOST: usize = 256;

const SECOND_NS: u64 = 1_000_000_000;

/// How much sooner than an app's rate has it a frame may come: a screen's
/// frames are not a whole number of nanoseconds apart, and one that is a
/// moment early would wait for the next.
const EARLY_NS: u64 = 1_000_000;

/// What a capture is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The screen of this name.
    Screen(String),
    /// The window of this surface.
    Window(ObjectId),
    /// These pixels of the screen of this name.
    Area(String, Rectangle<i32, Physical>),
}

impl Source {
    fn kind(&self) -> Kind {
        match self {
            Source::Screen(_) => Kind::Screen,
            Source::Window(_) => Kind::Window,
            Source::Area(..) => Kind::Area,
        }
    }
}

/// Who asks, as its connection says.
struct Who {
    program: ClientId,
    process: u64,
    /// The bundle's ID, if the program is an app.
    bundle: Option<String>,
}

impl Who {
    fn of(handle: &Handle, program: ClientId) -> Who {
        let data: Option<Arc<dyn ClientData>> = handle.get_client_data(program.clone()).ok();
        let peer = data.as_ref().and_then(|data| data.downcast_ref::<Peer>());
        Who {
            program,
            process: peer.map_or(0, |peer| peer.who.process),
            bundle: peer.and_then(Peer::app).map(str::to_owned),
        }
    }
}

/// Why an app is given nothing, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Why {
    NoApp,
    NotAllowed,
    Away,
    NoPress,
    Picking,
    Many,
    NoToken,
}

impl Why {
    fn words(self) -> &'static str {
        match self {
            Why::NoApp => "it is no app",
            Why::NotAllowed => "it may not use screen.capture, or it does not ask for permissions",
            Why::Away => "the session is locked or not in front",
            Why::NoPress => {
                "it names no key or button event that it was sent in the last second, or one that \
                 it captured with before"
            }
            Why::Picking => "the person picks for another capture, or a color",
            Why::Many => "it has as many captures as it may, or all apps do",
            Why::NoToken => "its token stands for nothing",
        }
    }

    fn reason(self) -> Reason {
        match self {
            Why::NoApp | Why::NotAllowed => Reason::NotAllowed,
            Why::Away | Why::NoPress | Why::Picking | Why::Many => Reason::NotNow,
            Why::NoToken => Reason::Gone,
        }
    }
}

/// A capture that has not ended.
#[derive(Debug)]
struct Capture {
    object: ObjectId,
    process: u64,
    bundle: String,
    asks: Asks,
    /// What it is of: none while the person picks.
    source: Option<Source>,
    /// The number of the last frame, and when that was drawn.
    last: Option<(u32, u64)>,
    /// Its picture as it was last drawn, in the memory of its frames.
    drawing: Drawing,
    /// When it was last looked at whether what it is of changed.
    looked_ns: Option<u64>,
    /// Whether that may have changed since then.
    stale: bool,
    /// How many times in a row it could not be drawn.
    missed: u32,
}

impl Capture {
    /// The soonest that the app wants its next frame, and that it is looked
    /// at again: a mouse may move the pointer a thousand times a second.
    fn after(&self) -> u64 {
        let next = |at: u64, rate: u32| at + SECOND_NS / u64::from(rate) - EARLY_NS;
        let looked = self.looked_ns.map_or(0, |at| next(at, RATE_MOST));
        match (self.last, self.asks.max_rate) {
            (Some((_, at)), rate @ 1..) => next(at, rate).max(looked),
            _ => looked,
        }
    }

    /// Whether there is a frame for it, as soon as the app wants one: not
    /// while the app has as many as there is room for.
    fn takes(&self) -> bool {
        self.source.is_some() && self.drawing.is_free()
    }
}

/// A capture that waits for the person to pick what it is of.
#[derive(Clone, Copy, Debug)]
pub struct Picking<'a> {
    pub object: &'a ObjectId,
    pub process: u64,
    /// The ID of the app.
    pub bundle: &'a str,
    pub asks: &'a Asks,
}

/// A capture that is to be looked at again.
#[derive(Debug)]
pub struct Stale {
    pub object: ObjectId,
    /// The ID of its app.
    pub app: String,
    pub source: Source,
    /// Where its app wants the pointer.
    pub pointer: Pointer,
}

/// Every capture there is.
#[derive(Debug)]
pub struct Captures {
    display: DisplayHandle,
    all: Vec<Capture>,
    tokens: Tokens,
    acts: Acts,
    /// The color that the person points at for a program, if one wants it.
    color: Option<color::Wanted>,
    /// How many objects of captures and colors each program has.
    objects: HashMap<ClientId, usize>,
    /// What the log says already, of which process.
    said: BTreeSet<(u64, Why)>,
    /// Whether the session is locked or not in front.
    away: bool,
    /// Where the pointer was as the captures were last looked at.
    pointed: Point<f64, Logical>,
}

impl Captures {
    /// None, for a desktop that serves on `display`.
    pub fn new(display: &DisplayHandle) -> Captures {
        Captures {
            display: display.clone(),
            all: Vec::new(),
            tokens: Tokens::default(),
            acts: Acts::default(),
            color: None,
            objects: HashMap::new(),
            said: BTreeSet::new(),
            away: false,
            pointed: Point::default(),
        }
    }

    /// Sends the event `opcode` to `object`. One whose program is gone hears
    /// nothing.
    fn tell(
        &self,
        object: &ObjectId,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>,
    ) {
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        let _ = self.display.backend_handle().send_event(event);
    }

    fn tell_ended(&self, object: &ObjectId, reason: Reason) {
        self.tell(object, stream::ENDED, [Argument::Uint(reason as u32)]);
    }

    /// Whether `who` gets a capture at `now_ns` after the event `serial`: its
    /// bundle's ID if so.
    fn consider(
        &mut self,
        now_ns: u64,
        who: &Who,
        serial: u32,
        (inputs, permissions): (&Inputs, &mut Permissions),
    ) -> Result<String, Why> {
        let bundle = who.bundle.clone().ok_or(Why::NoApp)?;
        if !permissions.may(who.process, ScreenCapture) {
            return Err(Why::NotAllowed);
        }
        if self.away {
            return Err(Why::Away);
        }
        if self.asks_the_person() {
            return Err(Why::Picking);
        }
        let of_app = self.all.iter().filter(|capture| capture.bundle == bundle).count();
        if of_app >= STREAMS_OF_APP || self.all.len() >= STREAMS_IN_ALL {
            return Err(Why::Many);
        }
        let mut pressed = self.acts.count(inputs, (&bundle, &who.program), serial, now_ns);
        if serial == ACT && !pressed {
            // One that came before a press it captured with is used up too.
            let yes = permissions.take_yes(now_ns, who.process, ScreenCapture);
            pressed = yes.is_some_and(|at| self.acts.is_unused(&bundle, at));
        }
        pressed.then_some(bundle).ok_or(Why::NoPress)
    }

    /// Whether the person picks for a capture, or points at a color.
    fn asks_the_person(&self) -> bool {
        self.color.is_some() || self.all.iter().any(|capture| capture.source.is_none())
    }

    /// Counts one more object of `program`, if it may have another.
    fn made(&mut self, program: ClientId) -> bool {
        let count = self.objects.entry(program).or_default();
        *count += 1;
        *count <= OBJECTS_MOST
    }

    /// An object of `program` is gone.
    fn unmade(&mut self, program: ClientId) {
        if let Entry::Occupied(mut count) = self.objects.entry(program) {
            *count.get_mut() -= 1;
            if *count.get() == 0 {
                count.remove();
            }
        }
    }

    /// The capture `object` of `who` gets nothing, which the log says once.
    fn refuse(&mut self, object: &ObjectId, who: &Who, why: Why) {
        self.tell_ended(object, why.reason());
        self.say_refused(who, why, "captures nothing");
    }

    /// The log says once that `who` is refused what `what` says, and `why`.
    fn say_refused(&mut self, who: &Who, why: Why, what: &str) {
        if self.said.len() >= SAID_MOST {
            self.said.clear();
        }
        if self.said.insert((who.process, why)) {
            let bundle = who.bundle.as_deref().unwrap_or("a program");
            log::say(&format!(
                "capture: {bundle} (process {}) {what}: {}",
                who.process,
                why.words()
            ));
        }
    }

    /// `who` asks for `asks` with `object` at `now_ns`, after the event
    /// `serial`: the person picks, or it hears that they do not. With a token
    /// it streams what that stands for.
    fn ask(
        &mut self,
        now_ns: u64,
        (who, object): (&Who, ObjectId),
        (asks, token): (Asks, Option<&str>),
        serial: u32,
        knows: (&Inputs, &mut Permissions),
    ) {
        let considered = self.consider(now_ns, who, serial, knows).and_then(|bundle| {
            let source = match token {
                Some(token) => Some(self.tokens.take(&bundle, token).ok_or(Why::NoToken)?),
                None => None,
            };
            Ok((bundle, source))
        });
        match considered {
            Ok((bundle, source)) => {
                self.all.push(Capture {
                    object: object.clone(),
                    process: who.process,
                    bundle,
                    asks,
                    source: None,
                    last: None,
                    drawing: Drawing::default(),
                    looked_ns: None,
                    stale: true,
                    missed: 0,
                });
                if let Some(source) = source {
                    self.choose(&object, source);
                }
            }
            Err(why) => self.refuse(&object, who, why),
        }
    }

    fn place(&self, object: &ObjectId) -> Option<usize> {
        self.all.iter().position(|capture| capture.object == *object)
    }

    /// The capture for which the person is to pick.
    pub fn picking(&self) -> Option<Picking<'_>> {
        let Capture { object, process, bundle, asks, .. } =
            self.all.iter().find(|capture| capture.source.is_none())?;
        Some(Picking { object, process: *process, bundle, asks })
    }

    /// Every capture that has its source, with the ID of its app.
    pub fn sources(&self) -> impl Iterator<Item = (&ObjectId, &str, &Source)> {
        self.all.iter().filter_map(|capture| {
            Some((&capture.object, &*capture.bundle, capture.source.as_ref()?))
        })
    }

    /// What each app streams, in the order they began: the process and the ID
    /// of the app, and what of. One picture is there and gone.
    pub fn streams(&self) -> impl Iterator<Item = (u64, &str, &Source)> {
        let streams = self.all.iter().filter(|capture| capture.asks.how == How::Stream);
        streams.filter_map(|capture| {
            Some((capture.process, &*capture.bundle, capture.source.as_ref()?))
        })
    }

    /// The person stops what the app `bundle` captures. What they picked for
    /// it is forgotten too, or its next press would have it go on.
    pub fn stop(&mut self, bundle: &str) {
        let its = |capture: &&Capture| capture.bundle == bundle && capture.source.is_some();
        let its: Vec<_> = self.all.iter().filter(its).map(|it| it.object.clone()).collect();
        for object in its {
            self.end(&object, Reason::Stopped);
        }
        self.tokens.forget(|of| of == bundle);
    }

    /// The capture `object` is of `source` from now on.
    pub fn choose(&mut self, object: &ObjectId, source: Source) {
        let Some(at) = self.place(object) else { return };
        let capture = &mut self.all[at];
        let kind = source.kind();
        capture.source = Some(source.clone());
        self.acts.over(&capture.bundle);
        let token = match capture.asks.how {
            How::Picture => Ok(String::new()),
            How::Stream => self.tokens.make(&capture.bundle, source),
        };
        match token.map(|token| CString::new(token).unwrap_or_default()) {
            Ok(token) => {
                let args = [Argument::Uint(kind as u32), Argument::Str(Some(Box::new(token)))];
                self.tell(object, stream::CHOSEN, args);
            }
            Err(error) => {
                log::say(&format!("capture: no token can be made: {error}"));
                self.end(object, Reason::Failed);
            }
        }
    }

    /// The person picks no more for `capture`, if they did.
    fn over(&mut self, capture: &Capture) {
        if capture.source.is_none() {
            self.acts.over(&capture.bundle);
        }
    }

    /// The capture `object` has no more frames, for `reason`.
    pub fn end(&mut self, object: &ObjectId, reason: Reason) {
        if let Some(at) = self.place(object) {
            let capture = self.all.remove(at);
            self.over(&capture);
            self.tell_ended(object, reason);
        }
    }

    /// The window of `surface` has other contents, whether it shows or not.
    pub fn committed(&mut self, surface: &ObjectId) {
        let is = |source: &Source| matches!(source, Source::Window(of) if of == surface);
        for capture in self.all.iter_mut().filter(|it| it.source.as_ref().is_some_and(is)) {
            capture.stale = true;
        }
    }

    /// The captures of which a frame is to be drawn at `now_ns` if what they
    /// are of changed: what of, and where they want the pointer, which is at
    /// `pointer`. `drew` says whether a frame of the screens was drawn. One
    /// whose app has as many frames as there is room for, or wants its next
    /// later, is not among them, and is once that is over.
    pub fn take_stale(
        &mut self,
        now_ns: u64,
        drew: bool,
        pointer: Point<f64, Logical>,
    ) -> Vec<Stale> {
        let moved = std::mem::replace(&mut self.pointed, pointer) != pointer;
        let mut stale = Vec::new();
        for capture in &mut self.all {
            capture.stale |= drew || moved && capture.asks.pointer != Pointer::Hidden;
            if capture.stale && capture.takes() && now_ns >= capture.after() {
                capture.stale = false;
                capture.looked_ns = Some(now_ns);
                stale.extend(capture.source.clone().map(|source| Stale {
                    object: capture.object.clone(),
                    app: capture.bundle.clone(),
                    source,
                    pointer: capture.asks.pointer,
                }));
            }
        }
        stale
    }

    /// When a capture is to be drawn that may have changed, if one is, with
    /// the pointer at `pointer`.
    pub fn due(&self, pointer: Point<f64, Logical>) -> Option<u64> {
        let moved = pointer != self.pointed;
        let stale = |of: &Capture| of.stale || moved && of.asks.pointer != Pointer::Hidden;
        let due = self.all.iter().filter(|capture| stale(capture) && capture.takes());
        due.map(Capture::after).min()
    }

    /// The picture of the capture `object` as it was last drawn, to draw what
    /// changed, and how many bytes its frames may have beside those of the
    /// others. [`Captures::drawn`] has it back.
    pub fn take_drawing(&mut self, object: &ObjectId) -> (Drawing, usize) {
        let Some(at) = self.place(object) else { return Default::default() };
        let drawing = std::mem::take(&mut self.all[at].drawing);
        let taken = |of: &dyn Fn(&Capture) -> bool| -> usize {
            self.all.iter().filter(|capture| of(capture)).map(|it| it.drawing.len()).sum()
        };
        let bundle = &self.all[at].bundle;
        let of_app = memory::MOST_OF_APP.saturating_sub(taken(&|other| other.bundle == *bundle));
        (drawing, of_app.min(memory::MOST_IN_ALL.saturating_sub(taken(&|_| true))))
    }

    /// Has the `drawing` of the capture `object` back, and gives its app the
    /// frame if `changed` says that anything in it did. A capture of one
    /// picture is done with it.
    ///
    /// One that could not be drawn, as when a program cut its pixels short, is
    /// drawn anew, and ends after [`MISSED_MOST`] times in a row.
    pub fn drawn<E: std::fmt::Display>(
        &mut self,
        now_ns: u64,
        object: &ObjectId,
        drawing: Drawing,
        changed: Result<Changed, E>,
    ) {
        let Some(at) = self.place(object) else { return };
        let capture = &mut self.all[at];
        capture.drawing = drawing;
        let changed = match changed {
            Ok(changed) => changed,
            Err(why) => {
                capture.missed += 1;
                capture.stale = true;
                if capture.missed >= MISSED_MOST {
                    log::say(&format!("capture: {} captures no more: {why}", capture.bundle));
                    self.end(object, Reason::Failed);
                }
                return;
            }
        };
        capture.missed = 0;
        let number = capture.last.map_or(0, |(number, _)| number.wrapping_add(1));
        let given = changed.and_then(|changed| Some((changed, capture.drawing.give(number)?)));
        let Some((changed, frame)) = given else { return };
        capture.last = Some((number, now_ns));
        let Asks { how, pointer, .. } = capture.asks;
        // The bound of all memory is far below 4 GiB, so each number of bytes
        // is one of the protocol's, and inside a picture nothing is below
        // zero.
        if let Some((memory, size)) = &frame.memory {
            let args = [Argument::Fd(memory.as_raw_fd()), Argument::Uint(*size as u32)];
            self.tell(object, stream::MEMORY, args);
        }
        for area in changed {
            let numbers = [area.loc.x, area.loc.y, area.size.w, area.size.h];
            self.tell(object, stream::CHANGED, numbers.map(|of| Argument::Uint(of as u32)));
        }
        if pointer == Pointer::Beside {
            let (x, y) = frame.pointer.unwrap_or_default();
            let shown = Argument::Uint(frame.pointer.is_some().into());
            self.tell(object, stream::POINTER, [Argument::Int(x), Argument::Int(y), shown]);
        }
        let (width, height) = (frame.size.w as u32, frame.size.h as u32);
        // The time's halves are the 32 bits each cast takes.
        let numbers = [
            number,
            frame.offset as u32,
            width,
            height,
            width * 4,
            (now_ns >> 32) as u32,
            now_ns as u32,
            stream::SRGB,
        ];
        self.tell(object, stream::FRAME, numbers.map(Argument::Uint));
        if how == How::Picture {
            self.end(object, Reason::Done);
        }
    }

    /// Ends what may not go on, with the session `locked` and this desktop in
    /// `front` or not. What the person picked for an app that `permissions`
    /// says may not capture is forgotten.
    pub fn settle(&mut self, permissions: &Permissions, locked: bool, front: bool) {
        self.away = locked || !front;
        let away = self.away;
        let may = |capture: &Capture| permissions.may(capture.process, ScreenCapture);
        let over: Vec<_> = self.all.extract_if(.., |capture| away || !may(capture)).collect();
        let reason = if away { Reason::Away } else { Reason::TakenBack };
        if let Some(wanted) = self.color.as_ref().filter(|_| away) {
            self.end_color(&wanted.object.clone(), Reason::Away);
        }
        for capture in over {
            self.over(&capture);
            self.tell_ended(&capture.object, reason);
        }
        self.tokens.forget(|bundle| permissions.refuses(bundle, ScreenCapture));
    }

    /// The app gave the frame `number` of the capture `object` back.
    fn release(&mut self, object: &ObjectId, number: u32) {
        if let Some(at) = self.place(object) {
            self.all[at].drawing.release(number);
        }
    }

    /// The object `id` is gone, or its program is.
    fn gone(&mut self, id: &ObjectId) {
        if let Some(at) = self.place(id) {
            let capture = self.all.remove(at);
            self.over(&capture);
        }
    }
}

/// What a program that has the global is given.
#[derive(Debug)]
struct Offer;

/// A capture of its.
#[derive(Debug)]
struct OfOne;

/// Offers the global on `display`. It stays for as long as the display
/// does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    let handle = display.backend_handle();
    handle.create_global::<Shell>(&CAPTURE, CAPTURE.version, Arc::new(Offer))
}

impl GlobalHandler<Shell> for Offer {
    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _id: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

/// A request of the global, read.
struct Asked<'a> {
    object: ObjectId,
    asks: Asks,
    token: Option<&'a str>,
    serial: u32,
}

/// Reads the arguments of the request `opcode`.
///
/// # Errors
///
/// The number of the protocol's error, and what it says.
fn read(opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) -> Result<Asked<'_>, (u32, CString)> {
    let bad_value = || (object::BAD_VALUE, c"an argument is none of the protocol's".to_owned());
    match (opcode, args) {
        (object::PICK, [Argument::NewId(object), numbers @ ..]) => {
            let &[
                Argument::Uint(sources),
                Argument::Uint(how),
                Argument::Uint(pointer),
                Argument::Uint(rate),
                Argument::Uint(serial),
            ] = numbers
            else {
                return Err(bad_value());
            };
            let asks = Asks::of([sources, how, pointer, rate]).ok_or_else(bad_value)?;
            Ok(Asked { object: object.clone(), asks, token: None, serial })
        }
        (
            object::RESTORE,
            [
                Argument::NewId(object),
                Argument::Str(Some(token)),
                Argument::Uint(pointer),
                Argument::Uint(rate),
                Argument::Uint(serial),
            ],
        ) => {
            let text = token.to_str().ok().filter(|text| is_token(text.as_bytes()));
            let bad = || (object::BAD_TOKEN, c"it is no token of windowd's".to_owned());
            let token = Some(text.ok_or_else(bad)?);
            // The token says what it is of, so nothing is picked by its kind.
            let numbers = [Kind::Screen as u32, How::Stream as u32, *pointer, *rate];
            let asks = Asks::of(numbers).ok_or_else(bad_value)?;
            Ok(Asked { object: object.clone(), asks, token, serial: *serial })
        }
        _ => Err(bad_value()),
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        if request.opcode == object::DESTROY {
            return None;
        }
        if !shell.captures.made(client.clone()) {
            let said = c"the program has as many captures as it may";
            handle.post_error(request.sender_id, object::TOO_MANY, said.to_owned());
            return Some(Arc::new(OfOne));
        }
        if request.opcode == object::PICK_COLOR {
            match color::read(&request.args) {
                Ok(asked) => {
                    let who = Who::of(handle, client);
                    let inputs = &shell.clipboard.inputs;
                    shell.captures.ask_color(monotonic_ns(), &who, asked, inputs);
                }
                Err((error, said)) => handle.post_error(request.sender_id, error, said),
            }
            return Some(Arc::new(OfColor));
        }
        match read(request.opcode, &request.args) {
            Ok(Asked { object, asks, token, serial }) => {
                let who = Who::of(handle, client);
                let knows = (&shell.clipboard.inputs, &mut shell.permissions);
                let asker = (&who, object);
                shell.captures.ask(monotonic_ns(), asker, (asks, token), serial, knows);
            }
            Err((error, said)) => handle.post_error(request.sender_id, error, said),
        }
        Some(Arc::new(OfOne))
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _id: ObjectId,
    ) {
    }
}

impl ObjectData<Shell> for OfOne {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy` has no arguments and is told of in `destroyed`.
        if let (stream::RELEASE, &[Argument::Uint(number)]) = (request.opcode, &request.args[..]) {
            shell.captures.release(&request.sender_id, number);
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        id: ObjectId,
    ) {
        shell.captures.unmade(client);
        shell.captures.gone(&id);
    }
}
