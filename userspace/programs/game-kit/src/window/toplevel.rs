// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game's window: what it is to a window server, and what the game
//! asks of it.
//!
//! The window is the game's before it is the window server's: it keeps
//! its size, its scale, its scheme and its last picture whether a window
//! server shows it or not, so that it outlives one (ADRs 0865 and 0866).
//! What it is to a window server, its surface and what goes with it, is
//! made when there is one ([`Window::show`]) and let go when that one is
//! gone ([`Window::hide`]).
//!
//! What the window server tells is taken in by [`Window::came`] and kept
//! as what the game hears ([`Heard`]), in order, for the loop to give the
//! game. Nothing is drawn when something changes: the game says what
//! moves ([`Game::animating`]) or that it changed ([`Window::redraw`]),
//! and [`Window::draw`] has it painted once, when the window server has
//! shown the picture before. A window nothing is asked of costs
//! nothing.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::rc::Rc;

use sysapi::memory::MemoryFile;
use wayland_client::Proxy;
use wayland_client::protocol::wl_surface;
use wayland_protocols::wp::viewporter::client::wp_viewport;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};
use window_frame::letters::Letters;
use window_protocols::client::{self, Accessible, TitleBar};
use window_protocols::title_bar::{self, Scheme};

use super::access::{Described, Said, Tree};
use super::desktop::{Asked, Came, Desktop, Frame};
use super::pixels::Pixels;
use super::pointer::Pointer;
use super::scale::{Scale, pixels_of};
use super::{Button, Game, Heard, Setup, View};
use crate::keys::Key;

/// The name the window server knows the game's window again by, so
/// that it shows where it was (ADR 0729): the game has the one window.
const NAME: &str = "main";

/// What the window is to a window server.
#[derive(Debug)]
struct Shown {
    surface: wl_surface::WlSurface,
    role: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    viewport: Option<wp_viewport::WpViewport>,
    bar: Option<TitleBar>,
    /// Through which a screen reader is told what the window holds.
    accessible: Option<Accessible>,
    /// The configure the next drawing answers.
    serial: Option<u32>,
    /// Whether the window server said what the window is to be: until
    /// then it has no picture.
    configured: bool,
    /// Whether the window server has a picture it has not shown yet.
    awaited: bool,
    /// What the viewport was last told the window's size is.
    destination: (i32, i32),
}

/// The game's window.
#[derive(Debug)]
pub struct Window {
    setup: Setup,
    shown: Option<Shown>,
    pixels: Pixels,
    view: View,
    /// What the game is to hear, in order.
    outbox: VecDeque<Heard>,
    /// The keys that are down, by their codes.
    keys: Vec<u32>,
    keyboard: bool,
    minimized: bool,
    /// Whether the window server gave the window a size of its own, as it
    /// does when the window is maximized, full screen or sized by the
    /// person; otherwise the size is the game's.
    sized: bool,
    /// Where the pointer last was, in window units.
    at: (f64, f64),
    pointer: Pointer,
    /// Whether the game said something changed that it did not draw.
    redraw: bool,
    /// Whether the window was shown, and the window server went away.
    gone: bool,
    described: Described,
    /// Words to say beside the next update of the tree.
    saying: Vec<Said>,
}

impl Window {
    /// The window `setup` describes, which no window server shows yet.
    pub(super) fn new(setup: Setup, letters: Rc<dyn Letters>) -> Window {
        let view = View {
            scale: Scale::ONE,
            pixels: pixels_of(Scale::ONE, setup.size),
            units: setup.size,
            scheme: Scheme::default(),
            full: false,
            whole: false,
            letters,
        };
        Window {
            setup,
            shown: None,
            pixels: Pixels::default(),
            view,
            outbox: VecDeque::new(),
            keys: Vec::new(),
            keyboard: false,
            minimized: false,
            sized: false,
            at: (0.0, 0.0),
            pointer: Pointer::default(),
            redraw: false,
            gone: false,
            described: Described::default(),
            saying: Vec::new(),
        }
    }

    /// How the window looks: its size, its scale and its scheme.
    pub fn view(&self) -> &View {
        &self.view
    }

    /// Has the game painted at the next frame the window server is
    /// ready for, though nothing moves: a menu's row was chosen.
    pub fn redraw(&mut self) {
        self.redraw = true;
    }

