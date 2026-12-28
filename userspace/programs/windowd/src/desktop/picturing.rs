// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps of a picture of the screen (ADR 1211): who may take one, the
//! input while the person marks, and the pixels handed on to be saved.
//!
//! A picture is asked for by a Print key of the person's, by desktopd with
//! the serial of a press of theirs, or by a window's own menu. It is passed
//! over while the session is locked, the desktop is not in front, a card is
//! up or another picture is being marked.

use input::abi::{BTN_LEFT, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_UP};
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::backend::ObjectId;
#[cfg(test)]
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use sysapi::time::monotonic_ns;
use window_frame::Rect;
use window_protocols::capture::Reason;
use window_protocols::shell::{Layer, Shot};

use super::{Desktop, own_notice, shown};
use crate::capture::sign::Sign;
use crate::consent::Status;
use crate::constraints::{Held, Kind};
use crate::link::Link;
use crate::osd::OnScreen;
use crate::picture::Picture;
use crate::pointer::Shape;
use crate::scene::leave_out::{self, For, Has, Hides, LeaveOut, has, hides, places};
use crate::scene::{Behind, Scene};
use crate::screen_picture::marking::look::bar;
use crate::screen_picture::marking::{Does, Marking, Screen, Seen, Thing, Way};
use crate::screen_picture::saving::Png;
use crate::screen_picture::taking::{self, On, Pixels};
use crate::screen_picture::{Asked, Counting, HeldArrow, Shown, Stage, Taken, WAITING_MOST};
use crate::screens::Pointing;
use crate::shell_protocol::Desktopd;
use crate::shell_protocol::surfaces::Panel;
use crate::tips::Help;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// The pictures that were taken since this was last asked, for `main`
    /// to have saved.
    pub fn take_pictures(&mut self) -> Vec<Taken> {
        std::mem::take(&mut self.picturing.taken)
    }

    /// The clipboard holds the picture `png` from now on.
    pub fn copy_picture(&mut self, png: Png) {
        self.shell.clipboard.copy_picture(png);
        self.settle();
    }

    /// What the person marks, if they do, and the seconds that are left
    /// until they mark again.
    #[cfg(test)]
    pub fn picturing(&self) -> (Option<&Marking>, Option<u32>) {
        let left = match &self.picturing.stage {
            Some(Stage::Counting(counting)) => Some(counting.left()),
            _ => None,
        };
        (self.picturing.marking(), left)
    }

    /// Whether a picture may be taken now.
    pub(super) fn lets_picture(&self) -> bool {
        self.shows_here() && self.shell.cards.area().is_none() && self.picturing.stage.is_none()
    }

    /// Whether the screens show this desktop, and not what windowd does not
    /// draw and has no picture of: the trusted prompt, the lock screen, the
    /// shield over a paused session, or another person's desktop.
    fn shows_here(&self) -> bool {
        !self.locked && self.screens.front()
    }

    /// The pictures of all screens as an app may have them, which shows them
    /// to others, or none while something else is in front.
    ///
    /// # Errors
    ///
    /// What the renderer fails with, as when a program cut its pixels short.
    #[cfg_attr(not(test), expect(dead_code, reason = "the tests of captures ask it"))]
    pub fn as_shared(&mut self) -> Result<Vec<Pixels>, PixmanError> {
        if !self.shows_here() {
            return Ok(Vec::new());
        }
        let on = self.screens.as_pictured();
        self.stills(&on, For::Others)
    }

    /// The window of `surface` as an app that captures it has it, drawn at
    /// once and whole.
    #[cfg(test)]
    pub fn window_alone(&mut self, surface: &WlSurface) -> Result<Pixels, PixmanError> {
        self.glaze_over_plates(For::Others)?;
        let windows = &self.shell.windows;
        let framed = windows.of_surface(surface).and_then(|window| windows.framed(window));
        taking::window(&mut self.renderer, windows, framed.unwrap())
    }

    /// Takes the picture `asked` for, or has the person mark one. One that
    /// may not be taken is passed over.
    pub(super) fn take_picture(&mut self, asked: Asked) {
        if !self.lets_picture() {
            return;
        }
        let at = self.shell.pointer_at();
        let done = match asked {
            Asked::Shot(Shot::Part) => self.mark(at, None),
            Asked::Shot(Shot::Screen) => self.picture_screen(at),
            Asked::Shot(Shot::Window) => match self.shell.active().cloned() {
                Some(window) => self.picture_window(&window, For::Person, None),
                None => {
                    self.tell("No picture", "No window is worked in.");
                    Ok(())
                }
            },
            Asked::Window(window) => self.picture_window(&window, For::PersonOfOne, None),
        };
        self.say_failed(done);
    }

    /// Tells the person why no picture was taken where the renderer failed,
    /// as it does when a program cut its pixels short.
    pub(super) fn say_failed(&mut self, done: Result<(), PixmanError>) {
        if let Err(why) = done {
            self.said.push(format!("no picture of the screen was taken: {why}"));
            self.tell("No picture", "The screen could not be drawn. Try again.");
        }
    }

    fn tell(&mut self, title: &str, body: &str) {
        self.notified(monotonic_ns(), own_notice(title, body));
    }

    /// The pictures of the screens `on` for `whom` as they are now, with the
    /// pointer if the person wants it in theirs. What a frame shows for a moment is not in
    /// them ([`crate::scene::leave_out`]), nor is what the magnifier makes
    /// larger.
    pub(super) fn stills(&mut self, on: &[On], whom: For) -> Result<Vec<Pixels>, PixmanError> {
        if self.shell.windows.draw_for(None) {
            // The frames are drawn for the magnifier, and are again once
            // the desktop settles.
            let active = self.shell.active().cloned();
            self.shell.windows.redraw(active.as_ref(), None, None);
        }
        let leaves = self.glaze_over_plates(whom)?;
        let own = whom == For::Person && self.picturing.pointer;
        self.with_scene(&leaves, |renderer, scene, pointing| {
            let pointing = own.then_some(pointing);
            on.iter().map(|on| taking::screen(renderer, scene, on, pointing)).collect()
        })
    }

    /// What `draw` makes of what the screens show, without what `leaves`
    /// leaves out, and of the pointer. The frames of glass are drawn over the plates by then
    /// ([`Desktop::glaze_over`]).
    pub(super) fn with_scene<T>(
        &mut self,
        leaves: &LeaveOut,
        draw: impl FnOnce(&mut PixmanRenderer, &Scene<'_>, &Pointing<'_>) -> Result<T, PixmanError>,
    ) -> Result<T, PixmanError> {
        let Desktopd { surfaces: panels, wallpapers, .. } = &self.shell.desktopd;
        let (offered, overs) = (self.manager.picture_places(), self.manager.overs());
        let elsewhere: Vec<_> = self.shell.cards.over_elsewhere().collect();
        let live = self.live();
        let scene = Scene {
            windows: &self.shell.windows,
            panels,
            wallpapers,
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
            mark: None,
            locator: None,
            drag_edge: None,
            leaves: None,
            picturing: self.picturing.stage.as_ref(),
        };
        let scene = scene.pictured(leaves);
        scene.glaze_panels(&mut self.renderer)?;
        let pointing = Pointing {
            at: self.shell.pointer_at(),
            shown: shown(self.own, &self.shell),
            picture: self.pointer_picture,
            turn: self.turn,
            own: &self.pictures,
        };
        draw(&mut self.renderer, &scene, &pointing)
    }

    /// What a picture for `whom` leaves out. The glass of the frames shows
    /// the plates of that beneath it then, and none of the windows they stand
    /// for: the next frame looks beneath it again.
    fn glaze_over_plates(&mut self, whom: For) -> Result<LeaveOut, PixmanError> {
        let leaves =
            LeaveOut::new(&self.shell.windows, whom, self.shell.text_input.takes_secrets());
        self.glaze_over(&leaves)?;
        Ok(leaves)
    }

    /// Has the glass of the frames show the plates of `leaves`.
    pub(super) fn glaze_over(&mut self, leaves: &LeaveOut) -> Result<(), PixmanError> {
        let Desktopd { surfaces: panels, wallpapers, .. } = &self.shell.desktopd;
        let behind = Behind { panels, wallpapers, leaves: Some(leaves) };
        let preview = self.manager.preview();
        self.shell.windows.glaze(&mut self.renderer, preview, behind).map(|_| ())
    }

    /// Where something lies over the windows: the desktop's own panels, and
    /// what windowd shows itself.
    pub(super) fn over_windows(&self) -> Vec<Rectangle<i32, Logical>> {
        let (windows, panels) = (&self.shell.windows, &self.shell.desktopd.surfaces);
        let mut over = Vec::new();
        for screen in windows.space.outputs() {
            over.extend(panels.shown(Layer::Top, screen).map(Panel::area));
            // The taskbar lies under a window that fills the screen.
            if windows.over_panels(&screen.name()) == 0 {
                over.extend(panels.shown(Layer::Panel, screen).map(Panel::area));
            }
        }
        let level = self.level.as_ref().map(OnScreen::over);
        let own = self.status.iter().map(Status::over).chain(level).chain(self.banners.overs());
        let own = own.chain(self.shell.numbers.overs()).chain(self.signs.iter().map(Sign::over));
        over.extend(own.map(|own| own.picture.lies(own.at)));
        over
    }

    /// Takes the screen the place `at` is on.
    fn picture_screen(&mut self, at: Point<f64, Logical>) -> Result<(), PixmanError> {
        let screens = self.screens.as_pictured();
        let on = screens.iter().find(|on| on.area.to_f64().contains(at)).or(screens.first());
        let Some(on) = on.copied() else { return Ok(()) };
        let stills = self.stills(&[on], For::Person)?;
        let left_out = places(&self.shell.windows, For::Person);
        let left_out = left_out.iter().filter(|place| place.overlaps(on.area)).count();
        for pixels in stills {
            self.keep_picture(pixels, left_out);
        }
        Ok(())
    }

    /// Takes `window` for `whom`, unless it is one that such a picture leaves
    /// out: the person is told why then. With `stood`, the screens as they
    /// stood when the person marked it, it is as it was then wherever nothing
    /// covered it.
    fn picture_window(
        &mut self,
        window: &Window,
        whom: For,
        stood: Option<&Shown>,
    ) -> Result<(), PixmanError> {
        let why = hides(&self.shell.windows, window);
        if has(leave_out::Thing::Window(why), whom) != Has::Itself {
            let why = if why == Some(Hides::Elevated) {
                "This window is an administrator's, and is in no picture."
            } else {
                "This window hides its contents. Its own menu has \
                 \u{201c}Take a picture of it\u{201d}."
            };
            self.tell("No picture", why);
            return Ok(());
        }
        self.glaze_over_plates(whom)?;
        let windows = &self.shell.windows;
        let Some(framed) = windows.framed(window) else {
            self.tell("No picture", "The window is gone.");
            return Ok(());
        };
        let mut pixels = taking::window(&mut self.renderer, windows, framed)?;
        let stood = stood.and_then(|shown| Some((shown, shown.uncovered(window, framed.frame())?)));
        if let Some((shown, at)) = stood {
            let screen = &shown.marking.screens()[at];
            let Rect { x, y, .. } = screen.pixels_of(framed.frame());
            if screen.zoom == framed.zoom() {
                taking::as_it_stood(&mut pixels, (x, y), &shown.stills[at], screen.size);
            }
        }
        self.keep_picture(pixels, 0);
        Ok(())
    }

    /// Keeps `pixels` for `main` to have saved, unless too many wait.
    fn keep_picture(&mut self, pixels: Pixels, left_out: usize) {
        if self.picturing.taken.len() >= WAITING_MOST {
            self.pictures_wait();
            return;
        }
        let folder = self.picturing.folder.clone();
        self.picturing.taken.push(Taken { pixels, left_out, folder });
        self.shell.reader.did("Picture taken");
    }

    /// Tells the person that a picture was not kept, as too many wait to be
    /// saved.
    pub fn pictures_wait(&mut self) {
        self.tell("No picture", "The pictures before it are still being saved.");
    }

    /// Has the person mark the part of a screen that the app of the capture
    /// `object` gets a picture of. The screens stand still as the app may
    /// have them, and the picture is of what they show once it is marked.
    pub(super) fn mark_for(&mut self, object: &ObjectId) {
        let done = self.mark(self.shell.pointer_at(), Some(object.clone()));
        if !self.picturing.marks() {
            self.shell.captures.end(object, Reason::Failed);
        }
        self.say_failed(done);
    }

    /// Has the screens stand still for the person, whose pointer is at
    /// `at`, to mark what they want: for the capture `for_app`, if it is for
    /// one, a part of a screen.
    fn mark(
        &mut self,
        at: Point<f64, Logical>,
        for_app: Option<ObjectId>,
    ) -> Result<(), PixmanError> {
        let on = self.screens.as_pictured();
        if on.is_empty() {
            return Ok(());
        }
        let whom = if for_app.is_some() { For::Others } else { For::Person };
        let ways = if for_app.is_some() { &Way::OF_AREA[..] } else { &Way::ALL };
        let stills = self.stills(&on, whom)?;
        let dress = self.shell.windows.dress().clone();
        let screens: Vec<Screen> = on
            .iter()
            .map(|&On { area, zoom, size }| Screen {
                area,
                zoom,
                size,
                bar: bar(&dress, zoom, size.0, ways),
            })
            .collect();
        let still =
            |(on, pixels): (&On, Pixels)| Picture::of_screen(on.zoom, on.size, &pixels.bytes);
        let stills = on.iter().zip(stills).map(still).collect();
        let mut over = self.over_windows();
        let seen = self.shell.windows.seen().into_iter().map(|(framed, frame)| {
            let covered = over.iter().any(|over| over.overlaps(frame));
            over.push(frame);
            (Seen { frame, title: framed.title().to_owned(), covered }, framed.window.clone())
        });
        let (seen, windows) = seen.unzip();
        let left_out = places(&self.shell.windows, whom);
        let marking = match for_app {
            Some(_) => Marking::of_area(screens, at),
            None => Marking::new(screens, seen, at),
        };
        self.picturing.held_at = self.holds_pointer().then_some(at);
        let does = if for_app.is_some() { "Mark what it gets" } else { "Take a picture" };
        self.shell.reader.did(does);
        self.picturing.for_app = for_app;
        self.shell.reader.did(&marking.says());
        let shown = Shown::new(&dress, marking, stills, windows, left_out);
        self.picturing.stage = Some(Stage::Marking(Box::new(shown)));
        self.shell.changed.windows = true;
        Ok(())
    }

    /// Whether a program holds the pointer where it is.
    pub(super) fn holds_pointer(&self) -> bool {
        matches!(self.shell.held, Some(Held { kind: Kind::Locked { .. }, .. }))
    }

    /// The key `code` went down while the person marks or points at a color.
    pub(super) fn marking_key(&mut self, time_ns: u64, code: u16, shift: bool, ctrl: bool) {
        let is_arrow = [KEY_LEFT, KEY_RIGHT, KEY_UP, KEY_DOWN].contains(&code);
        let due_ns = time_ns.saturating_add(u64::from(self.repeat.0) * 1_000_000);
        self.picturing.arrow = is_arrow.then_some(HeldArrow { code, due_ns, again: false });
        self.key_steps(time_ns, code, (shift, ctrl), true);
    }

    /// Does what the key `code` is for, with Shift and Ctrl held or not. With
    /// `says` the screen reader says where that led.
    fn key_steps(&mut self, time_ns: u64, code: u16, (shift, ctrl): (bool, bool), says: bool) {
        self.pointing_key(time_ns, code, shift, says);
        self.marks_on(time_ns, |marking| marking.key(code, shift, ctrl), says);
    }

    /// The arrow key that is held goes one step further, if that is due at
    /// `now_ns`. One step also where several are: a desktop that was busy
    /// goes no further than the person sees.
    fn arrow_goes_on(&mut self, now_ns: u64) {
        if self.picturing.due().is_none_or(|due| due > now_ns) {
            return;
        }
        let each_ns = 1_000_000_000 / u64::from(self.repeat.1.max(1));
        let Some(arrow) = &mut self.picturing.arrow else { return };
        (arrow.due_ns, arrow.again) = (now_ns.saturating_add(each_ns), true);
        let code = arrow.code;
        let held = self.shell.seat.get_keyboard().map(|keyboard| keyboard.modifier_state());
        let held = held.map_or((false, false), |held| (held.shift, held.ctrl));
        self.key_steps(now_ns, code, held, false);
    }

    /// The key `code` came up: an arrow goes no further, and a screen reader
    /// says where it went, which it does not say at each step.
    pub(super) fn marking_key_up(&mut self, code: u16) {
        let arrow = self.picturing.arrow.take_if(|arrow| arrow.code == code);
        if !arrow.is_some_and(|arrow| arrow.again) {
            return;
        }
        let says = match &self.picturing.stage {
            Some(Stage::Pointing(dropper)) => dropper.says(),
            Some(Stage::Marking(shown)) => shown.marking.says(),
            _ => return,
        };
        self.shell.reader.did(&says);
    }

    /// The button `code` went down or up with the pointer at `at`. Returns
    /// whether that is the marking's: a button that was down before it
    /// began goes up for whom it went down.
    pub(super) fn marking_button(
        &mut self,
        time_ns: u64,
        at: Point<f64, Logical>,
        code: u16,
        pressed: bool,
    ) -> bool {
        if !self.picturing.marks() {
            return false;
        }
        if pressed {
            // Its release is no program's either, should the marking be
            // over by then.
            self.on_banner.push(code);
        } else if let Some(was) = self.on_banner.iter().position(|other| *other == code) {
            self.on_banner.swap_remove(was);
        } else {
            return false;
        }
        self.pointing_button(time_ns, code, pressed);
        if code == BTN_LEFT {
            let does = |marking: &mut Marking| {
                if pressed { marking.pressed(at) } else { marking.released(at) }
            };
            self.marks_on(time_ns, does, false);
        }
        true
    }

    /// The pointer is to go to `at`. Returns whether the person marks: no
    /// program hears of the motion then.
    pub(super) fn marking_moves(&mut self, time_ns: u64, at: Point<f64, Logical>) -> bool {
        if !self.picturing.marks() {
            return false;
        }
        if let Some(pointer) = self.shell.seat.get_pointer() {
            pointer.set_location(at);
        }
        self.screens.point(at);
        self.pointing_moves(time_ns);
        self.marks_on(time_ns, |marking| marking.moved(at), false);
        true
    }

    /// Does what follows from `input` to the marking. With `says` the
    /// screen reader says what is lit then, as after a key.
    fn marks_on(&mut self, time_ns: u64, input: impl FnOnce(&mut Marking) -> Does, says: bool) {
        if self.picturing.driven && self.picturing.for_app.is_some() {
            return;
        }
        let Some(Stage::Marking(shown)) = &mut self.picturing.stage else { return };
        match input(&mut shown.marking) {
            Does::Nothing => {}
            Does::Changed => {
                shown.settle(self.shell.windows.dress());
                if says {
                    self.shell.reader.did(&shown.marking.says());
                }
                self.screens.stale();
            }
            Does::Takes(thing) => {
                let Some(Stage::Marking(shown)) = self.picturing.stage.take() else { return };
                if let Some(object) = self.picturing.for_app.take() {
                    let marked = match thing {
                        Thing::Part(on, part) => Some((shown.marking.screens()[on].area, part)),
                        Thing::Window(_) | Thing::Screen(_) => None,
                    };
                    self.marked_for(&object, marked);
                } else {
                    let done = self.taken(&shown, thing);
                    self.say_failed(done);
                }
                self.end_marking(time_ns);
            }
            Does::Later => {
                let on = shown.marking.screens()[shown.marking.on()];
                let counting =
                    Counting::new(self.shell.windows.dress(), time_ns, (on.area, on.zoom));
                self.picturing.stage = Some(Stage::Counting(counting));
                self.shell.reader.did("In 5 seconds");
                self.end_marking(time_ns);
            }
            Does::Leaves => {
                self.picturing.stage = None;
                if let Some(object) = self.picturing.for_app.take() {
                    self.marked_for(&object, None);
                }
                self.shell.reader.did("No picture taken");
                self.end_marking(time_ns);
            }
        }
        self.settle();
    }

    /// Takes `thing` of what `shown` has.
    fn taken(&mut self, shown: &Shown, thing: Thing) -> Result<(), PixmanError> {
        if let Thing::Window(at) = thing {
            return self.picture_window(&shown.windows[at], For::Person, Some(shown));
        }
        if let Some((pixels, left_out)) = shown.taken(thing) {
            self.keep_picture(pixels, left_out);
        }
        Ok(())
    }

    /// The desktop is the programs' again: the one under the pointer hears
    /// where it is, and one that held it has it back where it was.
    pub(super) fn end_marking(&mut self, time_ns: u64) {
        self.shell.changed.windows = true;
        let at = self.picturing.held_at.take().unwrap_or_else(|| self.shell.pointer_at());
        self.put(time_ns, at);
    }

    /// Whatever is under way of a picture ends without one: the session
    /// locks, the desktop goes to the back or its screens are others.
    pub(super) fn drop_marking(&mut self) {
        self.picturing.held_at = None;
        self.picturing.arrow = None;
        if let Some(object) = self.picturing.for_app.take() {
            // The app hears of the lock, if it is that.
            self.settle_captures();
            self.marked_for(&object, None);
            self.shell.captures.end_color(&object, Reason::Canceled);
        }
        if self.picturing.stage.take().is_some() {
            self.shell.changed.windows = true;
        }
    }

    /// Counts the seconds at `now_ns` until the person marks again, and has
    /// them mark once they are over. An arrow key that is held goes on.
    pub(super) fn picture_step(&mut self, now_ns: u64) {
        self.arrow_goes_on(now_ns);
        if let Some(Stage::Pointing(dropper)) = &mut self.picturing.stage {
            dropper.shows(now_ns);
        }
        let Some(Stage::Counting(counting)) = &mut self.picturing.stage else { return };
        if counting.due() > now_ns {
            return;
        }
        if !counting.step(self.shell.windows.dress(), now_ns) {
            self.picturing.stage = None;
            self.take_picture(Asked::Shot(Shot::Part));
        }
        self.shell.changed.windows = true;
        self.settle();
    }

    /// The shape the pointer shows while the person marks or points at a
    /// color: a cross, and an arrow over the marking's bar.
    pub(super) fn marking_shape(&self) -> Option<Shape> {
        if matches!(self.picturing.stage, Some(Stage::Pointing(_))) {
            return Some(Shape::Crosshair);
        }
        let marking = self.picturing.marking()?;
        let over_bar = marking.way_at(self.shell.pointer_at()).is_some();
        Some(if over_bar { Shape::Default } else { Shape::Crosshair })
    }
}
