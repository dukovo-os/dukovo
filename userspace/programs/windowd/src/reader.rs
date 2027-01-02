// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's screen reader, as windowd serves it
//! (`dukovo_reader_v1`, ADR 0881).
//!
//! The reader is a program of its own, desktop-reader(8), which windowd
//! starts with one end of a pair of sockets ([`child`]). The global
//! shows on that connection and on no other. Through it the reader is
//! told of the windows, of which has the keyboard, and of the keys
//! pressed with the reader key held; it is passed what the windows'
//! programs say they hold ([`crate::access`]), and what windowd shows
//! of its own as the tree of window 0 ([`own`]). What it has said and
//! shown on a braille display is kept here until the session passes it
//! to consoled ([`screen_loan::borrowed`]), which alone speaks to the person.
//!
//! The reader is told what the desktop is like after each thing that
//! changed it, in one place ([`settle`]): nothing in the window
//! manager knows that a reader listens.
//!
//! It is never told what a person types into a program: of a key that
//! goes to one it hears [`Went`], which is no more than the consoles'
//! reader makes of a key (ADR 0884).
//!
//! The protocol is spoken from the tables of `window-protocols`, with
//! no code written by a tool.

pub mod child;
pub mod own;

use std::ffi::{CStr, CString};
use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::sync::Arc;

use crate::access::Described;
use crate::clients::{self, Peer, Serves};
use crate::scene::ReadIn;
use crate::shell::{Shell, app_of};
use crate::shell_protocol::surfaces::Surfaces;
use crate::windows::layouts::Layout;
use crate::windows::zones::{Fills, Level, Place, Side, Zone};
use crate::windows::{Framed, Windows};
use display::loan::reader::{Rows, Screen, Shape, Speech, TEXT_MAX};
use reading::tree::{Say, Update};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::utils::{Logical, Point, Rectangle};
use sysapi::memory::MemoryFile;
use window_protocols::accessibility::{Action, wanted};
pub use window_protocols::reader::Typed as Went;
use window_protocols::reader::{self as protocol, HELD_SHIFT, HOW_NOW, Kind, READER};
use window_protocols::reader::{event, request};

use own::{Asking, Own};

/// How many things the reader has asked to have said may wait for the
/// session to pass them on. Of more, a plain one is dropped.
const SPEECH_MOST: usize = 64;

/// How long a window's title and its program's name are at most as the
/// reader is told them: a program chooses both, and an event holds
/// fewer than 4096 bytes.
const NAME_MAX: usize = 512;

/// Further than any window reaches: the mark's rectangle is kept
/// within this of its window's corner.
pub const FAR: i32 = 1 << 20;

/// A window the reader was told of.
#[derive(Debug)]
struct Known {
    /// The number the reader knows it by.
    number: u32,
    /// The window, or the panel of desktopd's that it is a window as.
    what: Described,
    /// Its title and its program's name, as the reader was told them.
    title: String,
    program: String,
    /// What it filled of its screen, whether it was off the screens,
    /// and the place of its screen among the screens, when the desktop
    /// was last settled.
    shape: (Fills, bool, usize),
}

/// What windowd keeps for the screen reader.
#[derive(Debug)]
pub struct Reader {
    display: DisplayHandle,
    /// The reader's object, while it has bound the global, and the
    /// version it is spoken in.
    object: Option<ObjectId>,
    version: u32,
    known: Vec<Known>,
    /// The number the last window was given.
    last: u32,
    /// The window it was last told has the keyboard, and whether it
    /// was last told the desktop is in front.
    keyboard: Option<u32>,
    front: Option<bool>,
    /// The desktop each screen showed when the desktop was last
    /// settled, by the screen's name.
    desks: Vec<(String, usize)>,
    /// windowd's own tree as it was last sent, and the serial of that.
    own: Vec<u8>,
    own_serial: u32,
    /// The notices the reader has been told show.
    notices: Vec<String>,
    /// The AI clients the reader has been told act, by number.
    acting: Vec<u32>,
    /// The card the reader has been told shows.
    card: Option<Asking>,
    /// What a key of the desktop's did, to be said when the desktop
    /// next settles.
    did: Vec<String>,
    /// Whether every window's program is asked where the thing with
    /// the keyboard and the text cursor are (`wanted`'s spot): the
    /// magnifier follows them, whether a reader listens or not (ADR
    /// 0886).
    spots: bool,
    /// What it asked to have said, until the session takes it.
    speech: Vec<Speech>,
    /// The text screen it is sending, and the last one that came
    /// whole, until the session takes it.
    rows: Rows,
    screen: Option<Screen>,
    /// Where it reads: a window's number, or 0 for the desktop, and a
    /// rectangle from that one's corner.
    mark: Option<(u32, Rectangle<i32, Logical>)>,
}