    /// Asks for the window to fill its screen, or to be as it was. The
    /// window server answers with the view's size then
    /// ([`Heard::Changed`]).
    pub fn full_screen(&mut self, full: bool) {
        let Some(shown) = &self.shown else { return };
        if full {
            shown.toplevel.set_fullscreen(None);
        } else {
            shown.toplevel.unset_fullscreen();
        }
    }

    /// Asks for the window to be `units` wide and high, at least the
    /// setup's least size, as a game does when its board takes another
    /// size. A window the window server gave a size of its own, as when
    /// it is maximized, full screen or sized by the person, keeps it. The
    /// game hears [`Heard::Changed`] when the size does change.
    pub fn resize(&mut self, units: (i32, i32)) {
        let units = (units.0.max(self.setup.least.0), units.1.max(self.setup.least.1));
        if self.sized || units == self.view.units {
            return;
        }
        self.view.units = units;
        // Before its first configure the window takes its size from the
        // view, and fits its picture to it then.
        if self.shown.as_ref().is_some_and(|shown| shown.configured) {
            self.fit();
        }
    }

    /// Asks for the pointer to be held to the window, hidden, and for
    /// the mouse's own motion ([`Heard::Held`], [`Heard::Mouse`]).
    pub fn hold_pointer(&mut self) {
        self.pointer.hold();
    }

    /// Lets the pointer go again.
    pub fn release_pointer(&mut self) {
        self.pointer.release();
    }

    /// Whether a screen reader listens. A game builds the words it says
    /// only while one does.
    pub fn listens(&self) -> bool {
        let accessible = self.shown.as_ref().and_then(|shown| shown.accessible.as_ref());
        accessible.is_some_and(Accessible::wants_tree)
    }

    /// Has a screen reader say `words`: at once, over what was being
    /// said, if `now`, and after it otherwise. Nothing is said, or kept,
    /// while no reader listens.
    pub fn say(&mut self, words: &str, now: bool) {
        if self.listens() {
            self.saying.push(Said { text: words.to_owned(), now });
        }
    }

    /// What the game has yet to hear, the oldest first.
    pub(super) fn next_heard(&mut self) -> Option<Heard> {
        self.outbox.pop_front()
    }

    /// Tells the game the window server's `Close` wish: the person
    /// closed the window, or the game was asked to end.
    pub(super) fn wish_close(&mut self) {
        self.outbox.push_back(Heard::Close);
    }

    /// Makes the window at the window server, under the name that
    /// window server knows it again by, so that it shows where it last
    /// was (ADR 0729). The window server answers with what the window is
    /// to be ([`Window::came`]).
    ///
    /// # Errors
    ///
    /// When the window server offers no windows.
    pub(super) fn show(&mut self, desktop: &Desktop) -> io::Result<()> {
        let (told, handle) = (&desktop.told, desktop.handle());
        let (Some(compositor), Some(shell)) = (&told.compositor, &told.shell) else {
            return Err(io::Error::other("the window server offers no windows"));
        };
        let surface = compositor.create_surface(&handle, ());
        let role = shell.get_xdg_surface(&surface, &handle, ());
        let toplevel = role.get_toplevel(&handle, ());
        toplevel.set_app_id(self.setup.app_id.to_owned());
        toplevel.set_title(self.setup.title.to_owned());
        toplevel.set_min_size(self.setup.least.0, self.setup.least.1);
        // Without a viewport a picture is as large as it shows: the game
        // then draws in window units whatever the screen's scale is, and
        // does not ask for it.
        let viewport = told.viewporter.as_ref().map(|all| all.get_viewport(&surface, &handle, ()));
        // The scale and the choice of who draws the frame are told by
        // objects that go on until the window does: nothing is asked of
        // them again.
        if let Some(all) = told.fractions.as_ref().filter(|_| viewport.is_some()) {
            all.get_fractional_scale(&surface, &handle, ());
        }
        // The frame is the window server's, as for any program.
        if let Some(all) = &told.decorations {
            let decoration = all.get_toplevel_decoration(&toplevel, &handle, ());
            decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        }
        // A connection that is gone is found when it is read: a bar or a
        // name that could not be asked for is not a failure of its own.
        let backend = desktop.connection.backend();
        let registry = desktop.registry();
        // The bar is the window server's whole, with the window's title: the
        // game says that it draws no part of it, and learns its tone.
        let bars = told.title_bars.filter(|&(_, version)| version >= title_bar::bar::HINTS_SINCE);
        let bar = registry.as_ref().zip(bars).and_then(|(registry, global)| {
            let bar = TitleBar::of(&backend, registry, global, &toplevel.id()).ok()?;
            bar.keep_full().ok()?;
            Some(bar)
        });
        if let Some((registry, global)) = registry.as_ref().zip(told.names) {
            let _ = client::name_window(&backend, registry, global, &toplevel.id(), NAME);
        }
        // The program describes its windows in version 1, whose three
        // actions are all it takes.
        let accessible = registry.as_ref().zip(told.describes).and_then(|(registry, global)| {
            let global = (global.0, global.1.min(1));
            Accessible::of(&backend, registry, global, &toplevel.id()).ok()
        });
        // A commit with no picture asks for the first configure.
        surface.commit();
        self.shown = Some(Shown {
            surface,
            role,
            toplevel,
            viewport,
            bar,
            accessible,
            serial: None,
            configured: false,
            awaited: false,
            destination: (0, 0),
        });
        Ok(())
    }

