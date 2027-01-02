// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's title bar, shared with the window's program
//! (`dukovo_title_bar_v1`, ADR 0720).
//!
//! A program that wants to draw a part of its window's title bar makes
//! a title bar object for the window. Whether it may is the person's to
//! say ([`crate::settings`]); the [`Shell`] settles it and tells the
//! program with the `bar` event, each time before a configure of the
//! window.
//!
//! Every window has a [`TitleBar`], with or without such an object:
//! whose the bar is as the program was last told, and as the program
//! last drew. The two differ from the configure that tells the program
//! until the commit that answers it, and the window's frame is drawn
//! as the program drew, so that frame and content never differ on the
//! screen.
//!
//! A program whose object is of the protocol's second version is told
//! the bar's [`Tone`] too, before the first `bar` event and whenever
//! the person's look changes it (ADR 0876).
//!
//! Every window also has what its program says of it from version 3
//! (ADR 1055): its [`Hints`], its aspect ratio and whether it stays
//! above the others, each the window's from its next commit. The
//! person's choice of Keep on top is kept here too, so a window with no
//! object has it as well. From version 4 it says how many rows below the
//! bar the frame goes on under, for a header of glass (ADR 1238), and
//! from version 5 that its title opens something (ADR 1250).
//!
//! The protocol is spoken from the tables of `window-protocols`, with
//! no code written by a tool.

use std::cell::{RefCell, RefMut};
use std::collections::VecDeque;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::Serial;
use window_frame::theme::Scheme;
use window_frame::{Bar, Colour, Layout, Rect, Theme};
use window_protocols::title_bar::{self, Kind, MANAGER, Mode, bar, manager};

use crate::look::Dress;
use crate::shell::Shell;

/// Further than any window reaches: a region a program names is kept
/// within this of the window's corner, so that no sum of its sides
/// leaves the numbers' range.
const FAR: i32 = 1 << 20;

/// The tone of the title bars, as a program is told it: the scheme,
/// and the colour in the middle of the bar's rows and the title's, of
/// the window the person works in, each as 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone {
    scheme: title_bar::Scheme,
    ground: u32,
    words: u32,
}

impl Tone {
    /// The tone of the bars drawn with `dress`.
    pub fn of(dress: &Dress) -> Tone {
        let theme = &dress.theme;
        let number = |colour: Colour| {
            u32::from(colour.red) << 16 | u32::from(colour.green) << 8 | u32::from(colour.blue)
        };
        let scheme = match dress.scheme {
            Scheme::Dark => title_bar::Scheme::Dark,
            Scheme::Light => title_bar::Scheme::Light,
            Scheme::HighContrast => title_bar::Scheme::HighContrast,
        };
        let (ground, words) = theme.bar_tone();
        Tone { scheme, ground: number(ground), words: number(words) }
    }
}

/// What a program says of its window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hints {
    /// No other program is shown the window.
    pub private: bool,
    /// The title and the close button have the dot of unsaved changes.
    pub edited: bool,
    /// The title opens something of the program's, which hears of a press
    /// on it.
    pub opens: bool,
    /// The program would have the frame's glass go on behind its command
    /// bar. From version 4 it says how far ([`TitleBar::glass`]), and
    /// the frame is drawn from that.
    pub glass: bool,
    /// What the window is for. A utility window has no taskbar entry.
    pub kind: Kind,
}

/// What a commit changed of what a program said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// Whether the window is kept above.
    pub above: bool,
    /// The aspect ratio.
    pub aspect: bool,
}

/// What a program is told of a title bar beside whose it is, in points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sizes {
    height: u32,
    /// What stays windowd's at the left and at the right.
    left: u32,
    right: u32,
}

impl Sizes {
    fn of(theme: &Theme) -> Sizes {
        let (left, right) = Layout::insets(theme);
        Sizes { height: theme.bar as u32, left: left as u32, right: right as u32 }
    }
}