/// `text` as an argument of an event, cut to [`NAME_MAX`] bytes.
fn text(text: &str) -> Argument<ObjectId, RawFd> {
    let mut end = text.len().min(NAME_MAX);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    // A zero byte ends a string of the protocol's.
    let whole: Vec<u8> = text.as_bytes()[..end].iter().copied().filter(|&byte| byte != 0).collect();
    Argument::Str(Some(Box::new(CString::new(whole).unwrap_or_default())))
}

/// The name of `zone`, as it is said.
pub fn zone_name(zone: Zone) -> &'static str {
    match zone {
        Zone::Half(Side::Left) => "left half",
        Zone::Half(Side::Right) => "right half",
        Zone::Quarter(Side::Left, Level::Upper) => "top left quarter",
        Zone::Quarter(Side::Right, Level::Upper) => "top right quarter",
        Zone::Quarter(Side::Left, Level::Lower) => "bottom left quarter",
        Zone::Quarter(Side::Right, Level::Lower) => "bottom right quarter",
        Zone::Third(Place::Left) => "left third",
        Zone::Third(Place::Middle) => "middle third",
        Zone::Third(Place::Right) => "right third",
    }
}

/// The name of `layout`, as it is said.
fn layout_name(layout: Layout) -> &'static str {
    match layout {
        Layout::Halves => "two halves",
        Layout::TwoThirds => "two thirds and one third",
        Layout::Columns => "three columns",
        Layout::Quarters => "four quarters",
        Layout::Stacked => "one large and two stacked",
        Layout::Middle => "a wide middle and two sides",
    }
}

/// Where `zone` lies in a layout, as it is said: how large it is, the
/// layout's name says.
fn place_name(zone: Zone) -> &'static str {
    match zone {
        Zone::Half(Side::Left) | Zone::Third(Place::Left) => "left",
        Zone::Half(Side::Right) | Zone::Third(Place::Right) => "right",
        Zone::Third(Place::Middle) => "middle",
        Zone::Quarter(Side::Left, Level::Upper) => "top left",
        Zone::Quarter(Side::Right, Level::Upper) => "top right",
        Zone::Quarter(Side::Left, Level::Lower) => "bottom left",
        Zone::Quarter(Side::Right, Level::Lower) => "bottom right",
    }
}

/// What the reader calls the window `framed` of `windows`: its title, and of
/// one that lies in a place of another window in which one that is.
fn name_of(windows: &Windows, framed: &Framed) -> String {
    let title = framed.title_shown().into_owned();
    let holder = windows.parent(&framed.window).filter(|_| framed.in_pane());
    let holder = holder.and_then(|holder| windows.framed(holder)).map(Framed::title_shown);
    match holder.filter(|holder| !holder.is_empty()) {
        Some(holder) => format!("{title}, in {holder}"),
        None => title,
    }
}

/// What a window fills, whether it is off the screens, and the place
/// of its screen among `windows`' screens.
fn shape_of(windows: &Windows, framed: &Framed) -> (Fills, bool, usize) {
    let frame = framed.frame();
    let middle = frame.loc + frame.size.downscale(2).to_point();
    let screens = windows.screens();
    let on = screens.iter().position(|(_, area)| area.contains(middle));
    (framed.fills(), framed.minimized(), on.unwrap_or(0))
}