    /// The window server is gone: the window is no window server's, and
    /// keeps its size and its picture. The keys that were down are up,
    /// and the pointer is free, as far as the game is concerned.
    pub(super) fn hide(&mut self) {
        self.keyboard_left();
        if self.pointer.gone() {
            self.outbox.push_back(Heard::Held(false));
        }
        self.shown = None;
        self.pixels.forget_buffers();
        self.described.forget();
        self.saying.clear();
        self.gone = true;
        self.outbox.push_back(Heard::Gone);
    }

    /// Notes that the view changed, once for what the game hears next.
    fn changed(&mut self) {
        self.redraw = true;
        if !matches!(self.outbox.back(), Some(Heard::Changed)) {
            self.outbox.push_back(Heard::Changed);
        }
    }

    /// Gives the picture the size the view's units and scale make.
    fn fit(&mut self) {
        self.view.pixels = pixels_of(self.view.scale, self.view.units);
        self.pixels.resize(self.view.pixels);
        self.changed();
    }

    /// Takes the scheme the title bar's tone names. Returns whether the
    /// view's scheme changed.
    fn look(&mut self) -> bool {
        let tone =
            self.shown.as_ref().and_then(|shown| shown.bar.as_ref()).and_then(TitleBar::tone);
        let Some(scheme) =
            tone.map(|tone| tone.scheme).filter(|scheme| *scheme != self.view.scheme)
        else {
            return false;
        };
        self.view.scheme = scheme;
        self.pixels.redo();
        true
    }

    /// The window server says what the window is to be from its next
    /// drawing, which answers `serial`.
    fn configure(&mut self, asked: Asked, serial: u32) {
        let Some(shown) = &mut self.shown else { return };
        let first = !std::mem::replace(&mut shown.configured, true);
        shown.serial = Some(serial);
        // A size left to the game is the one the window has.
        let pick = |asked: i32, own: i32| if asked > 0 { asked } else { own };
        let units = (pick(asked.size.0, self.view.units.0), pick(asked.size.1, self.view.units.1));
        self.sized = asked.size.0 > 0 || asked.size.1 > 0;
        let moved = first || units != self.view.units || asked.full != self.view.full;
        self.view.units = units;
        self.view.full = asked.full;
        if self.look() || moved {
            self.fit();
        }
        if std::mem::replace(&mut self.minimized, asked.suspended) != asked.suspended {
            self.outbox.push_back(Heard::Minimized(asked.suspended));
        }
        if std::mem::take(&mut self.gone) {
            // The window server that answered has none of the picture.
            self.pixels.resend();
            self.outbox.push_back(Heard::Back);
        }
    }

    /// The screen the window is on has the scale `scale`, in 120ths. A
    /// scale of 0, which the protocol never names, is not taken.
    fn rescale(&mut self, scale: u32) {
        let scale = Scale(scale);
        if scale.0 == 0 || scale == self.view.scale {
            return;
        }
        self.view.scale = scale;
        if self.shown.as_ref().is_some_and(|shown| shown.configured) {
            self.fit();
        }
    }