/// Whose the title bar of one window is, and what its program says of
/// it.
#[derive(Debug)]
pub struct TitleBar {
    /// The program's title bar object for the window, while it has one,
    /// and whether it is of a version that hears the tone.
    object: Option<ObjectId>,
    toned: bool,
    /// Whether the object is of a version that hears `above`.
    hinted: bool,
    /// Whether the object hears what covers the window, and what it was
    /// last told: nothing is all zeros.
    hears_cover: bool,
    covered: [i32; 4],
    /// Whether the object draws no part of the bar.
    keeps_full: bool,
    /// What the program said, and what of it is the window's now.
    named_hints: Hints,
    hints: Hints,
    named_aspect: Option<f64>,
    aspect: Option<f64>,
    named_above: Option<bool>,
    above: bool,
    /// Whether the program was the last to change `above`, so that the
    /// choice goes with its object.
    above_by_program: bool,
    /// The sizes the object was sent with its last `bar` event, if it was
    /// sent any, and the tone it was last sent.
    sizes: Option<Sizes>,
    tone: Option<Tone>,
    /// The region the program last named, which is the window's from
    /// its next commit.
    named: Option<Rect>,
    /// The region the program draws.
    region: Option<Rect>,
    /// How many rows of the window below the title bar the program last
    /// said the frame goes on under, and how many are the window's now.
    named_glass: i32,
    glass: i32,
    /// What the program was told and has not drawn yet, each with the
    /// serial of the configure that followed.
    out: VecDeque<(Serial, Bar)>,
    /// Whose the bar is in what the program last drew.
    drawn: Bar,
}

impl TitleBar {
    /// The title bar of `window`.
    ///
    /// # Panics
    ///
    /// If it is taken while it is held already: every use here is over
    /// before the next begins.
    pub fn of(window: &Window) -> RefMut<'_, TitleBar> {
        window.user_data().get_or_insert(|| RefCell::new(TitleBar::new())).borrow_mut()
    }

    fn new() -> TitleBar {
        TitleBar {
            object: None,
            toned: false,
            hinted: false,
            hears_cover: false,
            covered: [0; 4],
            keeps_full: false,
            named_hints: Hints::default(),
            hints: Hints::default(),
            named_aspect: None,
            aspect: None,
            named_above: None,
            above: false,
            above_by_program: false,
            sizes: None,
            tone: None,
            named: None,
            region: None,
            named_glass: 0,
            glass: 0,
            out: VecDeque::new(),
            drawn: Bar::Full,
        }
    }

    /// What the program says of the window.
    pub fn hints(&self) -> Hints {
        self.hints
    }

    /// The width over height the window's content keeps, if any.
    pub fn aspect(&self) -> Option<f64> {
        self.aspect
    }

    /// Whether the window is kept above the others.
    pub fn above(&self) -> bool {
        self.above
    }

    /// Whether it is because the person keeps it there, and not its program.
    pub fn above_by_person(&self) -> bool {
        self.above && !self.above_by_program
    }

    /// Keeps the window above the others, or not, as the person asks,
    /// and tells a program that hears it if that is a change.
    pub fn keep_above(&mut self, display: &DisplayHandle, above: bool) {
        if std::mem::replace(&mut self.above, above) != above {
            self.above_by_program = false;
            self.say_above(display);
        }
    }

    /// Tells a program that hears it whether the window is kept above.
    pub fn say_above(&self, display: &DisplayHandle) {
        let Some(object) = self.object.as_ref().filter(|_| self.hinted) else { return };
        send(display, object, bar::ABOVE, &[u32::from(self.above)]);
    }

    /// Tells the program of a press on the window's title, which is at
    /// `at` from the corner of the window's geometry.
    pub fn say_pressed(&self, display: &DisplayHandle, serial: Serial, at: Rect) {
        let Some(object) = self.object.as_ref().filter(|_| self.hints.opens) else { return };
        let serial = Argument::Uint(serial.into());
        let place = [at.x, at.y, at.w, at.h].map(Argument::Int);
        let args = std::iter::once(serial).chain(place).collect();
        say(display, Message { sender_id: object.clone(), opcode: bar::TITLE_PRESSED, args });
    }

    /// Tells a program that hears it what of its window is covered, from
    /// the corner of the window's geometry, if that changed: all zeros is
    /// nothing.
    pub fn say_covered(&mut self, display: &DisplayHandle, covered: [i32; 4]) {
        let Some(object) = self.object.as_ref().filter(|_| self.hears_cover) else { return };
        if std::mem::replace(&mut self.covered, covered) != covered {
            let args = covered.map(Argument::Int).into_iter().collect();
            say(display, Message { sender_id: object.clone(), opcode: bar::COVERED, args });
        }
    }

    /// Whether the window's program asks to share the bar.
    pub fn asked(&self) -> bool {
        self.object.is_some() && !self.keeps_full
    }

    /// Whose the bar is as the program was last told.
    pub fn told(&self) -> Bar {
        self.out.back().map_or(self.drawn, |(_, bar)| *bar)
    }

    /// Whose the bar is in what the program last drew, and the region
    /// the program draws of a bar that is shared, from the corner of
    /// the window's geometry.
    pub fn drawn(&self) -> (Bar, Option<Rect>) {
        match self.drawn {
            Bar::Full => (Bar::Full, None),
            Bar::Shared => (Bar::Shared, self.region),
        }
    }

    /// How many rows of the window below the title bar the frame goes on
    /// under, in what the program last drew.
    pub fn glass(&self) -> i32 {
        self.glass
    }

    /// The program committed the window's surface, having answered the
    /// configure of `answered` and those before it. What the program
    /// said of the window is the window's now. Returns what of it
    /// changed.
    pub fn committed(&mut self, display: &DisplayHandle, answered: Option<Serial>) -> Applied {
        self.region = self.named;
        self.glass = self.named_glass;
        self.hints = self.named_hints;
        let aspect = std::mem::replace(&mut self.aspect, self.named_aspect) != self.named_aspect;
        let above = self.named_above.take().filter(|above| *above != self.above);
        if let Some(above) = above {
            self.keep_above(display, above);
            self.above_by_program = true;
        }
        while let Some((serial, bar)) = self.out.front().copied()
            && answered.is_some_and(|answered| answered.is_no_older_than(&serial))
        {
            self.drawn = bar;
            self.out.pop_front();
        }
        Applied { above: above.is_some(), aspect }
    }

    /// Whether the program is to hear that the bar is `bar`'s, with the
    /// sizes of `theme` and in the tone `tone`: it was last told
    /// otherwise, or its object has heard nothing yet.
    pub fn owes(&self, theme: &Theme, bar: Bar, tone: Tone) -> bool {
        let unheard =
            self.sizes != Some(Sizes::of(theme)) || (self.toned && self.tone != Some(tone));
        bar != self.told() || (self.object.is_some() && unheard)
    }

    /// Tells the program's object, if there is one, that the bar is
    /// `bar`'s, with the sizes of `theme`: first the tone, if the
    /// object hears it and was last told another.
    pub fn tell(&mut self, display: &DisplayHandle, theme: &Theme, bar: Bar, tone: Tone) {
        let Some(object) = &self.object else { return };
        if self.toned && self.tone != Some(tone) {
            send(display, object, bar::TONE, &[tone.scheme as u32, tone.ground, tone.words]);
            self.tone = Some(tone);
        }
        let mode = match bar {
            Bar::Full => Mode::Full,
            Bar::Shared => Mode::Shared,
        };
        let sizes = Sizes::of(theme);
        send(display, object, bar::BAR, &[mode as u32, sizes.height, sizes.left, sizes.right]);
        self.sizes = Some(sizes);
    }

    /// The program draws as it was told from its commit that answers
    /// the configure of `serial`, or, for a window that has had no
    /// configure yet, from its first.
    pub fn sent(&mut self, bar: Bar, serial: Option<Serial>) {
        match serial {
            Some(serial) => self.out.push_back((serial, bar)),
            None => self.drawn = bar,
        }
    }
}