/// What is said of a window whose shape went from `before` to `now`
/// on a desktop of `screens` screens: nothing of one that stayed as it
/// was, or that shows again.
fn shape_words(
    (before, was_off, was_on): (Fills, bool, usize),
    now: (Fills, bool, usize),
    screens: usize,
) -> Option<String> {
    let (fills, off, on) = now;
    if off != was_off {
        return off.then(|| "minimized".to_owned());
    }
    if fills != before {
        return Some(match fills {
            Fills::Nothing => "restored".to_owned(),
            Fills::Zone(zone) => zone_name(zone).to_owned(),
            Fills::All => "maximized".to_owned(),
            Fills::Screen => "full screen".to_owned(),
        });
    }
    (on != was_on && screens > 1).then(|| format!("screen {}", on + 1))
}

impl Reader {
    /// What windowd keeps for a reader of the desktop on `display`:
    /// none listens yet.
    pub fn new(display: &DisplayHandle) -> Reader {
        Reader {
            display: display.clone(),
            object: None,
            version: 1,
            known: Vec::new(),
            last: 0,
            keyboard: None,
            front: None,
            desks: Vec::new(),
            own: Vec::new(),
            own_serial: 0,
            notices: Vec::new(),
            acting: Vec::new(),
            card: None,
            did: Vec::new(),
            spots: false,
            speech: Vec::new(),
            rows: Rows::default(),
            screen: None,
            mark: None,
        }
    }

    /// Whether a reader listens: it has bound the global.
    pub fn listens(&self) -> bool {
        self.object.is_some()
    }

    /// What is wanted of the program of `what` now
    /// (`dukovo_accessible_v1.wanted`): its tree, once a reader that
    /// listens was told of the window, and the spot while the
    /// magnifier follows it.
    pub fn listens_to(&self, what: &Described) -> u32 {
        let tree = if self.number_of(what).is_some() { wanted::TREE } else { 0 };
        tree | self.spot()
    }

    /// The spot, as `wanted` has it, while it is wanted.
    fn spot(&self) -> u32 {
        if self.spots { wanted::SPOT } else { 0 }
    }

    /// The magnifier follows the thing with the keyboard and the text
    /// cursor from now on, if `wants`, or does not: the program of
    /// each window of `windows` and of each panel of `panels` is told.
    pub fn want_spots(&mut self, windows: &Windows, panels: &Surfaces, wants: bool) {
        if self.spots == wants {
            return;
        }
        self.spots = wants;
        let windows = windows.by_use().into_iter();
        let windows = windows.map(|framed| Described::Window(framed.window.clone()));
        for what in windows.chain(panels.all_described()) {
            what.accessible().want(&self.display, self.listens_to(&what));
        }
    }

    /// The number the reader knows `what` by, if it was told of it.
    pub fn number_of(&self, what: &Described) -> Option<u32> {
        self.object.as_ref()?;
        self.known.iter().find(|known| known.what == *what).map(|known| known.number)
    }

    /// Sends the reader the event `opcode` with `args`, if one listens.
    fn send(&self, opcode: u16, args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>) {
        let Some(object) = &self.object else { return };
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        // A reader that is gone hears nothing.
        let _ = self.display.backend_handle().send_event(event);
    }

    /// Whether the reader takes updates in pieces and actions with an
    /// argument: it speaks version 2.
    pub fn takes_parts(&self) -> bool {
        self.version >= protocol::PARTS_SINCE
    }

    /// Tells the reader that the program of the window `number`
    /// describes it in `version` of `dukovo_accessible_v1`, if the
    /// reader hears of versions.
    pub fn speaks(&self, number: u32, version: u32) {
        if self.takes_parts() {
            self.send(event::SPEAKS, [Argument::Uint(number), Argument::Uint(version)]);
        }
    }