    /// Takes in what the window server said. Everything the game is to
    /// hear of it waits for [`Window::next_heard`].
    pub(super) fn came(&mut self, came: Came, desktop: &mut Desktop) {
        match came {
            // The window is made when the window server says all it
            // offers, which the loop sees to.
            Came::Ready => {}
            Came::Configure { asked, serial } => self.configure(asked, serial),
            Came::Close => self.wish_close(),
            Came::Scale(scale) => self.rescale(scale),
            Came::Shown => {
                if let Some(shown) = &mut self.shown {
                    shown.awaited = false;
                }
            }
            Came::Free(buffer) => self.pixels.given_back(buffer),
            Came::Keyboard(true) => {
                self.keyboard = true;
                self.outbox.push_back(Heard::Keyboard(true));
            }
            Came::Keyboard(false) => self.keyboard_left(),
            Came::Key { code, down } => self.key(code, down),
            Came::Entered(at) => {
                if self.pointer.holds() {
                    // The window server shows what it is asked after the
                    // pointer came, whatever it showed here before.
                    desktop.hide_pointer();
                }
                self.moved(at);
            }
            Came::Left => self.outbox.push_back(Heard::PointerLeft),
            Came::Moved(at) => self.moved(at),
            Came::Button { button, down } => {
                self.outbox.push_back(Heard::Button { button: Button(button), at: self.at, down });
            }
            Came::Mouse(by) => {
                if self.pointer.holds() {
                    self.outbox.push_back(Heard::Mouse { by });
                }
            }
            Came::Held(holds) => {
                if self.pointer.held(desktop, holds) {
                    self.outbox.push_back(Heard::Held(holds));
                }
            }
        }
    }

    /// A key went down or up.
    fn key(&mut self, code: u32, down: bool) {
        if down {
            if !self.keys.contains(&code) {
                self.keys.push(code);
            }
        } else {
            self.keys.retain(|held| *held != code);
        }
        self.outbox.push_back(Heard::Key { key: Key(code), down });
    }

    /// The keyboard went elsewhere: every key that was down is up.
    fn keyboard_left(&mut self) {
        for code in std::mem::take(&mut self.keys) {
            self.outbox.push_back(Heard::Key { key: Key(code), down: false });
        }
        if std::mem::take(&mut self.keyboard) {
            self.outbox.push_back(Heard::Keyboard(false));
        }
    }

    /// The pointer moved to `at`. While the window server holds it, it
    /// does not move.
    fn moved(&mut self, at: (f64, f64)) {
        self.at = at;
        if !self.pointer.holds() {
            self.outbox.push_back(Heard::Moved { at });
        }
    }

    /// Does what the game asked of the window server since the last
    /// turn: the pointer's holding, the scheme the title bar names, and
    /// what a screen reader asked of the window's items.
    pub(super) fn sync(&mut self, desktop: &mut Desktop) {
        if self.look() {
            self.changed();
        }
        let Some(shown) = &self.shown else { return };
        if !shown.configured {
            return;
        }
        if self.pointer.follow(desktop, &shown.surface) {
            self.outbox.push_back(Heard::Held(false));
        }
        let asked = shown.accessible.as_ref().map_or_default(Accessible::asked);
        for asked in asked {
            let (node, action) = (asked.node, asked.action);
            self.outbox.push_back(Heard::Asked { node, action });
        }
    }

    /// Tells a screen reader what the window holds, when one listens
    /// and the window is not as the reader was last told
    /// (dukovo-accessibility(7)). `tree` is asked for only then.
    pub(super) fn describe(&mut self, tree: impl FnOnce() -> Tree) {
        let Some(shown) = &self.shown else { return };
        let Some(accessible) = &shown.accessible else { return };
        let wanted = accessible.wants_tree();
        if !wanted || accessible.reader_began() {
            // Whoever listens next is told of everything.
            self.described.forget();
        }
        if !wanted {
            self.saying.clear();
            return;
        }
        if !shown.configured {
            return;
        }
        let said = std::mem::take(&mut self.saying);
        let Some(update) = self.described.update(&tree(), said) else { return };
        if !told(accessible, &update) {
            // The reader has less than was noted: it is told of
            // everything the next time.
            self.described.forget();
        }
    }

    /// Whether the window is ready for a picture and has a reason to
    /// make one: the window server shows the last, and the game moves,
    /// changed, or has a configure to be answered.
    fn is_due(&self, animating: bool) -> bool {
        let Some(shown) = &self.shown else { return false };
        shown.configured
            && !shown.awaited
            && (self.redraw
                || animating
                || self.pixels.whole()
                || self.pixels.changed()
                || shown.serial.is_some())
    }