/// Sends the event `opcode` with `args` from `object`.
fn send(display: &DisplayHandle, object: &ObjectId, opcode: u16, args: &[u32]) {
    let args = args.iter().copied().map(Argument::Uint).collect();
    say(display, Message { sender_id: object.clone(), opcode, args });
}

/// Sends `event`. An object whose program is gone hears nothing.
fn say(display: &DisplayHandle, event: Message<ObjectId, RawFd>) {
    let _ = display.backend_handle().send_event(event);
}

/// The global, and each program's bound manager: a manager keeps
/// nothing.
#[derive(Debug)]
struct Manager;

/// A program's title bar object for the window whose own surface is
/// `surface`, or for none: the window was gone when it was made.
#[derive(Debug)]
struct Object {
    surface: Option<WlSurface>,
}

impl Object {
    /// The window `object`, which this is the data of, is the title
    /// bar object of. A surface may have become another window's since
    /// the object was made; the object then does nothing more.
    fn window(&self, shell: &Shell, object: &ObjectId) -> Option<Window> {
        let window = shell.window_with(self.surface.as_ref()?)?;
        let its = TitleBar::of(&window).object.as_ref() == Some(object);
        its.then_some(window)
    }
}

/// Offers the title bar manager on `display`. The global stays for as
/// long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&MANAGER, MANAGER.version, Arc::new(Manager))
}