    /// Passes the piece of an update in the first `size` bytes of
    /// `file` on to the reader, as a piece of the next update of the
    /// window `number`.
    pub fn pass_part(&self, number: u32, file: &OwnedFd, size: u32) {
        let args = [Argument::Uint(number), Argument::Fd(file.as_raw_fd()), Argument::Uint(size)];
        self.send(event::TREE_PART, args);
    }

    /// Passes the update in the first `size` bytes of `file` on to the
    /// reader as the update of `serial` of the window `number`.
    pub fn pass(&self, number: u32, file: &OwnedFd, size: u32, serial: u32) {
        let args = [
            Argument::Uint(number),
            Argument::Fd(file.as_raw_fd()),
            Argument::Uint(size),
            Argument::Uint(serial),
        ];
        self.send(event::TREE, args);
    }

    /// The program of `what` describes it no more: the reader is
    /// told the window is gone, and of it again, with another number,
    /// when the desktop is next settled, so that it keeps nothing of
    /// what the window held.
    pub fn undescribed(&mut self, what: &Described) {
        let Some(at) = self.known.iter().position(|known| known.what == *what) else { return };
        let gone = self.known.swap_remove(at);
        self.send(event::WINDOW_GONE, [Argument::Uint(gone.number)]);
    }

    /// A key of the code `code` (input(2)) was pressed with the reader
    /// key held, and with Shift if `shift`.
    pub fn key(&self, code: u16, shift: bool) {
        let held = if shift { HELD_SHIFT } else { 0 };
        self.send(event::KEY, [Argument::Uint(code.into()), Argument::Uint(held)]);
    }

    /// A key went to the program that has the keyboard: `what` is all
    /// the reader hears of it.
    pub fn typed(&self, what: Went) {
        self.send(event::TYPED, [Argument::Uint(what as u32)]);
    }

    /// A key of the desktop's did what `words` say: a reader that
    /// listens says them when the desktop next settles.
    pub fn did(&mut self, words: &str) {
        if self.listens() {
            self.did.push(words.to_owned());
        }
    }

    /// `words` are said at once, in place of what waits to be, if a reader
    /// listens.
    pub fn say_now(&mut self, words: &str) {
        if self.listens() {
            self.say(Speech::Now(words.to_owned()));
        }
    }

    /// What the reader asked to have said, and the text screen it last
    /// sent whole, since this was last asked.
    pub fn take(&mut self) -> (Vec<Speech>, Option<Screen>) {
        (core::mem::take(&mut self.speech), self.screen.take())
    }

    /// Where the reader reads, on the desktop, and in what, if it marks a
    /// place of a window or a panel that shows or of the desktop.
    pub fn mark(
        &self,
        windows: &Windows,
        panels: &Surfaces,
    ) -> Option<(Rectangle<i32, Logical>, ReadIn<'_>)> {
        let (number, area) = self.mark?;
        if number == protocol::OWN {
            return Some((area, ReadIn::Own));
        }
        let known = self.known.iter().find(|known| known.number == number)?;
        let (at, of) = match &known.what {
            Described::Window(window) => {
                let framed = windows.framed(window).filter(|framed| !framed.minimized())?;
                (framed.geometry_at(), ReadIn::Window(window))
            }
            Described::Panel(surface, _) => (panels.of(surface)?.at(), ReadIn::Panel),
        };
        Some((Rectangle::new(at + area.loc, area.size), of))
    }

    /// The reader's object `object` of `version` is bound: it is told
    /// of everything when the desktop is next settled.
    fn bound(&mut self, object: ObjectId, version: u32) {
        self.unbound();
        (self.object, self.version) = (Some(object), version);
    }

    /// No reader listens any more: no program is asked for its tree,
    /// and nothing the reader asked for is kept.
    fn unbound(&mut self) {
        let spot = self.spot();
        for known in self.known.drain(..) {
            known.what.accessible().want(&self.display, spot);
        }
        *self = Reader { last: self.last, spots: self.spots, ..Reader::new(&self.display) };
    }