    /// Has `game` paint what changed and sends the picture to the window
    /// server, with the answer to its last configure. Nothing is done
    /// while the window server has a picture it has not shown, and
    /// nothing is painted unless the game moves or said it changed.
    ///
    /// # Errors
    ///
    /// When a buffer's memory cannot be had or written.
    pub(super) fn draw(
        &mut self,
        game: &mut impl Game,
        animating: bool,
        desktop: &Desktop,
    ) -> io::Result<()> {
        let Some(shm) = &desktop.told.shm else { return Ok(()) };
        if !self.is_due(animating) {
            return Ok(());
        }
        if self.redraw || animating || self.pixels.whole() {
            self.redraw = false;
            self.view.whole = self.pixels.whole();
            let view = &self.view;
            self.pixels.paint(|canvas| game.paint(canvas, view));
            self.view.whole = false;
        }
        let Some(shown) = &mut self.shown else { return Ok(()) };
        if self.view.units != shown.destination {
            if let Some(viewport) = &shown.viewport {
                viewport.set_destination(self.view.units.0, self.view.units.1);
            }
            shown.destination = self.view.units;
        }
        let handle = desktop.handle();
        let sent = self.pixels.send(&shown.surface, shm, &handle)?;
        if !sent && self.pixels.changed() {
            // The window server reads every buffer: the picture goes
            // when it gives one back.
            return Ok(());
        }
        if let Some(serial) = shown.serial.take() {
            shown.role.ack_configure(serial);
        }
        if sent {
            shown.surface.frame(&handle, Frame);
            shown.awaited = true;
        }
        shown.surface.commit();
        Ok(())
    }
}

/// Sends the update `bytes` to the reader through `accessible`, in a
/// memory file of its own. Returns whether it went.
fn told(accessible: &Accessible, bytes: &[u8]) -> bool {
    let Ok(size) = u32::try_from(bytes.len()) else { return false };
    let file = MemoryFile::new().and_then(MemoryFile::into_fd).map(File::from);
    file.and_then(|mut file| file.write_all(bytes).map(|()| file))
        .is_ok_and(|file| accessible.update(file.as_fd(), size).is_ok())
}

#[cfg(test)]
mod tests {
    use window_frame::letters::Fixed;

    use super::*;

    const SETUP: Setup =
        Setup { app_id: "org.dukovo.test", title: "Test", size: (400, 300), least: (200, 150) };

    fn window() -> (Window, Desktop) {
        (Window::new(SETUP, Rc::new(Fixed::new())), Desktop::silent())
    }

    /// What the game has yet to hear.
    fn heard(window: &mut Window) -> Vec<Heard> {
        std::iter::from_fn(|| window.next_heard()).collect()
    }

    #[test]
    fn a_window_opens_at_the_size_its_setup_asks_for_at_the_scale_of_one() {
        let (window, _desktop) = window();
        let view = window.view();
        assert_eq!((view.units, view.pixels), ((400, 300), (400, 300)));
        assert_eq!((view.scale, view.scheme, view.full), (Scale::ONE, Scheme::Dark, false));
    }

    #[test]
    fn a_key_is_told_by_its_evdev_code_with_down_or_up() {
        let (mut window, mut desktop) = window();
        window.came(Came::Key { code: 17, down: true }, &mut desktop);
        window.came(Came::Key { code: 17, down: false }, &mut desktop);
        assert_eq!(
            heard(&mut window),
            [Heard::Key { key: Key::W, down: true }, Heard::Key { key: Key::W, down: false },]
        );
    }

    #[test]
    fn when_the_keyboard_leaves_each_key_held_goes_up_before_it_is_told() {
        let (mut window, mut desktop) = window();
        window.came(Came::Keyboard(true), &mut desktop);
        window.came(Came::Key { code: 30, down: true }, &mut desktop);
        window.came(Came::Key { code: 32, down: true }, &mut desktop);
        window.came(Came::Key { code: 30, down: true }, &mut desktop);
        window.came(Came::Key { code: 32, down: false }, &mut desktop);
        heard(&mut window);
        window.came(Came::Keyboard(false), &mut desktop);
        // Only the A key is still down, and it is told once.
        assert_eq!(
            heard(&mut window),
            [Heard::Key { key: Key::A, down: false }, Heard::Keyboard(false)]
        );
        // A keyboard that was not the window's leaves nothing to tell.
        window.came(Came::Keyboard(false), &mut desktop);
        assert_eq!(heard(&mut window), []);
    }