impl GlobalHandler<Shell> for Manager {
    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _manager: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

impl ObjectData<Shell> for Manager {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // The backend has held the arguments to the table: the other
        // request, `destroy`, has none and makes nothing.
        let [Argument::NewId(object), Argument::Object(toplevel)] = &request.args[..] else {
            return None;
        };
        debug_assert_eq!(request.opcode, manager::GET_TITLE_BAR);
        let display = DisplayHandle::from(handle.clone());
        let window = XdgToplevel::from_id(&display, toplevel.clone())
            .ok()
            .and_then(|toplevel| shell.window_of_toplevel(&toplevel));
        let Some(window) = window else { return Some(Arc::new(Object { surface: None })) };
        let has = TitleBar::of(&window).object.is_some();
        if has {
            let said = c"the toplevel has a title bar object already".to_owned();
            handle.post_error(request.sender_id, manager::ALREADY_EXISTS, said);
            return None;
        }
        let version = handle.object_info(object.clone()).map_or(1, |info| info.version);
        {
            let mut bar = TitleBar::of(&window);
            bar.object = Some(object.clone());
            bar.toned = version >= bar::TONE_SINCE;
            bar.hinted = version >= bar::HINTS_SINCE;
            bar.hears_cover = version >= bar::COVERED_SINCE;
            bar.covered = [0; 4];
            bar.keeps_full = false;
            bar.sizes = None;
            bar.tone = None;
            (bar.named, bar.named_glass) = (None, 0);
        }
        let surface = window.toplevel().map(|toplevel| toplevel.wl_surface().clone());
        shell.settle_bar(&window);
        TitleBar::of(&window).say_above(&display);
        Some(Arc::new(Object { surface }))
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _manager: ObjectId,
    ) {
    }
}