    /// The reader has `speech` said: at once and in the place of what
    /// waits if it is not plain, after it otherwise.
    fn say(&mut self, speech: Speech) {
        if !matches!(speech, Speech::Say(_) | Speech::Faster | Speech::Slower) {
            self.speech.retain(|waits| matches!(waits, Speech::Faster | Speech::Slower));
        }
        if self.speech.len() < SPEECH_MOST {
            self.speech.push(speech);
        }
    }

    /// Does what the reader asked with `request`. Returns whether what
    /// the screens show changed with it, and the window or the panel whose
    /// program was asked to do something for the person.
    fn asked(&mut self, request: &Message<ObjectId, OwnedFd>) -> (bool, Option<Described>) {
        match (request.opcode, &request.args[..]) {
            (request::READ, &[Argument::Uint(number), Argument::Uint(serial)]) => {
                let window = self.known.iter().find(|known| known.number == number);
                if let Some(known) = window
                    && known.what.accessible().read(serial)
                {
                    // All of it is read: its program may go on.
                    let listens = self.listens_to(&known.what);
                    known.what.accessible().want(&self.display, listens);
                }
            }
            (request::SAY, [Argument::Str(Some(said)), Argument::Uint(how)]) => {
                let said = said.to_string_lossy();
                let mut end = said.len().min(TEXT_MAX);
                while !said.is_char_boundary(end) {
                    end -= 1;
                }
                let said = said[..end].to_owned();
                if !said.is_empty() {
                    self.say(if *how == HOW_NOW { Speech::Now(said) } else { Speech::Say(said) });
                }
            }
            (request::STOP, []) => self.say(Speech::Stop),
            (request::RATE, &[Argument::Uint(up)]) => {
                self.say(if up == 0 { Speech::Slower } else { Speech::Faster });
            }
            (
                request::SCREEN,
                &[
                    Argument::Uint(columns),
                    Argument::Uint(rows),
                    Argument::Uint(x),
                    Argument::Uint(y),
                ],
            ) => match Shape::of(columns, rows, x, y) {
                Some(shape) => self.rows.start(shape),
                None => self.rows = Rows::default(),
            },
            (request::ROW, [Argument::Str(Some(row))]) => {
                // A row of no screen is dropped.
                if let Ok(Some(screen)) = self.rows.row(&row.to_string_lossy()) {
                    self.screen = Some(screen);
                }
            }
            (
                request::ACT,
                &[Argument::Uint(number), Argument::Uint(node), Argument::Uint(action)],
            ) => {
                // The actions with an argument come by `act_on`.
                let action = Action::of(action).filter(|action| !action.has_argument());
                return (false, self.act(number, node, action, c""));
            }
            (
                request::ACT_ON,
                [
                    Argument::Uint(number),
                    Argument::Uint(node),
                    Argument::Uint(action),
                    Argument::Str(Some(argument)),
                ],
            ) => {
                let action = Action::of(*action).filter(|action| action.has_argument());
                return (false, self.act(*number, *node, action, argument));
            }
            (
                request::MARK,
                &[
                    Argument::Uint(number),
                    Argument::Int(x),
                    Argument::Int(y),
                    Argument::Int(width),
                    Argument::Int(height),
                ],
            ) => {
                let near = |value: i32| value.clamp(-FAR, FAR);
                let area = Rectangle::new(
                    Point::from((near(x), near(y))),
                    (near(width), near(height)).into(),
                );
                let mark = (!area.is_empty()).then_some((number, area));
                return (core::mem::replace(&mut self.mark, mark) != mark, None);
            }
            (request::NO_MARK, []) => return (self.mark.take().is_some(), None),
            _ => {}
        }
        (false, None)
    }

    /// Asks the program of the window `number` to do `action`, if it is
    /// one, with the node `node`, and `argument`. Returns the window it
    /// was asked of.
    fn act(
        &self,
        number: u32,
        node: u32,
        action: Option<Action>,
        argument: &CStr,
    ) -> Option<Described> {
        let action = action?;
        let known = self.known.iter().find(|known| known.number == number)?;
        known.what.accessible().act(&self.display, node, action, argument);
        Some(known.what.clone())
    }