    #[test]
    fn a_button_is_told_with_the_place_the_pointer_was_last_at() {
        let (mut window, mut desktop) = window();
        window.came(Came::Entered((10.5, 20.0)), &mut desktop);
        window.came(Came::Moved((30.25, 40.5)), &mut desktop);
        window.came(Came::Button { button: 0x110, down: true }, &mut desktop);
        window.came(Came::Button { button: 0x111, down: false }, &mut desktop);
        window.came(Came::Left, &mut desktop);
        assert_eq!(
            heard(&mut window),
            [
                Heard::Moved { at: (10.5, 20.0) },
                Heard::Moved { at: (30.25, 40.5) },
                Heard::Button { button: Button::LEFT, at: (30.25, 40.5), down: true },
                Heard::Button { button: Button::RIGHT, at: (30.25, 40.5), down: false },
                Heard::PointerLeft,
            ]
        );
    }

    #[test]
    fn the_buttons_are_their_evdev_codes() {
        assert_eq!(Button::LEFT, Button(0x110));
        assert_eq!(Button::RIGHT, Button(0x111));
        assert_eq!(Button::MIDDLE, Button(0x112));
    }

    #[test]
    fn a_held_pointer_tells_the_mouse_s_motion_and_not_the_pointer_s() {
        let (mut window, mut desktop) = window();
        window.came(Came::Mouse((3.0, 4.0)), &mut desktop);
        assert_eq!(heard(&mut window), []);
        window.came(Came::Held(true), &mut desktop);
        window.came(Came::Held(true), &mut desktop);
        window.came(Came::Moved((5.0, 6.0)), &mut desktop);
        window.came(Came::Mouse((-1.5, 0.25)), &mut desktop);
        assert_eq!(heard(&mut window), [Heard::Held(true), Heard::Mouse { by: (-1.5, 0.25) }]);
        window.came(Came::Held(false), &mut desktop);
        window.came(Came::Moved((7.0, 8.0)), &mut desktop);
        window.came(Came::Mouse((9.0, 9.0)), &mut desktop);
        assert_eq!(heard(&mut window), [Heard::Held(false), Heard::Moved { at: (7.0, 8.0) }]);
    }

    #[test]
    fn a_window_server_that_goes_frees_the_keys_and_the_pointer_and_says_so() {
        let (mut window, mut desktop) = window();
        window.came(Came::Keyboard(true), &mut desktop);
        window.came(Came::Key { code: 57, down: true }, &mut desktop);
        window.came(Came::Held(true), &mut desktop);
        heard(&mut window);
        window.hide();
        assert_eq!(
            heard(&mut window),
            [
                Heard::Key { key: Key::SPACE, down: false },
                Heard::Keyboard(false),
                Heard::Held(false),
                Heard::Gone,
            ]
        );
        // The window keeps its size.
        assert_eq!(window.view().units, (400, 300));
    }

    #[test]
    fn the_close_wish_comes_from_the_window_server_and_from_a_signal_alike() {
        let (mut window, mut desktop) = window();
        window.came(Came::Close, &mut desktop);
        window.wish_close();
        assert_eq!(heard(&mut window), [Heard::Close, Heard::Close]);
    }

    #[test]
    fn a_scale_is_kept_for_the_window_that_has_no_size_from_the_window_server_yet() {
        let (mut window, mut desktop) = window();
        window.came(Came::Scale(150), &mut desktop);
        window.came(Came::Scale(0), &mut desktop);
        assert_eq!(window.view().scale, Scale(150));
        // Nothing changed for the game: the window has not been shown.
        assert_eq!(heard(&mut window), []);
    }

    #[test]
    fn a_game_sizes_its_window_unless_the_window_server_did() {
        let (mut window, _desktop) = window();
        window.resize((640, 100));
        assert_eq!(window.view().units, (640, 150), "never below the least size");
        window.sized = true;
        window.resize((300, 200));
        assert_eq!(window.view().units, (640, 150));
    }

    #[test]
    fn nothing_is_said_while_no_reader_listens() {
        let (mut window, _desktop) = window();
        assert!(!window.listens());
        window.say("Hit the wall", true);
        assert!(window.saying.is_empty());
    }

    #[test]
    fn changes_to_the_view_are_told_once_for_each_turn() {
        let (mut window, _desktop) = window();
        window.changed();
        window.changed();
        assert_eq!(heard(&mut window), [Heard::Changed]);
        window.changed();
        assert_eq!(heard(&mut window), [Heard::Changed]);
        assert!(window.redraw);
    }
}