impl ObjectData<Shell> for Object {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy` has no arguments, and is told of in `destroyed`.
        if request.opcode == bar::DESTROY {
            return None;
        }
        let window = self.window(shell, &request.sender_id)?;
        match (request.opcode, &request.args[..]) {
            (
                bar::SET_REGION,
                &[Argument::Int(x), Argument::Int(y), Argument::Int(width), Argument::Int(height)],
            ) => {
                let near = |value: i32| value.clamp(-FAR, FAR);
                let named = Rect::new(near(x), near(y), near(width), near(height));
                TitleBar::of(&window).named = (!named.is_empty()).then_some(named);
            }
            (bar::SET_HINTS, &[Argument::Uint(flags), Argument::Uint(kind)]) => {
                let version = handle.object_info(request.sender_id.clone());
                let version = version.map_or(1, |info| info.version);
                let opens = if version >= bar::OPENS_SINCE { bar::OPENS } else { 0 };
                let known = bar::PRIVATE | bar::EDITED | bar::GLASS | opens;
                let kind = Kind::of(kind).filter(|_| flags & !known == 0);
                let Some(kind) = kind else {
                    let said = c"a flag or a kind that is not named".to_owned();
                    handle.post_error(request.sender_id, bar::INVALID_HINTS, said);
                    return None;
                };
                TitleBar::of(&window).named_hints = Hints {
                    private: flags & bar::PRIVATE != 0,
                    edited: flags & bar::EDITED != 0,
                    opens: flags & bar::OPENS != 0,
                    glass: flags & bar::GLASS != 0,
                    kind,
                };
            }
            (bar::SET_ABOVE, &[Argument::Uint(above)]) => {
                TitleBar::of(&window).named_above = Some(above != 0);
            }
            (bar::SET_ASPECT, &[Argument::Fixed(ratio)]) => {
                let ratio = f64::from(ratio) / 256.0;
                if ratio != 0.0 && !bar::ASPECTS.contains(&ratio) {
                    let said = c"an aspect ratio outside 0.05 to 20".to_owned();
                    handle.post_error(request.sender_id, bar::INVALID_ASPECT, said);
                    return None;
                }
                TitleBar::of(&window).named_aspect = (ratio != 0.0).then_some(ratio);
            }
            (bar::SET_GLASS, &[Argument::Uint(rows)]) => {
                TitleBar::of(&window).named_glass = rows.min(FAR as u32) as i32;
            }
            (bar::KEEP_FULL | bar::SHARE, []) => {
                TitleBar::of(&window).keeps_full = request.opcode == bar::KEEP_FULL;
                shell.settle_bar(&window);
            }
            _ => {}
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
        let Some(window) = self.window(shell, &object) else { return };
        let lowered = {
            let mut bar = TitleBar::of(&window);
            bar.object = None;
            (bar.named, bar.named_glass) = (None, 0);
            // What the program said of the window goes with the object:
            // that it is kept above too, unless the person was the last
            // to choose that.
            (bar.named_hints, bar.hints) = (Hints::default(), Hints::default());
            (bar.named_aspect, bar.aspect, bar.named_above) = (None, None, None);
            let lowered = std::mem::take(&mut bar.above_by_program) && bar.above;
            bar.above &= !lowered;
            lowered
        };
        if lowered {
            shell.windows.restack();
            shell.changed.windows = true;
        }
        shell.settle_bar(&window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar() -> TitleBar {
        TitleBar::new()
    }

    /// A display with no program, to say events to.
    fn display() -> DisplayHandle {
        static DISPLAY: std::sync::OnceLock<
            std::sync::Mutex<smithay::reexports::wayland_server::Display<()>>,
        > = std::sync::OnceLock::new();
        let display = DISPLAY.get_or_init(|| {
            std::sync::Mutex::new(smithay::reexports::wayland_server::Display::new().unwrap())
        });
        display.lock().unwrap().handle()
    }

    #[test]
    fn the_bar_is_as_drawn_until_the_program_answers_what_it_was_told() {
        let mut bar = bar();
        let (first, second) = (Serial::from(7), Serial::from(9));
        bar.sent(Bar::Shared, Some(first));
        bar.sent(Bar::Full, Some(second));
        assert_eq!((bar.told(), bar.drawn().0), (Bar::Full, Bar::Full));
        // A commit that answers an older configure changes nothing.
        bar.committed(&display(), Some(Serial::from(6)));
        assert_eq!(bar.drawn().0, Bar::Full);
        bar.committed(&display(), Some(first));
        assert_eq!((bar.told(), bar.drawn().0), (Bar::Full, Bar::Shared));
        bar.committed(&display(), Some(Serial::from(8)));
        assert_eq!(bar.drawn().0, Bar::Shared);
        // One that answers a later configure answers those before it.
        bar.committed(&display(), Some(Serial::from(12)));
        assert_eq!((bar.told(), bar.drawn().0), (Bar::Full, Bar::Full));
        assert!(bar.out.is_empty());
    }

    #[test]
    fn a_window_with_no_configure_yet_draws_as_it_is_told() {
        let mut bar = bar();
        bar.sent(Bar::Shared, None);
        assert_eq!((bar.told(), bar.drawn().0), (Bar::Shared, Bar::Shared));
        let dress = Dress::default();
        let tone = Tone::of(&dress);
        assert!(!bar.owes(&dress.theme, Bar::Shared, tone));
        assert!(bar.owes(&dress.theme, Bar::Full, tone));
    }

    #[test]
    fn the_tone_is_the_scheme_with_the_bars_middle_and_the_titles_colour() {
        let dress = Dress::default();
        let tone = Tone::of(&dress);
        let front = dress.theme.tone(true, false);
        let middle = front.fill.at(dress.theme.bar / 2, 900);
        let (red, green, blue) = (tone.ground >> 16, (tone.ground >> 8) & 0xff, tone.ground & 0xff);
        assert_eq!(tone.scheme, title_bar::Scheme::Dark);
        assert_eq!(
            (red, green, blue),
            (middle.red.into(), middle.green.into(), middle.blue.into())
        );
        assert_eq!(tone.words, 0xff_ffff);
        let mut light = dress;
        light.scheme = Scheme::Light;
        assert_eq!(Tone::of(&light).scheme, title_bar::Scheme::Light);
    }

    #[test]
    fn a_region_is_the_windows_from_the_next_commit_and_of_a_shared_bar_alone() {
        let mut bar = bar();
        let region = Rect::new(40, 4, 200, 28);
        bar.named = Some(region);
        bar.sent(Bar::Shared, None);
        assert_eq!(bar.drawn(), (Bar::Shared, None));
        bar.committed(&display(), None);
        assert_eq!(bar.drawn(), (Bar::Shared, Some(region)));
        bar.sent(Bar::Full, None);
        assert_eq!(bar.drawn(), (Bar::Full, None));
    }
}