    /// Tells the reader of the windows of `windows` and the panels of
    /// `panels` it was not told of, of the windows whose title changed,
    /// and of those that are gone; then which has the keyboard, `keyed`,
    /// unless windowd's own thing has (`own_has`). Returns what is to be
    /// said of what changed of the window with the keyboard, and of the
    /// desktops.
    fn windows(
        &mut self,
        (windows, panels): (&Windows, &Surfaces),
        keyed: Option<&Described>,
        own_has: bool,
    ) -> Vec<Say> {
        let mut say = Vec::new();
        let all = windows.by_use();
        let is_there = |known: &Known| match &known.what {
            Described::Window(window) => all.iter().any(|framed| framed.window == *window),
            Described::Panel(..) => panels.all_named().any(|(_, panel)| panel == known.what),
        };
        let (there, gone): (Vec<Known>, Vec<Known>) =
            core::mem::take(&mut self.known).into_iter().partition(is_there);
        self.known = there;
        let had = self.keyboard;
        for known in gone {
            // A menu goes with each use of it, of which nothing is said.
            if had == Some(known.number) && matches!(known.what, Described::Window(_)) {
                say.push(Say { text: "closed".to_owned(), now: false });
            }
            self.send(event::WINDOW_GONE, [Argument::Uint(known.number)]);
        }
        let screens = windows.screens().len();
        // The window that has had the keyboard longest ago first, so
        // that the numbers follow the order the windows came in.
        for framed in all.iter().rev() {
            let Some(toplevel) = framed.window.toplevel() else { continue };
            let (title, program) = (name_of(windows, framed), app_of(toplevel));
            let shape = shape_of(windows, framed);
            let kind = match clients::kind_of(toplevel.wl_surface()) {
                Some(clients::Kind::App(_)) => Kind::App,
                Some(clients::Kind::Elevated) => Kind::Elevated,
                Some(clients::Kind::Own) | None => Kind::Own,
            };
            let tell = |reader: &Reader, number: u32| {
                let args = [
                    Argument::Uint(number),
                    text(&title),
                    text(&program),
                    Argument::Uint(kind as u32),
                ];
                reader.send(event::WINDOW, args);
            };
            let what = Described::Window(framed.window.clone());
            match self.known.iter_mut().find(|known| known.what == what) {
                Some(known) => {
                    let number = known.number;
                    let before = core::mem::replace(&mut known.shape, shape);
                    let renamed = known.title != title || known.program != program;
                    if renamed {
                        (known.title, known.program) = (title.clone(), program.clone());
                    }
                    if had == Some(number)
                        && let Some(words) = shape_words(before, shape, screens)
                    {
                        say.push(Say { text: words, now: false });
                    }
                    if renamed {
                        tell(self, number);
                    }
                }
                None => {
                    let number = self.next();
                    tell(self, number);
                    self.knows(Known { number, what, title, program, shape });
                }
            }
        }
        self.panels(panels);
        let has = keyed.filter(|_| !own_has).and_then(|what| self.number_of(what));
        let has = has.unwrap_or(protocol::OWN);
        if self.keyboard != Some(has) {
            self.keyboard = Some(has);
            if has != protocol::OWN
                && let Some(Described::Window(window)) = keyed
                && let Some(text) = tab_words(windows, window)
            {
                say.push(Say { text, now: false });
            }
            self.send(event::KEYBOARD, [Argument::Uint(has)]);
        }
        let desks: Vec<(String, usize)> = windows
            .desks()
            .rows
            .iter()
            .map(|(screen, row)| (screen.clone(), row.shown()))
            .collect();
        for (screen, shown) in &desks {
            let before = self.desks.iter().find(|(name, _)| name == screen);
            // A screen with no entry has the one desktop, the first.
            if before.map_or(0, |(_, shown)| *shown) != *shown {
                say.push(Say { text: format!("desktop {}", shown + 1), now: false });
            }
        }
        self.desks = desks;
        say
    }

    /// The number of the next window the reader is told of.
    fn next(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1).max(1);
        self.last
    }

    /// The reader was told of `known`: its program is asked for its tree.
    fn knows(&mut self, known: Known) {
        // Before the program is asked, the reader hears how it answers.
        if let Some(version) = known.what.accessible().speaks() {
            self.speaks(known.number, version);
        }
        known.what.accessible().want(&self.display, wanted::TREE | self.spot());
        self.known.push(known);
    }

    /// Tells the reader of the panels of `panels` that show and that it was
    /// not told of: as windows of desktopd's without a title. What the person
    /// calls one is in its tree; the name that desktopd gave it is for the log
    /// and for windowd's rules, and no word of theirs.
    fn panels(&mut self, panels: &Surfaces) {
        for (_, what) in panels.all_named() {
            if self.known.iter().any(|known| known.what == what) {
                continue;
            }
            let number = self.next();
            let args =
                [Argument::Uint(number), text(""), text(""), Argument::Uint(Kind::Own as u32)];
            self.send(event::WINDOW, args);
            self.knows(Known {
                number,
                what,
                title: String::new(),
                program: String::new(),
                shape: (Fills::Nothing, false, 0),
            });
        }
    }

    /// Sends the reader windowd's own tree, `own`, if it is another
    /// than the reader has, with `say` to be said: as the tree of
    /// window 0, in a file of its own.
    fn own(&mut self, own: &Own, mut say: Vec<Say>) {
        for (number, name) in own.acting() {
            if !self.acting.contains(number) {
                say.push(Say { text: format!("{name}, an AI client, is acting."), now: false });
            }
        }
        self.acting = own.acting().iter().map(|(number, _)| *number).collect();
        let notices = own.notices();
        for notice in &notices {
            if !self.notices.contains(notice) {
                say.push(Say { text: notice.clone(), now: false });
            }
        }
        self.notices = notices;
        let same = match (&self.card, own.card()) {
            (Some(before), Some(card)) => card.same_as(before),
            (before, card) => before.is_none() && card.is_none(),
        };
        if !same {
            self.card = own.card().cloned();
            say.extend(self.card.iter().map(|card| Say { text: card.said.clone(), now: false }));
        }
        let tree = own.update().written();
        if tree == self.own && say.is_empty() {
            return;
        }
        let update = Update { say, ..own.update() };
        let bytes = update.written();
        let Ok(size) = u32::try_from(bytes.len()) else { return };
        let file = MemoryFile::new().and_then(MemoryFile::into_fd).map(std::fs::File::from);
        let written = file.and_then(|mut file| file.write_all(&bytes).map(|()| file));
        // With no file to pass, the reader hears of it with the next
        // thing that changes.
        let Ok(file) = written else { return };
        self.own = tree;
        self.own_serial = self.own_serial.wrapping_add(1);
        self.pass(protocol::OWN, &file.into(), size, self.own_serial);
    }
}

/// What is said of `window` as the keyboard comes to it, if it shares its
/// frame: which tab it is, and whether it has changes not saved.
fn tab_words(windows: &Windows, window: &Window) -> Option<String> {
    let tabs = windows.tabs_of(window);
    let place = tabs.iter().position(|tab| tab == window).filter(|_| tabs.len() > 1)?;
    let edited = windows.framed(window).is_some_and(Framed::edited);
    let edited = if edited { ", not saved" } else { "" };
    Some(format!("tab {} of {}{edited}", place + 1, tabs.len()))
}

/// Tells the reader, if one listens, what the desktop is like now:
/// whether it is in front (`front`), its windows and which has the
/// keyboard, and windowd's own things, `own`.
pub fn settle(shell: &mut Shell, front: bool, own: &Own) {
    if !shell.reader.listens() {
        return;
    }
    let panel = shell.panel_with_keys();
    let panel = panel.and_then(|panel| shell.desktopd.surfaces.described(panel));
    let keyed = panel.or_else(|| shell.active().cloned().map(Described::Window));
    let Shell { reader, windows, desktopd, .. } = shell;
    if reader.front != Some(front) {
        reader.front = Some(front);
        reader.send(event::FRONT, [Argument::Uint(front.into())]);
    }
    let all = (&*windows, &desktopd.surfaces);
    let mut say = reader.windows(all, keyed.as_ref(), own.has_keys());
    say.extend(reader.did.drain(..).map(|text| Say { text, now: false }));
    reader.own(own, say);
}

/// The global, and the reader's bound object: both keep nothing.
#[derive(Debug)]
struct Global;

/// Offers the reader's protocol on `display`, to the reader's
/// connection alone. The global stays for as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&READER, READER.version, Arc::new(Global))
}

impl GlobalHandler<Shell> for Global {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        // Who a program is, is what windowd took it in as: the reader
        // is the one it started itself. No other is offered the
        // global, and none can bind it.
        data.downcast_ref::<Peer>().is_some_and(|peer| peer.serves() == Some(Serves::Reader))
    }

    fn bind(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        // The reader binds once. Were it to bind again, the newer
        // object is the one that hears.
        let version = handle.object_info(object.clone()).map_or(1, |info| info.version);
        shell.reader.bound(object, version);
        shell.changed.windows = true;
        self
    }
}

impl ObjectData<Shell> for Global {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        if shell.reader.object.as_ref() == Some(&request.sender_id) {
            let (shows, acted) = shell.reader.asked(&request);
            shell.changed.windows |= shows;
            if let Some(surface) = acted.and_then(|what| what.surface()) {
                shell.brought_to(&surface);
            }
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        if shell.reader.object == Some(object) {
            shell.reader.unbound();
            shell.changed.windows = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: (Fills, bool, usize) = (Fills::Nothing, false, 0);

    #[test]
    fn what_a_key_did_to_a_window_is_said_by_its_name() {
        let left = Fills::Zone(Zone::Half(Side::Left));
        let corner = Fills::Zone(Zone::Quarter(Side::Right, Level::Lower));
        let said = |before, now| shape_words(before, now, 2);
        assert_eq!(said(FREE, (Fills::All, false, 0)).as_deref(), Some("maximized"));
        assert_eq!(said((Fills::All, false, 0), FREE).as_deref(), Some("restored"));
        assert_eq!(said(FREE, (left, false, 0)).as_deref(), Some("left half"));
        assert_eq!(
            said((left, false, 0), (corner, false, 0)).as_deref(),
            Some("bottom right quarter")
        );
        assert_eq!(said(FREE, (Fills::Screen, false, 0)).as_deref(), Some("full screen"));
        assert_eq!(said(FREE, (Fills::Nothing, true, 0)).as_deref(), Some("minimized"));
        assert_eq!(said(FREE, (Fills::Nothing, false, 1)).as_deref(), Some("screen 2"));
        // A window that shows again is named when it has the keyboard.
        assert_eq!(said((Fills::All, true, 0), (Fills::All, false, 0)), None);
        assert_eq!(said(FREE, FREE), None);
        // With one screen there is no other to be on.
        assert_eq!(shape_words(FREE, (Fills::Nothing, false, 1), 1), None);
    }

    #[test]
    fn every_zone_has_a_name_of_its_own() {
        let mut names: Vec<&str> = Zone::ALL.into_iter().map(zone_name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Zone::ALL.len());
    }

    #[test]
    fn a_name_is_cut_where_a_letter_ends_and_holds_no_zero_byte() {
        let long = "é".repeat(NAME_MAX);
        let Argument::Str(Some(cut)) = text(&long) else { panic!("no string") };
        assert_eq!(cut.as_bytes().len(), NAME_MAX);
        let Argument::Str(Some(plain)) = text("a\0b") else { panic!("no string") };
        assert_eq!(plain.as_bytes(), b"ab");
    }
}
